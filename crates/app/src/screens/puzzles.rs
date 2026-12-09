//! Puzzles: tactics from the Lichess puzzle database and from reviewed games in the user's
//! databases, with a puzzle rating.

use std::{collections::VecDeque, path::PathBuf, time::Instant};

use chess_core::Move;
use db::{GameSet, ImportControl, PuzzleAttempt, PuzzleCounts};
use gpui::{
    AppContext as _, Context, Entity, FontWeight, IntoElement, Render, SharedString, Subscription,
    Task, WeakEntity, Window, div, prelude::*, px, rgb,
};
use gpui_component::input::InputState;
use trainer::{Puzzle, PuzzleRating, Solver};
use ui::{
    BoardEvent, BoardView, T,
    widgets::{Listen, StyleExt, badge, btn, h_flex, mono, v_flex},
};

use crate::{
    controls::new_input,
    model::{AppModel, ModelEvent},
    shell::Workspace,
};

mod advice;
mod analysis;
mod filters;
mod library;
mod make_dialog;
mod moves;
mod rating;
mod solve;

/// Which puzzles the screen deals out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Lichess,
    /// Untried puzzles made from games in the user's databases.
    Games,
    /// Puzzles from games that are due again.
    MissedAgain,
}

/// Where the user is in the current puzzle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The opponent's setup move is about to be played.
    Setup,
    /// Waiting for the user's move.
    Asking,
    /// The last move was right and the opponent answered.
    Correct,
    /// The last move was wrong; the user may try again.
    Wrong,
    /// Solved, or the solution was shown.
    Done,
}

/// The puzzle on the board.
pub struct Current {
    pub puzzle: Puzzle,
    pub solver: Solver,
    /// A wrong move, hint or shown solution: the attempt counts as failed.
    pub failed: bool,
    /// The attempt has been saved.
    pub recorded: bool,
    pub started: Instant,
}

/// A running Lichess download, import or removal.
pub struct Job {
    pub text: SharedString,
    pub fraction: Option<f32>,
    pub control: ImportControl,
    _task: Task<()>,
}

