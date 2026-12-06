//! Long tasks on this tab, such as imports, downloads, copies, index builds and reviews,
//! and the strip above the table that shows each one with its progress and Cancel.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::*;

/// What a job does, for the rules on what may run together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JobKind {
    Import,
    Download,
    /// Adding a new database from a file or the web.
    Install,
    Copy,
    StructureIndex,
    Review,
}

/// How a job is stopped or paused.
#[derive(Clone)]
pub(super) enum Stop {
    Import(ImportControl),
    Review {
        cancelled: Arc<AtomicBool>,
        paused: Arc<AtomicBool>,
    },
}

impl Stop {
    fn cancel(&self) {
        match self {
            Self::Import(control) => control.cancel(),
            Self::Review { cancelled, .. } => cancelled.store(true, Ordering::Relaxed),
        }
    }

    fn cancelled(&self) -> bool {
        match self {
            Self::Import(control) => control.is_cancelled(),
            Self::Review { cancelled, .. } => cancelled.load(Ordering::Relaxed),
        }
    }

    fn paused(&self) -> Option<bool> {
        match self {
            Self::Import(_) => None,
            Self::Review { paused, .. } => Some(paused.load(Ordering::Relaxed)),
        }
    }
}

/// Which running job a progress update or result belongs to.
pub(super) type JobId = usize;

/// One running job: what it says in the strip and how to stop it.
pub(super) struct Job {
    id: JobId,
    pub kind: JobKind,
    /// The databases this job writes to; other changes to them wait until it is done.
    pub databases: Vec<PathBuf>,
    pub title: String,
    pub detail: String,
    /// How far it is, when that is known.
    pub fraction: Option<f32>,
    stop: Stop,
}

/// A job that stopped on an error, kept in the strip until dismissed so the error and
/// the engine's log can still be read.
pub(super) struct FailedJob {
    id: JobId,
    title: String,
    error: String,
    /// The engine whose log is shown, and the log itself.
    engine: String,
    log: Option<engine::EngineLog>,
}

/// The jobs running on this tab.
#[derive(Default)]
pub(super) struct Jobs {
    next: JobId,
    running: Vec<Job>,
    failed: Vec<FailedJob>,
}

impl Jobs {
    /// Adds a job to the strip and returns its id for updates.
    pub(super) fn start(
        &mut self,
        kind: JobKind,
        databases: Vec<PathBuf>,
        title: String,
        stop: Stop,
    ) -> JobId {
        self.next += 1;
        self.running.push(Job {
            id: self.next,
            kind,
            databases,
            title,
            detail: String::new(),
            fraction: None,
            stop,
        });
        self.next
    }

    /// The running job with this id, to change what the strip says about it.
    pub(super) fn get_mut(&mut self, id: JobId) -> Option<&mut Job> {
        self.running.iter_mut().find(|job| job.id == id)
    }

    /// Updates what the strip says about a job and how far it is.
    pub(super) fn report(&mut self, id: JobId, detail: String, fraction: Option<f32>) {
        if let Some(job) = self.get_mut(id) {
            job.detail = detail;
            job.fraction = fraction;
        }
    }

    /// Takes a finished job off the strip.
    pub(super) fn finish(&mut self, id: JobId) {
        self.running.retain(|job| job.id != id);
    }

    /// Takes a job off the strip and puts its error in its place, with the engine's
    /// log when there is one.
    pub(super) fn fail(&mut self, id: JobId, failure: review::ReviewFailure, engine: String) {
        let title = self
            .running
            .iter()
            .find(|job| job.id == id)
            .map(|job| job.title.clone())
            .unwrap_or_default();
        self.finish(id);
        self.failed.push(FailedJob {
            id,
            title,
            error: format!("{:#}", failure.error),
            engine,
            log: failure.log,
        });
    }

    /// Takes a failed job's error off the strip.
    fn dismiss(&mut self, id: JobId) {
        self.failed.retain(|job| job.id != id);
    }

    /// Whether a running job writes to the database at `path`, so another change to it
    /// must wait.
    pub(super) fn blocks(&self, path: &std::path::Path) -> bool {
        self.running
            .iter()
            .any(|job| job.databases.iter().any(|database| database == path))
    }

    /// Whether a job of this kind is running.
    pub(super) fn has(&self, kind: JobKind) -> bool {
        self.running.iter().any(|job| job.kind == kind)
    }

    /// Whether a running job of this kind writes to `path`.
    pub(super) fn has_on(&self, kind: JobKind, path: &std::path::Path) -> bool {
        self.running
            .iter()
            .any(|job| job.kind == kind && job.databases.iter().any(|database| database == path))
    }

    /// The progress of a running job of this kind on `path`: `Some(None)` while it
    /// runs without a known fraction, `None` when no such job runs.
    pub(super) fn progress_on(&self, kind: JobKind, path: &std::path::Path) -> Option<Option<f32>> {
        self.running
            .iter()
            .find(|job| job.kind == kind && job.databases.iter().any(|database| database == path))
            .map(|job| job.fraction)
    }

    /// Whether engines are reviewing games.
    pub(super) fn reviewing(&self) -> bool {
        self.has(JobKind::Review)
    }

    /// Asks every running job to stop.
    pub(super) fn cancel_all(&self) {
        for job in &self.running {
            job.stop.cancel();
        }
    }

