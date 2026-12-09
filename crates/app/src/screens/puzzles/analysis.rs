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
        self.explored = true;
        self.start_analysis(cx);
        cx.notify();
    }

    /// Puts the position at the end of the puzzle back on the board.
    fn reset_exploration(&mut self, cx: &mut Context<Self>) {
        let Some((position, last)) = self.final_position.clone() else {
            return;
        };
        self.board.update(cx, |board, cx| {
            board.set_arrows(Vec::new(), cx);
            board.set_position(position, last, false, cx);
        });
        self.explored = false;
        self.start_analysis(cx);
        cx.notify();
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
        let best = line
            .filter(|line| !line.sans.is_empty())
            .map(|line| chess_core::format_pv(ply, &line.sans))
            .unwrap_or_else(|| {
                ui::i18n::t(if analysis.running {
                    "common.searching"
                } else if position.is_game_over() {
                    "puzzles.analysis.game_over"
                } else {
                    "puzzles.analysis.waiting"
                })
                .to_owned()
            });
        let header = panel_header("puzzles.analysis.title")
            .child(
                div()
                    .text_as(12., T.muted)
                    .whitespace_nowrap()
                    .child(analysis.name.clone()),
            )
            .when(self.explored, |header| {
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
                .child(mono(best).text_as(13., T.fg_2))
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
