//! The Moves panel and stepping through the puzzle: the game's moves before the puzzle,
//! for a puzzle from a game, then every move played on the board. Clicking a move or the
//! arrow keys show earlier positions; the board takes moves again back at the latest one.

use chess_core::{Chess, Position, Square, shakmaty::san::SanPlus};
use trainer::PuzzleSource;
use ui::widgets::{panel, panel_header};

use super::*;

/// The most moves of the game before the puzzle that the panel lists; earlier ones are
/// left out behind an ellipsis, but the arrow keys still reach them.
const SHOWN_GAME_PLIES: usize = 60;

/// A move and the position it leads to.
#[derive(Clone)]
pub struct Entry {
    pub san: String,
    pub pos: Chess,
    pub last: Option<(Square, Square)>,
}

impl Entry {
    /// `mv` played from `before`.
    pub fn new(before: &Chess, mv: Move) -> Self {
        let mut pos = before.clone();
        pos.play_unchecked(mv);
        Self {
            san: SanPlus::from_move(before.clone(), mv).to_string(),
            pos,
            last: mv.from().map(|from| (from, mv.to())),
        }
    }
}

/// The game a puzzle was taken from, up to the position the puzzle starts in.
pub struct PuzzleGame {
    pub white: String,
    pub black: String,
    /// The game's first position.
    pub base: Chess,
    /// The game's moves up to the puzzle's start, before the setup move.
    pub entries: Vec<Entry>,
}

impl PuzzlesScreen {
    /// Reads the game of the puzzle on the board in the background, for puzzles from games.
    pub(super) fn load_game(&mut self, cx: &mut Context<Self>) {
        self.game = None;
        self._game_task = None;
        let Some(current) = &self.current else {
            return;
        };
        let PuzzleSource::MyGame {
            database,
            game_id,
            ply,
        } = current.puzzle.source.clone()
        else {
            return;
        };
        let puzzle_id = current.puzzle.id.clone();
        let puzzle_board = current.solver.position().board().clone();
        let path = self.model.read(cx).paths.databases_dir().join(database);
        self._game_task = Some(crate::event_reader::spawn_job(
            cx,
            move || -> anyhow::Result<Option<PuzzleGame>> {
                let Some(game) = db::Database::open(&path)?.game(game_id)? else {
                    return Ok(None);
                };
                // The puzzle starts after the game's first `ply - 1` moves.
                let count = ply as usize;
                if count == 0 || game.sans.len() < count {
                    return Ok(None);
                }
                let Some((base, entries)) = replay(&game.start_fen, &game.sans[..count - 1]) else {
                    return Ok(None);
                };
                // A game edited or re-imported since may no longer lead to the puzzle.
                let end = entries.last().map_or(&base, |entry| &entry.pos);
                if end.board() != &puzzle_board {
                    return Ok(None);
                }
                Ok(Some(PuzzleGame {
                    white: game.row.white,
                    black: game.row.black,
                    base,
                    entries,
                }))
            },
            move |this, result, cx| {
                if this
                    .current
                    .as_ref()
                    .is_some_and(|current| current.puzzle.id == puzzle_id)
                {
                    let game = result.unwrap_or_else(|err| {
                        log::warn!("reading the puzzle's game: {err}");
                        None
                    });
                    // Keep a viewed position in place as the game's moves come before it.
                    let added = game.as_ref().map_or(0, |game| game.entries.len());
                    this.viewing = this.viewing.map(|index| index + added);
                    this.game = game;
                }
                cx.notify();
            },
        ));
    }

    /// Adds a move played on the board to the list, from the latest position.
    pub(super) fn record_move(&mut self, mv: Move) {
        if let Some(before) = self.live_position() {
            self.played.push(Entry::new(&before, mv));
        }
    }

    /// The latest position of the puzzle, with every move played so far.
    pub(super) fn live_position(&self) -> Option<Chess> {
        self.played
            .last()
            .map(|entry| entry.pos.clone())
            .or_else(|| self.start.clone())
    }

