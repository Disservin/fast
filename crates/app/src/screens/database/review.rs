//! Batch review: analysing the matching games with engines, storing each position's
//! evaluation and each game's accuracy.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use super::*;

/// How long each position is searched.
#[derive(Clone, Copy, Debug)]
pub enum ReviewLimit {
    Time(u64),
    Depth(u32),
    Nodes(u64),
}

impl ReviewLimit {
    const ALL: [Self; 4] = [
        Self::Time(100),
        Self::Time(500),
        Self::Depth(18),
        Self::Nodes(500_000),
    ];

    /// The limit as stored with reviews and in their identity, so it stays in English.
    fn label(self) -> String {
        match self {
            Self::Time(ms) => format!("{ms} ms / position"),
            Self::Depth(depth) => format!("Depth {depth}"),
            Self::Nodes(nodes) => format!("{nodes} nodes"),
        }
    }

    /// The limit as the review dialog shows it.
    fn display(self) -> String {
        match self {
            Self::Time(ms) => ui::i18n::tf("database.review.ms_per_position", &[&ms.to_string()]),
            Self::Depth(depth) => ui::i18n::tf("database.review.depth", &[&depth.to_string()]),
            Self::Nodes(nodes) => ui::i18n::tf("database.review.nodes", &[&format_count(nodes)]),
        }
    }

    fn limits(self) -> engine::Limits {
        match self {
            Self::Time(ms) => engine::Limits {
                movetime_ms: Some(ms),
                ..Default::default()
            },
            Self::Depth(depth) => engine::Limits {
                depth: Some(depth),
                ..Default::default()
            },
            Self::Nodes(nodes) => engine::Limits {
                nodes: Some(nodes),
                ..Default::default()
            },
        }
    }
}

/// The search limit, the side whose accuracy goes in the table and each engine's hash.
#[derive(Clone, Copy, Debug)]
struct ReviewSettings {
    limit: ReviewLimit,
    side: usize,
    /// Hash in MB, or `None` for the engine's own setting.
    hash_mb: Option<u32>,
}

/// The largest hash the review dialog offers, in MB.
const MAX_REVIEW_HASH_MB: u32 = 65_536;

/// The hash a review engine runs with: the one chosen for review, else the engine's own
/// Hash option, else 16 MB, the usual UCI default.
fn review_hash(config: &crate::config::Config, engine: &engine::EngineConfig) -> u32 {
    config
        .review_hash_mb
        .or_else(|| {
            engine
                .options
                .get("Hash")
                .and_then(|hash| hash.parse().ok())
        })
        .unwrap_or(16)
        .clamp(1, MAX_REVIEW_HASH_MB)
}

/// The position one review engine has reached in its current game.
#[derive(Clone, Copy, Default)]
struct ReviewProgress {
    plies: usize,
    ply: usize,
}

impl ReviewProgress {
    /// The share of the current game already reviewed. A game whose last position is
    /// done counts as nothing here, since it is counted as finished right after.
    fn partial(self) -> f32 {
        if self.ply < self.plies {
            self.ply as f32 / self.plies as f32
        } else {
            0.
        }
    }
}

/// Why a review engine stopped, with its log so the user can see what the engine said.
pub(super) struct ReviewFailure {
    pub error: anyhow::Error,
    pub log: Option<engine::EngineLog>,
}

/// Shared state of a batch review: stop and pause flags, and the queue of games that
/// every engine takes its next game from.
struct ReviewControlRef<'a> {
    cancelled: &'a AtomicBool,
    paused: &'a AtomicBool,
    next: &'a AtomicUsize,
    finished: &'a AtomicUsize,
}

/// The choices in the review dialog, kept while the tab is open.
pub(super) struct ReviewOptions {
    engine: Option<engine::EngineId>,
    /// Index into `ReviewLimit::ALL`.
    limit: usize,
    /// The filtered player, White, Black or both.
    side: usize,
    /// Only the selected game rather than all matching games.
    selected_only: bool,
}

impl ReviewOptions {
    /// Starts on the first engine set up for review.
    pub(super) fn new(config: &crate::config::Config) -> Self {
        Self {
            engine: config
                .engines
                .iter()
                .find(|engine| engine.enabled && engine.use_review)
                .map(|engine| engine.id),
            limit: 0,
            side: 0,
            selected_only: false,
        }
    }
}