pub struct PuzzlesScreen {
    model: Entity<AppModel>,
    workspace: WeakEntity<Workspace>,
    board: Entity<BoardView>,
    visible: bool,
    source: Source,
    min_rating: u32,
    max_rating: u32,
    /// The rating range follows the user's rating until it is changed by hand.
    range_set: bool,
    themes: Vec<&'static str>,
    themes_open: bool,
    opening: Entity<InputState>,
    queue: VecDeque<Puzzle>,
    fetching: Option<Task<()>>,
    /// The last fetch found nothing new, so no more are made until the filters or the
    /// collection change.
    exhausted: bool,
    /// Bumped whenever the filter changes, so puzzles fetched for an old filter are dropped.
    generation: u64,
    current: Option<Current>,
    phase: Phase,
    message: Option<SharedString>,
    rating: PuzzleRating,
    /// How much the last rated attempt changed the rating.
    last_change: Option<f64>,
    history: Vec<PuzzleAttempt>,
    counts: PuzzleCounts,
    imported_at: Option<i64>,
    /// The puzzle sets made from databases.
    sets: Vec<GameSet>,
    /// The set Games and Missed deal from, by database file name; `None` for all.
    games_database: Option<String>,
    /// The Make puzzles dialog, while it is open.
    make: Option<make_dialog::MakeDialog>,
    /// The engine that analyses the board once a puzzle is over.
    analysis: Entity<crate::kibitz::Kibitz>,
    /// Counts the puzzles dealt, so the engine starts each one as a new game.
    analysis_game: u64,
    /// How many moves were played when the puzzle ended, to return to after exploring.
    final_moves: usize,
    /// The position the puzzle starts in, before the setup move.
    start: Option<chess_core::Chess>,
    /// The moves played on the board since then, with their positions.
    played: Vec<moves::Entry>,
    /// Scrolls the move list, kept at its end as moves are added.
    moves_scroll: gpui::ScrollHandle,
    /// The earlier position shown on the board, counted in moves from the first one of
    /// the Moves panel; `None` shows the latest.
    viewing: Option<usize>,
    /// The game the puzzle on the board comes from, for puzzles from games.
    game: Option<moves::PuzzleGame>,
    _game_task: Option<Task<()>>,
    /// Whether the collection has been read once, so the empty state is not shown early.
    loaded: bool,
    job: Option<Job>,
    _timer: Option<Task<()>>,
    _stats: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PuzzlesScreen {
    pub fn new(
        model: Entity<AppModel>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let board = cx.new(|_| BoardView::new("puzzle-board"));
        let prefs = model.read(cx).config.board.prefs();
        board.update(cx, |board, cx| board.set_prefs(prefs, cx));
        let opening = new_input(
            "",
            ui::i18n::t("puzzles.filters.opening_placeholder"),
            window,
            cx,
        );
        let analysis = cx.new(|_| crate::kibitz::Kibitz::default());
        let subscriptions = vec![
            cx.observe(&analysis, |this, _, cx| {
                this.show_best_arrow(cx);
                cx.notify();
            }),
            cx.subscribe_in(&board, window, |this, _, event, _, cx| match event {
                BoardEvent::Moved(mv) => this.user_move(*mv, cx),
                BoardEvent::Square { .. } | BoardEvent::Premove(_) => {}
            }),
            cx.subscribe_in(&opening, window, |this, _, event, _, cx| {
                if matches!(
                    event,
                    gpui_component::input::InputEvent::PressEnter { .. }
                        | gpui_component::input::InputEvent::Blur
                ) {
                    this.filters_changed(cx);
                }
            }),
            cx.subscribe_in(&model, window, |this, model, event, _, cx| match event {
                ModelEvent::BoardPrefs => {
                    let prefs = model.read(cx).config.board.prefs();
                    this.board
                        .update(cx, |board, cx| board.set_prefs(prefs, cx));
                }
                ModelEvent::Puzzles | ModelEvent::Restored => this.refresh(cx),
                ModelEvent::Databases | ModelEvent::PuzzleSetProgress => cx.notify(),
                _ => {}
            }),
        ];
        let mut this = Self {
            model,
            workspace,
            board,
            visible: false,
            source: Source::Lichess,
            min_rating: 1400,
            max_rating: 1700,
            range_set: false,
            themes: Vec::new(),
            themes_open: false,
            opening,
            queue: VecDeque::new(),
            fetching: None,
            exhausted: false,
            generation: 0,
            current: None,
            phase: Phase::Setup,
            message: None,
            rating: PuzzleRating::default(),
            last_change: None,
            history: Vec::new(),
            counts: PuzzleCounts::default(),
            imported_at: None,
            sets: Vec::new(),
            games_database: None,
            make: None,
            analysis,
            analysis_game: 0,
            final_moves: 0,
            start: None,
            played: Vec::new(),
            moves_scroll: gpui::ScrollHandle::new(),
            viewing: None,
            game: None,
            _game_task: None,
            loaded: false,
            job: None,
            _timer: None,
            _stats: None,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        let was_visible = self.visible;
        self.visible = visible;
        if visible && !was_visible {
            self.refresh(cx);
            self.start_analysis(cx);
        } else if !visible && was_visible {
            self.stop_analysis(cx);
        }
    }

    pub fn flip(&mut self, cx: &mut Context<Self>) {
        self.board.update(cx, |board, cx| {
            let flipped = board.is_flipped();
            board.set_flipped(!flipped, cx);
        });
    }

    fn store_path(&self, cx: &Context<Self>) -> PathBuf {
        self.model.read(cx).paths.puzzles_file()
    }

    /// Reads the counts, rating and recent attempts again, then deals a puzzle if none is
    /// on the board.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        // The collection may have changed, so a fetch may find puzzles again.
        self.exhausted = false;
        let path = self.store_path(cx);
        let today = crate::model::today();
        self._stats =
            Some(crate::event_reader::spawn_job(
                cx,
                move || -> anyhow::Result<_> {
                    let store = db::PuzzleStore::open(&path)?;
                    Ok((
                        store.counts(today)?,
                        store.rating()?,
                        store.history(rating::HISTORY)?,
                        store.lichess_imported_at()?,
                        store.game_sets()?,
                    ))
                },
                |this, result, cx| {
                    match result {
                        Ok((counts, rating, history, imported_at, sets)) => {
                            this.counts = counts;
                            if this.games_database.as_ref().is_some_and(|chosen| {
                                !sets.iter().any(|set| &set.database == chosen)
                            }) {
                                this.games_database = None;
                                this.generation += 1;
                                this.exhausted = false;
                                this.queue.clear();
                                this.fetching = None;
                            }
                            this.sets = sets;
                            this.rating = rating;
                            this.history = history;
                            this.imported_at = imported_at;
                            if !this.range_set {
                                // Bounds on the stepper's 50-point grid.
                                let centre = ((rating.rating / 50.).round() * 50.).max(500.) as u32;
                                this.min_rating = centre.saturating_sub(100);
                                this.max_rating = centre + 200;
                            }
                        }
                        Err(err) => log::error!("reading puzzles: {err}"),
                    }
                    this.loaded = true;
                    if this.current.is_none() {
                        this.deal(cx);
                    }
                },
            ));
    }

    /// The board column: what to do, the puzzle's facts once it is over, and the board.
    fn render_center(
        &mut self,
        board_size: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let heading = match (&self.current, self.phase) {
            (None, _) => ui::i18n::t(if self.fetching.is_some() || !self.loaded {
                "puzzles.finding_puzzle"
            } else {
                self.empty_heading()
            })
            .to_owned(),
            (Some(_), Phase::Done) => ui::i18n::t("puzzles.puzzle_over").to_owned(),
            (Some(current), _) => {
                let white = current
                    .puzzle
                    .user_color()
                    .is_none_or(|color| color.is_white());
                ui::i18n::t(if white {
                    "puzzles.your_move_white"
                } else {
                    "puzzles.your_move_black"
                })
                .to_owned()
            }
        };
        let done = self.phase == Phase::Done;
        let puzzle_rating = self
            .current
            .as_ref()
            .and_then(|current| current.puzzle.rating)
            .filter(|_| done)
            .map(|rating| rating.to_string());
        let from_game = self
            .current
            .as_ref()
            .and_then(|current| match &current.puzzle.source {
                trainer::PuzzleSource::MyGame { database, .. } => Some(ui::i18n::tf(
                    "puzzles.from_database",
                    &[&self.model.read(cx).database_name(database)],
                )),
                trainer::PuzzleSource::Lichess { .. } => None,
            });
        // Once the puzzle is over, its first themes go beside the heading.
        let themes: Vec<String> = self
            .current
            .as_ref()
            .filter(|_| done)
            .map(|current| {
                current
                    .puzzle
                    .themes
                    .iter()
                    .take(SHOWN_THEMES)
                    .map(|theme| filters::theme_label(theme))
                    .collect()
            })
            .unwrap_or_default();
        let has_puzzle = self.current.is_some();
        v_flex()
            .flex_none()
            .w(board_size)
            .child(
                h_flex()
                    .h(px(30.))
                    .mt(px(20.))
                    .mb(px(10.))
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .child(heading),
                    )
                    .children(from_game.map(badge))
                    .children(themes.into_iter().map(badge))
                    .children(
                        puzzle_rating
                            .map(|rating| badge(ui::i18n::tf("puzzles.rated", &[&rating]))),
                    ),
            )
            .when(has_puzzle, |column| {
                column.child(div().size(board_size).flex_none().child(self.board.clone()))
            })
            .when(
                !has_puzzle && self.loaded && self.fetching.is_none(),
                |column| {
                    column.child(
                        v_flex().mt(px(4.)).gap(px(8.)).max_w(px(560.)).children(
                            self.empty_advice(cx)
                                .into_iter()
                                .map(|line| div().text_as(14., T.fg_2).child(line)),
                        ),
                    )
                },
            )
    }

