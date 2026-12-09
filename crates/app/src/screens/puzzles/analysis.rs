//! Analysis once a puzzle is over: the first analysis engine searches the position on the
//! board, which the user may change by playing moves for either side.

use chess_core::{
    GameTree, Position,
    shakmaty::{EnPassantMode, fen::Fen, uci::UciMove},
};
use ui::{
    Arrow,
    widgets::{figure, note, panel, panel_header},
};

use super::*;

impl PuzzlesScreen {
    /// Analyses the position on the board, when the puzzle is over and an engine is set up.
    pub(super) fn start_analysis(&mut self, cx: &mut Context<Self>) {
        if self.phase != Phase::Done || !self.visible {
            return;
        }
        let model = self.model.read(cx);
        let engine = (!model.demo)
            .then(|| model.analysis_engines().into_iter().next())
            .flatten();
        let Some(engine) = engine else {
            return;
        };
        let settings = model.config.kibitz.clone();
        let fen = Fen::from_position(self.board.read(cx).position(), EnPassantMode::Legal);
        let Ok(tree) = GameTree::from_fen(&fen.to_string()) else {
            return;
        };
        let game = self.analysis_game;
        self.analysis.update(cx, |analysis, cx| {
            analysis.analyse(&engine, &settings, &tree, GameTree::ROOT, &[], game, cx)
        });
    }

    /// Stops the engine and clears its arrow.
    pub(super) fn stop_analysis(&mut self, cx: &mut Context<Self>) {
        self.analysis.update(cx, |analysis, cx| analysis.stop(cx));
    }

    /// A move played on the board after the puzzle: the engine analyses the new position.
    pub(super) fn explore_move(&mut self, mv: Move, cx: &mut Context<Self>) {
        let mut after = self.board.read(cx).position().clone();
        if !after.is_legal(mv) {
            return;
        }
        self.record_move(mv);
        after.play_unchecked(mv);
        self.model
            .read(cx)
            .config
            .board
            .play_move_sound(&mv, &after, None);
        let last = mv.from().map(|from| (from, mv.to()));
        self.board.update(cx, |board, cx| {
            board.set_arrows(Vec::new(), cx);
            board.set_position(after, last, false, cx);
        });
        self.start_analysis(cx);
        cx.notify();
    }

    /// Puts the position at the end of the puzzle back on the board.
    fn reset_exploration(&mut self, cx: &mut Context<Self>) {
        self.played.truncate(self.final_moves);
        self.viewing = None;
        let Some(position) = self.live_position() else {
            return;
        };
        let last = self.played.last().and_then(|entry| entry.last);
        self.board.update(cx, |board, cx| {
            board.set_arrows(Vec::new(), cx);
            board.set_position(position, last, false, cx);
            board.set_interactive(true, cx);
        });
        self.start_analysis(cx);
        cx.notify();
    }

    /// Opens the engine's line in a new Analyse tab, played up to its move at `index`.
    fn open_line(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.analysis.read(cx).line.clone() else {
            return;
        };
        let fen = Fen::from_position(self.board.read(cx).position(), EnPassantMode::Legal);
        let Ok(mut tree) = GameTree::from_fen(&fen.to_string()) else {
            return;
        };
        let mut node = GameTree::ROOT;
        for uci in line.update.pv.iter().take(index + 1) {
            let pos = tree.node(node).pos.clone();
            let Some(mv) = UciMove::from_ascii(uci.as_bytes())
                .ok()
                .and_then(|uci| uci.to_move(&pos).ok())
            else {
                break;
            };
            node = tree.add_move(node, mv);
        }
        let _ = self.workspace.update(cx, |workspace, cx| {
            workspace.open_analysis_at(tree, node, window, cx)
        });
    }

