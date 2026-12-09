//! The Game panel: for a puzzle from a game, the players and the moves that led to it,
//! ending with the opponent's move that sets the puzzle up.

use chess_core::Position;
use trainer::PuzzleSource;
use ui::widgets::{panel, panel_header};

use super::*;

/// The most moves the panel lists; earlier ones are left out behind an ellipsis.
const SHOWN_PLIES: usize = 60;

/// The game a puzzle was taken from, up to the setup move.
pub struct PuzzleGame {
    pub white: String,
    pub black: String,
    /// Ply of the position before the first move in `sans`.
    pub start_ply: u32,
    /// The game's moves up to and including the setup move.
    pub sans: Vec<String>,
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
        // The puzzle starts just before the setup move, at the game's ply `ply - 1`.
        let setup_ply = current
            .solver
            .position()
            .fullmoves()
            .get()
            .saturating_sub(1)
            * 2
            + u32::from(current.solver.position().turn().is_black());
        let path = self.model.read(cx).paths.databases_dir().join(database);
        self._game_task = Some(crate::event_reader::spawn_job(
            cx,
            move || -> anyhow::Result<Option<PuzzleGame>> {
                let Some(game) = db::Database::open(&path)?.game(game_id)? else {
                    return Ok(None);
                };
                let count = ply as usize;
                if count == 0 || game.sans.len() < count {
                    return Ok(None);
                }
                // A game edited or re-imported since may no longer lead to the puzzle.
                if reached(&game.start_fen, &game.sans[..count - 1]).as_ref() != Some(&puzzle_board)
                {
                    return Ok(None);
                }
                Ok(Some(PuzzleGame {
                    white: game.row.white,
                    black: game.row.black,
                    start_ply: setup_ply.saturating_sub(count as u32 - 1),
                    sans: game.sans[..count].to_vec(),
                }))
            },
            move |this, result, cx| {
                if this
                    .current
                    .as_ref()
                    .is_some_and(|current| current.puzzle.id == puzzle_id)
                {
                    this.game = result.unwrap_or_else(|err| {
                        log::warn!("reading the puzzle's game: {err}");
                        None
                    });
                }
                cx.notify();
            },
        ));
    }

    /// The Game panel, for a puzzle from a game.
    pub(super) fn render_game(&self) -> Option<impl IntoElement + use<>> {
        let game = self.game.as_ref()?;
        let skipped = game.sans.len().saturating_sub(SHOWN_PLIES);
        let last = game.sans.len() - 1;
        let mut moves = h_flex().flex_wrap().gap_x(px(5.)).gap_y(px(2.));
        if skipped > 0 {
            moves = moves.child(mono("…").text_as(13., T.faint));
        }
        for (index, san) in game.sans.iter().enumerate().skip(skipped) {
            let ply = game.start_ply + index as u32;
            let number = if ply.is_multiple_of(2) {
                Some(format!("{}.", ply / 2 + 1))
            } else if index == skipped {
                Some(format!("{}...", ply / 2 + 1))
            } else {
                None
            };
            let setup = index == last;
            moves = moves.child(
                h_flex()
                    .children(number.map(|number| mono(number).text_as(13., T.faint)))
                    .child(
                        mono(san.clone())
                            .text_as(13., if setup { T.accent } else { T.fg_2 })
                            .when(setup, |text| text.font_weight(FontWeight::SEMIBOLD)),
                    ),
            );
        }
        Some(
            panel()
                .flex_none()
                .child(panel_header("puzzles.game.title"))
                .child(
                    v_flex()
                        .px(px(16.))
                        .py(px(12.))
                        .gap(px(8.))
                        .child(
                            div()
                                .text_as(13., T.fg)
                                .font_weight(FontWeight::MEDIUM)
                                .child(ui::i18n::tf(
                                    "puzzles.game.players",
                                    &[&game.white, &game.black],
                                )),
                        )
                        .child(moves),
                ),
        )
    }
}

/// The board after playing `sans` from `start_fen`, the standard start when empty.
fn reached(start_fen: &str, sans: &[String]) -> Option<chess_core::shakmaty::Board> {
    let mut pos = if start_fen.is_empty() {
        chess_core::Chess::default()
    } else {
        chess_core::GameTree::from_fen(start_fen)
            .ok()?
            .node(chess_core::GameTree::ROOT)
            .pos
            .clone()
    };
    for san in sans {
        let mv = san
            .parse::<chess_core::shakmaty::san::San>()
            .ok()?
            .to_move(&pos)
            .ok()?;
        pos.play_unchecked(mv);
    }
    Some(pos.board().clone())
}
