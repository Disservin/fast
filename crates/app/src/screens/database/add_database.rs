//! The Add database dialog: a new database from a local file, a download, or empty.

use super::*;

/// The Add database dialog's fields.
pub(super) struct AddDatabase {
    /// From the web rather than a local file.
    web: bool,
    name: Entity<InputState>,
    description: Entity<InputState>,
    source: Entity<InputState>,
    web_source: Entity<InputState>,
    pub(super) public: public_sources::PublicSource,
    pub(super) error: Option<String>,
}

impl DatabaseScreen {
    /// Opens Add database without starting any network traffic.
    pub(super) fn open_add_database(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let add = AddDatabase {
            web: false,
            name: new_input("", "database.management.database_name", window, cx),
            description: new_input("", "database.management.description", window, cx),
            web_source: new_input("", "database.management.https_download_url", window, cx),
            source: new_input("", "database.management.pgn_pgn_gz_pgn_zst", window, cx),
            public: public_sources::PublicSource::new(window, cx),
            error: None,
        };
        self.open_dialog(Dialog::AddDatabase(add), cx);
    }

    /// The open Add database dialog, to change it.
    pub(super) fn add_database_mut(&mut self) -> Option<&mut AddDatabase> {
        match &mut self.dialog {
            Some(Dialog::AddDatabase(add)) => Some(add),
            _ => None,
        }
    }

    /// Chooses a local file, keeping the new database's details.
    fn browse_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                        if let Some(add) = screen.add_database_mut() {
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

    /// Shows why the dialog cannot go ahead.
    fn add_database_error(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(add) = self.add_database_mut() {
            add.error = Some(ui::i18n::t(key).to_owned());
        }
        cx.notify();
    }

    /// Closes the dialog and imports or downloads into a new database file in the
    /// background, with progress and Cancel in the job strip.
    fn install_database(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::AddDatabase(add)) = &self.dialog else {
            return;
        };
        let typed = add.name.read(cx).value().trim().to_owned();
        let description = add.description.read(cx).value().trim().to_owned();
        let (name, source) = if add.web && add.public.catalog.is_some() {
            let Some(file) = add.public.chosen(cx) else {
                return self.add_database_error("database.management.choose_file_download", cx);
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
                return self.add_database_error("database.management.enter_name_source", cx);
            }
            let source = if add.web {
                crate::database_sources::Source::Web(input)
            } else {
                crate::database_sources::Source::Local(PathBuf::from(input))
            };
            (typed, source)
        };
        self.close_dialog(cx);
        let config = &self.model.read(cx).config;
        let options = ImportOptions {
            keep_annotations: config.import_keep_annotations,
            build_structure_index: config.import_structure_index,
            ..Default::default()
        };
        let directory = self.model.read(cx).paths.databases_dir();
        let control = ImportControl::default();
        let job = self.jobs.start(
            JobKind::Install,
            Vec::new(),
            ui::i18n::tf("database.adding_database", &[&name]),
            jobs::Stop::Import(control.clone()),
        );
        self.jobs.report(
            job,
            ui::i18n::t("database.management.preparing_database").to_owned(),
            None,
        );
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
                    screen.jobs.report(job, progress.text, progress.fraction);
                    cx.notify();
                });
            }
            let result = worker.await;
            let _ = this.update_in(cx, |screen, window, cx| {
                screen.jobs.finish(job);
                match result {
                    Ok(path) => {
                        screen
                            .model
                            .update(cx, |model, cx| model.refresh_databases(cx));
                        screen.model.toast("database.management.database_added", cx);
                        // Show all of the new database's games.
                        screen.selected_db = Some(path);
                        screen.list.selected = None;
                        screen.clear_filters(window, cx);
                    }
                    Err(err) => screen
                        .model
                        .toast(ui::i18n::t(&err.to_string()).to_owned(), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The source (a local file, a public collection or a URL), the new database's
    /// name and description, and Add database or Create empty database.
    pub(super) fn render_add_database(
        &self,
        add: &AddDatabase,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let public = add.web && add.public.catalog.is_some();
        let mut body = dialogs::dialog_body()
            .child(choice(
                "add-database-source",
                [
                    (false, "database.management.local"),
                    (true, "database.management.web"),
                ],
                add.web,
                cx,
                |screen, web| {
                    if let Some(add) = screen.add_database_mut() {
                        add.web = web;
                    }
                },
            ))
            .when(add.web, |body| {
                body.child(self.render_public_source(&add.public))
            });
        if !public {
            let source = if add.web {
                text_input(&add.web_source).into_any_element()
            } else {
                h_flex()
                    .gap(px(6.))
                    .child(div().flex_1().min_w_0().child(text_input(&add.source)))
                    .child(btn("browse-collection", "common.browse").on_click(
                        this.listen(|screen, window, cx| screen.browse_source(window, cx)),
                    ))
                    .into_any_element()
            };
            body = body
                .child(field(
                    if add.web {
                        "database.management.pgn_download_url"
                    } else {
                        "database.management.local_file"
                    },
                    source,
                ))
                .child(div().text_as(13., T.muted).child(ui::i18n::t(if add.web {
                    "database.management.download_pgn_pgn_gz_pgn"
                } else {
                    "database.management.import_pgn_pgn_gz_pgn"
                })));
        }
        body = body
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
        if let Some(error) = &add.error {
            body = body.child(div().text_as(13., T.warn).child(error.clone()));
        }
        let footer = h_flex()
            .gap(px(6.))
            .px(px(16.))
            .py(px(12.))
            .border_t_as(T.border)
            .child(
                btn(
                    "create-empty-database",
                    "database.management.create_empty_database",
                )
                .on_click(this.listen(|screen, window, cx| {
                    if let Some(Dialog::AddDatabase(add)) = screen.dialog.take() {
                        let name = add.name.read(cx).value().to_string();
                        let description = add.description.read(cx).value().to_string();
                        screen.create_db(name, description, window, cx);
                    }
                })),
            )
            .child(div().flex_1())
            .child(
                btn("add-database-cancel", "common.cancel")
                    .on_click(this.listen(|screen, _, cx| screen.close_dialog(cx))),
            )
            .child(
                btn("add-collection", "database.add_database")
                    .primary()
                    .on_click(
                        this.listen(|screen, window, cx| screen.install_database(window, cx)),
                    ),
            );
        dialogs::dialog(
            "add-database-dialog",
            "database.add_database",
            600.,
            v_flex().child(body).child(footer),
            this,
        )
    }
}