/// The most engines a batch review may run at once: one per logical CPU.
pub(super) fn max_review_engines() -> u32 {
    std::thread::available_parallelism().map_or(4, |n| n.get() as u32)
}

/// What to search for one position of a reviewed game.
struct PositionSearch<'a> {
    chess960: bool,
    start_fen: &'a str,
    moves: &'a [String],
    game: i64,
    pos: &'a chess_core::Chess,
    limit: ReviewLimit,
}

/// What a position search found: White's evaluation in centipawns, the mate distance,
/// the depth and the principal variation.
type Found = (Option<i32>, Option<i32>, u32, String);

/// Waits while the review is paused. Returns true when it was cancelled meanwhile.
fn wait_while_paused(paused: &AtomicBool, cancelled: &AtomicBool) -> bool {
    use Ordering;
    while paused.load(Ordering::Relaxed) && !cancelled.load(Ordering::Relaxed) {
        smol::block_on(smol::Timer::after(std::time::Duration::from_millis(50)));
    }
    cancelled.load(Ordering::Relaxed)
}

/// Searches one position to the review's limit and returns White's evaluation in
/// centipawns, the mate distance, the depth and the principal variation. A pause stops
/// the engine and searches again afterwards; `None` means the review was cancelled.
fn search_position(
    handle: &engine::EngineHandle,
    events: &smol::channel::Receiver<engine::EngineEvent>,
    search_id: &mut u64,
    search: PositionSearch<'_>,
    paused: &AtomicBool,
    cancelled: &AtomicBool,
) -> anyhow::Result<Option<Found>> {
    use Ordering;
    use engine::{EngineEvent, Score, SearchRequest};
    let pos = search.pos;
    let mut eval = None;
    let mut mate_distance = None;
    let mut depth = 0;
    let mut pv = String::new();
    'position_search: loop {
        if paused.load(Ordering::Relaxed) {
            handle.stop();
            if wait_while_paused(paused, cancelled) {
                return Ok(None);
            }
        }
        *search_id += 1;
        handle.search(SearchRequest {
            chess960: search.chess960,
            search_moves: Vec::new(),
            fen: search.start_fen.to_owned(),
            moves: search.moves.to_vec(),
            limits: Some(search.limit.limits()),
            search_id: *search_id,
            game: search.game as u64,
        });
        loop {
            if cancelled.load(Ordering::Relaxed) {
                handle.stop();
                return Ok(None);
            }
            if paused.load(Ordering::Relaxed) {
                handle.stop();
                if wait_while_paused(paused, cancelled) {
                    return Ok(None);
                }
                continue 'position_search;
            }
            match smol::block_on(events.recv()) {
                Ok(EngineEvent::Analysis {
                    search_id: from,
                    update,
                }) if from == *search_id => {
                    if update.depth >= depth && !update.pv.is_empty() {
                        depth = update.depth;
                        pv = update.pv.join(" ");
                    }
                    if let Some(score) = update.score {
                        let white = if pos.turn().is_white() {
                            score
                        } else {
                            score.negate()
                        };
                        eval = Some(match white {
                            Score::Cp(cp) => cp,
                            Score::Mate(mate) if mate > 0 => 3000,
                            Score::Mate(_) => -3000,
                        });
                        mate_distance = match score {
                            Score::Mate(mate) if pos.turn().is_white() => Some(mate),
                            Score::Mate(mate) => Some(-mate),
                            Score::Cp(_) => None,
                        };
                    }
                }
                Ok(EngineEvent::BestMove {
                    search_id: from, ..
                }) if from == *search_id => break 'position_search,
                Ok(EngineEvent::Crashed(reason)) => anyhow::bail!(reason),
                Ok(_) => {}
                Err(_) => anyhow::bail!("engine channel closed"),
            }
        }
    }
    Ok(Some((eval, mate_distance, depth, pv)))
}

