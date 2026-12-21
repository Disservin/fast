//! Backward analysis: stepping back through the game while the engines search each position.

use super::*;

/// Each position is shown at least this long, even when a search ends at once.
pub(super) const BACKWARD_DWELL: std::time::Duration = std::time::Duration::from_millis(250);

impl AnalyseScreen {
    /// Starts analysing the shown line from its end back to the first move, or stops.
    pub fn toggle_backward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backward.as_ref().is_some_and(|run| !run.mate) {
            self.stop_backward(
                Some(ui::i18n::t("analyse.backward.backwards_analysis_stopped")),
                cx,
            );
            return;
        }
        self.start_backward(false, window, cx);
    }

    /// Starts a reverse mate search, or stops it: from the end of the shown line, each
    /// position is searched until an engine finds a mate, then the run steps back a move.
    pub fn toggle_mate_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backward.as_ref().is_some_and(|run| run.mate) {
            self.stop_backward(
                Some(ui::i18n::t("analyse.backward.mate_search_stopped")),
                cx,
            );
            return;
        }
        self.start_backward(true, window, cx);
    }

    /// Jumps to the end of the shown line and starts stepping back from it, replacing
    /// any run already going.
    fn start_backward(&mut self, mate: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_backward(None, cx);
        if self.model.read(cx).analysis_engines().is_empty() {
            self.model.toast(
                "Add an engine for analysis first, in Settings › Engines.",
                cx,
            );
            return;
        }
        if self.model.read(cx).demo {
            self.model.toast(
                "Backwards analysis needs a real engine; demo mode only has scripted lines.",
                cx,
            );
            return;
        }
        self.stop_engine_play(cx);
        let fallback = if mate {
            // Every running engine searches without end, and the first mate any of
            // them finds moves the run back.
            self.live.update(cx, |live, cx| {
                live.limit_override = Some(crate::config::AnalysisLimit::Infinite);
                if !live.on {
                    live.toggle(cx);
                }
                live.set_paused(false, cx);
            });
            false
        } else {
            // A fixed node count, set in Settings › Analysis, so every position gets the
            // same search whatever the limit for ordinary analysis.
            let nodes = self.model.read(cx).config.backward_nodes.max(1);
            let wanted = self.model.read(cx).config.backward_engine;
            self.live.update(cx, |live, cx| {
                live.limit_override = Some(crate::config::AnalysisLimit::Nodes(nodes));
                if !live.on {
                    live.toggle(cx);
                }
                // One engine reviews the game, so every move is judged by the same engine
                // and the run does not wait for the slowest of several.
                let running = live.engine_ids();
                let engine = wanted
                    .filter(|id| running.contains(id))
                    .or_else(|| running.first().copied());
                live.only_engine = engine;
                live.set_paused(false, cx);
                wanted.is_some() && engine != wanted
            })
        };
        if fallback {
            let name = self
                .live
                .read(cx)
                .only_engine
                .and_then(|id| self.model.read(cx).engine(id))
                .map(|engine| engine.name.clone())
                .unwrap_or_default();
            self.model.toast(
                ui::i18n::t("analyse.backward.review_engine_not_analysing_reviews")
                    .replace("{}", &name),
                cx,
            );
        }
        let end = self
            .tree
            .line_through(self.current)
            .last()
            .copied()
            .unwrap_or(self.current);
        // The jump searches the end position under the new limit.
        self.jump(end, window, cx);
        let poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let alive = this.update_in(cx, |this, window, cx| this.backward_tick(window, cx));
                if !matches!(alive, Ok(true)) {
                    return;
                }
            }
        });
        self.backward = Some(BackwardRun {
            node: end,
            started: std::time::Instant::now(),
            mate,
            _poll: poll,
        });
        cx.notify();
    }

    /// Moves one position back once the run is done with this one: every engine has
    /// finished, or for a mate search, an engine has found a mate. False ends the poll.
    pub(super) fn backward_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(run) = &self.backward else {
            return false;
        };
        let mate = run.mate;
        if run.node != self.current {
            self.stop_backward(None, cx);
            return false;
        }
        if run.started.elapsed() < BACKWARD_DWELL {
            return true;
        }
        let (loaded, done) = {
            let live = self.live.read(cx);
            // The review engine was turned off during the run: nothing searches any more.
            let reviewer_gone = live
                .only_engine
                .is_some_and(|id| !live.engine_ids().contains(&id));
            let loaded = if reviewer_gone { 0 } else { live.loaded() };
            let done = if mate { mate_found(live) } else { live.idle() };
            (loaded, done)
        };
        if loaded == 0 {
            let message = if mate {
                "analyse.backward.mate_search_stopped_no_engine"
            } else {
                "analyse.backward.backwards_analysis_stopped_no_engine"
            };
            self.stop_backward(Some(ui::i18n::t(message)), cx);
            return false;
        }
        if mate && !done && self.live.read(cx).end.is_some() {
            // A stalemate or draw ends the line: there is no mate to search back from.
            self.stop_backward(
                Some(ui::i18n::t("analyse.backward.mate_search_no_mate")),
                cx,
            );
            return false;
        }
        if !done {
            return true;
        }
        let Some(parent) = self.tree.node(self.current).parent else {
            if mate {
                self.stop_backward(
                    Some(ui::i18n::t("analyse.backward.mate_search_finished")),
                    cx,
                );
                return false;
            }
            let reviewer = self.live.read(cx).only_engine;
            let annotated = reviewer.map_or(0, |engine| self.annotate_review(engine, cx));
            if annotated > 0 {
                self.rebuild_rows(cx);
            }
            self.stop_backward(
                Some(ui::i18n::t("analyse.backward.backwards_analysis_finished")),
                cx,
            );
            return false;
        };
        // Recorded before the jump, so the run sees its own move and carries on.
        if let Some(run) = &mut self.backward {
            run.node = parent;
            run.started = std::time::Instant::now();
        }
        self.jump(parent, window, cx);
        true
    }

    pub(super) fn stop_backward(&mut self, message: Option<&str>, cx: &mut Context<Self>) {
        // Dropping the run drops its poll task.
        if self.backward.take().is_none() {
            return;
        }
        self.live.update(cx, |live, cx| {
            live.limit_override = None;
            live.only_engine = None;
            live.search(cx);
        });
        if let Some(message) = message {
            self.model.toast(message.to_owned(), cx);
        }
        cx.notify();
    }
}

