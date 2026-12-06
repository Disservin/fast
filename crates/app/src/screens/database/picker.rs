//! The bar across the top: the database picker and the actions on the shown database
//! itself, such as adding games, renaming, duplicating and removing it.

use gpui_component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    menu::DropdownMenu as _,
};

use super::*;

/// Creates an empty database file in `dir` under an unused file name and gives it the
/// user's name and description.
pub(super) fn new_database_file(
    dir: &std::path::Path,
    name: &str,
    description: &str,
) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for number in 1_u64.. {
        let path = dir.join(format!("custom-{number}.sqlite"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.into()),
        }
        Database::open(&path)?.set_details(name, description)?;
        return Ok(path);
    }
    unreachable!("an unused database file name")
}

/// A 28px button that opens a menu below it.
pub(super) fn menu_button(id: &'static str, label: &str) -> Button {
    Button::new(id)
        .label(ui::i18n::t(label).to_owned())
        .compact()
        .dropdown_caret(true)
        .h(px(28.))
}

/// The searchable database choice and the names it lists, kept in step with the
/// model's database list.
pub(super) struct Picker {
    select: TextSelect,
    entries: Vec<DbEntry>,
    /// The names shown, with a number added where two databases share a name.
    labels: Vec<SharedString>,
}

impl Picker {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DatabaseScreen>) -> Self {
        let select = cx.new(|cx| {
            gpui_component::select::SelectState::new(
                gpui_component::select::SearchableVec::<SharedString>::new(Vec::new()),
                None,
                window,
                cx,
            )
            .searchable(true)
        });
        Self {
            select,
            entries: Vec::new(),
            labels: Vec::new(),
        }
    }
}