/// Stores both sides' accuracy for a fully reviewed game, and the accuracy shown in the
/// games table: the reviewed side's, or the average when both sides were reviewed.
#[allow(clippy::too_many_arguments)]
fn store_summary(
    database: &Database,
    id: i64,
    job_key: &str,
    engine: &engine::EngineConfig,
    limit_label: &str,
    evals: &[Option<i32>],
    first_white: bool,
    player_is_white: bool,
    player: &str,
    side: usize,
) -> anyhow::Result<()> {
    let reviewed_white = match side {
        1 => true,
        2 => false,
        _ => player.is_empty() || player_is_white,
    };
    let white_accuracy = review_accuracy(evals, true, first_white);
    let black_accuracy = review_accuracy(evals, false, first_white);
    database.set_review_summary(
        id,
        job_key,
        &ReviewSummary {
            job_key: job_key.to_owned(),
            engine: format!("{} {}", engine.name, engine.version),
            search_limit: limit_label.to_owned(),
            white_accuracy,
            black_accuracy,
        },
        crate::analysis_store::timestamp(),
    )?;
    if let Some(accuracy) = match side {
        0 if reviewed_white => white_accuracy,
        0 => black_accuracy,
        1 => white_accuracy,
        2 => black_accuracy,
        _ => match (white_accuracy, black_accuracy) {
            (Some(white), Some(black)) => Some((white + black) / 2.0),
            _ => None,
        },
    } {
        database.set_accuracy(id, accuracy)?;
    }
    Ok(())
}

/// Runs engine review for each game on a worker thread and stores the accuracy. A
/// failure keeps the engine's log.
fn review_games(
    engine: &engine::EngineConfig,
    path: &std::path::Path,
    ids: &[i64],
    player: &str,
    settings: ReviewSettings,
    control: ReviewControlRef<'_>,
    on_progress: impl FnMut(ReviewProgress),
) -> Result<(), ReviewFailure> {
    use engine::EngineHandle;
    let database = Database::open(path).map_err(|error| ReviewFailure {
        error: error.into(),
        log: None,
    })?;
    let mut options: Vec<(String, String)> = engine
        .options
        .iter()
        .filter(|(name, _)| settings.hash_mb.is_none() || name.as_str() != "Hash")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    // Without a saved option list, send Hash anyway and let the engine ignore it.
    let knows_hash =
        engine.info.options.is_empty() || engine.info.options.iter().any(|o| o.name == "Hash");
    if let Some(hash) = settings.hash_mb.filter(|_| knows_hash) {
        options.push(("Hash".to_owned(), hash.to_string()));
    }
    let handle = EngineHandle::spawn(engine.path.clone(), Vec::new(), options);
    struct QuitGuard(EngineHandle);
    impl Drop for QuitGuard {
        fn drop(&mut self) {
            self.0.quit();
        }
    }
    let _quit = QuitGuard(handle.clone());
    review_with(
        &handle,
        &database,
        engine,
        ids,
        player,
        settings,
        control,
        on_progress,
    )
    .map_err(|error| ReviewFailure {
        error,
        log: Some(handle.log()),
    })
}

