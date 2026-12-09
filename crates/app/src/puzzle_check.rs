//! Checks that a puzzle has one clearly best move: an engine searches the two best moves
//! of the puzzle's position, and the first must be far better than the second. The
//! solution goes on while each next position also has one. It has no GPUI code.

use std::collections::HashMap;

use engine::{EngineConfig, EngineEvent, EngineHandle, Limits, Score, SearchRequest};

/// How far the best move's expected score, from 0 to 1, must be above the second best's.
/// With several winning moves, several mates, or several ways to hold, it is no puzzle.
pub const ONLY_MOVE_GAP: f64 = 0.3;
/// The search for each position: enough to see short tactics, quick enough for hundreds
/// of positions.
const CHECK_NODES: u64 = 1_000_000;

/// An engine process that checks puzzle positions one after another.
pub struct OnlyMoveCheck {
    handle: EngineHandle,
    events: smol::channel::Receiver<EngineEvent>,
    search_id: u64,
    game: u64,
}

impl Drop for OnlyMoveCheck {
    fn drop(&mut self) {
        self.handle.quit();
    }
}

/// The most moves the solver plays in one puzzle.
const MAX_SOLUTION_MOVES: usize = 3;

/// Names the engine and search behind a verdict, so another engine checks again.
pub fn signature(engine: &EngineConfig) -> String {
    format!(
        "{} {} {CHECK_NODES} nodes, up to {MAX_SOLUTION_MOVES} moves",
        engine.name, engine.version
    )
}

/// The side to move's expected score, from 0 to 1.
fn expected(score: Score) -> f64 {
    match score {
        Score::Cp(cp) => crate::review::win_percent(cp) / 100.0,
        Score::Mate(mate) if mate > 0 => 1.0,
        Score::Mate(_) => 0.0,
    }
}

/// The best move when it is far ahead of the second best, from each line's score and
/// first move. A position with one legal move, or an engine that gave one line, has no
/// puzzle.
fn clear_best(first: Option<&(Score, String)>, second: Option<&(Score, String)>) -> Option<String> {
    let (best, mv) = first?;
    let (next, _) = second?;
    (expected(*best) - expected(*next) >= ONLY_MOVE_GAP).then(|| mv.clone())
}

impl OnlyMoveCheck {
    /// Starts `engine` with two lines and the review's threads and hash.
    pub fn start(engine: &EngineConfig, threads: u32, hash_mb: u32) -> Self {
        let options = crate::review::search_options(engine, threads, hash_mb, 2);
        let handle = EngineHandle::spawn(engine.path.clone(), Vec::new(), options);
        let events = handle.events();
        Self {
            handle,
            events,
            search_id: 0,
            game: 0,
        }
    }

    /// The solution after `setup` from `fen`, in UCI, or `None` when the position has no
    /// single clearly best move. While the side to move keeps having one clearly best
    /// move, the line goes on with the opponent's best reply and that move, so a
    /// combination is played to its end, up to `MAX_SOLUTION_MOVES` moves of the solver.
    pub fn only_line(&mut self, fen: &str, setup: &str) -> anyhow::Result<Option<Vec<String>>> {
        // One game per puzzle, so the engine keeps its hash between the steps.
        self.game += 1;
        let first = self.search(fen, &[setup.to_owned()])?;
        let Some(best) = clear_best(first.get(&1), first.get(&2)) else {
            return Ok(None);
        };
        let mut line = vec![best];
        while line.len() < MAX_SOLUTION_MOVES * 2 - 1 {
            let mut moves: Vec<String> = std::iter::once(setup.to_owned())
                .chain(line.iter().cloned())
                .collect();
            // No reply means the last move ended the game.
            let Some((_, reply)) = self.search(fen, &moves)?.remove(&1) else {
                break;
            };
            moves.push(reply.clone());
            let next = self.search(fen, &moves)?;
            let Some(again) = clear_best(next.get(&1), next.get(&2)) else {
                break;
            };
            line.push(reply);
            line.push(again);
        }
        Ok(Some(line))
    }