    fn cancel(&self, id: JobId) {
        if let Some(job) = self.running.iter().find(|job| job.id == id) {
            job.stop.cancel();
        }
    }

    fn toggle_pause(&self, id: JobId) {
        if let Some(Job {
            stop: Stop::Review { paused, .. },
            ..
        }) = self.running.iter().find(|job| job.id == id)
        {
            paused.fetch_xor(true, Ordering::Relaxed);
        }
    }
}

/// A row in the job strip: a title, a mono line of counts, actions on the right and a
/// 2px bar along the bottom, filled when the share done is known.
pub(super) fn job_row(
    id: impl Into<gpui::ElementId>,
    title: String,
    detail: String,
    fraction: Option<f32>,
    actions: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let id = id.into();
    let bar = match fraction {
        Some(fraction) => ui::widgets::progress_bar(fraction).into_any_element(),
        None => ui::widgets::busy_bar(id).into_any_element(),
    };
    v_flex()
        .child(
            h_flex()
                .gap(px(12.))
                .justify_between()
                .px(px(16.))
                .py(px(8.))
                .child(
                    v_flex()
                        .gap(px(4.))
                        .min_w_0()
                        .child(div().text_size(px(14.)).truncate().child(title))
                        .child(mono(detail).text_as(12., T.fg_2).truncate()),
                )
                .child(h_flex().flex_none().gap(px(6.)).children(actions)),
        )
        .child(bar)
        .into_any_element()
}

/// A row for a job that stopped on an error: its title, the error in `warn`, a button
/// that opens the engine's log in its own window, and Dismiss.
fn failed_row(job: &FailedJob, this: &Entity<DatabaseScreen>) -> AnyElement {
    let id = job.id;
    let mut actions = Vec::new();
    if let Some(log) = job.log.clone() {
        let engine = job.engine.clone();
        actions.push(
            btn(("failed-job-log", id), "database.jobs.show_engine_log")
                .compact()
                .on_click(move |_, cx| {
                    crate::debug_window::DebugWindow::open(&engine, log.clone(), cx);
                })
                .into_any_element(),
        );
    }
    actions.push(
        btn(("failed-job-dismiss", id), "database.jobs.dismiss")
            .compact()
            .on_click(this.listen(move |screen, _, cx| {
                screen.jobs.dismiss(id);
                cx.notify();
            }))
            .into_any_element(),
    );
    h_flex()
        .gap(px(12.))
        .justify_between()
        .px(px(16.))
        .py(px(8.))
        .child(
            v_flex()
                .gap(px(4.))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.))
                        .truncate()
                        .child(ui::i18n::tf("database.jobs.stopped", &[&job.title])),
                )
                .child(
                    mono(job.error.clone())
                        .text_as(12., T.warn)
                        .whitespace_normal(),
                ),
        )
        .child(h_flex().flex_none().gap(px(6.)).children(actions))
        .into_any_element()
}

impl DatabaseScreen {
    /// Every running job of this tab, and the position index update of the whole app,
    /// as rows of one panel above the table.
    pub(super) fn render_jobs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let this = cx.entity();
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(running) = self.model.read(cx).position_indexing.as_ref() {
            let model = self.model.clone();
            rows.push(job_row(
                "position-index-job",
                ui::i18n::tf(
                    "database.import.updating_position_index_of",
                    &[&running.name],
                ),
                ui::i18n::tf(
                    "database.import.games_of",
                    &[&format_count(running.done), &format_count(running.total)],
                ),
                (running.total > 0).then(|| running.done as f32 / running.total as f32),
                [btn("cancel-position-index", "common.cancel")
                    .compact()
                    .on_click(model.listen(|model, _, cx| model.cancel_position_index(cx)))
                    .into_any_element()],
            ));
        }
        for job in &self.jobs.running {
            let id = job.id;
            let cancelled = job.stop.cancelled();
            let mut actions = Vec::new();
            if let Some(paused) = job.stop.paused() {
                actions.push(
                    btn(
                        ("pause-job", id),
                        if paused {
                            "database.table.resume"
                        } else {
                            "common.pause"
                        },
                    )
                    .compact()
                    .disabled(cancelled)
                    .on_click(this.listen(move |screen, _, cx| {
                        screen.jobs.toggle_pause(id);
                        cx.notify();
                    }))
                    .into_any_element(),
                );
            }
            actions.push(
                btn(
                    ("cancel-job", id),
                    if cancelled {
                        "database.jobs.stopping"
                    } else {
                        "common.cancel"
                    },
                )
                .compact()
                .disabled(cancelled)
                .on_click(this.listen(move |screen, _, cx| {
                    screen.jobs.cancel(id);
                    cx.notify();
                }))
                .into_any_element(),
            );
            rows.push(job_row(
                ("job", id),
                job.title.clone(),
                job.detail.clone(),
                job.fraction,
                actions,
            ));
        }
        for job in &self.jobs.failed {
            rows.push(failed_row(job, &this));
        }
        if rows.is_empty() {
            return None;
        }
        let count = rows.len();
        let mut strip = panel().flex_none().overflow_hidden();
        for (index, row) in rows.into_iter().enumerate() {
            strip = strip.child(
                div()
                    .when(index + 1 < count, |row| row.border_b_as(T.divider))
                    .child(row),
            );
        }
        Some(strip.into_any_element())
    }
}
