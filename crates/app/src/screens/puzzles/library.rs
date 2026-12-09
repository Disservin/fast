//! The puzzle library: the Lichess puzzles, with downloading, importing and removing them,
//! and the puzzle sets made from databases, with updating and removing each one.

use db::{GameSet, Whose};
use ui::widgets::{Listen, icon_btn, progress_bar, section_label};

use super::*;
use crate::{database_sources::InstallProgress, format::format_count, puzzle_sources};

/// What a background library job does.
#[derive(Clone, Copy)]
enum Work {
    Download,
    Import,
    Remove,
}

impl PuzzlesScreen {
    /// Starts a job that reports progress, and refreshes the library when it ends.
    fn start_job(&mut self, work: Work, file: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let control = ImportControl::default();
        let path = self.store_path(cx);
        let job_control = control.clone();
        let task = crate::event_reader::spawn_with_progress(
            cx,
            move |report| -> anyhow::Result<String> {
                let progress = |progress: InstallProgress| {
                    let fraction = progress.fraction.unwrap_or(-1.);
                    report(format!("{fraction}\t{}", progress.text));
                };
                Ok(match work {
                    Work::Download => {
                        let count =
                            puzzle_sources::download_lichess(&path, &job_control, &progress)?;
                        ui::i18n::tf("puzzles.library.imported", &[&format_count(count)])
                    }
                    Work::Import => {
                        let file = file.unwrap_or_default();
                        let count =
                            puzzle_sources::import_file(&path, &file, &job_control, &progress)?;
                        ui::i18n::tf("puzzles.library.imported", &[&format_count(count)])
                    }
                    Work::Remove => {
                        db::PuzzleStore::open(&path)?.clear_lichess()?;
                        ui::i18n::t("puzzles.library.removed").to_owned()
                    }
                })
            },
            |this, message, cx| {
                if let Some(job) = this.job.as_mut() {
                    let (fraction, text) = message.split_once('\t').unwrap_or(("-1", &message));
                    job.fraction = fraction.parse::<f32>().ok().filter(|f| *f >= 0.);
                    job.text = text.to_owned().into();
                    cx.notify();
                }
            },
            |this, result, cx| {
                let cancelled = this
                    .job
                    .as_ref()
                    .is_some_and(|job| job.control.is_cancelled());
                this.job = None;
                let text = match result {
                    Ok(text) => text,
                    Err(_) if cancelled => ui::i18n::t("puzzles.library.cancelled").to_owned(),
                    Err(err) => ui::i18n::tf("puzzles.library.failed", &[&err.to_string()]),
                };
                this.model.update(cx, |model, cx| model.toast(text, cx));
                this.generation += 1;
                this.exhausted = false;
                this.queue.clear();
                this.fetching = None;
                this.refresh(cx);
                cx.notify();
            },
        );
        self.job = Some(Job {
            text: ui::i18n::t("puzzles.library.starting").into(),
            fraction: None,
            control,
            _task: task,
        });
        cx.notify();
    }

    fn import_file(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity();
        crate::model::pick_path(
            self.model.clone(),
            "Import puzzles",
            None,
            cx,
            move |path, cx| {
                this.update(cx, |screen, cx| {
                    screen.start_job(Work::Import, Some(path), cx)
                });
            },
        );
    }

    /// The library at the foot of the left column.
    pub(super) fn render_library(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let busy = self.job.is_some();
        let imported = self
            .imported_at
            .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
            .map(|at| at.format("%Y-%m-%d").to_string());
        let figure = |label: &'static str, value: String| {
            h_flex()
                .justify_between()
                .h(px(24.))
                .child(div().text_as(13., T.muted).child(ui::i18n::t(label)))
                .child(mono(value).text_as(13., T.fg_2).whitespace_nowrap())
        };
        let has_lichess = self.counts.lichess > 0;
        v_flex()
            .flex_none()
            .px(px(18.))
            .pt(px(12.))
            .pb(px(16.))
            .gap(px(8.))
            .border_t_as(T.border)
            .child(section_label("puzzles.library.title"))
            .child(
                v_flex()
                    .child(figure(
                        "puzzles.library.lichess_puzzles",
                        if has_lichess {
                            format_count(self.counts.lichess)
                        } else {
                            "—".to_owned()
                        },
                    ))
                    .child(figure(
                        "puzzles.library.imported_on",
                        imported.unwrap_or_else(|| "—".to_owned()),
                    )),
            )
            .children(self.job.as_ref().map(|job| {
                v_flex()
                    .gap(px(6.))
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_as(13., T.fg_2)
                                    .child(job.text.clone()),
                            )
                            .child(btn("puzzle-cancel", "common.cancel").mini().on_click(
                                this.listen(|screen, _, cx| {
                                    if let Some(job) = &screen.job {
                                        job.control.cancel();
                                    }
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(progress_bar(job.fraction.unwrap_or(0.)))
            }))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        btn(
                            "puzzle-download",
                            if has_lichess {
                                "puzzles.library.update"
                            } else {
                                "puzzles.library.download"
                            },
                        )
                        .compact()
                        .kind(if has_lichess {
                            ui::widgets::BtnKind::Normal
                        } else {
                            ui::widgets::BtnKind::Primary
                        })
                        .disabled(busy)
                        .tooltip(ui::i18n::t("puzzles.library.download_tooltip"))
                        .on_click(
                            this.listen(|screen, _, cx| screen.start_job(Work::Download, None, cx)),
                        ),
                    )
                    .child(
                        btn("puzzle-import", "puzzles.library.import_file")
                            .compact()
                            .disabled(busy)
                            .tooltip(ui::i18n::t("puzzles.library.import_tooltip"))
                            .on_click(this.listen(|screen, _, cx| screen.import_file(cx))),
                    )
                    .when(has_lichess, |row| {
                        row.child(
                            btn("puzzle-remove", "puzzles.library.remove")
                                .compact()
                                .disabled(busy)
                                .tooltip(ui::i18n::t("puzzles.library.remove_tooltip"))
                                .on_click(this.listen(|screen, _, cx| {
                                    screen.start_job(Work::Remove, None, cx)
                                })),
                        )
                    }),
            )
            .child(self.render_sets(cx))
    }