/// Reviews games from the shared queue with one running engine.
#[allow(clippy::too_many_arguments)]
fn review_with(
    handle: &engine::EngineHandle,
    database: &Database,
    engine: &engine::EngineConfig,
    ids: &[i64],
    player: &str,
    settings: ReviewSettings,
    control: ReviewControlRef<'_>,
    mut on_progress: impl FnMut(ReviewProgress),
) -> anyhow::Result<()> {
    use Ordering;
    let ReviewControlRef {
        cancelled,
        paused,
        next,
        finished,
    } = control;
    /// Counts a game as finished when this engine moves on from it.
    struct Finished<'a>(&'a AtomicUsize);
    impl Drop for Finished<'_> {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    let events = handle.events();
    let mut search_id = 0;
    let limit_label = settings.limit.label();
    let job_key = crate::analysis_store::identity("batch-review", engine, &limit_label);
    'games: loop {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let Some(&id) = ids.get(next.fetch_add(1, Ordering::Relaxed)) else {
            break;
        };
        let _finished = Finished(finished);
        let Some(game) = database.game(id)? else {
            continue;
        };
        let start_fen = if game.start_fen.is_empty() {
            START
        } else {
            &game.start_fen
        };
        let Ok(start_tree) = (if game.chess960 {
            chess_core::GameTree::from_fen_variant(start_fen, chess_core::Variant::Chess960)
        } else {
            chess_core::GameTree::from_fen(start_fen)
        }) else {
            continue;
        };
        let mut moves: Vec<String> = Vec::new();
        let mut pos = start_tree.node(chess_core::GameTree::ROOT).pos.clone();
        let first_white = pos.turn().is_white();
        let mut history = vec![pos.clone()];
        let mut evals: Vec<Option<i32>> = Vec::with_capacity(game.sans.len() + 1);
        let mut positions: HashMap<usize, ReviewPosition> = database
            .review_positions(id, &job_key)?
            .into_iter()
            .map(|position| (position.ply as usize, position))
            .collect();
        for san_index in 0..=game.sans.len() {
            if cancelled.load(Ordering::Relaxed) {
                handle.stop();
                break 'games;
            }
            let fen = chess_core::GameTree::fen_of(&pos);
            let (eval, mate_distance, depth, pv) = if let Some(saved) = positions.get(&san_index) {
                (
                    Some(saved.eval_cp),
                    saved.mate_distance,
                    saved.depth,
                    saved.pv.clone(),
                )
            } else if let Some(end) = chess_core::game_end(&pos, &history) {
                let eval = match end {
                    chess_core::GameEnd::Checkmate { winner } if winner.is_white() => 3000,
                    chess_core::GameEnd::Checkmate { .. } => -3000,
                    _ => 0,
                };
                (Some(eval), None, 0, String::new())
            } else {
                let found = search_position(
                    handle,
                    &events,
                    &mut search_id,
                    PositionSearch {
                        chess960: start_tree.variant == chess_core::Variant::Chess960,
                        start_fen,
                        moves: &moves,
                        game: id,
                        pos: &pos,
                        limit: settings.limit,
                    },
                    paused,
                    cancelled,
                )?;
                let Some(found) = found else {
                    break 'games;
                };
                found
            };
            if let Some(eval_cp) = eval {
                let result = ReviewPosition {
                    ply: san_index as u32,
                    fen,
                    eval_cp,
                    mate_distance,
                    depth,
                    pv: pv.clone(),
                };
                database.set_review_position(id, &job_key, &result)?;
                positions.insert(san_index, result);
            }
            evals.push(eval);
            on_progress(ReviewProgress {
                plies: game.sans.len() + 1,
                ply: san_index + 1,
            });
            let Some(san) = game.sans.get(san_index) else {
                break;
            };
            let parsed: chess_core::shakmaty::san::San = san.parse()?;
            let mv = parsed.to_move(&pos)?;
            moves.push(start_tree.uci(mv));
            pos.play_unchecked(mv);
            history.push(pos.clone());
        }
        if evals.len() == game.sans.len() + 1 && evals.iter().all(Option::is_some) {
            let white = !player.is_empty() && game.row.white.eq_ignore_ascii_case(player);
            store_summary(
                database,
                id,
                &job_key,
                engine,
                &limit_label,
                &evals,
                first_white,
                white,
                player,
                settings.side,
            )?;
        }
    }
    Ok(())
}