    /// Every move in the list: the game's, then the puzzle's.
    fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.game
            .iter()
            .flat_map(|game| game.entries.iter())
            .chain(&self.played)
    }

    /// The position after `index` moves of the list, and its last move.
    fn position_at(&self, index: usize) -> Option<(Chess, Option<(Square, Square)>)> {
        match index.checked_sub(1) {
            None => self
                .game
                .as_ref()
                .map(|game| game.base.clone())
                .or_else(|| self.start.clone())
                .map(|pos| (pos, None)),
            Some(entry) => self
                .entries()
                .nth(entry)
                .map(|entry| (entry.pos.clone(), entry.last)),
        }
    }

    /// Shows the position after `index` moves; the last one is the live board.
    pub(super) fn view(&mut self, index: usize, cx: &mut Context<Self>) {
        let total = self.entries().count();
        if index >= total {
            self.show_live(cx);
            return;
        }
        let Some((pos, last)) = self.position_at(index) else {
            return;
        };
        self.viewing = Some(index);
        self.board.update(cx, |board, cx| {
            board.set_arrows(Vec::new(), cx);
            board.set_position(pos, last, false, cx);
            board.set_interactive(false, cx);
        });
        self.start_analysis(cx);
        cx.notify();
    }

    /// Puts the latest position back on the board, taking moves again.
    pub(super) fn show_live(&mut self, cx: &mut Context<Self>) {
        if self.viewing.take().is_none() {
            return;
        }
        let Some(pos) = self.live_position() else {
            return;
        };
        let last = self.played.last().and_then(|entry| entry.last);
        let interactive = matches!(
            self.phase,
            Phase::Asking | Phase::Wrong | Phase::Correct | Phase::Done
        );
        self.board.update(cx, |board, cx| {
            board.set_arrows(Vec::new(), cx);
            board.set_position(pos, last, false, cx);
            board.set_interactive(interactive, cx);
        });
        self.start_analysis(cx);
        cx.notify();
    }

    /// Steps `delta` positions back or forward through the list.
    pub fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.current.is_none() {
            return;
        }
        let total = self.entries().count();
        let at = self.viewing.unwrap_or(total) as isize;
        self.view((at + delta).clamp(0, total as isize) as usize, cx);
    }

    /// Shows the first position of the list.
    pub fn go_first(&mut self, cx: &mut Context<Self>) {
        if self.current.is_some() {
            self.view(0, cx);
        }
    }

    /// Shows the latest position.
    pub fn go_last(&mut self, cx: &mut Context<Self>) {
        self.show_live(cx);
    }

    /// The Moves panel: the players for a puzzle from a game, then the moves, each one
    /// showing its position when clicked.
    pub(super) fn render_moves(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.current.as_ref()?;
        let this = cx.entity();
        let game_moves = self.game.as_ref().map_or(0, |game| game.entries.len());
        let total = game_moves + self.played.len();
        let shown = self.viewing.unwrap_or(total);
        let skipped = game_moves.saturating_sub(SHOWN_GAME_PLIES);
        let base_ply = self.position_at(0).map_or(0, |(pos, _)| ply_of(&pos));
        if self.viewing.is_none() {
            // The live position is the last move: keep it in view.
            self.moves_scroll.scroll_to_bottom();
        }
        let mut moves = h_flex().flex_wrap().gap_y(px(2.));
        if skipped > 0 {
            moves = moves.child(mono("…").px(px(3.)).text_as(13., T.faint));
        }
        for (index, entry) in self.entries().enumerate().skip(skipped) {
            let ply = base_ply + index as u32;
            let number = if ply.is_multiple_of(2) {
                Some(format!("{}.", ply / 2 + 1))
            } else if index == skipped {
                Some(format!("{}...", ply / 2 + 1))
            } else {
                None
            };
            let chosen = index + 1 == shown;
            let colour = if chosen {
                T.accent
            } else if index < game_moves {
                T.fg_2
            } else {
                T.fg
            };
            moves = moves.child(
                h_flex()
                    .id(("puzzle-move", index))
                    .px(px(3.))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .when(chosen, |token| token.bg(rgb(T.selected)))
                    .hover(|style| style.bg(rgb(T.hover)))
                    .children(number.map(|number| mono(number).text_as(13., T.faint)))
                    .child(
                        mono(entry.san.clone())
                            .text_as(13., colour)
                            .when(chosen, |text| text.font_weight(FontWeight::SEMIBOLD)),
                    )
                    .on_click(
                        this.listen_event(move |screen, _: &gpui::ClickEvent, _, cx| {
                            screen.view(index + 1, cx)
                        }),
                    ),
            );
        }
        let players = self.game.as_ref().map(|game| {
            div()
                .text_as(13., T.fg)
                .font_weight(FontWeight::MEDIUM)
                .child(ui::i18n::tf(
                    "puzzles.game.players",
                    &[&game.white, &game.black],
                ))
        });
        Some(
            panel()
                .flex_1()
                .min_h_0()
                .child(panel_header("puzzles.game.title"))
                .child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .px(px(16.))
                        .py(px(12.))
                        .gap(px(8.))
                        .children(players)
                        .child(
                            div()
                                .id("puzzle-moves")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&self.moves_scroll)
                                .child(moves),
                        )
                        .child(
                            div()
                                .text_as(12., T.muted)
                                .child(ui::i18n::t("puzzles.game.step_hint")),
                        ),
                ),
        )
    }
}

/// The ply of a position, counted from the start of the game.
fn ply_of(pos: &Chess) -> u32 {
    (pos.fullmoves().get() - 1) * 2 + u32::from(pos.turn().is_black())
}

/// The game's first position, from `start_fen` or the standard start when empty, and each
/// of `sans` played from it.
fn replay(start_fen: &str, sans: &[String]) -> Option<(Chess, Vec<Entry>)> {
    let base = if start_fen.is_empty() {
        Chess::default()
    } else {
        chess_core::GameTree::from_fen(start_fen)
            .ok()?
            .node(chess_core::GameTree::ROOT)
            .pos
            .clone()
    };
    let mut pos = base.clone();
    let mut entries = Vec::with_capacity(sans.len());
    for san in sans {
        let mv = san
            .parse::<chess_core::shakmaty::san::San>()
            .ok()?
            .to_move(&pos)
            .ok()?;
        let entry = Entry::new(&pos, mv);
        pos = entry.pos.clone();
        entries.push(entry);
    }
    Some((base, entries))
}
