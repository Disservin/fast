//! Shared application state: configuration, databases, repertoire, notes, toasts.

use crate::event_reader::spawn_job;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use chess_core::notation::numbered;
use db::{Database, NoteStore};
use engine::{EngineConfig, EngineId, EngineManager, EngineStatus};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, PathPromptOptions, SharedString, Task,
};
use trainer::{BookGap, GameLine, Leak, Repertoire, RepertoireIndex, find_book_gaps, find_leaks};

use crate::config::{Config, Paths};

/// One database file known to the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbEntry {
    pub path: PathBuf,
    pub name: SharedString,
    pub games: u64,
    /// The PGN file the database was last imported from, for "Re-import from file".
    pub source_file: Option<PathBuf>,
    /// Every game is in the position index, so Explorer and position search are complete.
    pub positions_ready: bool,
}

pub type PathCallback = Box<dyn FnOnce(Vec<PathBuf>, &mut App)>;

/// A file request waiting for the user to type a path.
pub struct PendingPath {
    pub title: SharedString,
    pub multiple: bool,
    pub on_paths: PathCallback,
}

/// A temporary notification about an operation.
#[derive(Clone)]
pub struct Toast {
    pub id: u64,
    pub text: SharedString,
    /// The saved file shown below the message, when applicable.
    pub path: Option<PathBuf>,
    /// An optional action the user can take from the notification.
    pub action: Option<ToastAction>,
}

/// What a toast does when its action is activated.
pub type ToastRun = std::rc::Rc<dyn Fn(&mut gpui::Window, &mut App)>;

/// A labelled action on either a toast button or the whole toast.
#[derive(Clone)]
pub struct ToastAction {
    pub label: SharedString,
    pub run: ToastRun,
    pub activate_on_toast_body: bool,
}

/// The message and presentation for a notification before it is queued.
struct ToastRequest {
    text: SharedString,
    kind: ToastKind,
}

/// The ways a notification can present information and offer an action.
enum ToastKind {
    Message,
    Button { label: SharedString, run: ToastRun },
    SavedFile(PathBuf),
}

/// Emitted when something other screens should re-read has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    Restored,
    BoardPrefs,
    Databases,
    Repertoire,
    Engines,
    /// Saved position notes changed outside the note being edited.
    Notes,
    /// New puzzles were found in the user's games.
    Puzzles,
}

pub struct AppModel {
    pub unsaved_config: bool,
    pub unsaved_repertoire: bool,
    pub pending_backup: Option<crate::backup::Archive>,
    pub paths: Paths,
    pub demo: bool,
    pub config: Config,
    pub databases: Vec<DbEntry>,
    pub repertoire: Repertoire,
    pub leaks: Vec<Leak>,
    pub gaps: Vec<BookGap>,
    pub notes: Option<NoteStore>,
    pub analyses: Option<crate::analysis_store::AnalysisStore>,
    pub toasts: Vec<Toast>,
    next_toast: u64,
    pub pending_path: Option<PendingPath>,
    leak_task: Option<Task<()>>,
    /// The search of the user's reviewed games for new puzzles, while it runs.
    puzzle_task: Option<Task<()>>,
    config_save_task: Option<Task<()>>,
    database_scan: Option<Task<()>>,
    /// The position index update running in the background, if any.
    pub position_indexing: Option<crate::position_index::PositionIndexing>,
    pub(crate) position_index_paused: crate::position_index::Paused,
    config_writer: Arc<crate::config_writer::ConfigWriter>,
    pub manager: EngineManager,
    pub engine_status: std::collections::BTreeMap<EngineId, EngineStatus>,
}

impl EventEmitter<ModelEvent> for AppModel {}

/// Asks for a file through the system dialog, falling back to a typed path when no
/// dialog service exists. `save_name` selects a save dialog with that default name.
pub fn pick_path(
    model: Entity<AppModel>,
    title: &'static str,
    save_name: Option<&str>,
    cx: &mut App,
    on_path: impl FnOnce(PathBuf, &mut App) + 'static,
) {
    pick_path_kind(
        model,
        title,
        save_name,
        false,
        false,
        cx,
        move |paths, cx| {
            if let Some(path) = paths.into_iter().next() {
                on_path(path, cx);
            }
        },
    );
}