impl DatabaseScreen {
    /// Reviews the matching games, or only the selected one, with the chosen engine,
    /// several engines taking games from one queue. Progress, Pause and Cancel show in
    /// the job strip.
    fn start_review(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected_db.clone() else {
            return;
        };
        if self.jobs.reviewing() || self.jobs.blocks(&path) {
            return;
        }
        let model = self.model.read(cx);
        let Some(engine) = model
            .config
            .engines
            .iter()
            .find(|engine| {
                engine.enabled && engine.use_review && Some(engine.id) == self.review.engine
            })
            .or_else(|| {
                model
                    .config
                    .engines
                    .iter()
                    .find(|engine| engine.enabled && engine.use_review)
            })
            .cloned()
        else {
            self.model
                .toast("database.review.choose_engine_batch_review_settings", cx);
            return;
        };
        if model.demo {
            self.model.toast("database.review.demo_needs_engine", cx);
            return;
        }
        let ids: Vec<i64> = if self.review.selected_only {
            self.list
                .selected
                .filter(|id| self.list.ids.contains(id))
                .into_iter()
                .collect()
        } else {
            self.list.ids.clone()
        };
        if ids.is_empty() {
            return;
        }
        let player = self.list.applied.player.trim().to_owned();
        let settings = ReviewSettings {
            limit: ReviewLimit::ALL[self.review.limit],
            side: self.review.side,
            hash_mb: model.config.review_hash_mb,
        };
        let engines = (model.config.review_engines.max(1) as usize).min(ids.len());
        let total = ids.len();
        let cancelled = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let next = Arc::new(AtomicUsize::new(0));
        let finished = Arc::new(AtomicUsize::new(0));
        let current = Arc::new(Mutex::new(vec![ReviewProgress::default(); engines]));
        let job = self.jobs.start(
            JobKind::Review,
            vec![path.clone()],
            ui::i18n::tf(
                "database.review.reviewing_with",
                &[&self.database_name(&path, cx), &engine.name],
            ),
            jobs::Stop::Review {
                cancelled: cancelled.clone(),
                paused: paused.clone(),
            },
        );
        self.jobs.report(
            job,
            ui::i18n::tf("database.import.games_of", &["0", &total.to_string()]),
            Some(0.),
        );
        let ids = Arc::new(ids);
        let (tx, rx) = smol::channel::bounded(1);
        let workers: Vec<_> = (0..engines)
            .map(|worker| {
                let (engine, path, ids, player, tx, current) = (
                    engine.clone(),
                    path.clone(),
                    ids.clone(),
                    player.clone(),
                    tx.clone(),
                    current.clone(),
                );
                let (cancelled, paused, next, finished) = (
                    cancelled.clone(),
                    paused.clone(),
                    next.clone(),
                    finished.clone(),
                );
                cx.background_spawn(async move {
                    let result = review_games(
                        &engine,
                        &path,
                        &ids,
                        &player,
                        settings,
                        ReviewControlRef {
                            cancelled: &cancelled,
                            paused: &paused,
                            next: &next,
                            finished: &finished,
                        },
                        |progress| {
                            if let Ok(mut current) = current.lock() {
                                current[worker] = progress;
                            }
                            let _ = tx.try_send(());
                        },
                    );
                    // One failed engine stops the others too, so the error is not hidden.
                    if result.is_err() {
                        cancelled.store(true, Ordering::Relaxed);
                    }
                    result
                })
            })
            .collect();
        drop(tx);
        let engine_name = engine.name.clone();
        cx.spawn(async move |this, cx| {
            while rx.recv().await.is_ok() {
                let _ = this.update(cx, |this, cx| {
                    let done = finished.load(Ordering::Relaxed).min(total);
                    let current = current.lock().map(|c| c.clone()).unwrap_or_default();
                    // Games under way count by the share of their positions done, so the
                    // bar moves within long games too.
                    let partial: f32 = current.iter().map(|p| p.partial()).sum();
                    let fraction = ((done as f32 + partial) / total.max(1) as f32).min(1.);
                    let mut detail = ui::i18n::tf(
                        "database.import.games_of",
                        &[&done.to_string(), &total.to_string()],
                    );
                    // With one engine its position in the current game says how far it is.
                    if let [progress] = current[..]
                        && progress.ply < progress.plies
                    {
                        detail.push_str(", ");
                        detail.push_str(&ui::i18n::tf(
                            "database.table.position",
                            &[&progress.ply.to_string(), &progress.plies.to_string()],
                        ));
                    }
                    this.jobs.report(job, detail, Some(fraction));
                    cx.notify();
                });
            }
            let mut failure = None;
            for worker in workers {
                if let Err(err) = worker.await {
                    failure.get_or_insert(err);
                }
            }
            let _ = this.update(cx, |this, cx| {
                // A failure stays in the job strip with the engine's log until dismissed.
                match failure {
                    Some(failure) => this.jobs.fail(job, failure, engine_name),
                    None => this.jobs.finish(job),
                }
                this.apply_filter(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// The review dialog: engine, limit, side, which games, how many engines run at
    /// once, the hash each one gets, and Start review.
    pub(super) fn render_review_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let available: Vec<(engine::EngineId, SharedString)> = self
            .model
            .read(cx)
            .config
            .engines
            .iter()
            .filter(|engine| engine.enabled && engine.use_review)
            .map(|engine| (engine.id, engine.name.clone().into()))
            .collect();
        let chosen_engine = available
            .iter()
            .find(|(id, _)| Some(*id) == self.review.engine)
            .or(available.first())
            .map(|(id, _)| *id);
        let config = &self.model.read(cx).config;
        let engines = config.review_engines.max(1);
        let hash = config
            .engines
            .iter()
            .find(|engine| Some(engine.id) == chosen_engine)
            .map_or(16, |engine| review_hash(config, engine));
        let max_engines = max_review_engines();
        let this = cx.entity();
        let set_hash = |next: u32| {
            this.listen(move |screen, _, cx| {
                screen
                    .model
                    .edit_config(cx, |config| config.review_hash_mb = Some(next));
                cx.notify();
            })
        };
        let set_engines = |next: u32| {
            this.listen(move |screen, _, cx| {
                screen
                    .model
                    .edit_config(cx, |config| config.review_engines = next);
                cx.notify();
            })
        };
        let (fewer, more) = (
            engines.saturating_sub(1).max(1),
            (engines + 1).min(max_engines),
        );
        let row = |label: &'static str, control: AnyElement| {
            h_flex()
                .gap(px(10.))
                .child(
                    div()
                        .col_w(130.)
                        .text_as(13., T.muted)
                        .child(ui::i18n::t(label)),
                )
                .child(div().flex_1().min_w_0().child(control))
        };
        let engine_control = match chosen_engine {
            Some(chosen) => choice("review-engine", available, chosen, cx, |screen, id| {
                screen.review.engine = Some(id)
            })
            .flex_wrap()
            .into_any_element(),
            None => div()
                .text_as(13., T.warn)
                .child(ui::i18n::t(
                    "database.review.choose_engine_batch_review_settings",
                ))
                .into_any_element(),
        };
        let limit_control = choice(
            "review-limit",
            ReviewLimit::ALL
                .iter()
                .enumerate()
                .map(|(index, limit)| (index, limit.display())),
            self.review.limit,
            cx,
            |screen, index| screen.review.limit = index,
        )
        .flex_wrap();
        let side_control = choice(
            "review-side",
            [
                "database.review.filtered_player",
                "common.white",
                "common.black",
                "database.review.both",
            ]
            .into_iter()
            .enumerate(),
            self.review.side,
            cx,
            |screen, index| screen.review.side = index,
        )
        .flex_wrap();
        let scope_control = choice(
            "review-scope",
            [
                (false, "database.review.filtered_games"),
                (true, "database.review.selected_game"),
            ],
            self.review.selected_only,
            cx,
            |screen, selected_only| screen.review.selected_only = selected_only,
        );
        let parallel = ui::widgets::stepper("review-engines", engines.to_string())
            .value_width(28.)
            .on_down(fewer != engines, set_engines(fewer))
            .on_up(more != engines, set_engines(more));
        let hash_control = ui::widgets::stepper("review-hash", engine::format_hash(hash.into()))
            .value_width(64.)
            .on_down(hash > 1, set_hash((hash / 2).max(1)))
            .on_up(
                hash < MAX_REVIEW_HASH_MB,
                set_hash(hash.saturating_mul(2).min(MAX_REVIEW_HASH_MB)),
            );
        let body = dialogs::dialog_body()
            .child(row("common.engine", engine_control))
            .child(row(
                "database.review.limit",
                limit_control.into_any_element(),
            ))
            .child(row("database.review.side", side_control.into_any_element()))
            .child(row("common.games", scope_control.into_any_element()))
            .child(row(
                "database.review.engines_once",
                parallel.into_any_element(),
            ))
            .child(row("database.review.hash", hash_control.into_any_element()));
        let start = btn("start-review", "database.review.start")
            .primary()
            .disabled(chosen_engine.is_none())
            .on_click(this.listen(|screen, _, cx| {
                screen.close_dialog(cx);
                screen.start_review(cx);
            }))
            .into_any_element();
        dialogs::dialog(
            "review-dialog",
            "database.review.batch_review",
            560.,
            v_flex()
                .child(body)
                .child(dialogs::dialog_footer("review-cancel", cx, [start])),
            this,
        )
    }
}