impl DatabaseScreen {
    /// Shows the database chosen in the picker.
    pub(super) fn subscribe_picker(&mut self, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(
            &self.picker.select,
            |screen, _, event: &SelectEvent<_>, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                if let Some(index) = screen.picker.labels.iter().position(|item| item == label)
                    && let Some(entry) = screen.picker.entries.get(index)
                {
                    let path = entry.path.clone();
                    screen.select_database(path, cx);
                }
            },
        )
    }

    /// Keeps the picker in step with databases added, renamed or selected elsewhere.
    pub(super) fn sync_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.model.read(cx).databases.clone();
        if self.picker.entries != entries {
            let mut used = std::collections::HashSet::new();
            let labels: Vec<SharedString> = entries
                .iter()
                .map(|entry| {
                    let mut label = entry.name.to_string();
                    let mut number = 2;
                    while !used.insert(label.clone()) {
                        label = format!("{} ({number})", entry.name);
                        number += 1;
                    }
                    label.into()
                })
                .collect();
            self.picker.select.update(cx, |picker, cx| {
                picker.set_items(
                    gpui_component::select::SearchableVec::new(labels.clone()),
                    window,
                    cx,
                );
            });
            self.picker.entries = entries;
            self.picker.labels = labels;
        }
        let selected = self
            .picker
            .entries
            .iter()
            .position(|entry| Some(&entry.path) == self.selected_db.as_ref())
            .map(gpui_component::IndexPath::new);
        if self.picker.select.read(cx).selected_index(cx) != selected {
            self.picker.select.update(cx, |picker, cx| {
                picker.set_selected_index(selected, window, cx)
            });
        }
    }

    /// Whether this is My games, which keeps its name and cannot be removed, since
    /// saving games from Analyse looks for it.
    pub(super) fn is_my_games(&self, path: &std::path::Path, cx: &gpui::App) -> bool {
        path == self.model.read(cx).my_games_path()
    }

    /// The database picker with the game count and Add database beside it, and on the
    /// right, Add games and the Database menu for the shown database.
    pub(super) fn render_database_bar(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity();
        let rename_cancel = this.clone();
        h_flex()
            .min_h(px(56.))
            .flex_none()
            .w_full()
            .gap(px(12.))
            .px(px(16.))
            .py(px(10.))
            .bg(rgb(T.surface))
            .border_b_as(T.border)
            .child(section_label("common.database"))
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(
                        div()
                            .w(px(280.))
                            .min_w_0()
                            .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                                if event.keystroke.key == "escape" {
                                    rename_cancel.update(cx, |screen, cx| {
                                        screen.finish_rename(false, window, cx)
                                    });
                                }
                            })
                            .child(if let Some(rename) = &self.renaming {
                                text_input(&rename.input).into_any_element()
                            } else {
                                div()
                                    .bg(rgb(T.bg))
                                    .rounded(px(4.))
                                    .child(
                                        gpui_component::select::Select::new(&self.picker.select)
                                            .h(px(34.))
                                            .text_size(px(13.5))
                                            .placeholder(ui::i18n::t(
                                                "database.collections.choose_database",
                                            ))
                                            .search_placeholder(ui::i18n::t(
                                                "database.collections.search_databases",
                                            )),
                                    )
                                    .into_any_element()
                            }),
                    )
                    .child(
                        icon_btn("add-database", "icons/plus.svg")
                            .compact()
                            .square()
                            .tooltip(ui::i18n::t("database.add_database"))
                            .on_click(
                                this.listen(|screen, window, cx| {
                                    screen.open_add_database(window, cx)
                                }),
                            ),
                    ),
            )
            .child(
                mono(self.db_snapshot.as_ref().map_or_else(
                    || "—".to_owned(),
                    |entry| ui::i18n::tf("common.games_count", &[&format_count(entry.games)]),
                ))
                .text_as(13., T.muted)
                .whitespace_nowrap(),
            )
            .child(div().flex_1())
            .child(self.render_add_games_menu(cx))
            .child(self.render_database_menu(cx))
    }

    /// Add games: from a PGN file, Lichess or Chess.com, and updating the accounts
    /// already downloaded into the shown database.
    fn render_add_games_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let selected = self.selected_db.clone();
        let accounts: Vec<_> = self
            .model
            .read(cx)
            .config
            .accounts
            .iter()
            .enumerate()
            .filter(|(_, account)| Some(&account.database) == selected.as_ref())
            .map(|(index, account)| {
                (
                    index,
                    account.site,
                    account.name.clone(),
                    self.jobs.blocks(&account.database),
                )
            })
            .collect();
        menu_button("add-games", "database.picker.add_games")
            .primary()
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu;
                for (source, label) in [
                    (
                        add_games::ImportSource::File,
                        "database.picker.from_pgn_file",
                    ),
                    (
                        add_games::ImportSource::Site(Site::Lichess),
                        "database.picker.from_lichess",
                    ),
                    (
                        add_games::ImportSource::Site(Site::ChessCom),
                        "database.picker.from_chess_com",
                    ),
                ] {
                    menu = menu.item(PopupMenuItem::new(ui::i18n::t(label)).on_click(
                        this.listen_event(move |screen, _, window, cx| {
                            screen.open_add_games(source, window, cx)
                        }),
                    ));
                }
                if !accounts.is_empty() {
                    menu = menu.separator();
                }
                for (index, site, name, blocked) in &accounts {
                    let index = *index;
                    menu =
                        menu.item(
                            PopupMenuItem::new(ui::i18n::tf(
                                "database.table.update",
                                &[name, site.name()],
                            ))
                            .disabled(*blocked)
                            .on_click(this.listen_event(
                                move |screen, _, _, cx| screen.update_account(index, cx),
                            )),
                        );
                }
                menu
            })
    }

    /// The Database menu: properties, renaming, duplicating, merging, cleaning up,
    /// re-importing, exporting and removing the shown database.
    fn render_database_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let selected = self.selected_db.clone();
        let my_games = selected
            .as_ref()
            .is_some_and(|path| self.is_my_games(path, cx));
        let blocked = selected.as_ref().is_none_or(|path| self.jobs.blocks(path));
        let reimport = self
            .db_snapshot
            .as_ref()
            .and_then(|entry| Some((entry.path.clone(), entry.source_file.clone()?)));
        let none = selected.is_none();
        menu_button("database-menu", "common.database")
            .disabled(none)
            .dropdown_menu(move |menu, _, _| {
                let path = selected.clone();
                let item = |label: &str| PopupMenuItem::new(ui::i18n::t(label));
                let mut menu = menu
                    .item(
                        item("database.picker.properties").on_click(this.listen_event(
                            move |screen, _, window, cx| screen.open_properties(window, cx),
                        )),
                    )
                    .item(
                        item("database.table.rename_database")
                            .disabled(my_games)
                            .on_click(this.listen_event({
                                let path = path.clone();
                                move |screen, _, window, cx| {
                                    if let Some(path) = &path {
                                        screen.start_rename(path.clone(), window, cx);
                                    }
                                }
                            })),
                    )
                    .item(
                        item("database.table.duplicate_database").on_click(this.listen_event({
                            let path = path.clone();
                            move |screen, _, _, cx| {
                                if let Some(path) = &path {
                                    screen.duplicate_db(path.clone(), cx);
                                }
                            }
                        })),
                    )
                    .separator()
                    .item(
                        item("database.picker.merge_database")
                            .disabled(blocked)
                            .on_click(this.listen_event(move |screen, _, window, cx| {
                                screen.open_merge(window, cx)
                            })),
                    )
                    .item(item("database.picker.clean_up").disabled(blocked).on_click(
                        this.listen_event(move |screen, _, window, cx| {
                            screen.open_clean_up(window, cx)
                        }),
                    ));
                if let Some((database, file)) = &reimport {
                    let (database, file) = (database.clone(), file.clone());
                    menu = menu.item(
                        item("database.table.re_import_file")
                            .disabled(blocked)
                            .on_click(this.listen_event(move |screen, _, _, cx| {
                                screen.open_dialog(
                                    Dialog::ConfirmReimport {
                                        database: database.clone(),
                                        file: file.clone(),
                                    },
                                    cx,
                                )
                            })),
                    );
                }
                menu.item(item("database.picker.export_all").on_click(
                    this.listen_event(move |screen, _, _, cx| screen.export_games(None, cx)),
                ))
                .separator()
                .item(
                    item("database.picker.remove_database")
                        .disabled(my_games || blocked)
                        .on_click(this.listen_event({
                            let path = path.clone();
                            move |screen, _, _, cx| {
                                if let Some(path) = &path {
                                    screen.open_dialog(Dialog::ConfirmRemove(path.clone()), cx);
                                }
                            }
                        })),
                )
            })
    }

    /// Opens a field in the picker's place to type a new name for the database.
    pub(super) fn start_rename(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_my_games(&path, cx) {
            return;
        }
        let Some(entry) = self
            .model
            .read(cx)
            .databases
            .iter()
            .find(|entry| entry.path == path)
        else {
            return;
        };
        let current = entry.name.to_string();
        self.renaming = Some(crate::controls::Rename::start(
            path,
            current,
            window,
            cx,
            |this, window, cx| this.finish_rename(true, window, cx),
        ));
        cx.notify();
    }

    /// Closes the rename field, storing the typed name when `keep` is set and it is not
    /// empty.
    pub(super) fn finish_rename(
        &mut self,
        keep: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rename) = self.renaming.take() else {
            return;
        };
        cx.notify();
        let name = rename.text(cx);
        let path = rename.key;
        let unchanged = self
            .model
            .read(cx)
            .databases
            .iter()
            .any(|entry| entry.path == path && entry.name == name);
        if !keep || name.is_empty() || unchanged {
            return;
        }
        self.change_database(
            path,
            cx,
            move |database| Ok(database.set_name(&name)?),
            |screen, result, cx| {
                if let Err(err) = result {
                    screen.model.toast(
                        ui::i18n::tf("database.picker.could_not_rename", &[&err.to_string()]),
                        cx,
                    );
                }
            },
        );
    }

    /// Creates an empty database, asking for a name in place when none was given.
    pub(super) fn create_db(
        &mut self,
        name: String,
        description: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rename = name.trim().is_empty();
        let name = if rename {
            ui::i18n::t("database.collections.new_database").to_owned()
        } else {
            name.trim().to_owned()
        };
        let dir = self.model.read(cx).paths.databases_dir();
        let entry_name: SharedString = name.clone().into();
        let task = cx.background_spawn(async move { new_database_file(&dir, &name, &description) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(path) => {
                    // List the empty database at once, so it can be renamed before the
                    // re-scan finishes.
                    this.model.update(cx, |model, cx| {
                        model.databases.push(DbEntry {
                            path: path.clone(),
                            name: entry_name,
                            games: 0,
                            source_file: None,
                            positions_ready: true,
                        });
                        model.refresh_databases(cx);
                    });
                    this.show_newest(path.clone(), window, cx);
                    if rename {
                        this.start_rename(path, window, cx);
                    }
                }
                Err(err) => this.model.toast(
                    format!(
                        "{}: {err}",
                        ui::i18n::t("database.collections.could_not_create_database")
                    ),
                    cx,
                ),
            });
        })
        .detach();
    }

    /// Copies a database to a new file next to it, named "<name> copy", and shows the
    /// copy.
    pub(super) fn duplicate_db(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let Some(entry) = model.databases.iter().find(|entry| entry.path == path) else {
            return;
        };
        let name = format!("{} {}", entry.name, ui::i18n::t("common.copy_lowercase"));
        let dir = model.paths.databases_dir();
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "database".to_owned());
        let dest = (1..)
            .map(|n| {
                let suffix = if n == 1 {
                    String::new()
                } else {
                    format!("-{n}")
                };
                dir.join(format!("{stem}-copy{suffix}.sqlite"))
            })
            .find(|candidate| !candidate.exists())
            .expect("an unused file name");
        self.model.toast("database.picker.duplicating", cx);
        self.change_database(
            path,
            cx,
            {
                let dest = dest.clone();
                move |database| Ok(database.duplicate_to(&dest, &name)?)
            },
            move |screen, result, cx| match result {
                Ok(()) => {
                    screen.model.toast("database.picker.duplicated", cx);
                    screen.select_database(dest, cx);
                }
                Err(err) => screen.model.toast(
                    ui::i18n::tf("database.picker.could_not_duplicate", &[&err.to_string()]),
                    cx,
                ),
            },
        );
    }

    /// Asks before moving a database into the removed folder.
    pub(super) fn render_confirm_remove(
        &self,
        path: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = self.database_name(path, cx);
        let path = path.to_path_buf();
        dialogs::confirm_dialog(
            "confirm-remove",
            "database.picker.remove_database_title",
            ui::i18n::tf("database.picker.remove_question", &[&name]),
            "common.move_removed_folder",
            "database.picker.remove",
            cx,
            move |screen, cx| {
                let path = path.clone();
                screen
                    .model
                    .update(cx, |model, cx| model.remove_database(path, cx));
            },
        )
    }
}