/// Suggests a portable PGN filename from the collection's display name.
fn pgn_filename(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let clean = clean.trim().trim_matches('.').trim();
    let base = if clean.is_empty() { "database" } else { clean };
    let stem = base.split('.').next().unwrap_or(base).to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && matches!(stem.as_bytes()[3], b'1'..=b'9');
    let base = if reserved {
        format!("_{base}")
    } else {
        base.to_owned()
    };
    if base.to_ascii_lowercase().ends_with(".pgn") {
        base
    } else {
        format!("{base}.pgn")
    }
}

/// Opens Save As so the user chooses both a destination folder and an editable PGN filename.
pub fn save_pgn(
    model: Entity<AppModel>,
    collection_name: &str,
    cx: &mut App,
    on_path: impl FnOnce(PathBuf, &mut App) + 'static,
) {
    let filename = pgn_filename(collection_name);
    pick_path(model, "common.export_pgn", Some(&filename), cx, on_path);
}

/// Select several files in one native dialog.
pub fn pick_paths(
    model: Entity<AppModel>,
    title: &'static str,
    cx: &mut App,
    on_paths: impl FnOnce(Vec<PathBuf>, &mut App) + 'static,
) {
    pick_path_kind(model, title, None, false, true, cx, on_paths);
}

/// Select a directory using the platform's native folder dialog.
pub fn pick_directory(
    model: Entity<AppModel>,
    title: &'static str,
    cx: &mut App,
    on_path: impl FnOnce(PathBuf, &mut App) + 'static,
) {
    pick_path_kind(model, title, None, true, false, cx, move |paths, cx| {
        if let Some(path) = paths.into_iter().next() {
            on_path(path, cx);
        }
    });
}

fn pick_path_kind(
    model: Entity<AppModel>,
    title: &'static str,
    save_name: Option<&str>,
    directory: bool,
    multiple: bool,
    cx: &mut App,
    on_paths: impl FnOnce(Vec<PathBuf>, &mut App) + 'static,
) {
    let save_name = save_name.map(str::to_owned);
    let prompt = match save_name.as_deref() {
        Some(name) => {
            let dir = dirs::document_dir().unwrap_or_else(|| PathBuf::from("."));
            let answer = cx.prompt_for_new_path(&dir, Some(name));
            cx.background_spawn(async move {
                answer
                    .await
                    .map(|result| result.map(|path| path.map(|path| vec![path])))
            })
        }
        None => {
            let answer = cx.prompt_for_paths(PathPromptOptions {
                files: !directory,
                directories: directory,
                multiple,
                prompt: Some(ui::i18n::t(title).into()),
            });
            cx.background_spawn(answer)
        }
    };
    cx.spawn(async move |cx| match prompt.await {
        Ok(Ok(Some(paths))) => {
            cx.update(|cx| on_paths(paths, cx));
        }
        // Cancelled by the user.
        Ok(Ok(None)) => {}
        Ok(Err(err)) => {
            log::info!("no desktop file dialog: {err:#}");
            let native = cx
                .background_spawn(async move {
                    crate::file_dialog::pick(
                        ui::i18n::t(title),
                        save_name.as_deref(),
                        directory,
                        multiple,
                    )
                })
                .await;
            match native {
                Ok(paths) => {
                    if !paths.is_empty() {
                        cx.update(|cx| on_paths(paths, cx));
                    }
                }
                Err(err) => {
                    log::info!("no alternative native file dialog: {err:#}");
                    model.update(cx, |model, cx| {
                        model.pending_path = Some(PendingPath {
                            title: title.into(),
                            multiple,
                            on_paths: Box::new(on_paths),
                        });
                        cx.notify();
                    });
                }
            }
        }
        Err(_) => {}
    })
    .detach();
}

/// Days since the Unix epoch; the scheduler's clock.
pub fn today() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| (elapsed.as_secs() / 86_400) as i64)
        .unwrap_or(0)
}

