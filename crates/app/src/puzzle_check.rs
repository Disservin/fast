//! Checks that a puzzle has one clearly best move: an engine searches the two best moves
//! of the puzzle's position, and the first must be far better than the second. The
//! solution goes on while each next position also has one. It has no GPUI code.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
};

use chess_core::Position as _;
use engine::{EngineConfig, EngineEvent, EngineHandle, Limits, Score, SearchRequest};

/// How far the best move's expected score, from 0 to 1, must be above the second best's.
/// With several winning moves, several mates, or several ways to hold, it is no puzzle.
pub const ONLY_MOVE_GAP: f64 = 0.3;
/// The same for the later moves of a solution, which follow from the first.
const FOLLOW_UP_GAP: f64 = 0.15;

/// The search for each position: enough to see short tactics, quick enough for hundreds
/// of positions.
const CHECK_NODES: u64 = 400_000;

/// What one search found: each line's score, for the side to move, and first move, by
/// line number, and the opponent's reply to the best move when the engine gave one.
#[derive(Default)]
struct Searched {
    lines: HashMap<u32, (Score, String)>,
    reply: Option<String>,
}

/// Checks `jobs`, each a FEN and setup move, with `workers` engines side by side, and
/// hands each solution to `on_result` on this thread as it comes in, with the job's
/// index, so it can be saved at once. The first error stops the rest.
pub fn solve_all(
    engine: &EngineConfig,
    threads: u32,
    hash_mb: u32,
    workers: usize,
    jobs: &[(String, String)],
    on_result: &mut dyn FnMut(usize, Option<Vec<String>>) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    let workers = workers.clamp(1, jobs.len());
    let next = AtomicUsize::new(0);
    let (sender, results) = mpsc::channel();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let sender = sender.clone();
            let next = &next;
            scope.spawn(move || {
                let mut check = OnlyMoveCheck::start(engine, threads, hash_mb);
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some((fen, setup)) = jobs.get(index) else {
                        break;
                    };
                    let result = check.only_line(fen, setup);
                    let failed = result.is_err();
                    if sender.send((index, result)).is_err() || failed {
                        break;
                    }
                }
            });
        }
        drop(sender);
        let mut error = None;
        for (index, result) in results {
            if error.is_some() {
                continue;
            }
            if let Err(err) = result.and_then(|solution| on_result(index, solution)) {
                // Stop handing out work; the engines finish their current position.
                next.store(jobs.len(), Ordering::Relaxed);
                error = Some(err);
            }
        }
        error.map_or(Ok(()), Err)
    })
}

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
        "{} {} {CHECK_NODES} nodes, up to {MAX_SOLUTION_MOVES} moves, wins material back",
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
fn clear_best(
    first: Option<&(Score, String)>,
    second: Option<&(Score, String)>,
    gap: f64,
) -> Option<String> {
    let (best, mv) = first?;
    let (next, _) = second?;
    (expected(*best) - expected(*next) >= gap).then(|| mv.clone())
}

/// The position after the UCI `moves` from `fen`.
fn position_after(fen: &str, moves: &[String]) -> Option<chess_core::Chess> {
    use chess_core::shakmaty::{CastlingMode, fen::Fen};
    let mut pos: chess_core::Chess = fen
        .parse::<Fen>()
        .ok()?
        .into_position(CastlingMode::Standard)
        .ok()?;
    for text in moves {
        let mv = parse_move(&pos, text)?;
        pos.play_unchecked(mv);
    }
    Some(pos)
}

/// The UCI move `text` in `pos`, if it is legal there.
fn parse_move(pos: &chess_core::Chess, text: &str) -> Option<chess_core::Move> {
    chess_core::shakmaty::uci::UciMove::from_ascii(text.as_bytes())
        .ok()?
        .to_move(pos)
        .ok()
}

