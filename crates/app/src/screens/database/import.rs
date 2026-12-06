//! Importing PGN files into a database, and exporting games.

use super::*;

/// The toast after an import: games, how many have annotations, skipped games and
/// variations left out.
pub(super) fn import_message(summary: &db::ImportSummary) -> String {
    let mut message = ui::i18n::tf(
        "database.import.imported_games_annotations",
        &[
            &format_count(summary.games),
            &format_count(summary.annotated),
        ],
    );
    if summary.skipped > 0 {
        message.push(' ');
        message.push_str(&ui::i18n::tf(
            "database.import.games_skipped",
            &[&format_count(summary.skipped)],
        ));
    }
    if summary.variations_dropped > 0 {
        message.push(' ');
        message.push_str(&ui::i18n::tf(
            "database.import.variations_had_illegal_moves_were",
            &[&format_count(summary.variations_dropped)],
        ));
    }
    message
}

/// A label in the Import dialog's left column.
fn import_label(text: &str) -> gpui::Div {
    div()
        .col_w(72.)
        .text_as(13., T.muted)
        .child(ui::i18n::t(text).to_owned())
}

impl DatabaseScreen {
    /// Opens the Import dialog, unless an import is already running.
    pub fn prompt_import(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.importing.is_some() {
            return;
        }
        self.import_dialog = true;
        cx.notify();
    }

    /// Closes the Import dialog and asks for the PGN file to import.
    pub(super) fn choose_import_file(&mut self, cx: &mut Context<Self>) {
        self.import_dialog = false;
        cx.notify();
        let this = cx.entity().downgrade();
        pick_path(
            self.model.clone(),
            "common.import_pgn",
            None,
            cx,
            move |path, cx| {
                let _ = this.update(cx, |this, cx| this.import_file(path, false, cx));
            },
        );
    }