/// Whether the analysed position is checkmate, or a running engine's best line is a
/// forced mate. A bound is only a guess mid-search, so it does not count.
fn mate_found(live: &crate::live::LiveAnalysis) -> bool {
    matches!(live.end, Some(chess_core::GameEnd::Checkmate { .. }))
        || live
            .engines
            .iter()
            .filter(|engine| engine.handle.is_some())
            .filter_map(|engine| engine.lines.get(&1))
            .any(|line| !line.update.bound && matches!(line.score, Some(Score::Mate(_))))
}

impl AnalyseScreen {
    /// Marks each inaccuracy, mistake and blunder in the shown line as a finished game
    /// review on Lichess does: its symbol, a comment naming the best move, and the
    /// engine's best line from the position before it as a variation. Returns how many
    /// moves were marked.
    fn annotate_review(&mut self, engine: EngineId, cx: &gpui::App) -> usize {
        let ids = self.timeline_ids();
        let (root_eval, _) = self.line_evals(&[GameTree::ROOT], cx);
        let (evals, _) = self.line_evals(&ids, cx);
        let first_ply = ids.first().map_or(0, |id| self.tree.node(*id).ply - 1);
        let line: Vec<Option<i32>> = root_eval.into_iter().chain(evals).collect();
        let (_, marks) = review_card::review_line(&line, &[], first_ply);
        let mut annotated = 0;
        for (index, mark) in marks {
            let review_card::Mark::Error(quality) = mark else {
                continue;
            };
            let Some(&id) = ids.get(index) else { continue };
            let Some(parent) = self.tree.node(id).parent else {
                continue;
            };
            let best = {
                let live = self.live.read(cx);
                live.cache
                    .best_line(
                        engine,
                        position_hash(&self.tree.node(parent).pos),
                        &crate::analysis_store::tree_position_key(&self.tree, parent),
                    )
                    .map(|line| line.sans.clone())
                    .unwrap_or_default()
            };
            let played = self.tree.node(id).san.clone();
            let Some(first) = best.first().filter(|best| !same_move(best, &played)) else {
                continue;
            };
            let Some(nag) = quality_nag(quality) else {
                continue;
            };
            let comment = review_comment(quality, first);
            let node = self.tree.node_mut(id);
            if !node.nags.iter().any(|nag| (1..=6).contains(nag)) {
                node.nags.push(nag);
                node.nags.sort_unstable();
            }
            if !node.comment.contains(&comment) {
                node.comment = match node.comment.trim() {
                    "" => comment,
                    text => format!("{text} {comment}"),
                };
            }
            let mut at = parent;
            for san in best.iter().take(REVIEW_LINE_PLIES) {
                match self.tree.add_san(at, san) {
                    Ok(next) => at = next,
                    Err(err) => {
                        log::warn!("could not add review line move {san}: {err}");
                        break;
                    }
                }
            }
            annotated += 1;
        }
        annotated
    }
}

/// The most moves of the engine's line a review adds as a variation.
const REVIEW_LINE_PLIES: usize = 12;

/// The NAG for a move judged an inaccuracy, mistake or blunder.
fn quality_nag(quality: Quality) -> Option<u8> {
    match quality {
        Quality::Inaccuracy => Some(6),
        Quality::Mistake => Some(2),
        Quality::Blunder => Some(4),
        _ => None,
    }
}

/// The comment a review writes on a weak move, as Lichess does: "Mistake. dxc5 was
/// best." It is stored in the game, so it stays in English.
fn review_comment(quality: Quality, best: &str) -> String {
    let kind = match quality {
        Quality::Inaccuracy => "Inaccuracy",
        Quality::Mistake => "Mistake",
        _ => "Blunder",
    };
    format!("{kind}. {best} was best.")
}

/// Whether two SAN moves are the same move, ignoring check and mate marks.
pub(super) fn same_move(a: &str, b: &str) -> bool {
    a.trim_end_matches(['+', '#']) == b.trim_end_matches(['+', '#'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_comments_name_the_best_move() {
        assert_eq!(
            review_comment(Quality::Mistake, "dxc5"),
            "Mistake. dxc5 was best."
        );
        assert_eq!(quality_nag(Quality::Blunder), Some(4));
        assert_eq!(quality_nag(Quality::Good), None);
        assert!(same_move("Qxf7#", "Qxf7"));
        assert!(!same_move("Nf3", "Nc3"));
    }
}
