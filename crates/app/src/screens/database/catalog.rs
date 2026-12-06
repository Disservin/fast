//! Figures for every database, for comparing them in the Databases view: games,
//! players, events, size and description, loaded in the background.

use super::*;

/// What the Databases view knows about one database beyond its list entry.
#[derive(Clone, Debug, Default)]
pub(super) struct Figures {
    pub stats: db::DatabaseStats,
    /// The file's size on disk, with its write-ahead log.
    pub bytes: u64,
    pub description: String,
}

/// A column the Databases table can be sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CatalogSort {
    /// The order of the database list.
    #[default]
    List,
    Name,
    Games,
    Players,
    Events,
    Size,
}

/// The figures loaded so far, and the table's order.
#[derive(Default)]
pub(super) struct Catalog {
    /// Each database's figures, with the game count they were counted at, so a
    /// database whose games changed is counted again.
    figures: HashMap<PathBuf, (u64, Figures)>,
    /// Databases being counted now.
    pending: std::collections::HashSet<PathBuf>,
    pub sort: CatalogSort,
    pub descending: bool,
}

impl Catalog {
    /// The figures of the database at `path`, once counted.
    pub(super) fn get(&self, path: &std::path::Path) -> Option<&Figures> {
        self.figures.get(path).map(|(_, figures)| figures)
    }

    /// Forgets a database's figures so they are counted again, as after its structure
    /// index changed.
    pub(super) fn invalidate(&mut self, path: &std::path::Path) {
        self.figures.remove(path);
    }

    /// Keeps a saved description without counting the database again.
    pub(super) fn set_description(&mut self, path: &std::path::Path, description: String) {
        if let Some((_, figures)) = self.figures.get_mut(path) {
            figures.description = description;
        }
    }

    /// Whether the database at `path` is being counted.
    pub(super) fn loading(&self, path: &std::path::Path) -> bool {
        self.pending.contains(path)
    }
}

/// Reads one database's figures.
fn count(path: &std::path::Path) -> anyhow::Result<Figures> {
    let database = Database::open(path)?;
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let bytes =
        std::fs::metadata(path)?.len() + std::fs::metadata(wal).map_or(0, |meta| meta.len());
    Ok(Figures {
        stats: database.database_stats()?,
        bytes,
        description: database.description()?,
    })
}

impl DatabaseScreen {
    /// Counts the databases whose figures are missing or out of date, one after another
    /// on a background task, showing each as soon as it is done.
    pub(super) fn refresh_catalog(&mut self, cx: &mut Context<Self>) {
        let entries = self.model.read(cx).databases.clone();
        let catalog = &mut self.catalog;
        catalog
            .figures
            .retain(|path, _| entries.iter().any(|entry| &entry.path == path));
        let wanted: Vec<(PathBuf, u64)> = entries
            .iter()
            .filter(|entry| {
                !catalog.pending.contains(&entry.path)
                    && catalog
                        .figures
                        .get(&entry.path)
                        .is_none_or(|(games, _)| *games != entry.games)
            })
            .map(|entry| (entry.path.clone(), entry.games))
            .collect();
        if wanted.is_empty() {
            return;
        }
        catalog
            .pending
            .extend(wanted.iter().map(|(path, _)| path.clone()));
        let (send, receive) = smol::channel::unbounded();
        let worker = cx.background_spawn(async move {
            for (path, games) in wanted {
                let figures = count(&path);
                if send.send_blocking((path, games, figures)).is_err() {
                    return;
                }
            }
        });
        // A count still running goes on; this one counts only the databases it lacks.
        cx.spawn(async move |this, cx| {
            while let Ok((path, games, figures)) = receive.recv().await {
                let _ = this.update(cx, |screen, cx| {
                    screen.catalog.pending.remove(&path);
                    match figures {
                        Ok(figures) => {
                            screen.catalog.figures.insert(path, (games, figures));
                        }
                        Err(err) => log::warn!("counting {}: {err}", path.display()),
                    }
                    cx.notify();
                });
            }
            worker.await;
        })
        .detach();
    }

    /// The databases in the table's order.
    pub(super) fn catalog_entries(&self, cx: &gpui::App) -> Vec<DbEntry> {
        let mut entries = self.model.read(cx).databases.clone();
        let catalog = &self.catalog;
        let figure =
            |entry: &DbEntry, pick: fn(&Figures) -> u64| catalog.get(&entry.path).map_or(0, pick);
        match catalog.sort {
            CatalogSort::List => {}
            CatalogSort::Name => entries.sort_by_key(|entry| entry.name.to_lowercase()),
            CatalogSort::Games => entries.sort_by_key(|entry| entry.games),
            CatalogSort::Players => {
                entries.sort_by_key(|entry| figure(entry, |figures| figures.stats.players))
            }
            CatalogSort::Events => {
                entries.sort_by_key(|entry| figure(entry, |figures| figures.stats.events))
            }
            CatalogSort::Size => {
                entries.sort_by_key(|entry| figure(entry, |figures| figures.bytes))
            }
        }
        if catalog.descending && catalog.sort != CatalogSort::List {
            entries.reverse();
        }
        entries
    }

    /// Sorts the Databases table by `sort`, reversing it when it is already sorted so.
    pub(super) fn sort_catalog(&mut self, sort: CatalogSort, cx: &mut Context<Self>) {
        let catalog = &mut self.catalog;
        if catalog.sort == sort {
            catalog.descending = !catalog.descending;
        } else {
            catalog.sort = sort;
            // Names read A to Z; figures biggest first.
            catalog.descending = sort != CatalogSort::Name;
        }
        cx.notify();
    }
}
