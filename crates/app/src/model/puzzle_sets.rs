//! Making puzzle sets from databases on a background thread, one at a time, with the
//! requests that arrive meanwhile waiting their turn.

use std::collections::VecDeque;

use db::{GameSet, SetChanges, Whose};
use gpui::{Context, Task};

use super::{AppModel, ModelEvent};
use crate::puzzle_sources::{OnlyMoveSearch, make_game_set};

/// A request to make the puzzle set of one database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetRequest {
    /// File name of the database in the databases folder.
    pub database: String,
    /// Whose mistakes to use, and the player's name for `Whose::Player`. `None` updates
    /// the saved set, and does nothing when the database has none, except that My games
    /// gets a set of the user's moves.
    pub whose: Option<(Whose, String)>,
    /// Announce only new puzzles, as after a batch review.
    pub quiet: bool,
}

/// The set being made and the requests waiting.
#[derive(Default)]
pub(super) struct PuzzleSetJobs {
    running: Option<(String, Task<()>)>,
    /// How many positions of the running set have been checked, of how many.
    progress: Option<(usize, usize)>,
    waiting: VecDeque<SetRequest>,
}

/// How making a set ended.
enum Outcome {
    /// There was no saved set to update.
    NoSet,
    /// The set is of the user's moves but no player name is set.
    NoPlayerName,
    /// No engine is set up to check the positions.
    NoEngine,
    /// The set was made, with what changed and how many puzzles it now holds.
    Made(SetChanges, u64),
}

impl AppModel {
    /// Makes or updates the puzzle set of a database in the background, then tells the
    /// Puzzles tab. A request for a database already waiting replaces that one.
    pub fn make_puzzle_set(&mut self, request: SetRequest, cx: &mut Context<Self>) {
        let jobs = &mut self.puzzle_sets;
        if let Some(waiting) = jobs
            .waiting
            .iter_mut()
            .find(|waiting| waiting.database == request.database)
        {
            *waiting = request;
            return;
        }
        jobs.waiting.push_back(request);
        self.next_puzzle_set(cx);
        cx.notify();
    }

    /// Whether the puzzle set of `database` is being made or waits to be.
    pub fn making_puzzle_set(&self, database: &str) -> bool {
        let jobs = &self.puzzle_sets;
        jobs.running
            .as_ref()
            .is_some_and(|(name, _)| name == database)
            || jobs
                .waiting
                .iter()
                .any(|request| request.database == database)
    }

    /// The databases whose puzzle sets are being made or wait to be, in order.
    pub fn puzzle_sets_in_progress(&self) -> Vec<String> {
        let jobs = &self.puzzle_sets;
        jobs.running
            .iter()
            .map(|(name, _)| name.clone())
            .chain(jobs.waiting.iter().map(|request| request.database.clone()))
            .collect()
    }

    /// How many positions of the set of `database` have been checked, of how many, while
    /// it is being made.
    pub fn puzzle_set_progress(&self, database: &str) -> Option<(usize, usize)> {
        let jobs = &self.puzzle_sets;
        jobs.running
            .as_ref()
            .filter(|(name, _)| name == database)
            .and(jobs.progress)
    }

    /// Updates the puzzle set of the database at `path`, if it has one, after its games
    /// were reviewed.
    pub fn update_puzzle_set_quietly(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        if let Some(database) = path.file_name() {
            self.make_puzzle_set(
                SetRequest {
                    database: database.to_string_lossy().into_owned(),
                    whose: None,
                    quiet: true,
                },
                cx,
            );
        }
    }

    /// The name the user gave the database with this file name.
    pub fn database_name(&self, file_name: &str) -> String {
        self.databases
            .iter()
            .find(|entry| entry.path.file_name().is_some_and(|name| name == file_name))
            .map(|entry| entry.name.to_string())
            .unwrap_or_else(|| file_name.to_owned())
    }

