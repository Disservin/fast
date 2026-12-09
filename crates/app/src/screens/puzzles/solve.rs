//! Solving: dealing puzzles, playing the opponent's moves, checking the user's, hints,
//! the solution and saving each attempt.

use std::time::Duration;

use chess_core::{Position, shakmaty::san::SanPlus};
use db::PuzzleFilter;
use trainer::{Card, Grade, PuzzleSource, Step};
use ui::{
    Arrow,
    widgets::{badge, panel, panel_header},
};

use super::*;

/// How many puzzles to fetch at once, so Next is instant.
const BATCH: usize = 20;
/// The pause before the opponent's moves, so the user sees them being played.
const REPLY_DELAY: Duration = Duration::from_millis(450);

impl PuzzlesScreen {
    /// The filter for the chosen source and settings.
    pub(super) fn filter(&self, cx: &Context<Self>) -> PuzzleFilter {
        match self.source {
            Source::Lichess => PuzzleFilter::Lichess {
                min_rating: self.min_rating,
                max_rating: self.max_rating,
                themes: self.themes.iter().map(|theme| theme.to_string()).collect(),
                opening: self.opening.read(cx).value().to_string(),
            },
            Source::Games => PuzzleFilter::Games {
                database: self.games_database.clone(),
            },
            Source::MissedAgain => PuzzleFilter::Due {
                today: crate::model::today(),
                database: self.games_database.clone(),
            },
        }
    }

    /// Forgets queued puzzles after a filter change and deals a new one.
    pub(super) fn filters_changed(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.queue.clear();
        self.fetching = None;
        if self
            .current
            .as_ref()
            .is_none_or(|current| current.recorded || self.phase == Phase::Done)
        {
            self.current = None;
            self.deal(cx);
        } else {
            self.fetch(cx);
        }
        cx.notify();
    }