impl AppModel {
    pub fn load(demo: bool) -> Self {
        let paths = Paths::resolve(demo);
        crate::opening_data::load(&paths.data_dir);
        let mut config = Config::load(&paths.config_file);
        if demo {
            crate::demo::prepare(&paths, &mut config);
        }
        ui::i18n::set_language(config.language);
        let mut repertoire: Repertoire = [
            paths.repertoire_file(),
            paths.repertoire_file().with_extension("previous"),
        ]
        .into_iter()
        .filter_map(|path| std::fs::read(path).ok())
        .find_map(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| Repertoire::new("My repertoire", true));
        repertoire.migrate_cards();
        let notes = match NoteStore::open(paths.notes_file()) {
            Ok(notes) => Some(notes),
            Err(err) => {
                log::error!("notes unavailable: {err}");
                None
            }
        };
        let analyses = match crate::analysis_store::AnalysisStore::open(paths.analysis_file()) {
            Ok(analyses) => Some(analyses),
            Err(err) => {
                log::error!("saved analysis unavailable: {err:#}");
                None
            }
        };
        let engine_status = config
            .engines
            .iter()
            .map(|engine| (engine.id, engine.idle_status()))
            .collect();
        let mut model = Self {
            unsaved_config: false,
            unsaved_repertoire: false,
            pending_backup: None,
            paths,
            demo,
            config,
            databases: Vec::new(),
            repertoire,
            leaks: Vec::new(),
            gaps: Vec::new(),
            notes,
            analyses,
            toasts: Vec::new(),
            next_toast: 0,
            pending_path: None,
            leak_task: None,
            puzzle_task: None,
            config_save_task: None,
            database_scan: None,
            position_indexing: None,
            position_index_paused: Default::default(),
            config_writer: Arc::default(),
            manager: EngineManager::default(),
            engine_status,
        };
        model.databases = scan_databases(&model.paths.databases_dir());
        model
    }