    /// Empties a database and imports its source file again, so games imported before
    /// comments and variations were kept get them.
    pub(super) fn reimport_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some((database, file)) = self.confirm_reimport.take() else {
            return;
        };
        if self.importing.is_some() {
            return;
        }
        self.selected_db = Some(database);
        self.selected = None;
        self.import_file(file, true, cx);
    }

    /// Streams a PGN into the selected database, with progress and cancel. With
    /// `replace`, the database is emptied first.
    pub fn import_file(&mut self, file: PathBuf, replace: bool, cx: &mut Context<Self>) {
        let target = self
            .selected_db
            .clone()
            .unwrap_or_else(|| self.model.read(cx).my_games_path());
        let control = ImportControl::default();
        let options = ImportOptions {
            keep_annotations: self.model.read(cx).config.import_keep_annotations,
            build_structure_index: self.model.read(cx).config.import_structure_index,
            ..Default::default()
        };
        let size = std::fs::metadata(&file).map_or(0, |meta| meta.len());
        self.importing = Some(Importing {
            control: control.clone(),
            progress: ImportProgress::default(),
            size,
            file: file
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
                .into(),
        });
        let (progress_tx, progress_rx) = smol::channel::bounded(1);
        let worker = cx.background_spawn({
            let target = target.clone();
            async move {
                let reader = std::fs::File::open(&file)?;
                if replace {
                    Database::open(&target)?.clear_games()?;
                }
                let summary = import_games(&target, reader, &options, &control, |progress| {
                    let _ = progress_tx.try_send(progress);
                })?;
                if let Ok(database) = Database::open(&target) {
                    if target.file_stem().is_some_and(|stem| stem == "my_games") {
                        let _ = database.set_name("My games");
                    }
                    let _ = database.set_source_file(&file);
                }
                anyhow::Ok(summary)
            }
        });
        cx.spawn(async move |this, cx| {
            while let Ok(progress) = progress_rx.recv().await {
                let alive = this.update(cx, |this, cx| {
                    if let Some(importing) = &mut this.importing {
                        importing.progress = progress;
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
            let outcome = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.importing = None;
                let message = match &outcome {
                    Ok(summary) if summary.cancelled => ui::i18n::tf(
                        "database.import.import_cancelled_after_games",
                        &[&format_count(summary.games)],
                    ),
                    Ok(summary) => import_message(summary),
                    Err(err) => format!("{} {err:#}", ui::i18n::t("database.import.import_failed")),
                };
                let dropped = outcome
                    .as_ref()
                    .ok()
                    .map(|summary| summary.games_with_dropped.clone())
                    .filter(|games| !games.is_empty());
                this.selected_db = Some(target);
                let screen = cx.entity().downgrade();
                this.model.update(cx, |model, cx| {
                    match dropped {
                        Some(games) => model.toast_with_action(
                            message,
                            "database.import.show_details",
                            move |_, cx| {
                                let games = games.clone();
                                let _ = screen.update(cx, |screen, cx| {
                                    screen.dropped_details = Some(games);
                                    cx.notify();
                                });
                            },
                            cx,
                        ),
                        None => model.toast(message, cx),
                    }
                    model.refresh_databases(cx);
                    model.refresh_leaks(cx);
                });
            });
        })
        .detach();
        cx.notify();
    }

    /// Saves matching games as PGN after choosing a folder and filename in Save As.
    pub(super) fn export_pgn(&mut self, cx: &mut Context<Self>) {
        let Some(db_path) = self.selected_db.clone() else {
            return;
        };
        let ids = self.ids.clone();
        let this = cx.entity().downgrade();
        let model = self.model.clone();
        let name = self
            .db_snapshot
            .as_ref()
            .map_or("database", |entry| entry.name.as_str());
        crate::model::save_pgn(model, name, cx, move |path, cx| {
            let Some(this) = this.upgrade() else { return };
            this.update(cx, |_, cx| {
                cx.spawn(async move |this, cx| {
                    let written = cx
                        .background_spawn(async move {
                            use std::io::Write as _;
                            let database = Database::open(db_path)?;
                            let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
                            let mut count = 0usize;
                            for id in ids {
                                if let Some(game) = database.game(id)? {
                                    writeln!(out, "{}", game.to_pgn())?;
                                    count += 1;
                                }
                            }
                            out.flush()?;
                            anyhow::Ok(count)
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        let text = match written {
                            Ok(count) => format!("Exported {count} games."),
                            Err(err) => format!("Export failed: {err:#}"),
                        };
                        this.model.toast(text, cx);
                    });
                })
                .detach();
            });
        });
    }

    /// The Import dialog: a PGN file or a player's games from Lichess or Chess.com,
    /// where they go, and while a download runs, its progress.
    pub(super) fn render_import_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.import_dialog {
            return None;
        }
        let this = cx.entity();
        let keep = self.model.read(cx).config.import_keep_annotations;
        let selected_name = self.db_snapshot.as_ref().map(|entry| entry.name.clone());
        let source = choice(
            "import-source",
            [
                (ImportSource::File, "database.import.pgn_file"),
                (ImportSource::Site(Site::Lichess), Site::Lichess.name()),
                (ImportSource::Site(Site::ChessCom), Site::ChessCom.name()),
            ],
            self.import_source,
            cx,
            |screen, value| {
                screen.import_source = value;
                screen.download_error = None;
            },
        );
        let model = self.model.clone();
        let keep_check = check(
            "import-keep-annotations",
            keep,
            "database.import.keep_comments_variations",
        )
        .on_change(model.listen_with(move |model, value, _, cx| {
            model.config.import_keep_annotations = value;
            model.save_config(cx);
        }));
        let mut body = v_flex().px(px(16.)).py(px(14.)).gap(px(10.)).child(
            h_flex()
                .gap(px(8.))
                .child(import_label("common.source"))
                .child(source),
        );
        let footer = h_flex()
            .justify_end()
            .gap(px(6.))
            .px(px(16.))
            .py(px(12.))
            .border_t_as(T.border);
        let footer = match self.import_source {
            ImportSource::File => {
                let target = selected_name
                    .clone()
                    .unwrap_or_else(|| SharedString::from(ui::i18n::t("common.my_games")));
                body = body
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(import_label("database.import.into"))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(target),
                            ),
                    )
                    .child(keep_check)
                    .child({
                        let model = self.model.clone();
                        check(
                            "import-structure-index",
                            model.read(cx).config.import_structure_index,
                            "database.build_structure_index",
                        )
                        .on_change(move |value, _, cx| {
                            model.edit_config(cx, |config| config.import_structure_index = value)
                        })
                    })
                    .child(
                        div()
                            .text_as(13., T.muted)
                            .child(ui::i18n::t("database.import.turn_off_very_large_reference")),
                    );
                let (cancel, choose) = (this.clone(), this.clone());
                footer
                    .child(
                        btn("import-cancel", "common.cancel").on_click(cancel.listen(
                            move |screen, _, cx| {
                                screen.import_dialog = false;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        btn("import-choose", "database.import.choose_pgn_file")
                            .primary()
                            .disabled(self.downloading.is_some())
                            .on_click(
                                choose.listen(move |screen, _, cx| screen.choose_import_file(cx)),
                            ),
                    )
            }
            ImportSource::Site(site) => {
                if let Some(running) = &self.downloading {
                    body = body.child(self.render_download_progress(running));
                } else {
                    body = body.child(self.render_download_form(site, selected_name.clone(), cx));
                }
                if let Some(error) = &self.download_error {
                    body = body.child(div().text_as(13., T.warn).child(error.clone()));
                }
                let (close, act) = (this.clone(), this.clone());
                let running = self.downloading.is_some();
                let close_button = btn(
                    "download-close",
                    if running {
                        "common.close"
                    } else {
                        "common.cancel"
                    },
                );
                let close_button = if running {
                    close_button.tooltip("database.import.download_keeps_running")
                } else {
                    close_button
                };
                footer
                    .child(close_button.on_click(close.listen(move |screen, _, cx| {
                        screen.import_dialog = false;
                        cx.notify();
                    })))
                    .child(if running {
                        btn("download-stop", "common.cancel_download")
                            .disabled(
                                self.downloading
                                    .as_ref()
                                    .is_some_and(|running| running.control.is_cancelled()),
                            )
                            .on_click(act.listen(move |screen, _, cx| {
                                if let Some(running) = &screen.downloading {
                                    running.control.cancel();
                                }
                                cx.notify();
                            }))
                    } else {
                        btn("download-start", "database.import.download_games")
                            .primary()
                            .disabled(self.importing.is_some())
                            .on_click(
                                act.listen(move |screen, _, cx| screen.download_from_dialog(cx)),
                            )
                    })
            }
        };
        Some(dialog(
            "import-dialog",
            "database.import_games",
            480.,
            v_flex().child(body).child(footer).into_any_element(),
            this,
        ))
    }

    /// The fields for downloading an account's games: username, since when, into which
    /// database, and whether to keep clocks.
    fn render_download_form(
        &self,
        site: Site,
        selected_name: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let this = cx.entity();
        let has_account = self
            .typed_account(site, cx)
            .is_some_and(|account| account.last_game_ms.is_some());
        let since = choice(
            "download-since",
            [
                (Since::All, "common.all", false),
                (Since::LastYear, "database.import.last_year", false),
                (Since::LastMonth, "database.import.last_month", false),
                (
                    Since::LastUpdate,
                    "database.import.since_last_update",
                    !has_account,
                ),
            ],
            if self.download_since == Since::LastUpdate && !has_account {
                Since::All
            } else {
                self.download_since
            },
            cx,
            |screen, value| screen.download_since = value,
        );
        let my_games = SharedString::from(ui::i18n::t("common.my_games"));
        let into = match selected_name.clone().filter(|name| *name != my_games) {
            Some(name) => choice(
                "download-into",
                [(false, my_games), (true, name)],
                self.download_into_selected,
                cx,
                |screen, value| screen.download_into_selected = value,
            ),
            None => h_flex().child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(my_games),
            ),
        };
        v_flex()
            .gap(px(10.))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(import_label("database.username"))
                    .child(
                        div()
                            .w(px(220.))
                            .child(text_input(&self.download_user).height(32.)),
                    ),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(import_label("database.import.since"))
                    .child(since),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(import_label("database.import.into"))
                    .child(into),
            )
            .when(site == Site::Lichess, |body| {
                body.child(
                    check(
                        "download-clocks",
                        self.download_clocks,
                        "database.import.include_clocks_evaluations",
                    )
                    .on_change(this.listen_with(
                        move |screen, value, _, cx| {
                            screen.download_clocks = value;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(
                check(
                    "download-is-me",
                    self.download_is_me,
                    "database.import.my_account",
                )
                .on_change(this.listen_with(move |screen, value, _, cx| {
                    screen.download_is_me = value;
                    cx.notify();
                })),
            )
            .child(div().text_as(13., T.muted).child(ui::i18n::tf(
                "database.import.fast_connects_fetch_games_nothing",
                &[site.host()],
            )))
    }

    /// Asks before emptying a database to import its source file again.
    pub(super) fn render_confirm_reimport(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (database, file) = self.confirm_reimport.as_ref()?;
        let this = cx.entity();
        let name = self
            .model
            .read(cx)
            .databases
            .iter()
            .find(|entry| &entry.path == database)
            .map_or_else(|| SharedString::from(""), |entry| entry.name.clone());
        let (cancel, confirm) = (this.clone(), this.clone());
        let body = v_flex()
            .child(
                v_flex()
                    .px(px(16.))
                    .py(px(14.))
                    .gap(px(4.))
                    .child(div().text_size(px(14.)).child(ui::i18n::tf(
                        "database.import.replace_games",
                        &[&name, &file.display().to_string()],
                    )))
                    .child(div().text_as(13., T.muted).child(ui::i18n::t(
                        "database.import.edits_reviews_games_lost_cannot",
                    ))),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap(px(6.))
                    .px(px(16.))
                    .py(px(12.))
                    .border_t_as(T.border)
                    .child(
                        btn("reimport-cancel", "common.cancel").on_click(cancel.listen(
                            move |screen, _, cx| {
                                screen.confirm_reimport = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        btn("reimport-confirm", "database.import.re_import")
                            .primary()
                            .on_click(
                                confirm.listen(move |screen, _, cx| screen.reimport_confirmed(cx)),
                            ),
                    ),
            );
        Some(dialog(
            "confirm-reimport",
            "database.import.re_import_file",
            460.,
            body.into_any_element(),
            this,
        ))
    }

    /// The games whose variations had illegal moves in the last import, by their
    /// number in the file.
    pub(super) fn render_dropped_details(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let games = self.dropped_details.as_ref()?;
        let this = cx.entity();
        let shown: Vec<String> = games.iter().take(200).map(|n| format_count(*n)).collect();
        let more = games.len().saturating_sub(shown.len());
        let body = v_flex()
            .px(px(16.))
            .py(px(14.))
            .gap(px(8.))
            .child(
                div()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("database.import.games_kept_their_moves_but")),
            )
            .child(mono(shown.join(", ")).text_as(13., T.fg_2))
            .when(more > 0, |body| {
                body.child(div().text_as(13., T.muted).child(ui::i18n::tf(
                    "database.import.more",
                    &[&format_count(more as u64)],
                )))
            });
        Some(dialog(
            "dropped-details",
            "database.import.variations_left_out",
            460.,
            body.into_any_element(),
            this,
        ))
    }

    /// "Importing games.pgn" with games so far, how far through the file it is, a 2px
    /// bar and Cancel, while an import runs. Before any games are read (such as while the
    /// structure index is built), the bar runs without a fill level.
    pub(super) fn render_import_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let importing = self.importing.as_ref()?;
        let this = cx.entity();
        let progress = &importing.progress;
        let fraction = match progress.indexing {
            Some((done, total)) => (total > 0).then(|| done as f32 / total as f32),
            None => (importing.size > 0 && progress.bytes > 0)
                .then(|| (progress.bytes as f64 / importing.size as f64).min(1.) as f32),
        };
        let counts = match (progress.indexing, fraction) {
            // The games are in; their positions are being indexed.
            (Some((done, total)), _) => ui::i18n::tf(
                "common.indexing_positions",
                &[&format_count(done), &format_count(total)],
            ),
            (None, Some(fraction)) => ui::i18n::tf(
                "database.import.games_percent_read",
                &[
                    &format_count(progress.games),
                    &format!("{:.0}", fraction * 100.),
                ],
            ),
            (None, None) => ui::i18n::tf(
                "database.import.games_so_far",
                &[&format_count(progress.games)],
            ),
        };
        let bar = match fraction {
            Some(fraction) => ui::widgets::progress_bar(fraction).into_any_element(),
            None => ui::widgets::busy_bar("import-bar").into_any_element(),
        };
        let cancelling = importing.control.is_cancelled();
        Some(
            panel().flex_none().overflow_hidden().child(
                v_flex()
                    .child(
                        h_flex()
                            .justify_between()
                            .px(px(16.))
                            .py(px(8.))
                            .child(
                                v_flex()
                                    .gap(px(4.))
                                    .child(div().text_size(px(14.)).child(ui::i18n::tf(
                                        "database.import.importing_file",
                                        &[&importing.file],
                                    )))
                                    .child(mono(counts).text_as(12., T.fg_2)),
                            )
                            .child(
                                btn("cancel-import", ui::i18n::t("common.cancel"))
                                    .compact()
                                    .disabled(cancelling)
                                    .on_click(this.listen(move |screen, _, cx| {
                                        if let Some(importing) = &screen.importing {
                                            importing.control.cancel();
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(bar),
            ),
        )
    }

    /// "Updating the position index of Reference" with games done, a 2px bar and
    /// Cancel, while a database from before the compact index is rebuilt.
    pub(super) fn render_position_index_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let running = self.model.read(cx).position_indexing.as_ref()?;
        let fraction = (running.total > 0).then(|| running.done as f32 / running.total as f32);
        let bar = match fraction {
            Some(fraction) => ui::widgets::progress_bar(fraction).into_any_element(),
            None => ui::widgets::busy_bar("position-index-bar").into_any_element(),
        };
        let counts = ui::i18n::tf(
            "database.import.games_of",
            &[&format_count(running.done), &format_count(running.total)],
        );
        let title = ui::i18n::tf(
            "database.import.updating_position_index_of",
            &[&running.name],
        );
        let this = cx.entity();
        Some(
            panel().flex_none().overflow_hidden().child(
                v_flex()
                    .child(
                        h_flex()
                            .justify_between()
                            .px(px(16.))
                            .py(px(8.))
                            .child(
                                v_flex()
                                    .gap(px(4.))
                                    .child(div().text_size(px(14.)).child(title))
                                    .child(mono(counts).text_as(12., T.fg_2)),
                            )
                            .child(
                                btn("cancel-position-index", ui::i18n::t("common.cancel"))
                                    .compact()
                                    .on_click(this.listen(move |screen, _, cx| {
                                        screen
                                            .model
                                            .update(cx, |model, cx| model.cancel_position_index(cx))
                                    })),
                            ),
                    )
                    .child(bar),
            ),
        )
    }
}