/// Whether the side to move after `before` has less material after `moves` than it had
/// then, all from `fen`: a combination that has not yet won its material back.
fn material_behind(fen: &str, before: &[String], moves: &[String]) -> bool {
    let (Some(start), Some(now)) = (position_after(fen, before), position_after(fen, moves)) else {
        return false;
    };
    let white = start.turn().is_white();
    let score = |pos: &chess_core::Chess| {
        let score = chess_core::material_balance(pos.board()).score;
        if white { score } else { -score }
    };
    score(&now) < score(&start)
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
    /// single clearly best move. The line goes on with the opponent's best reply and the
    /// next move while that move is also clearly best, by a smaller margin, or is the best
    /// recapture after the opponent captured, so a combination is played until the
    /// material is won, up to `MAX_SOLUTION_MOVES` moves of the solver.
    pub fn only_line(&mut self, fen: &str, setup: &str) -> anyhow::Result<Option<Vec<String>>> {
        self.solve(fen, &[setup.to_owned()])
    }

    /// The solution in the position after `before` from `fen`, as for `only_line`.
    fn solve(&mut self, fen: &str, before: &[String]) -> anyhow::Result<Option<Vec<String>>> {
        // One game per puzzle, so the engine keeps its hash between the steps.
        self.game += 1;
        let first = self.search(fen, before)?;
        let Some(best) = clear_best(first.lines.get(&1), first.lines.get(&2), ONLY_MOVE_GAP) else {
            return Ok(None);
        };
        let mut line = vec![best];
        // The engine's line already holds the opponent's best reply to each move.
        let mut reply = first.reply;
        while line.len() < MAX_SOLUTION_MOVES * 2 - 1 {
            // No reply means the last move ended the game.
            let Some(answer) = reply.take() else {
                break;
            };
            let moves: Vec<String> = before
                .iter()
                .chain(&line)
                .chain(std::iter::once(&answer))
                .cloned()
                .collect();
            let next = self.search(fen, &moves)?;
            let again = match clear_best(next.lines.get(&1), next.lines.get(&2), FOLLOW_UP_GAP) {
                Some(again) => again,
                // Mid-combination, down material against the start, the engine's best
                // capture goes on even when another move also wins, until the material is
                // back.
                None => match next.lines.get(&1) {
                    Some((_, best))
                        if material_behind(fen, before, &moves)
                            && position_after(fen, &moves)
                                .and_then(|pos| parse_move(&pos, best))
                                .is_some_and(|mv| mv.is_capture()) =>
                    {
                        best.clone()
                    }
                    _ => break,
                },
            };
            line.push(answer);
            line.push(again);
            reply = next.reply;
        }
        Ok(Some(line))
    }

    /// Searches the position after `moves` from `fen`.
    fn search(&mut self, fen: &str, moves: &[String]) -> anyhow::Result<Searched> {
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
        let mut found = Searched::default();
        loop {
            match smol::block_on(self.events.recv()) {
                Ok(EngineEvent::Analysis { search_id, update })
                    if search_id == self.search_id && !update.bound =>
                {
                    if let (Some(score), Some(mv)) = (update.score, update.pv.first()) {
                        let number = update.multipv.max(1);
                        found.lines.insert(number, (score, mv.clone()));
                        if number == 1 {
                            found.reply = update.pv.get(1).cloned();
                        }
                    }
                }
                Ok(EngineEvent::BestMove { search_id, .. }) if search_id == self.search_id => {
                    return Ok(found);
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
        let check = |best, next| clear_best(Some(&line(best)), Some(&line(next)), ONLY_MOVE_GAP);
        // Winning against equal, and holding against losing.
        assert!(check(Score::Cp(400), Score::Cp(0)).is_some());
        assert!(check(Score::Cp(0), Score::Mate(-5)).is_some());
        assert!(check(Score::Mate(2), Score::Cp(50)).is_some());
        // Two ways to win, two mates, or two fine moves.
        assert!(check(Score::Cp(900), Score::Cp(600)).is_none());
        assert!(check(Score::Mate(1), Score::Mate(3)).is_none());
        assert!(check(Score::Cp(30), Score::Cp(10)).is_none());
        // One legal move.
        assert!(clear_best(Some(&line(Score::Cp(0))), None, ONLY_MOVE_GAP).is_none());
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
        // Rxf7 Rxf7 Qxc8+ wins back the exchange with a rook: the line goes on through the
        // recapture.
        let exchange = "2r2rk1/4qpbp/Q2p2p1/4p3/p3n3/5R2/BPP2PPP/R1B3K1 w - - 0 19";
        let line = check.solve(exchange, &[]).unwrap().unwrap();
        assert!(line.len() >= 3, "{line:?}");
        assert_eq!(&line[..3], ["f3f7", "f8f7", "a6c8"]);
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