    /// Opens the puzzle in Analyse: the game it came from, or its position.
    fn open_in_analyse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = &self.current else {
            return;
        };
        let workspace = self.workspace.clone();
        match current.puzzle.source.clone() {
            trainer::PuzzleSource::MyGame {
                database,
                game_id,
                ply,
            } => {
                let path = self.model.read(cx).paths.databases_dir().join(database);
                let task = cx.background_spawn(async move {
                    db::Database::open(&path)
                        .and_then(|database| database.game(game_id))
                        .ok()
                        .flatten()
                        .map(|game| game.to_pgn())
                });
                cx.spawn_in(window, async move |_, cx| {
                    let Some(pgn) = task.await else {
                        return;
                    };
                    let _ = workspace.update_in(cx, |workspace, window, cx| {
                        workspace.open_pgn(&pgn, ply as usize, window, cx);
                    });
                })
                .detach();
            }
            trainer::PuzzleSource::Lichess { .. } => {
                let fen = chess_core::shakmaty::fen::Fen::from_position(
                    current.solver.position(),
                    chess_core::shakmaty::EnPassantMode::Legal,
                )
                .to_string();
                if let Ok(tree) = chess_core::GameTree::from_fen(&fen) {
                    let _ = workspace.update(cx, |workspace, cx| {
                        workspace.open_analysis(tree, window, cx);
                    });
                }
            }
        }
    }
}