    /// Starts the next waiting request when none is running.
    fn next_puzzle_set(&mut self, cx: &mut Context<Self>) {
        if self.puzzle_sets.running.is_some() {
            return;
        }
        let Some(request) = self.puzzle_sets.waiting.pop_front() else {
            return;
        };
        let names = self.config.my_names();
        let store = self.paths.puzzles_file();
        let databases = self.paths.databases_dir();
        let my_games = self
            .my_games_path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        // The batch review's engine checks the positions, or else the first analysis engine.
        let engine = (!self.demo)
            .then(|| {
                let engines = &self.config.engines;
                engines
                    .iter()
                    .find(|engine| engine.enabled && engine.use_review)
                    .or_else(|| {
                        engines
                            .iter()
                            .find(|engine| engine.enabled && engine.use_analysis)
                    })
                    .cloned()
            })
            .flatten();
        // As many engines side by side as a batch review runs, each with its threads and hash.
        let (threads, hash_mb, workers) = (
            self.config.review_threads.max(1),
            self.config.review_hash_mb.max(1),
            self.config.review_engines.max(1) as usize,
        );
        let database = request.database.clone();
        let job_request = request.clone();
        self.puzzle_sets.progress = None;
        let task = crate::event_reader::spawn_with_progress(
            cx,
            move |report| -> anyhow::Result<Outcome> {
                let request = job_request;
                let saved = db::PuzzleStore::open(&store)?.game_set(&request.database)?;
                let set = match (request.whose, saved) {
                    (Some((whose, player)), _) => GameSet {
                        database: request.database,
                        whose,
                        player,
                        ..GameSet::default()
                    },
                    (None, Some(saved)) => saved,
                    (None, None) if Some(&request.database) == my_games.as_ref() => GameSet {
                        database: request.database,
                        ..GameSet::default()
                    },
                    (None, None) => return Ok(Outcome::NoSet),
                };
                if set.whose == Whose::Mine && names.is_empty() {
                    return Ok(Outcome::NoPlayerName);
                }
                let Some(engine) = engine else {
                    return Ok(Outcome::NoEngine);
                };
                // Engines start only when there are positions not checked before.
                let mut check =
                    |jobs: &[(String, String)],
                     found: &mut crate::puzzle_sources::SolutionCallback<'_>| {
                        crate::puzzle_check::solve_all(
                            &engine, threads, hash_mb, workers, jobs, found,
                        )
                    };
                let changes = make_game_set(
                    &store,
                    &databases,
                    &set,
                    &names,
                    OnlyMoveSearch {
                        signature: crate::puzzle_check::signature(&engine),
                        check: &mut check,
                        progress: &|done, total| report(format!("{done}\t{total}")),
                    },
                )?;
                let total = db::PuzzleStore::open(&store)?
                    .game_set(&set.database)?
                    .map_or(0, |set| set.puzzles);
                Ok(Outcome::Made(changes, total))
            },
            |model, message, cx| {
                let mut parts = message.split('\t').map(|part| part.parse::<usize>().ok());
                if let (Some(Some(done)), Some(Some(total))) = (parts.next(), parts.next()) {
                    model.puzzle_sets.progress = Some((done, total));
                    cx.emit(ModelEvent::PuzzleSetProgress);
                }
            },
            move |model, result, cx| {
                model.puzzle_sets.running = None;
                model.puzzle_sets.progress = None;
                let name = model.database_name(&request.database);
                let text = match result {
                    Ok(Outcome::NoSet) => None,
                    Ok(Outcome::NoPlayerName) => (!request.quiet)
                        .then(|| ui::i18n::t("puzzles.library.set_player_name").to_owned()),
                    Ok(Outcome::NoEngine) => {
                        Some(ui::i18n::t("puzzles.library.needs_engine").to_owned())
                    }
                    // After a review, only say so when the last puzzles went away.
                    Ok(Outcome::Made(changes, 0))
                        if !request.quiet || changes != SetChanges::default() =>
                    {
                        Some(ui::i18n::tf("puzzles.library.no_suitable", &[&name]))
                    }
                    Ok(Outcome::Made(changes, _)) if changes == SetChanges::default() => (!request
                        .quiet)
                        .then(|| ui::i18n::tf("puzzles.library.set_unchanged", &[&name])),
                    Ok(Outcome::Made(changes, _)) if request.quiet && changes.added == 0 => None,
                    Ok(Outcome::Made(changes, _)) => Some(ui::i18n::tf(
                        "puzzles.library.set_updated",
                        &[
                            &name,
                            &changes.added.to_string(),
                            &changes.changed.to_string(),
                            &changes.removed.to_string(),
                        ],
                    )),
                    Err(err) => {
                        log::error!("making puzzles from {name}: {err:#}");
                        Some(ui::i18n::tf("puzzles.library.failed", &[&err.to_string()]))
                    }
                };
                if let Some(text) = text {
                    model.toast(text, cx);
                }
                cx.emit(ModelEvent::Puzzles);
                model.next_puzzle_set(cx);
            },
        );
        self.puzzle_sets.running = Some((database, task));
    }
}