    /// Removes a reference database while keeping its file recoverable in the removed folder.
    pub fn remove_database(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if path == self.my_games_path() {
            return;
        }
        let removed_path = path.clone();
        let task = cx.background_spawn(async move {
            let connection = db::open_sqlite(&path)?;
            let busy: i64 =
                connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
            anyhow::ensure!(busy == 0, "database is busy");
            drop(connection);
            let directory = path
                .parent()
                .ok_or_else(|| anyhow::anyhow!("missing database directory"))?
                .join("removed");
            std::fs::create_dir_all(&directory)?;
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            for index in 1_u64.. {
                let destination = directory.join(format!("{name}-{index}.sqlite"));
                if !destination.exists() {
                    std::fs::rename(&path, destination)?;
                    break;
                }
            }
            Ok::<_, anyhow::Error>(())
        });
        let model = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = task.await;
            model.update(cx, |model, cx| match result {
                Ok(()) => {
                    model
                        .config
                        .accounts
                        .retain(|account| account.database != removed_path);
                    if model.config.explorer_default.as_ref() == Some(&removed_path) {
                        model.config.explorer_default = None;
                    }
                    model
                        .config
                        .database_sorts
                        .remove(&removed_path.to_string_lossy().to_string());
                    model.save_config(cx);
                    model.refresh_databases(cx);
                    model.refresh_leaks(cx);
                }
                Err(error) => model.toast(
                    format!(
                        "{}: {error}",
                        ui::i18n::t("app.model.could_not_remove_database")
                    ),
                    cx,
                ),
            });
        })
        .detach();
    }

    /// Re-scans the databases directory in the background, then announces the new list
    /// with [`ModelEvent::Databases`]. A newer scan replaces one still running.
    pub fn refresh_databases(&mut self, cx: &mut Context<Self>) {
        let dir = self.paths.databases_dir();
        self.database_scan = Some(spawn_job(
            cx,
            move || scan_databases(&dir),
            move |model, entries, cx| {
                model.databases = entries;
                model.database_scan = None;
                cx.emit(ModelEvent::Databases);
                model.update_position_indexes(cx);
            },
        ));
    }

    /// Whether a re-scan is running, so a database just created may be missing from the list.
    pub fn scanning_databases(&self) -> bool {
        self.database_scan.is_some()
    }

    /// The database holding the user's own games, created on demand.
    pub fn my_games_path(&self) -> PathBuf {
        self.paths.databases_dir().join("my_games.sqlite")
    }

    /// The first database that is not the user's own: the "reference" column.
    pub fn reference_db(&self) -> Option<&DbEntry> {
        let mine = self.my_games_path();
        self.databases.iter().find(|entry| entry.path != mine)
    }

    pub fn my_games(&self) -> Option<&DbEntry> {
        let mine = self.my_games_path();
        self.databases.iter().find(|entry| entry.path == mine)
    }

    pub fn set_engine_status(
        &mut self,
        id: EngineId,
        status: EngineStatus,
        cx: &mut Context<Self>,
    ) {
        self.engine_status.insert(id, status);
        cx.notify();
    }

    /// Changes which features use an engine, enabling or disabling it to match.
    pub fn set_engine_use(
        &mut self,
        id: EngineId,
        change: impl FnOnce(&mut EngineConfig),
        cx: &mut Context<Self>,
    ) {
        let Some(config) = self.engine_mut(id) else {
            return;
        };
        change(config);
        config.sync_enabled();
        let status = config.idle_status();
        self.engine_status.insert(id, status);
        self.save_config(cx);
        cx.emit(ModelEvent::Engines);
    }

    /// Shows a short notification.
    pub fn toast(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.push_toast(
            ToastRequest {
                text: text.into(),
                kind: ToastKind::Message,
            },
            cx,
        );
    }

    /// Shows a toast with a button, such as "Show details". It stays longer than a
    /// plain toast so there is time to use the button.
    pub fn toast_with_action(
        &mut self,
        text: impl Into<SharedString>,
        label: &str,
        run: impl Fn(&mut gpui::Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.push_toast(
            ToastRequest {
                text: text.into(),
                kind: ToastKind::Button {
                    label: ui::i18n::t(label).into(),
                    run: std::rc::Rc::new(run),
                },
            },
            cx,
        );
    }

    /// Shows where a file was saved and opens its folder when clicked.
    pub fn toast_for_file(
        &mut self,
        text: impl Into<SharedString>,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.push_toast(
            ToastRequest {
                text: text.into(),
                kind: ToastKind::SavedFile(path),
            },
            cx,
        );
    }

    /// Removes a toast at once, as after its action was used.
    pub fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|toast| toast.id != id);
        cx.notify();
    }

    /// Queues a notification and dismisses it once its display time elapses.
    fn push_toast(&mut self, request: ToastRequest, cx: &mut Context<Self>) {
        let (path, action) = match request.kind {
            ToastKind::Message => (None, None),
            ToastKind::Button { label, run } => (
                None,
                Some(ToastAction {
                    label,
                    run,
                    activate_on_toast_body: false,
                }),
            ),
            ToastKind::SavedFile(path) => {
                let action = path.parent().map(|folder| {
                    let folder = folder.to_path_buf();
                    ToastAction {
                        label: ui::i18n::t("open_folder").into(),
                        run: std::rc::Rc::new(move |_, _| crate::storage::reveal_folder(&folder)),
                        activate_on_toast_body: true,
                    }
                });
                (Some(path), action)
            }
        };

        let id = self.next_toast;
        self.next_toast += 1;
        let display_seconds = if action.is_some() { 10 } else { 5 };
        self.toasts.push(Toast {
            id,
            text: ui::i18n::t(&request.text).to_owned().into(),
            path,
            action,
        });

        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(display_seconds))
                .await;
            let _ = this.update(cx, |model, cx| {
                model.toasts.retain(|toast| toast.id != id);
                cx.notify();
            });
        })
        .detach();
    }

    /// Coalesce live resize events into one write after the drag settles.
    pub fn schedule_config_save(&mut self, cx: &mut Context<Self>) {
        self.unsaved_config = !self.demo;
        self.config_writer.changed();
        self.config_save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |model, cx| model.save_config(cx));
        }));
        cx.notify();
    }

    /// Saves a settings snapshot on a worker so disk flushes never pause interaction.
    pub fn save_config(&mut self, cx: &mut Context<Self>) {
        if self.demo {
            cx.notify();
            return;
        }
        self.unsaved_config = true;
        let writer = self.config_writer.clone();
        let revision = writer.changed();
        let config = self.config.clone();
        let path = self.paths.config_file.clone();
        self.config_save_task = Some(spawn_job(
            cx,
            move || writer.save(revision, &config, &path),
            move |model, result, cx| {
                if !model.config_writer.is_current(revision) {
                    return;
                }
                match result {
                    Ok(true) => model.unsaved_config = false,
                    Ok(false) => {}
                    Err(err) => model.toast(
                        format!(
                            "Settings remain unsaved: {err:#}. Check storage permissions and \
                             retry by changing the setting."
                        ),
                        cx,
                    ),
                }
            },
        ));
        cx.notify();
    }

    /// Lets app shutdown wait for the latest settings, including a pending debounce.
    pub fn finish_config_save(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        if self.unsaved_config {
            self.save_config(cx);
        }
        self.config_save_task.take()
    }

    /// Restores the backup waiting for confirmation on a background thread, replacing
    /// conflicting files when `replace` is set, then reloads the settings, repertoire and
    /// notes it brought back. On failure the backup stays pending so the user can retry.
    pub fn restore_pending_backup(&mut self, replace: bool, cx: &mut Context<Self>) {
        let Some(archive) = self.pending_backup.take() else {
            return;
        };
        self.config_save_task = None;
        self.config_writer.changed();
        let writer = self.config_writer.clone();
        let unsaved = self.unsaved_config.then(|| self.config.clone());
        let paths = self.paths.clone();
        let work = cx.background_spawn(async move {
            let restored = writer.exclusive(|| {
                if let Some(config) = &unsaved {
                    config.save(&paths.config_file)?;
                }
                archive.restore(&paths, replace)?;
                // Settings saves queued while the files were replaced are now stale.
                writer.changed();
                Ok(())
            });
            match restored {
                Ok(()) => {
                    let config = Config::load(&paths.config_file);
                    let repertoire = std::fs::read(paths.repertoire_file())
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<Repertoire>(&bytes).ok());
                    let notes = NoteStore::open(paths.notes_file()).ok();
                    Ok((config, repertoire, notes))
                }
                Err(err) => Err((err, archive)),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |model, cx| match result {
                Ok((config, repertoire, notes)) => {
                    model.unsaved_config = false;
                    model.config = config;
                    if let Some(repertoire) = repertoire {
                        model.repertoire = repertoire;
                    }
                    model.notes = notes;
                    model.refresh_databases(cx);
                    cx.emit(ModelEvent::Restored);
                    cx.emit(ModelEvent::Repertoire);
                    cx.emit(ModelEvent::BoardPrefs);
                    model.toast(
                        "Backup restored. Restart Fast to reload all settings and study state.",
                        cx,
                    );
                }
                Err((err, archive)) => {
                    model.pending_backup = Some(archive);
                    if model.unsaved_config {
                        model.save_config(cx);
                    }
                    model.toast(format!("Restore failed: {err:#}"), cx);
                }
            });
        })
        .detach();
        self.toast("Restoring backup…", cx);
        cx.notify();
    }

    pub fn save_repertoire(&mut self, cx: &mut Context<Self>) {
        self.unsaved_repertoire = true;
        match serde_json::to_string(&self.repertoire) {
            Ok(text) => {
                let path = self.paths.repertoire_file();
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(err) =
                    crate::persistence::atomic_write_checked(&path, text.as_bytes(), |bytes| {
                        serde_json::from_slice::<Repertoire>(bytes).is_ok()
                    })
                {
                    self.toast(format!("Repertoire remains unsaved: {err}. Check storage space and permissions, then retry Save."), cx);
                } else {
                    self.unsaved_repertoire = false;
                }
            }
            Err(err) => log::error!("could not serialise repertoire: {err}"),
        }
        cx.emit(ModelEvent::Repertoire);
        cx.notify();
    }

    pub fn note(&self, hash: u64) -> String {
        self.notes
            .as_ref()
            .and_then(|notes| notes.get(hash).ok())
            .unwrap_or_default()
    }

    /// Renames a note tag in the settings and in every saved note that carries it.
    pub fn rename_note_tag(&mut self, index: usize, name: &str, cx: &mut Context<Self>) {
        let Some(old) = self.config.note_tags.get(index).cloned() else {
            return;
        };
        if old == name {
            return;
        }
        if let Some(notes) = &self.notes
            && let Err(err) = notes.rename_tag(&old, name)
        {
            log::error!("could not rename note tag: {err}");
        }
        self.config.note_tags[index] = name.to_owned();
        self.save_config(cx);
        cx.emit(ModelEvent::Notes);
        cx.notify();
    }

    pub fn set_note(&self, hash: u64, text: &str) {
        if let Some(notes) = &self.notes
            && let Err(err) = notes.set(hash, text)
        {
            log::error!("could not save note: {err}");
        }
    }

    /// Recomputes `left_rep` for the user's games and the leak lists on a background
    /// thread, then tells screens to re-read. Collections can be large.
    pub fn refresh_leaks(&mut self, cx: &mut Context<Self>) {
        let path = self.my_games_path();
        if !path.exists() {
            self.leaks.clear();
            self.gaps.clear();
            return;
        }
        let players = self.config.my_names();
        let repertoire = self.repertoire.clone();
        self.leak_task = Some(spawn_job(
            cx,
            move || compute_leaks(&path, &players, &repertoire),
            move |model, result, cx| {
                match result {
                    Ok((leaks, gaps)) => {
                        model.leaks = leaks;
                        model.gaps = gaps;
                    }
                    Err(err) => log::error!("leak detection failed: {err:#}"),
                }
                cx.emit(ModelEvent::Databases);
            },
        ));
    }

    /// Turns the user's mistakes in reviewed games of My games into puzzles on a
    /// background thread, then tells the Puzzles tab. With `quiet`, only new puzzles are
    /// announced.
    pub fn find_puzzles(&mut self, quiet: bool, cx: &mut Context<Self>) {
        let names = self.config.my_names();
        if names.is_empty() {
            if !quiet {
                self.toast(ui::i18n::t("puzzles.library.set_player_name"), cx);
            }
            return;
        }
        let games = self.my_games_path();
        let store = self.paths.puzzles_file();
        self.puzzle_task = Some(spawn_job(
            cx,
            move || crate::puzzle_sources::mine_my_games(&store, &games, &names),
            move |model, result, cx| {
                model.puzzle_task = None;
                let text = match result {
                    Ok(0) if quiet => None,
                    Ok(0) => Some(ui::i18n::t("puzzles.library.no_new_mistakes").to_owned()),
                    Ok(added) => Some(ui::i18n::tf(
                        "puzzles.library.found_in_games",
                        &[&added.to_string()],
                    )),
                    Err(err) => {
                        log::error!("finding puzzles: {err:#}");
                        Some(ui::i18n::tf("puzzles.library.failed", &[&err.to_string()]))
                    }
                };
                if let Some(text) = text {
                    model.toast(text, cx);
                }
                cx.emit(ModelEvent::Puzzles);
            },
        ));
        cx.notify();
    }

    /// Whether the user's games are being searched for puzzles.
    pub fn finding_puzzles(&self) -> bool {
        self.puzzle_task.is_some()
    }

    pub fn engine(&self, id: EngineId) -> Option<&EngineConfig> {
        self.config.engines.iter().find(|engine| engine.id == id)
    }

    pub fn engine_mut(&mut self, id: EngineId) -> Option<&mut EngineConfig> {
        self.config
            .engines
            .iter_mut()
            .find(|engine| engine.id == id)
    }

    /// Engines to run in Analyse, in table order.
    pub fn analysis_engines(&self) -> Vec<EngineConfig> {
        self.config
            .engines
            .iter()
            .filter(|engine| engine.enabled && engine.use_analysis)
            .cloned()
            .collect()
    }

    /// The engine that analyses previewed lines, when the kibitz is on: the chosen
    /// one, or the first analysis engine.
    pub fn kibitz_engine(&self) -> Option<EngineConfig> {
        let kibitz = &self.config.kibitz;
        if !kibitz.enabled || self.demo {
            return None;
        }
        kibitz
            .engine
            .and_then(|id| self.engine(id).cloned())
            .or_else(|| self.analysis_engines().into_iter().next())
    }

    /// Engines offered as Play opponents.
    pub fn play_engines(&self) -> Vec<EngineConfig> {
        self.config
            .engines
            .iter()
            .filter(|engine| engine.enabled && engine.use_play)
            .cloned()
            .collect()
    }
}

