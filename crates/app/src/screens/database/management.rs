//! Adding collections and editing the selected database's details and contents.

use super::*;

/// The collection details being edited independently of table filters.
pub(super) struct Manager {
    pub(super) path: PathBuf,
    name: Entity<InputState>,
    description: Entity<InputState>,
    from: Entity<InputState>,
    into: Entity<InputState>,
    reference: bool,
    stats: Option<db::DatabaseStats>,
    /// Another database to merge into this one.
    pub(super) merge: super::transfer::Merge,
    bytes: u64,
    busy: bool,
    error: Option<String>,
}

/// A local file or web PGN to turn into a new independent collection.
pub(super) struct AddDatabase {
    web: bool,
    name: Entity<InputState>,
    description: Entity<InputState>,
    source: Entity<InputState>,
    web_source: Entity<InputState>,
    pub(super) public: super::public_sources::PublicSource,
}

/// The maintenance operation explicitly requested in the management dialog.
#[derive(Clone, Copy)]
enum Action {
    Save,
    Merge,
    Duplicates,
    Empty,
}

impl DatabaseScreen {
    /// Prevents collection maintenance while another writer on this screen is running. A
    /// structure index build only blocks changes to its own database (`manager_busy`).
    pub(super) fn collection_busy(&self) -> bool {
        self.importing.is_some()
            || self.downloading.is_some()
            || self.reviewing.is_some()
            || self.collection_control.is_some()
            || self.manager.as_ref().is_some_and(|manager| manager.busy)
    }

    /// Whether the open Manage dialog's actions must wait, including for a structure index
    /// build of the managed database.
    fn manager_busy(&self) -> bool {
        self.collection_busy()
            || self
                .manager
                .as_ref()
                .is_some_and(|manager| self.indexing_structure_of(&manager.path))
    }

    /// Opens the add dialog without starting any network traffic.
    pub(super) fn open_add_database(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.collection_error = None;
        self.add_database = Some(AddDatabase {
            web: false,
            name: new_input("", "database.management.database_name", window, cx),
            description: new_input("", "database.management.description", window, cx),
            web_source: new_input("", "database.management.https_download_url", window, cx),
            source: new_input("", "database.management.pgn_pgn_gz_pgn_zst", window, cx),
            public: super::public_sources::PublicSource::new(window, cx),
        });
        cx.notify();
    }

