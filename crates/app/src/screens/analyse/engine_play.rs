//! Playing against the engine on the Analyse board, as Nibbler does: the engine answers
//! for one side with a fixed node count per move, and every move goes into the game.

use super::*;

/// The engine waits at least this long before it moves, so its reply never lands in
/// the same instant as the move it answers.
const ENGINE_PLAY_DWELL: std::time::Duration = std::time::Duration::from_millis(300);

/// The engine playing one side on the Analyse board.
pub(super) struct EnginePlay {
    /// The side the engine moves for.
    pub side: chess_core::Color,
    /// The position the engine is to move in and when it got there, for the dwell.
    waiting: Option<(NodeId, std::time::Instant)>,
    /// Moves queued during the engine's turn: the first is played after its reply if
    /// still legal, the rest after its later replies.
    premove: Vec<(chess_core::Square, chess_core::Square)>,
    _poll: Task<()>,
}

impl AnalyseScreen {
    /// The side the engine plays on the board, if it plays.
    pub fn engine_side(&self) -> Option<chess_core::Color> {
        self.engine_play.as_ref().map(|play| play.side)
    }

    /// Whether the engine's view is kept off the screen: its lines, arrows, evaluations
    /// and move judgements, which would give its moves away while it plays.
    pub(super) fn engine_hidden(&self) -> bool {
        self.engine_play.is_some()
    }

    /// Lets the engine play `side` from the board, or stops it when it already does.
    /// It searches the backwards-analysis node count per move, with the review engine.
    pub fn toggle_engine_side(
        &mut self,
        side: chess_core::Color,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(play) = &mut self.engine_play {
            if play.side == side {
                self.stop_engine_play(cx);
            } else {
                play.side = side;
                play.waiting = None;
                play.premove.clear();
                self.sync_play_board(cx);
                cx.notify();
            }
            return;
        }
        if self.model.read(cx).analysis_engines().is_empty() {
            self.model.toast(
                "Add an engine for analysis first, in Settings › Engines.",
                cx,
            );
            return;
        }
        if self.model.read(cx).demo {
            self.model
                .toast("analyse.engine_play.needs_real_engine", cx);
            return;
        }
        self.stop_backward(None, cx);
        let nodes = self.model.read(cx).config.backward_nodes.max(1);
        let wanted = self.model.read(cx).config.backward_engine;
        self.live.update(cx, |live, cx| {
            live.limit_override = Some(crate::config::AnalysisLimit::Nodes(nodes));
            if !live.on {
                live.toggle(cx);
            }
            let running = live.engine_ids();
            live.only_engine = wanted
                .filter(|id| running.contains(id))
                .or_else(|| running.first().copied());
            live.set_paused(false, cx);
            // Search the shown position again under the per-move limit.
            live.search(cx);
        });
        let poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let alive =
                    this.update_in(cx, |this, window, cx| this.engine_play_tick(window, cx));
                if !matches!(alive, Ok(true)) {
                    return;
                }
            }
        });
        self.engine_play = Some(EnginePlay {
            side,
            waiting: None,
            premove: Vec::new(),
            _poll: poll,
        });
        self.sync_play_board(cx);
        self.rebuild_rows(cx);
    }

    /// Plays the engine's move once its search of the shown position has finished and
    /// it is the engine's turn; false ends the poll.
    fn engine_play_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(play) = &mut self.engine_play else {
            return false;
        };
        let pos = &self.tree.node(self.current).pos;
        if pos.turn() != play.side {
            play.waiting = None;
            return true;
        }
        let since = match play.waiting {
            Some((node, since)) if node == self.current => since,
            _ => {
                play.waiting = Some((self.current, std::time::Instant::now()));
                return true;
            }
        };
        let live = self.live.read(cx);
        let Some(engine) = live
            .only_engine
            .and_then(|id| live.engines.iter().find(|engine| engine.config.id == id))
            .filter(|engine| engine.handle.is_some())
        else {
            self.stop_engine_play(cx);
            self.model
                .toast("analyse.engine_play.stopped_no_engine", cx);
            return false;
        };
        // A finished game has nothing to search; the engine waits until a move is
        // taken back.
        if live.end.is_some() || since.elapsed() < ENGINE_PLAY_DWELL || !live.idle() {
            return true;
        }
        // `fresh` holds only this position's search, never lines remembered from
        // another visit or limit.
        let mv = engine
            .fresh
            .get(&1)
            .and_then(|line| line.update.pv.first())
            .and_then(|uci| uci.parse::<chess_core::shakmaty::uci::UciMove>().ok())
            .and_then(|uci| uci.to_move(pos).ok());
        if let Some(mv) = mv {
            self.play_move(mv, window, cx);
            self.play_premove(window, cx);
        }
        true
    }

    /// Plays the first move queued during the engine's turn if it is legal now; an
    /// illegal one drops the whole queue, as on Chess.com.
    fn play_premove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(play) = self.engine_play.as_mut() else {
            return;
        };
        if play.premove.is_empty() {
            return;
        }
        let (from, to) = play.premove.remove(0);
        let pos = &self.tree.node(self.current).pos;
        let mv =
            ui::board::premove_move(pos, from, to).filter(|_| self.live.read(cx).end.is_none());
        if mv.is_none() {
            play.premove.clear();
        }
        let rest = play.premove.clone();
        self.board
            .update(cx, |board, cx| board.set_premove(rest, cx));
        if let Some(mv) = mv {
            self.play_move(mv, window, cx);
        }
    }

    /// Keeps the moves queued on the board while the engine is to move.
    pub(super) fn queue_premove(
        &mut self,
        premove: Vec<(chess_core::Square, chess_core::Square)>,
        cx: &mut Context<Self>,
    ) {
        if let Some(play) = &mut self.engine_play {
            play.premove = premove;
            cx.notify();
        }
    }

    /// Drops the queued moves, as when the user goes to another position.
    pub(super) fn drop_premove(&mut self, cx: &mut Context<Self>) {
        if let Some(play) = &mut self.engine_play
            && !play.premove.is_empty()
        {
            play.premove.clear();
            self.board
                .update(cx, |board, cx| board.set_premove(Vec::new(), cx));
        }
    }

    /// Lets the board move only the player's pieces while the engine plays, and queue
    /// a premove during the engine's turn; otherwise both sides move freely.
    fn sync_play_board(&self, cx: &mut Context<Self>) {
        let player = self.engine_side().map(|side| !side);
        let premove = self
            .engine_play
            .as_ref()
            .map(|play| play.premove.clone())
            .unwrap_or_default();
        self.board.update(cx, |board, cx| {
            board.set_player(player, cx);
            board.set_premoves(player.is_some(), cx);
            board.set_multi_premoves(true, cx);
            board.set_premove(premove, cx);
        });
    }

    /// Stops the engine playing and returns the engines to ordinary analysis.
    pub(super) fn stop_engine_play(&mut self, cx: &mut Context<Self>) {
        // Dropping the run drops its poll task.
        if self.engine_play.take().is_none() {
            return;
        }
        self.sync_play_board(cx);
        self.live.update(cx, |live, cx| {
            live.limit_override = None;
            live.only_engine = None;
            live.search(cx);
        });
        self.rebuild_rows(cx);
    }
}