/// Opens the raw-output window for a running engine, or says how to start it.
/// Every database in `dir` with its name, game count and source file: "My games" first,
/// then reference databases, each alphabetical. Unreadable files are skipped.
pub fn scan_databases(dir: &Path) -> Vec<DbEntry> {
    let mut entries = Vec::new();
    if let Ok(read) = std::fs::read_dir(dir) {
        for file in read.flatten() {
            let path = file.path();
            if path.extension().is_none_or(|ext| ext != "sqlite") {
                continue;
            }
            match Database::open(&path).and_then(|db| {
                Ok((
                    db.name()?,
                    db.game_count()?,
                    db.source_file()?,
                    db.position_index_ready()?,
                ))
            }) {
                Ok((name, games, source_file, positions_ready)) => entries.push(DbEntry {
                    path,
                    name: name.into(),
                    games,
                    source_file,
                    positions_ready,
                }),
                Err(err) => log::warn!("skipping {}: {err}", path.display()),
            }
        }
    }
    entries.sort_by_key(|entry| {
        let name = entry.name.to_string();
        let rank = if name == "My games" {
            0
        } else if name.starts_with("Reference") {
            1
        } else {
            2
        };
        (rank, file_key(&entry.path))
    });
    entries
}

/// Shows a toast through a handle to the model, for screens that hold one.
pub trait ToastExt {
    fn toast(&self, text: impl Into<SharedString>, cx: &mut App);
}