    /// The puzzle sets made from databases, each with Update and Remove, and Make puzzles.
    fn render_sets(&self, cx: &mut Context<Self>) -> gpui::Div {
        let this = cx.entity();
        let model = self.model.read(cx);
        // A new set has no saved row yet, so it gets one while it is being made.
        let new_sets: Vec<GameSet> = model
            .puzzle_sets_in_progress()
            .into_iter()
            .filter(|database| !self.sets.iter().any(|set| &set.database == database))
            .map(|database| GameSet {
                database,
                ..GameSet::default()
            })
            .collect();
        let mut list = v_flex();
        for (index, set) in self.sets.iter().chain(&new_sets).enumerate() {
            let busy = model
                .making_puzzle_set(&set.database)
                .then(|| model.puzzle_set_progress(&set.database));
            list = list.child(set_row(
                &this,
                index,
                set,
                model.database_name(&set.database),
                busy,
            ));
        }
        v_flex()
            .gap(px(8.))
            .pt(px(6.))
            .child(section_label("puzzles.library.from_databases"))
            .child(if self.sets.is_empty() && new_sets.is_empty() {
                div()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("puzzles.library.no_sets"))
            } else {
                list
            })
            .child(
                h_flex().child(
                    btn("puzzle-make", "puzzles.library.make_puzzles")
                        .compact()
                        .tooltip("puzzles.library.make_tooltip")
                        .on_click(
                            this.listen(|screen, window, cx| screen.open_make_dialog(window, cx)),
                        ),
                ),
            )
    }

    /// Removes a database's puzzle set in the background.
    fn remove_set(&mut self, database: String, cx: &mut Context<Self>) {
        let path = self.store_path(cx);
        cx.spawn(async move |this, cx| {
            let removed = cx
                .background_spawn(async move {
                    db::PuzzleStore::open(&path)?.remove_game_set(&database)
                })
                .await;
            let _ = this.update(cx, |screen, cx| {
                if let Err(err) = removed {
                    let text = ui::i18n::tf("puzzles.library.failed", &[&err.to_string()]);
                    screen.model.update(cx, |model, cx| model.toast(text, cx));
                }
                screen.generation += 1;
                screen.queue.clear();
                screen.fetching = None;
                screen.refresh(cx);
            });
        })
        .detach();
    }
}

/// One puzzle set: the database, whose moves and when it was made, its puzzle count, and
/// Update and Remove. `busy` is set while it is being made, with how many positions have
/// been checked of how many once that is known.
fn set_row(
    this: &Entity<PuzzlesScreen>,
    index: usize,
    set: &GameSet,
    name: String,
    busy: Option<Option<(usize, usize)>>,
) -> gpui::Div {
    let progress = busy.flatten();
    let whose = match set.whose {
        Whose::Mine => ui::i18n::t("puzzles.library.whose_mine").to_owned(),
        Whose::Everyone => ui::i18n::t("puzzles.library.whose_everyone").to_owned(),
        Whose::Player => set.player.clone(),
    };
    let updated = chrono::DateTime::from_timestamp(set.updated_at, 0)
        .filter(|_| set.updated_at > 0)
        .map(|at| at.format("%Y-%m-%d").to_string());
    let detail = match (busy, updated) {
        (Some(Some((done, total))), _) => ui::i18n::tf(
            "puzzles.library.checking",
            &[&format_count(done as u64), &format_count(total as u64)],
        ),
        (Some(None), _) => ui::i18n::t("puzzles.library.making").to_owned(),
        (None, Some(updated)) => ui::i18n::tf("puzzles.library.set_detail", &[&whose, &updated]),
        (None, None) => whose,
    };
    let busy = busy.is_some();
    let database = set.database.clone();
    let row = h_flex()
        .gap(px(6.))
        .py(px(6.))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_as(13., T.fg).child(name))
                .child(div().truncate().text_as(12., T.muted).child(detail)),
        )
        .child(
            // A set never made has no count yet.
            mono(if set.updated_at == 0 && busy {
                "—".to_owned()
            } else {
                format_count(set.puzzles)
            })
            .text_as(13., T.fg_2)
            .whitespace_nowrap(),
        )
        .child(
            btn(("puzzle-set-update", index), "puzzles.library.update")
                .mini()
                .disabled(busy)
                .tooltip("puzzles.library.update_set_tooltip")
                .on_click({
                    let database = database.clone();
                    this.listen(move |screen, _, cx| {
                        let request = crate::model::SetRequest {
                            database: database.clone(),
                            whose: None,
                            quiet: false,
                        };
                        screen
                            .model
                            .update(cx, |model, cx| model.make_puzzle_set(request, cx));
                    })
                }),
        )
        .child(
            icon_btn(("puzzle-set-remove", index), "icons/trash.svg")
                .mini()
                .disabled(busy)
                .tooltip("puzzles.library.remove_set_tooltip")
                .on_click(
                    this.listen(move |screen, _, cx| screen.remove_set(database.clone(), cx)),
                ),
        );
    // Progress runs along the bottom of the row, in place of its rule.
    let rule = match progress {
        Some((done, total)) if total > 0 => {
            progress_bar(done as f32 / total as f32).into_any_element()
        }
        _ => div().h(px(1.)).bg(rgb(T.divider)).into_any_element(),
    };
    v_flex().child(row).child(rule)
}
