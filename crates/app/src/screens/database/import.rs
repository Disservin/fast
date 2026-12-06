//! Importing PGN files into a database, re-importing a database's source file, and
//! exporting games as PGN.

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

/// The import's progress for the job strip: games so far and how far through the file
/// it is, or the positions being indexed once the games are in.
fn import_progress(progress: &ImportProgress, size: u64) -> (String, Option<f32>) {
    let fraction = match progress.indexing {
        Some((done, total)) => (total > 0).then(|| done as f32 / total as f32),
        None => (size > 0 && progress.bytes > 0)
            .then(|| (progress.bytes as f64 / size as f64).min(1.) as f32),
    };
    let detail = match (progress.indexing, fraction) {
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
    (detail, fraction)
}

impl DatabaseScreen {
    /// Asks for a PGN file, then imports it into `target`.
    pub(super) fn choose_import_file(&mut self, target: PathBuf, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        pick_path(
            self.model.clone(),
            "common.import_pgn",
            None,
            cx,
            move |path, cx| {
                let _ = this.update(cx, |this, cx| this.import_file(path, target, false, cx));
            },
        );
    }

    /// Streams a PGN into `target`, with progress and Cancel in the job strip. With
    /// `replace`, the database is emptied first.
    pub fn import_file(
        &mut self,
        file: PathBuf,
        target: PathBuf,
        replace: bool,
        cx: &mut Context<Self>,
    ) {
        if self.jobs.blocks(&target) {
            return;
        }
        let control = ImportControl::default();
        let config = &self.model.read(cx).config;
        let options = ImportOptions {
            keep_annotations: config.import_keep_annotations,
            build_structure_index: config.import_structure_index,
            ..Default::default()
        };
        let size = std::fs::metadata(&file).map_or(0, |meta| meta.len());
        let file_name = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let job = self.jobs.start(
            JobKind::Import,
            vec![target.clone()],
            ui::i18n::tf("database.import.importing_file", &[&file_name]),
            jobs::Stop::Import(control.clone()),
        );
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
                    let (detail, fraction) = import_progress(&progress, size);
                    this.jobs.report(job, detail, fraction);
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
            let outcome = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.jobs.finish(job);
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
                let screen = cx.entity().downgrade();
                this.model.update(cx, |model, cx| {
                    match dropped {
                        Some(games) => model.toast_with_action(
                            message,
                            "database.import.show_details",
                            move |_, cx| {
                                let games = games.clone();
                                let _ = screen.update(cx, |screen, cx| {
                                    screen.open_dialog(Dialog::DroppedVariations(games), cx)
                                });
                            },
                            cx,
                        ),
                        None => model.toast(message, cx),
                    }
                    model.refresh_databases(cx);
                    model.refresh_leaks(cx);
                });
                this.select_database(target, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Saves games as PGN after choosing a file in Save As: the ones given, or with
    /// `None` every game of the shown database.
    pub(super) fn export_games(&mut self, ids: Option<Vec<i64>>, cx: &mut Context<Self>) {
        let Some(path) = self.selected_db.clone() else {
            return;
        };
        let name = self.database_name(&path, cx);
        let model = self.model.clone();
        crate::model::save_pgn(model.clone(), &name, cx, move |destination, cx| {
            let worker = cx.background_spawn(async move {
                let database = Database::open(&path)?;
                let ids = match ids {
                    Some(ids) => ids,
                    None => database.filtered_ids(&Filter::default())?,
                };
                database.export_pgn(&ids, &destination)
            });
            cx.spawn(async move |cx| {
                let result = worker.await;
                model.update(cx, |model, cx| match result {
                    Ok(count) => model.toast(
                        ui::i18n::tf(
                            "database.management.exported_games",
                            &[&format_count(count as u64)],
                        ),
                        cx,
                    ),
                    Err(err) => model.toast(
                        ui::i18n::tf("database.import.export_failed", &[&err.to_string()]),
                        cx,
                    ),
                });
            })
            .detach();
        });
    }

    /// Asks before emptying a database to import its source file again.
    pub(super) fn render_confirm_reimport(
        &self,
        database: &std::path::Path,
        file: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = self.database_name(database, cx);
        let (database, file) = (database.to_path_buf(), file.to_path_buf());
        dialogs::confirm_dialog(
            "confirm-reimport",
            "database.import.re_import_file",
            ui::i18n::tf(
                "database.import.replace_games",
                &[&name, &file.display().to_string()],
            ),
            "database.import.edits_reviews_games_lost_cannot",
            "database.import.re_import",
            cx,
            move |screen, cx| screen.import_file(file.clone(), database.clone(), true, cx),
        )
    }

    /// The games whose variations had illegal moves in the last import, by their
    /// number in the file.
    pub(super) fn render_dropped_details(
        &self,
        games: &[u64],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown: Vec<String> = games.iter().take(200).map(|n| format_count(*n)).collect();
        let more = games.len().saturating_sub(shown.len());
        let body = dialogs::dialog_body()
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
        dialogs::dialog(
            "dropped-details",
            "database.import.variations_left_out",
            460.,
            body,
            cx.entity(),
        )
    }
}