/// How many of a finished puzzle's themes show beside the heading.
const SHOWN_THEMES: usize = 3;
/// How far the board sits below the top of the side column: the heading's margins and
/// height, less the side column's own top padding.
const BOARD_OFFSET: f32 = 20. + 30. + 10. - 24.;

/// The puzzle board: as large as the window allows beside the two side columns.
fn board_size(window: &Window) -> gpui::Pixels {
    let viewport = window.viewport_size();
    ui::board::snap_board_size(
        // Title and tab bars, the heading above the board and a margin below it, and the
        // side columns.
        (viewport.height - px(180.))
            .min(viewport.width - px(760.))
            .max(px(320.)),
        window.scale_factor(),
    )
}

impl Render for PuzzlesScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board_size = board_size(window);
        let left = v_flex()
            .w(px(300.))
            .h_full()
            .flex_none()
            .bg(rgb(T.surface))
            .border_r_as(T.border)
            .child(
                div()
                    .id("puzzle-filters")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.render_filters(cx)),
            )
            .child(self.render_library(cx));
        let center = self.render_center(board_size, cx);
        // As tall as the board reaches, so the actions at its foot line up with the
        // board's bottom edge and stay put while panels above them come and go.
        let side = v_flex()
            .h(board_size + px(BOARD_OFFSET))
            .gap(px(16.))
            // Only Lichess puzzles are rated, so the rating shows only with them.
            .when(self.source == Source::Lichess, |side| {
                side.child(self.render_rating(cx))
            })
            .children(self.render_analysis(cx))
            .children(self.render_moves(cx))
            // With no puzzle the box would only say so; the board column explains why.
            .when(self.current.is_some(), |side| {
                side.child(self.render_actions(cx))
            });
        let dialog = self.render_make_dialog(cx);
        div()
            .relative()
            .size_full()
            .child(super::three_columns(
                left,
                "puzzle-center",
                center,
                "puzzle-side",
                side,
            ))
            .children(dialog)
    }
}