impl ToastExt for Entity<AppModel> {
    fn toast(&self, text: impl Into<SharedString>, cx: &mut App) {
        let text = text.into();
        self.update(cx, |model, cx| model.toast(text, cx));
    }
}

/// Changes the settings through a handle to the model and saves them.
pub trait ConfigExt {
    fn edit_config(&self, cx: &mut App, edit: impl FnOnce(&mut Config));
}

impl ConfigExt for Entity<AppModel> {
    fn edit_config(&self, cx: &mut App, edit: impl FnOnce(&mut Config)) {
        self.update(cx, |model, cx| {
            edit(&mut model.config);
            model.save_config(cx);
        });
    }
}

pub fn open_debug_window(model: &Entity<AppModel>, id: EngineId, cx: &mut App) {
    let (log, name) = {
        let model = model.read(cx);
        let name = model
            .engine(id)
            .map_or_else(|| "Engine".to_owned(), |config| config.name.clone());
        (model.manager.get(id).map(|handle| handle.log()), name)
    };
    match log {
        Some(log) => crate::debug_window::DebugWindow::open(&name, log, cx),
        None => model.toast(
            format!("{name} is not running. Turn it on for analysis to see its output."),
            cx,
        ),
    }
}

fn file_key(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Writes each game's deviation into the database and summarises the leaks.
pub fn compute_leaks(
    path: &Path,
    players: &[String],
    repertoire: &Repertoire,
) -> Result<(Vec<Leak>, Vec<BookGap>)> {
    let mut database = Database::open(path)?;
    let lines = database.player_lines(players)?;
    let index = RepertoireIndex::new(repertoire);
    database.in_transaction(|db| {
        for (id, sans, white, _) in &lines {
            let left = index
                .deviation(sans, *white)
                .map(|ply| numbered(ply as u32 + 1, sans[ply].trim_end_matches(['+', '#'])));
            db.set_left_rep(*id, left.as_deref())?;
        }
        Ok(())
    })?;
    let games: Vec<GameLine> = lines
        .into_iter()
        .map(|(_, sans, user_white, score)| GameLine {
            sans,
            user_white,
            score,
        })
        .collect();
    Ok((
        find_leaks(repertoire, &games),
        find_book_gaps(repertoire, &games),
    ))
}

/// A sensible display name and version from an engine's self-reported id.
pub fn split_engine_name(id_name: &str, fallback: &str) -> (String, String) {
    let text = id_name.trim();
    if text.is_empty() {
        return (fallback.to_owned(), String::new());
    }
    match text.split_once(' ') {
        Some((name, rest)) => {
            let version = rest.split_ascii_whitespace().next().unwrap_or("");
            if version.starts_with(|c: char| c.is_ascii_digit()) || version.starts_with("dev") {
                (name.to_owned(), version.to_owned())
            } else {
                (text.to_owned(), String::new())
            }
        }
        None => (text.to_owned(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    /// The scan lists "My games" first, then reference databases, then the rest, and
    /// skips files that are not databases.
    #[test]
    fn scan_lists_my_games_first_and_skips_other_files() {
        let dir = tempfile::tempdir().unwrap();
        for (file, name) in [
            ("b.sqlite", "Club games"),
            ("a.sqlite", "Reference: masters"),
            ("my.sqlite", "My games"),
        ] {
            db::Database::open(dir.path().join(file))
                .unwrap()
                .set_details(name, "")
                .unwrap();
        }
        std::fs::write(dir.path().join("notes.txt"), "not a database").unwrap();
        let entries = super::scan_databases(dir.path());
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_ref()).collect();
        assert_eq!(names, ["My games", "Reference: masters", "Club games"]);
        assert!(entries.iter().all(|entry| entry.games == 0));
        assert!(super::scan_databases(&dir.path().join("missing")).is_empty());
    }

    /// Collection names remain readable and safe as Windows and Linux save suggestions.
    #[test]
    fn pgn_save_names_are_portable() {
        assert_eq!(
            super::pgn_filename("Reference: OTB masters"),
            "Reference_ OTB masters.pgn"
        );
        assert_eq!(super::pgn_filename("Müller games"), "Müller games.pgn");
        assert_eq!(super::pgn_filename("games.PGN"), "games.PGN");
        assert_eq!(super::pgn_filename(" . "), "database.pgn");
        assert_eq!(super::pgn_filename("CON"), "_CON.pgn");
        assert_eq!(super::pgn_filename("a/b\\c"), "a_b_c.pgn");
    }

    use super::*;
    use db::{ImportControl, ImportOptions, import_games};

    #[test]
    fn engine_names_split_on_versions() {
        assert_eq!(
            split_engine_name("Stockfish 17.1", "x"),
            ("Stockfish".to_owned(), "17.1".to_owned())
        );
        assert_eq!(
            split_engine_name("Stockfish dev-20260101-abc", "x"),
            ("Stockfish".to_owned(), "dev-20260101-abc".to_owned())
        );
        assert_eq!(
            split_engine_name("Weird Engine", "x"),
            ("Weird Engine".to_owned(), String::new())
        );
        assert_eq!(
            split_engine_name("", "fallback"),
            ("fallback".to_owned(), String::new())
        );
    }

    #[test]
    fn leak_scan_marks_deviating_games() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mine.sqlite");
        let pgn = "[White \"me\"]\n[Black \"x\"]\n[Result \"0-1\"]\n\n1. e4 c5 2. c3 0-1\n\n\
                   [White \"me\"]\n[Black \"x\"]\n[Result \"1-0\"]\n\n1. e4 c5 2. Nf3 1-0\n";
        import_games(
            &path,
            pgn.as_bytes(),
            &ImportOptions::default(),
            &ImportControl::default(),
            |_| {},
        )
        .unwrap();
        let mut rep = Repertoire::new("r", true);
        rep.add_line(&["e4", "c5", "Nf3"]).unwrap();
        let (leaks, _) = compute_leaks(&path, &["me".to_owned()], &rep).unwrap();
        assert_eq!(leaks.len(), 1);
        assert_eq!(leaks[0].played, "c3");
        let database = Database::open(&path).unwrap();
        let ids = database.filtered_ids(&db::Filter::default()).unwrap();
        let rows = database.rows_by_ids(&ids).unwrap();
        let left: Vec<_> = rows.iter().map(|row| row.left_rep.clone()).collect();
        assert!(left.contains(&Some("2.c3".to_owned())));
        assert!(left.contains(&None));
    }
}