    /// Fetches more puzzles in the background.
    pub(super) fn fetch(&mut self, cx: &mut Context<Self>) {
        if self.fetching.is_some() {
            return;
        }
        let path = self.store_path(cx);
        let filter = self.filter(cx);
        let generation = self.generation;
        let skip: Vec<String> = self
            .queue
            .iter()
            .chain(self.current.as_ref().map(|current| &current.puzzle))
            .map(|puzzle| puzzle.id.clone())
            .collect();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos() ^ time.as_secs() as u32)
            .wrapping_mul(0x9e37_79b9);
        self.fetching = Some(crate::event_reader::spawn_job(
            cx,
            move || db::PuzzleStore::open(&path)?.next(&filter, seed, BATCH),
            move |this, result, cx| {
                if generation != this.generation {
                    return;
                }
                this.fetching = None;
                match result {
                    Ok(puzzles) => this.queue.extend(
                        puzzles
                            .into_iter()
                            .filter(|puzzle| !skip.contains(&puzzle.id)),
                    ),
                    Err(err) => log::error!("fetching puzzles: {err}"),
                }
                if this.current.is_none() {
                    this.deal(cx);
                }
            },
        ));
    }

    /// Puts the next queued puzzle on the board, fetching more when the queue runs low.
    pub(super) fn deal(&mut self, cx: &mut Context<Self>) {
        self.current = None;
        self.stop_analysis(cx);
        self.analysis_game += 1;
        self.final_position = None;
        self.explored = false;
        while let Some(puzzle) = self.queue.pop_front() {
            if let Some(solver) = Solver::new(&puzzle) {
                self.current = Some(Current {
                    puzzle,
                    solver,
                    failed: false,
                    recorded: false,
                    started: Instant::now(),
                });
                break;
            }
            log::warn!("skipping puzzle {} with an illegal move", puzzle.id);
        }
        if self.queue.len() < BATCH / 2 {
            self.fetch(cx);
        }
        self.load_game(cx);
        self.message = None;
        let Some(current) = &self.current else {
            self.board
                .update(cx, |board, cx| board.set_interactive(false, cx));
            cx.notify();
            return;
        };
        let user = current
            .puzzle
            .user_color()
            .unwrap_or(chess_core::Color::White);
        let start = current.solver.position().clone();
        self.phase = Phase::Setup;
        self.board.update(cx, |board, cx| {
            board.set_position(start, None, false, cx);
            board.set_arrows(Vec::new(), cx);
            board.set_player(Some(user), cx);
            board.set_flipped(user.is_black(), cx);
            board.set_interactive(false, cx);
        });
        self.after_delay(cx, |this, cx| {
            let Some(current) = this.current.as_mut() else {
                return;
            };
            let Some(mv) = current.solver.setup() else {
                return;
            };
            let after = current.solver.position().clone();
            current.started = Instant::now();
            this.show_move(mv, after, cx);
            this.phase = Phase::Asking;
            this.board
                .update(cx, |board, cx| board.set_interactive(true, cx));
        });
        cx.notify();
    }

    /// Runs `then` after the reply delay, unless another puzzle has been dealt by then.
    fn after_delay(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let id = self
            .current
            .as_ref()
            .map(|current| current.puzzle.id.clone());
        self._timer = Some(cx.spawn(async move |this: WeakEntity<Self>, cx| {
            cx.background_executor().timer(REPLY_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .current
                    .as_ref()
                    .map(|current| current.puzzle.id.clone())
                    == id
                {
                    then(this, cx);
                    cx.notify();
                }
            });
        }));
    }

    /// Shows a move on the board with its sound.
    fn show_move(&mut self, mv: Move, after: chess_core::Chess, cx: &mut Context<Self>) {
        if self.visible {
            self.model
                .read(cx)
                .config
                .board
                .play_move_sound(&mv, &after, None);
        }
        let last = mv.from().map(|from| (from, mv.to()));
        self.board
            .update(cx, |board, cx| board.set_position(after, last, true, cx));
    }

    pub(super) fn user_move(&mut self, mv: Move, cx: &mut Context<Self>) {
        if self.phase == Phase::Done {
            self.explore_move(mv, cx);
            return;
        }
        if !matches!(self.phase, Phase::Asking | Phase::Wrong | Phase::Correct) {
            return;
        }
        let Some(current) = self.current.as_mut() else {
            return;
        };
        let before = current.solver.position().clone();
        let mut after_user = before.clone();
        after_user.play_unchecked(mv);
        match current.solver.play(mv) {
            Step::Wrong => {
                let san = SanPlus::from_move(before.clone(), mv).to_string();
                self.phase = Phase::Wrong;
                self.message = Some(ui::i18n::tf("puzzles.solve.wrong_move", &[&san]).into());
                self.model.read(cx).config.board.play_wrong_sound();
                let last = self.board.read(cx).last_move();
                self.board
                    .update(cx, |board, cx| board.set_position(before, last, false, cx));
                self.fail(cx);
            }
            Step::Correct { reply } => {
                self.phase = Phase::Correct;
                self.message = Some(ui::i18n::t("puzzles.solve.best_move_keep_going").into());
                let after_reply = current.solver.position().clone();
                self.show_user_move(mv, after_user, cx);
                self.board
                    .update(cx, |board, cx| board.set_interactive(false, cx));
                self.after_delay(cx, move |this, cx| {
                    this.show_move(reply, after_reply, cx);
                    this.board
                        .update(cx, |board, cx| board.set_interactive(true, cx));
                });
            }
            Step::Solved => {
                self.show_user_move(mv, after_user, cx);
                self.finish(true, cx);
            }
        }
        cx.notify();
    }

    /// The user's own move, already dropped on the board: only the position and sound.
    fn show_user_move(&mut self, mv: Move, after: chess_core::Chess, cx: &mut Context<Self>) {
        self.model
            .read(cx)
            .config
            .board
            .play_move_sound(&mv, &after, None);
        let last = mv.from().map(|from| (from, mv.to()));
        self.board
            .update(cx, |board, cx| board.set_position(after, last, false, cx));
    }

    /// Names the piece to move. The puzzle then counts as failed.
    pub(super) fn hint(&mut self, cx: &mut Context<Self>) {
        let Some(mv) = self
            .current
            .as_ref()
            .and_then(|current| current.solver.expected())
        else {
            return;
        };
        let key = match mv.role() {
            chess_core::Role::Pawn => "puzzles.solve.hint_pawn",
            chess_core::Role::Knight => "puzzles.solve.hint_knight",
            chess_core::Role::Bishop => "puzzles.solve.hint_bishop",
            chess_core::Role::Rook => "puzzles.solve.hint_rook",
            chess_core::Role::Queen => "puzzles.solve.hint_queen",
            chess_core::Role::King => "puzzles.solve.hint_king",
        };
        self.message = Some(ui::i18n::t(key).into());
        if let Some(from) = mv.from() {
            self.board.update(cx, |board, cx| {
                board.set_arrows(vec![Arrow::new(from, from)], cx)
            });
        }
        self.fail(cx);
        cx.notify();
    }

    /// Plays the rest of the solution, one move at a time.
    pub(super) fn show_solution(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Asking | Phase::Wrong | Phase::Correct) {
            return;
        }
        self.fail(cx);
        self.board.update(cx, |board, cx| {
            board.set_arrows(Vec::new(), cx);
            board.set_interactive(false, cx);
        });
        self.play_solution_step(cx);
    }

    fn play_solution_step(&mut self, cx: &mut Context<Self>) {
        let Some(current) = self.current.as_mut() else {
            return;
        };
        let mut position = current.solver.position().clone();
        let moves = current.solver.reveal_step();
        let solved = current.solver.is_solved();
        let Some(&first) = moves.first() else {
            self.finish(false, cx);
            return;
        };
        position.play_unchecked(first);
        self.show_move(first, position.clone(), cx);
        if let Some(&reply) = moves.get(1) {
            position.play_unchecked(reply);
            let after = position.clone();
            self.after_delay(cx, move |this, cx| {
                this.show_move(reply, after, cx);
                this.after_delay(cx, |this, cx| this.play_solution_step(cx));
            });
        } else if solved {
            self.finish(false, cx);
        }
    }

    /// Marks the attempt failed and saves it the first time.
    fn fail(&mut self, cx: &mut Context<Self>) {
        if let Some(current) = self.current.as_mut() {
            current.failed = true;
        }
        self.record(cx);
    }

    /// Ends the puzzle: the board stops taking moves and the result is saved.
    fn finish(&mut self, solved: bool, cx: &mut Context<Self>) {
        self.phase = Phase::Done;
        let failed = self.current.as_ref().is_none_or(|current| current.failed);
        self.message = Some(
            ui::i18n::t(if solved && !failed {
                "puzzles.solve.solved"
            } else if solved {
                "puzzles.solve.solved_after_mistake"
            } else {
                "puzzles.solve.solution_shown"
            })
            .into(),
        );
        // The board stays open for trying moves for either side, which the engine analyses.
        let board = self.board.read(cx);
        self.final_position = Some((board.position().clone(), board.last_move()));
        self.explored = false;
        self.board.update(cx, |board, cx| {
            board.set_player(None, cx);
            board.set_interactive(true, cx);
        });
        self.record(cx);
        self.start_analysis(cx);
        cx.notify();
    }

    /// Saves the attempt once, with the new rating for Lichess puzzles and the repetition
    /// card for puzzles from the user's games.
    fn record(&mut self, cx: &mut Context<Self>) {
        let Some(current) = self.current.as_mut() else {
            return;
        };
        if current.recorded {
            return;
        }
        current.recorded = true;
        let solved = !current.failed;
        let seconds = current.started.elapsed().as_secs().min(u32::MAX as u64) as u32;
        let rated = current.puzzle.rating.map(|rating| {
            self.rating.after(
                f64::from(rating),
                f64::from(current.puzzle.rating_dev),
                solved,
            )
        });
        if let Some(rated) = rated {
            self.last_change = Some(rated.rating - self.rating.rating);
            self.rating = rated;
        }
        let id = current.puzzle.id.clone();
        let own = matches!(current.puzzle.source, PuzzleSource::MyGame { .. });
        let path = self.store_path(cx);
        let today = crate::model::today();
        let task = cx.background_spawn(async move {
            let mut store = db::PuzzleStore::open(&path)?;
            store.record_attempt(&id, solved, seconds, rated)?;
            if own {
                // A miss comes back tomorrow; a solve moves on along the usual ladder.
                let card: Card = store
                    .card(&id)?
                    .and_then(|json| serde_json::from_str(&json).ok())
                    .unwrap_or_default();
                let card = card.answered(if solved { Grade::Good } else { Grade::Again }, today);
                let due = if solved { card.due_day } else { today + 1 };
                store.set_card(&id, due, &serde_json::to_string(&card).unwrap_or_default())?;
            }
            anyhow::Ok(())
        });
        let model = self.model.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            if let Err(err) = task.await {
                log::error!("saving puzzle attempt: {err}");
                model.update(cx, |model, cx| {
                    model.toast(ui::i18n::t("puzzles.solve.could_not_save"), cx)
                });
            }
            let _ = this.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    /// Moves on to the next puzzle. A puzzle left half-way counts as failed.
    pub(super) fn next(&mut self, cx: &mut Context<Self>) {
        if self.current.as_ref().is_some_and(|current| {
            current.solver.expected().is_some() && self.phase != Phase::Setup
        }) {
            self.fail(cx);
        }
        self.deal(cx);
    }

    /// Plays the same puzzle again from the start, unrated.
    pub(super) fn retry(&mut self, cx: &mut Context<Self>) {
        let Some(current) = self.current.take() else {
            return;
        };
        self.queue.push_front(current.puzzle);
        self.deal(cx);
        if let Some(current) = self.current.as_mut() {
            current.recorded = true;
            current.failed = true;
        }
    }

    /// The Puzzle panel beside the board: the message, Hint and Show solution while
    /// solving, then Next, Retry, Open in Analyse and the themes.
    pub(super) fn render_puzzle_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let solving = self.current.is_some() && self.phase != Phase::Done;
        let done = self.current.is_some() && self.phase == Phase::Done;
        let tool =
            |id: &'static str, label: &'static str, action: fn(&mut Self, &mut Context<Self>)| {
                btn(id, label)
                    .flex_1()
                    .disabled(!solving || self.phase == Phase::Setup)
                    .on_click(this.listen(move |screen, _, cx| action(screen, cx)))
            };
        let themes: Vec<String> = self
            .current
            .as_ref()
            .filter(|_| done)
            .map(|current| {
                current
                    .puzzle
                    .themes
                    .iter()
                    .map(|theme| filters::theme_label(theme))
                    .collect()
            })
            .unwrap_or_default();
        let open_this = this.clone();
        panel()
            .flex_none()
            .child(panel_header("puzzles.solve.title"))
            .child(
                v_flex()
                    .px(px(16.))
                    .py(px(14.))
                    .gap(px(10.))
                    .child(
                        btn("puzzle-next", "puzzles.next")
                            .kind(if done {
                                ui::widgets::BtnKind::Primary
                            } else {
                                ui::widgets::BtnKind::Normal
                            })
                            .full()
                            .h(48.)
                            .text(16.)
                            .disabled(self.current.is_none() && self.queue.is_empty())
                            .on_click(this.listen(|screen, _, cx| screen.next(cx))),
                    )
                    .children(self.render_message())
                    .when(solving, |column| {
                        column.child(
                            h_flex()
                                .gap(px(6.))
                                .child(tool("puzzle-hint", "puzzles.solve.hint", Self::hint))
                                .child(tool(
                                    "puzzle-solution",
                                    "puzzles.solve.show_solution",
                                    Self::show_solution,
                                )),
                        )
                    })
                    .when(done, |column| {
                        column
                            .when(!themes.is_empty(), |column| {
                                column.child(
                                    h_flex()
                                        .flex_wrap()
                                        .gap(px(4.))
                                        .children(themes.into_iter().map(badge)),
                                )
                            })
                            .child(
                                h_flex()
                                    .gap(px(6.))
                                    .child(
                                        btn("puzzle-retry", "puzzles.solve.retry")
                                            .compact()
                                            .on_click(
                                                this.listen(|screen, _, cx| screen.retry(cx)),
                                            ),
                                    )
                                    .child(
                                        btn("puzzle-analyse", "puzzles.solve.open_in_analyse")
                                            .compact()
                                            .on_click(move |window, cx| {
                                                open_this.update(cx, |screen, cx| {
                                                    screen.open_in_analyse(window, cx)
                                                });
                                            }),
                                    ),
                            )
                    })
                    .when(self.current.is_none(), |column| {
                        column.child(
                            div()
                                .text_as(13., T.muted)
                                .child(ui::i18n::t("puzzles.solve.nothing_to_solve")),
                        )
                    }),
            )
    }

    /// The trainer's last word, in the same box as Train uses: `warn` with a cross for a
    /// wrong move, `good` with a tick once solved.
    fn render_message(&self) -> Option<impl IntoElement + use<>> {
        let message = self.message.clone()?;
        let solved = self.phase == Phase::Done
            && self.current.as_ref().is_some_and(|current| !current.failed);
        let (outline, mark) = match self.phase {
            Phase::Wrong => (T.warn, Some("icons/x.svg")),
            Phase::Correct => (T.good, Some("icons/check.svg")),
            Phase::Done if solved => (T.good, Some("icons/check.svg")),
            _ => (T.border_strong, None),
        };
        Some(
            h_flex()
                .gap(px(8.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(6.))
                .bg(rgb(T.surface))
                .border_1()
                .border_color(rgb(outline))
                .children(mark.map(|path| ui::widgets::icon(path, px(16.), outline)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_as(14., T.fg)
                        .font_weight(FontWeight::MEDIUM)
                        .child(message),
                ),
        )
    }
}