    /// Shows the engine's best move as an arrow once the puzzle is over.
    pub(super) fn show_best_arrow(&mut self, cx: &mut Context<Self>) {
        if self.phase != Phase::Done {
            return;
        }
        let position = self.board.read(cx).position().clone();
        let best = self
            .analysis
            .read(cx)
            .line
            .as_ref()
            .and_then(|line| line.update.pv.first())
            .and_then(|uci| UciMove::from_ascii(uci.as_bytes()).ok())
            .and_then(|uci| uci.to_move(&position).ok());
        let arrows = best
            .and_then(|mv| Some(Arrow::new(mv.from()?, mv.to()).with_color(T.q_best)))
            .into_iter()
            .collect();
        self.board
            .update(cx, |board, cx| board.set_arrows(arrows, cx));
    }

    /// The Analysis panel, once the puzzle is over: score, depth and best line, and a way
    /// back to the puzzle's last position after playing moves.
    pub(super) fn render_analysis(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if self.current.is_none() || self.phase != Phase::Done {
            return None;
        }
        let this = cx.entity();
        let model = self.model.read(cx);
        let has_engine = !model.demo && !model.analysis_engines().is_empty();
        let analysis = self.analysis.read(cx);
        let line = analysis.line.as_ref();
        let position = self.board.read(cx).position();
        let ply = (position.fullmoves().get() - 1) * 2 + u32::from(position.turn().is_black());
        let score = line
            .and_then(|line| line.score)
            .map_or_else(|| "—".to_owned(), engine::Score::display);
        let depth = line.map_or_else(|| "—".to_owned(), |line| line.update.depth.to_string());
        let best = match line.filter(|line| !line.sans.is_empty()) {
            Some(line) => line_moves(&this, ply, &line.sans).into_any_element(),
            None => mono(ui::i18n::t(if analysis.running {
                "common.searching"
            } else if position.is_game_over() {
                "puzzles.analysis.game_over"
            } else {
                "puzzles.analysis.waiting"
            }))
            .text_as(13., T.fg_2)
            .into_any_element(),
        };
        let header = panel_header("puzzles.analysis.title")
            .child(
                div()
                    .text_as(12., T.muted)
                    .whitespace_nowrap()
                    .child(analysis.name.clone()),
            )
            .when(self.played.len() > self.final_moves, |header| {
                header.child(
                    btn("puzzle-explore-reset", "puzzles.analysis.reset")
                        .mini()
                        .tooltip("puzzles.analysis.reset_tooltip")
                        .on_click(this.listen(|screen, _, cx| screen.reset_exploration(cx))),
                )
            });
        let body = if has_engine {
            v_flex()
                .px(px(16.))
                .py(px(12.))
                .gap(px(10.))
                .child(
                    h_flex()
                        .gap(px(18.))
                        .child(figure("common.eval", score))
                        .child(figure("common.depth", depth)),
                )
                .child(best)
                .child(
                    div()
                        .text_as(12., T.muted)
                        .child(ui::i18n::t("puzzles.analysis.try_moves")),
                )
        } else {
            note("puzzles.analysis.no_engine")
        };
        Some(panel().flex_none().child(header).child(body))
    }
}

/// The engine's line as moves that highlight under the pointer; a click opens the line in
/// Analyse up to that move. `ply` is the ply of the position the line starts from.
fn line_moves(this: &Entity<PuzzlesScreen>, ply: u32, sans: &[String]) -> gpui::Div {
    let mut moves = h_flex().flex_wrap().gap_y(px(2.));
    for (index, san) in sans.iter().enumerate() {
        let at = ply + index as u32;
        let number = if at.is_multiple_of(2) {
            Some(format!("{}.", at / 2 + 1))
        } else if index == 0 {
            Some(format!("{}...", at / 2 + 1))
        } else {
            None
        };
        moves = moves.child(
            h_flex()
                .id(("puzzle-line-move", index))
                .px(px(3.))
                .rounded(px(3.))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(T.hover)))
                .children(number.map(|number| mono(number).text_as(13., T.faint)))
                .child(mono(san.clone()).text_as(13., T.fg_2))
                .on_click(
                    this.listen_event(move |screen, _: &gpui::ClickEvent, window, cx| {
                        screen.open_line(index, window, cx)
                    }),
                ),
        );
    }
    moves
}
