//! Brilliant and great moves: the engine's choice that gives up material, or the only
//! move that holds the position, judged from the analysis already found.

use std::collections::BTreeMap;

use engine::Praise;

use super::*;
use crate::live::LiveLine;

impl AnalyseScreen {
    /// Whether the move that led to `id` was brilliant or great. It needs the lines of the
    /// position before the move and after it, both searched to `MIN_BADGE_DEPTH` while
    /// Settings › Board allows badges from live analysis. Telling a great move needs a
    /// second line before the move, so it shows only with more than one line.
    pub(super) fn move_praise(&self, id: NodeId, cx: &gpui::App) -> Option<Praise> {
        if self.engine_hidden() || !self.model.read(cx).config.board.live_move_badges {
            return None;
        }
        let node = self.tree.node(id);
        let parent = node.parent?;
        let live = self.live.read(cx);
        let engines = live.engine_ids();
        let lines_at = |at: NodeId| {
            live.cache
                .lines(
                    &engines,
                    position_hash(&self.tree.node(at).pos),
                    &crate::analysis_store::tree_position_key(&self.tree, at),
                )
                .filter(|lines| deep_enough(lines))
        };
        let before = lines_at(parent)?;
        let after = lines_at(id)?;
        let mover_white = self.tree.node(parent).pos.turn().is_white();
        let view = |score: Score| if mover_white { score } else { score.negate() };
        let best = view(before.get(&1)?.score?);
        let reply = after.get(&1)?;
        let played = view(reply.score?);
        let alternative = before
            .values()
            .filter(|line| {
                line.sans
                    .first()
                    .is_some_and(|first| !backward::same_move(first, &node.san))
            })
            .filter_map(|line| line.score.map(view))
            .max_by_key(|score| score.sort_key());
        engine::quality::praise(engine::PraiseInput {
            best,
            played,
            alternative,
            sacrifice: chess_core::is_sacrifice(&self.tree.node(parent).pos, &node.san),
            capture: node.san.contains('x'),
        })
    }
}

/// Whether a position's best line was searched deep enough to judge moves by.
fn deep_enough(lines: &BTreeMap<u32, LiveLine>) -> bool {
    lines
        .get(&1)
        .is_some_and(|line| !line.update.bound && line.update.depth >= MIN_BADGE_DEPTH)
}