    /// Chooses a local source while keeping the new collection's details visible.
    fn browse_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let handle = window.window_handle();
        pick_path(
            self.model.clone(),
            "database.add_database",
            None,
            cx,
            move |path, cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = weak.update(cx, |screen, cx| {
                        if let Some(add) = &screen.add_database {
                            add.source.update(cx, |input, cx| {
                                input.set_value(path.to_string_lossy().into_owned(), window, cx)
                            });
                        }
                        cx.notify();
                    });
                });
            },
        );
    }

    /// Starts a cancellable background import or download into a new database file.
    fn install_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.collection_busy() {
            return;
        }
        let Some(add) = &self.add_database else {
            return;
        };
        let typed = add.name.read(cx).value().trim().to_owned();
        let description = add.description.read(cx).value().trim().to_owned();
        let (name, source) = if add.web && add.public.catalog.is_some() {
            let Some(file) = add.public.chosen(cx) else {
                self.collection_error =
                    Some(ui::i18n::t("database.management.choose_file_download").to_owned());
                cx.notify();
                return;
            };
            let name = if typed.is_empty() { file.name } else { typed };
            (name, crate::database_sources::Source::Web(file.url))
        } else {
            let input = if add.web {
                &add.web_source
            } else {
                &add.source
            }
            .read(cx)
            .value()
            .trim()
            .to_owned();
            if typed.is_empty() || input.is_empty() {
                self.collection_error =
                    Some(ui::i18n::t("database.management.enter_name_source").to_owned());
                cx.notify();
                return;
            }
            let source = if add.web {
                crate::database_sources::Source::Web(input)
            } else {
                crate::database_sources::Source::Local(PathBuf::from(input))
            };
            (typed, source)
        };
        let model = self.model.read(cx);
        let directory = model.paths.databases_dir();
        let options = ImportOptions {
            keep_annotations: model.config.import_keep_annotations,
            build_structure_index: model.config.import_structure_index,
            ..Default::default()
        };
        let control = ImportControl::default();
        self.collection_control = Some(control.clone());
        self.collection_progress = ui::i18n::t("database.management.preparing_database").to_owned();
        self.collection_fraction = None;
        self.collection_error = None;
        let (send, receive) = smol::channel::bounded(1);
        let worker = cx.background_spawn(async move {
            crate::database_sources::install(
                &directory,
                source,
                &name,
                &description,
                &options,
                &control,
                |progress| {
                    let _ = send.try_send(progress);
                },
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(progress) = receive.recv().await {
                let _ = this.update(cx, |screen, cx| {
                    screen.collection_progress = progress.text;
                    screen.collection_fraction = progress.fraction;
                    cx.notify();
                });
            }
            let result = worker.await;
            let _ = this.update_in(cx, |screen, window, cx| {
                screen.collection_control = None;
                match result {
                    Ok(path) => {
                        screen.add_database = None;
                        screen.selected_db = Some(path);
                        screen.selected = None;
                        screen.model.update(cx, |model, cx| {
                            model.refresh_databases(cx);
                        });
                        screen.clear_filters(window, cx);
                        screen.model.toast("database.management.database_added", cx);
                    }
                    Err(err) => {
                        let message = ui::i18n::t(&err.to_string()).to_owned();
                        if screen.add_database.is_none() {
                            screen.model.toast(message.clone(), cx);
                        }
                        screen.collection_error = Some(message);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Opens the collection's settings and loads full statistics off the UI thread.
    pub(super) fn open_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.collection_busy() {
            return;
        }
        let Some(path) = self.selected_db.clone() else {
            return;
        };
        let name = self
            .model
            .read(cx)
            .databases
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| entry.name.to_string())
            .unwrap_or_default();
        self.manager = Some(Manager {
            reference: self.model.read(cx).config.explorer_default.as_ref() == Some(&path),
            path: path.clone(),
            name: new_input(name, "common.name", window, cx),
            description: new_input("", "database.management.description", window, cx),
            from: new_input("", "database.management.player_replace", window, cx),
            into: new_input("", "database.management.player_keep", window, cx),
            stats: None,
            merge: self.new_merge(&path, window, cx),
            bytes: 0,
            busy: true,
            error: None,
        });
        let worker = cx.background_spawn(async move {
            let database = Database::open(&path)?;
            let description = database.description()?;
            let stats = database.database_stats()?;
            let bytes = std::fs::metadata(&path)?.len();
            anyhow::Ok((path, description, stats, bytes))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = worker.await;
            let _ = this.update_in(cx, |screen, window, cx| {
                if let Some(manager) = &mut screen.manager {
                    manager.busy = false;
                    match result {
                        Ok((path, description, stats, bytes)) if manager.path == path => {
                            manager
                                .description
                                .update(cx, |input, cx| input.set_value(description, window, cx));
                            manager.stats = Some(stats);
                            manager.bytes = bytes;
                        }
                        Err(err) => manager.error = Some(err.to_string()),
                        _ => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Applies details or a player merge, or previews the precise games a cleanup would delete.
    fn manage_collection(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.manager_busy() {
            return;
        }
        let Some(manager) = &mut self.manager else {
            return;
        };
        let path = manager.path.clone();
        let name = manager.name.read(cx).value().trim().to_owned();
        let description = manager.description.read(cx).value().trim().to_owned();
        let from = manager.from.read(cx).value().trim().to_owned();
        let into = manager.into.read(cx).value().trim().to_owned();
        let reference = manager.reference;
        if matches!(action, Action::Save) && name.is_empty()
            || matches!(action, Action::Merge)
                && (from.is_empty() || into.is_empty() || from == into)
        {
            return;
        }
        manager.busy = true;
        manager.error = None;
        let fixed_name = path == self.model.read(cx).my_games_path();
        let worker = cx.background_spawn({
            let path = path.clone();
            async move {
                let mut database = Database::open(&path)?;
                match action {
                    Action::Save => {
                        database.set_details(
                            if fixed_name { "My games" } else { &name },
                            &description,
                        )?;
                        anyhow::Ok((0, Vec::new()))
                    }
                    Action::Merge => Ok((database.merge_player(&from, &into)?, Vec::new())),
                    Action::Duplicates => Ok((0, database.duplicate_game_ids()?)),
                    Action::Empty => Ok((0, database.empty_game_ids()?)),
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |screen, cx| {
                if let Some(manager) = &mut screen.manager {
                    manager.busy = false;
                }
                match result {
                    Ok((count, ids)) => {
                        if matches!(action, Action::Save) {
                            screen.model.update(cx, |model, cx| {
                                if reference {
                                    model.config.explorer_default = Some(path.clone());
                                } else if model.config.explorer_default.as_ref() == Some(&path) {
                                    model.config.explorer_default = None;
                                }
                                model.save_config(cx);
                            });
                            screen.manager = None;
                        }
                        if matches!(action, Action::Merge) {
                            screen.manager = None;
                            screen.model.toast(
                                ui::i18n::tf(
                                    "database.management.updated_games",
                                    &[&format_count(count)],
                                ),
                                cx,
                            );
                        }
                        if matches!(action, Action::Duplicates | Action::Empty) {
                            if ids.is_empty() {
                                screen
                                    .model
                                    .toast("database.management.no_matching_games_remove", cx);
                            } else {
                                screen.manager = None;
                                screen.selected_db = Some(path);
                                screen.apply_filter(cx);
                                screen.ask_delete(ids, cx);
                            }
                        }
                        screen.model.update(cx, |model, cx| {
                            model.refresh_databases(cx);
                            model.refresh_leaks(cx);
                        });
                    }
                    Err(err) => {
                        if let Some(manager) = &mut screen.manager {
                            manager.error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Keeps an installation's progress and cancellation visible after its dialog closes.
    pub(super) fn render_collection_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.collection_control.is_none() || self.add_database.is_some() {
            return None;
        }
        let this = cx.entity();
        Some(
            panel()
                .flex_none()
                .overflow_hidden()
                .child(
                    h_flex()
                        .gap(px(12.))
                        .justify_between()
                        .px(px(16.))
                        .py(px(8.))
                        .child(mono(self.collection_progress.clone()).text_as(13., T.fg_2))
                        .child(
                            btn("cancel-background-collection", "common.cancel")
                                .compact()
                                .on_click(this.listen(move |screen, _, _| {
                                    if let Some(control) = &screen.collection_control {
                                        control.cancel();
                                    }
                                })),
                        ),
                )
                .child(self.collection_progress_bar("collection-bar"))
                .into_any_element(),
        )
    }

    /// The running collection step's 2px bar: filled to its share when known, otherwise
    /// running without a fill level.
    fn collection_progress_bar(&self, id: &'static str) -> AnyElement {
        match self.collection_fraction {
            Some(fraction) => ui::widgets::progress_bar(fraction).into_any_element(),
            None => ui::widgets::busy_bar(id).into_any_element(),
        }
    }

    /// Renders local and web sources, with download/import progress and a Cancel action.
    pub(super) fn render_add_database(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let add = self.add_database.as_ref()?;
        let this = cx.entity();
        let busy = self.collection_busy();
        let public = add.web && add.public.catalog.is_some();
        let mut body = v_flex()
            .p(px(16.))
            .gap(px(12.))
            .child(choice(
                "add-database-source",
                [
                    (false, "database.management.local", busy),
                    (true, "database.management.web", busy),
                ],
                add.web,
                cx,
                |screen, web| {
                    if let Some(add) = &mut screen.add_database {
                        add.web = web;
                    }
                },
            ))
            .when(add.web, |body| {
                body.child(self.render_public_source(&add.public))
            })
            .child(field(
                if public {
                    "database.management.name_optional"
                } else {
                    "common.name"
                },
                text_input(&add.name),
            ))
            .child(field(
                "database.management.description",
                text_input(&add.description),
            ));
        if !public {
            body = body
                .child(field(
                    if add.web {
                        "database.management.pgn_download_url"
                    } else {
                        "database.management.local_file"
                    },
                    text_input(if add.web {
                        &add.web_source
                    } else {
                        &add.source
                    }),
                ))
                .child(div().text_as(13., T.muted).child(ui::i18n::t(if add.web {
                    "database.management.download_pgn_pgn_gz_pgn"
                } else {
                    "database.management.import_pgn_pgn_gz_pgn"
                })));
        }
        if !busy && !public {
            body = body.child(
                h_flex().child(
                    btn(
                        "create-empty-database",
                        "database.management.create_empty_database",
                    )
                    .compact()
                    .on_click(this.listen(move |screen, window, cx| {
                        if let Some(add) = screen.add_database.take() {
                            let name = add.name.read(cx).value().to_string();
                            let description = add.description.read(cx).value().to_string();
                            screen.create_db(name, description, window, cx);
                        }
                    })),
                ),
            );
        }
        if !add.web && !busy {
            let this = this.clone();
            body = body.child(
                h_flex().child(
                    btn("browse-collection", "common.browse")
                        .compact()
                        .on_click(this.listen(move |screen, window, cx| {
                            screen.browse_collection(window, cx)
                        })),
                ),
            );
        }
        if let Some(error) = &self.collection_error {
            body = body.child(div().text_as(13., T.warn).child(error.clone()));
        }
        let act = this.clone();
        if busy {
            body = body.child(self.collection_progress_bar("collection-dialog-bar"));
        }
        body = body.child(if busy {
            h_flex()
                .justify_between()
                .child(mono(self.collection_progress.clone()).text_size(px(12.)))
                .child(
                    btn("cancel-collection", "common.cancel")
                        .compact()
                        .on_click(act.listen(move |screen, _, cx| {
                            if let Some(control) = &screen.collection_control {
                                control.cancel();
                            }
                            cx.notify();
                        })),
                )
        } else {
            h_flex().justify_end().child(
                btn("add-collection", "database.add_database")
                    .primary()
                    .on_click(
                        act.listen(move |screen, window, cx| screen.install_collection(window, cx)),
                    ),
            )
        });
        Some(dialog(
            "add-database-dialog",
            "database.add_database",
            600.,
            body.into_any_element(),
            this,
        ))
    }

    /// Renders details, full-collection figures and explicit maintenance actions.
    pub(super) fn render_manager(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let manager = self.manager.as_ref()?;
        let busy = self.manager_busy();
        let indexing_here = self.indexing_structure_of(&manager.path);
        let this = cx.entity();
        let mut body = v_flex()
            .p(px(16.))
            .gap(px(12.))
            .child(if manager.path == self.model.read(cx).my_games_path() {
                field(
                    "common.name",
                    div()
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .child(ui::i18n::t("common.my_games")),
                )
                .into_any_element()
            } else {
                field("common.name", text_input(&manager.name)).into_any_element()
            })
            .child(field(
                "database.management.description",
                text_input(&manager.description),
            ))
            .child({
                check(
                    "reference-database",
                    manager.reference,
                    "database.management.use_reference_database",
                )
                .on_change(this.listen_with(move |screen, value, _, cx| {
                    if let Some(manager) = &mut screen.manager {
                        manager.reference = value;
                    }
                    cx.notify();
                }))
            });
        if let Some(stats) = &manager.stats {
            body = body.child(
                h_flex()
                    .gap(px(24.))
                    .child(stat("common.games", format_count(stats.games)))
                    .child(stat(
                        "database.management.players",
                        format_count(stats.players),
                    ))
                    .child(stat(
                        "database.management.events",
                        format_count(stats.events),
                    ))
                    .child(stat(
                        "common.size",
                        format!("{:.1} MB", manager.bytes as f64 / 1_048_576.),
                    )),
            );
            body = body.child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .child(ui::i18n::t("database.management.position_index_ready")),
                    )
                    .child({
                        btn(
                            "manage-structure-index",
                            if stats.structure_indexed || self.pattern_indexed {
                                "database.management.rebuild_structure_index"
                            } else {
                                "database.build_structure_index"
                            },
                        )
                        .compact()
                        .disabled(busy || self.pattern_control.is_some())
                        .on_click(this.listen(move |screen, _, cx| {
                            if let Some(manager) = &screen.manager {
                                let path = manager.path.clone();
                                screen.build_pattern_index(path, cx);
                            }
                        }))
                    }),
            );
        } else {
            body = body.child(mono(ui::i18n::t("Loading…")));
        }
        let explore = btn("explore-collection", "database.management.explore_games")
            .compact()
            .disabled(busy)
            .on_click(this.listen(move |screen, window, cx| {
                screen.manager = None;
                screen.clear_filters(window, cx);
            }));
        let merge_hint = ui::i18n::t("database.management.replace_exact_player_name_both");
        let merge_names = h_flex()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().child(text_input(&manager.from)))
            .child(div().flex_1().min_w_0().child(text_input(&manager.into)));
        let merge = btn("merge-players", "database.management.merge_players")
            .compact()
            .disabled(busy)
            .on_click(
                this.listen(move |screen, _, cx| screen.manage_collection(Action::Merge, cx)),
            );
        let clean_hint = ui::i18n::t("database.management.review_number_games_before_confirming");
        let clean = [
            (Action::Duplicates, "database.management.remove_duplicates"),
            (Action::Empty, "database.management.remove_empty_games"),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (action, label))| {
            btn(("clean-collection", index), label)
                .compact()
                .disabled(busy)
                .on_click(this.listen(move |screen, _, cx| screen.manage_collection(action, cx)))
        });
        body = body
            .child(h_flex().child(explore))
            .child(section_label("database.management.merge_players"))
            .child(div().text_as(13., T.muted).child(merge_hint))
            .child(merge_names)
            .child(h_flex().child(merge))
            .child(self.render_merge(&manager.path, &manager.merge, busy, cx))
            .child(section_label("database.management.clean_up"))
            .child(div().text_as(13., T.muted).child(clean_hint))
            .child(h_flex().gap(px(8.)).children(clean));
        if indexing_here {
            let this = this.clone();
            body = body
                .child(self.structure_index_progress_bar("manage-structure-index-bar"))
                .child(
                    h_flex()
                        .justify_between()
                        .child(mono(self.structure_index_counts()).text_as(12., T.fg_2))
                        .child(
                            btn(
                                "cancel-managed-index",
                                "database.management.cancel_indexing",
                            )
                            .compact()
                            .on_click(
                                this.listen(move |screen, _, cx| screen.cancel_structure_index(cx)),
                            ),
                        ),
                );
        }
        if let Some(error) = &manager.error {
            body = body.child(div().text_as(13., T.warn).child(error.clone()));
        }
        body = body.child(h_flex().child({
            btn(
                "remove-managed-database",
                "database.management.remove_database",
            )
            .compact()
            .disabled(busy || manager.path == self.model.read(cx).my_games_path())
            .tooltip(ui::i18n::t("common.move_removed_folder"))
            .on_click(this.listen(move |screen, _, cx| {
                if let Some(manager) = screen.manager.take() {
                    screen
                        .model
                        .update(cx, |model, cx| model.remove_database(manager.path, cx));
                }
                cx.notify();
            }))
        }));
        body = body.child(
            h_flex()
                .justify_end()
                .gap(px(8.))
                .child({
                    btn("manage-add-games", "database.management.add_games")
                        .compact()
                        .disabled(busy)
                        .on_click(this.listen(move |screen, _, cx| {
                            screen.manager = None;
                            screen.choose_import_file(cx);
                        }))
                })
                .child({
                    btn("manage-export", "common.export_pgn")
                        .compact()
                        .disabled(busy)
                        .on_click(this.listen(move |screen, _, cx| screen.export_collection(cx)))
                })
                .child({
                    btn("save-collection", "common.save")
                        .primary()
                        .disabled(busy)
                        .on_click(this.listen(move |screen, _, cx| {
                            screen.manage_collection(Action::Save, cx)
                        }))
                }),
        );
        Some(dialog(
            "manage-database-dialog",
            "database.management.manage_database",
            700.,
            body.into_any_element(),
            this,
        ))
    }

    /// Exports the whole collection regardless of the filters currently shown in the table.
    fn export_collection(&mut self, cx: &mut Context<Self>) {
        let Some(manager) = &self.manager else {
            return;
        };
        let path = manager.path.clone();
        let model = self.model.clone();
        let name = manager.name.read(cx).value().to_string();
        crate::model::save_pgn(model.clone(), &name, cx, move |destination, cx| {
            let worker = cx.background_spawn(async move {
                use std::io::Write as _;
                anyhow::ensure!(
                    destination.canonicalize().ok() != path.canonicalize().ok(),
                    "Choose a different file for PGN export"
                );
                let database = Database::open(&path)?;
                let parent = destination
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| std::path::Path::new("."));
                let temporary = tempfile::NamedTempFile::new_in(parent)?;
                let mut file = std::io::BufWriter::new(temporary);
                let ids = database.filtered_ids(&Filter::default())?;
                for id in &ids {
                    if let Some(game) = database.game(*id)? {
                        writeln!(file, "{}", game.to_pgn())?;
                    }
                }
                file.flush()?;
                file.into_inner()
                    .map_err(|err| err.into_error())?
                    .persist(destination)?;
                anyhow::Ok(ids.len())
            });
            cx.spawn(async move |cx| {
                let result = worker.await;
                model.update(cx, |model, cx| match result {
                    Ok(count) => model.toast(
                        ui::i18n::tf("database.management.exported_games", &[&count.to_string()]),
                        cx,
                    ),
                    Err(err) => model.toast(err.to_string(), cx),
                });
            })
            .detach();
        });
    }
}
