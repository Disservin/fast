//! The puzzle library: how many puzzles there are, and downloading, importing, finding
//! puzzles in the user's games and removing the Lichess puzzles.

use ui::widgets::{Listen, progress_bar, section_label};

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
                    ))
                    .child(figure(
                        "puzzles.library.from_my_games",
                        format_count(self.counts.my_games),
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
                    .child(
                        btn("puzzle-mine", "puzzles.library.find_in_my_games")
                            .compact()
                            .disabled(self.model.read(cx).finding_puzzles())
                            .tooltip(ui::i18n::t("puzzles.library.find_tooltip"))
                            .on_click(this.listen(|screen, _, cx| {
                                screen
                                    .model
                                    .update(cx, |model, cx| model.find_puzzles(false, cx))
                            })),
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
    }
}