    /// Searches the position after `moves` from `fen` and returns each line's score, for
    /// the side to move, and first move, by line number.
    fn search(
        &mut self,
        fen: &str,
        moves: &[String],
    ) -> anyhow::Result<HashMap<u32, (Score, String)>> {
        self.search_id += 1;
        self.handle.search(SearchRequest {
            fen: fen.to_owned(),
            moves: moves.to_vec(),
            search_moves: Vec::new(),
            limits: Some(Limits {
                nodes: Some(CHECK_NODES),
                ..Default::default()
            }),
            search_id: self.search_id,
            game: self.game,
            chess960: false,
        });
        let mut lines: HashMap<u32, (Score, String)> = HashMap::new();
        loop {
            match smol::block_on(self.events.recv()) {
                Ok(EngineEvent::Analysis { search_id, update })
                    if search_id == self.search_id && !update.bound =>
                {
                    if let (Some(score), Some(mv)) = (update.score, update.pv.first()) {
                        lines.insert(update.multipv.max(1), (score, mv.clone()));
                    }
                }
                Ok(EngineEvent::BestMove { search_id, .. }) if search_id == self.search_id => {
                    return Ok(lines);
                }
                Ok(EngineEvent::Crashed(reason)) => anyhow::bail!(reason),
                Ok(_) => {}
                Err(_) => anyhow::bail!("engine channel closed"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(score: Score) -> (Score, String) {
        (score, "e2e4".to_owned())
    }

    #[test]
    fn only_a_clearly_best_move_makes_a_puzzle() {
        let check = |best, next| clear_best(Some(&line(best)), Some(&line(next)));
        // Winning against equal, and holding against losing.
        assert!(check(Score::Cp(400), Score::Cp(0)).is_some());
        assert!(check(Score::Cp(0), Score::Mate(-5)).is_some());
        assert!(check(Score::Mate(2), Score::Cp(50)).is_some());
        // Two ways to win, two mates, or two fine moves.
        assert!(check(Score::Cp(900), Score::Cp(600)).is_none());
        assert!(check(Score::Mate(1), Score::Mate(3)).is_none());
        assert!(check(Score::Cp(30), Score::Cp(10)).is_none());
        // One legal move.
        assert!(clear_best(Some(&line(Score::Cp(0))), None).is_none());
    }

    /// Checks two positions with a real engine. Run with
    /// `FAST_TEST_ENGINE=/path/to/stockfish cargo test -p fast -- --ignored real_engine`.
    #[test]
    #[ignore]
    fn real_engine_finds_only_moves() {
        let path = std::env::var("FAST_TEST_ENGINE").expect("set FAST_TEST_ENGINE");
        let engine = EngineConfig {
            path: path.into(),
            ..Default::default()
        };
        let mut check = OnlyMoveCheck::start(&engine, 1, 16);
        // After 3.Bc4 Black can defend f7 with g6, Qe7 or Qf6: no puzzle.
        let scholar = "r1bqkbnr/pppp1ppp/2n5/4p2Q/4P3/8/PPPP1PPP/RNB1KBNR w KQkq - 2 3";
        assert_eq!(check.only_line(scholar, "f1c4").unwrap(), None);
        // After Qxd8+ only Kxd8 keeps the material, and then any move draws.
        let queens = "3qk3/8/8/8/8/8/8/3QK3 w - - 0 1";
        assert_eq!(
            check.only_line(queens, "d1d8").unwrap(),
            Some(vec!["e8d8".to_owned()])
        );
        // After ...Kh8 the knight forks king and queen: Nf7+ Kg8 Nxd8, three moves long.
        let fork = "3q2k1/6pp/8/4N3/8/8/6PP/6K1 b - - 0 1";
        assert_eq!(
            check.only_line(fork, "g8h8").unwrap(),
            Some(vec![
                "e5f7".to_owned(),
                "h8g8".to_owned(),
                "f7d8".to_owned()
            ])
        );
    }
}
