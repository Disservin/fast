//! Finds where real games left the repertoire and what it cost.

use std::collections::HashMap;

use chess_core::{Chess, Position, shakmaty::san::San};

use crate::Repertoire;
use crate::repertoire::{clean, identity};

/// A game reduced to what leak analysis needs. `score` is the user's result (0, 0.5, 1).
#[derive(Clone, Debug)]
pub struct GameLine {
    pub sans: Vec<String>,
    pub user_white: bool,
    pub score: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Leak {
    /// Moves before the deviation.
    pub path: Vec<String>,
    /// What the user played.
    pub played: String,
    /// The prepared move, or `None` if the opponent left book / the node has no answer.
    pub prepared: Option<String>,
    pub games: u32,
    /// The user's average score in these games.
    pub score: f32,
    /// The user's average score in other games reaching the prepared move, if any.
    pub prepared_score: Option<f32>,
}

/// The repertoire's moves by position, built once per scan so each ply of a game is a
/// lookup instead of a walk over the whole tree.
pub struct RepertoireIndex<'a> {
    repertoire: &'a Repertoire,
    moves: HashMap<String, Vec<&'a str>>,
}

/// One game followed through the repertoire.
struct Walk<'i> {
    /// The position before each move, and after the last one; `None` after an illegal move.
    keys: Vec<Option<String>>,
    /// The repertoire moves in the position before each move; `None` once out of book.
    moves: Vec<Option<&'i [&'i str]>>,
}

impl<'a> RepertoireIndex<'a> {
    /// Indexes every position of the repertoire with the moves prepared there.
    pub fn new(repertoire: &'a Repertoire) -> Self {
        let mut moves: HashMap<String, Vec<&'a str>> = HashMap::new();
        for (position, _, node) in repertoire.entries() {
            let list = moves.entry(position).or_default();
            if !list.contains(&node.san.as_str()) {
                list.push(&node.san);
            }
        }
        Self { repertoire, moves }
    }

    /// Plays through a game once and looks up each position, matching
    /// `Repertoire::moves_after` for every prefix of the game.
    fn walk(&self, sans: &[String]) -> Walk<'_> {
        let mut keys = Vec::with_capacity(sans.len() + 1);
        let mut moves = Vec::with_capacity(sans.len() + 1);
        let mut pos = Some(Chess::default());
        // The children at the game's literal path in the tree, while it stays in the tree.
        let mut level = Some(self.repertoire.roots.as_slice());
        let mut in_tree = true;
        for ply in 0..=sans.len() {
            let key = pos.as_ref().map(identity);
            moves.push(key.as_ref().and_then(|key| match self.moves.get(key) {
                Some(list) => Some(list.as_slice()),
                None if in_tree => Some(&[][..]),
                None => None,
            }));
            keys.push(key);
            let Some(san) = sans.get(ply) else { break };
            pos = pos.and_then(|pos| {
                let mv = san.parse::<San>().ok()?.to_move(&pos).ok()?;
                pos.play(mv).ok()
            });
            let node = level.and_then(|nodes| nodes.iter().find(|node| node.san == clean(san)));
            in_tree = node.is_some();
            level = node.map(|node| node.children.as_slice());
        }
        Walk { keys, moves }
    }

    /// Where a game first leaves the repertoire on the user's own move.
    /// Returns the ply index of the deviating move.
    pub fn deviation(&self, sans: &[String], user_white: bool) -> Option<usize> {
        if self.repertoire.white != user_white {
            return None;
        }
        first_deviation(&self.walk(sans), sans, user_white)
    }
}

/// The first ply where the user played a move the repertoire does not have.
fn first_deviation(walk: &Walk, sans: &[String], user_white: bool) -> Option<usize> {
    for (ply, san) in sans.iter().enumerate() {
        let Some(moves) = walk.moves[ply] else {
            continue;
        };
        if moves.is_empty() {
            continue;
        }
        let clean = san.trim_end_matches(['+', '#']);
        let user_move = (ply % 2 == 0) == user_white;
        if user_move && !moves.contains(&clean) {
            return Some(ply);
        }
    }
    None
}

/// Groups deviations, most frequent first (ties by earlier move).
pub fn find_leaks(repertoire: &Repertoire, games: &[GameLine]) -> Vec<Leak> {
    #[derive(Default)]
    struct Tally {
        games: u32,
        score: f32,
    }
    let index = RepertoireIndex::new(repertoire);
    let mut leaks: HashMap<(String, String), Tally> = HashMap::new();
    let mut followed: HashMap<(String, String), Tally> = HashMap::new();
    let mut paths = HashMap::new();
    for game in games {
        let walk = index.walk(&game.sans);
        let deviated = if repertoire.white == game.user_white {
            first_deviation(&walk, &game.sans, game.user_white)
        } else {
            None
        };
        let key_at = |ply: usize| walk.keys[ply].clone().unwrap_or_default();
        if let Some(ply) = deviated {
            let key = key_at(ply);
            paths
                .entry(key.clone())
                .or_insert_with(|| game.sans[..ply].to_vec());
            let tally = leaks.entry((key, game.sans[ply].clone())).or_default();
            tally.games += 1;
            tally.score += game.score;
        }
        // Record the moves followed in book before any deviation.
        let end = deviated.unwrap_or(game.sans.len());
        for ply in 0..end {
            let tally = followed
                .entry((key_at(ply), game.sans[ply].clone()))
                .or_default();
            tally.games += 1;
            tally.score += game.score;
        }
    }
    let mut out: Vec<Leak> = leaks
        .into_iter()
        .map(|((key, played), tally)| {
            let path = paths.get(&key).cloned().unwrap_or_default();
            let prepared = index
                .moves
                .get(&key)
                .and_then(|moves| moves.first())
                .map(|san| (*san).to_owned());
            let prepared_score = prepared.as_ref().and_then(|san| {
                followed
                    .get(&(key.clone(), san.clone()))
                    .map(|tally| tally.score / tally.games as f32)
            });
            Leak {
                score: tally.score / tally.games as f32,
                games: tally.games,
                path,
                played,
                prepared,
                prepared_score,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then(a.path.len().cmp(&b.path.len()))
            .then(a.played.cmp(&b.played))
    });
    out
}

/// A position the user's games keep reaching where the repertoire has no answer yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookGap {
    /// Moves up to and including the first move beyond the book.
    pub path: Vec<String>,
    pub games: u32,
}

/// Lines where the book ran out because of the opponent's move, most frequent first.
pub fn find_book_gaps(repertoire: &Repertoire, games: &[GameLine]) -> Vec<BookGap> {
    let index = RepertoireIndex::new(repertoire);
    let mut gaps: HashMap<String, (Vec<String>, u32)> = HashMap::new();
    for game in games {
        if game.user_white != repertoire.white {
            continue;
        }
        let walk = index.walk(&game.sans);
        for ply in 0..game.sans.len() {
            let Some(moves) = walk.moves[ply] else {
                break;
            };
            let clean = game.sans[ply].trim_end_matches(['+', '#']);
            if moves.contains(&clean) {
                continue;
            }
            let opponent_move = (ply % 2 == 0) != game.user_white;
            if moves.is_empty()
                && opponent_move
                && let Some(key) = walk.keys[ply + 1].clone()
            {
                let path = game.sans[..=ply].to_vec();
                gaps.entry(key).or_insert_with(|| (path, 0)).1 += 1;
            }
            break;
        }
    }
    let mut out: Vec<BookGap> = gaps
        .into_iter()
        .map(|(_, (path, games))| BookGap { path, games })
        .collect();
    out.sort_by(|a, b| b.games.cmp(&a.games).then(a.path.cmp(&b.path)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(moves: &str, user_white: bool, score: f32) -> GameLine {
        GameLine {
            sans: moves.split(' ').map(str::to_owned).collect(),
            user_white,
            score,
        }
    }

    fn rep() -> Repertoire {
        let mut rep = Repertoire::new("r", true);
        rep.add_line(&["e4", "c5", "Nf3", "d6", "d4"]).unwrap();
        rep
    }

    #[test]
    fn deviation_only_counts_the_users_moves() {
        let rep = rep();
        let index = RepertoireIndex::new(&rep);
        let user_left = line("e4 c5 Nc3 d6", true, 1.0);
        assert_eq!(index.deviation(&user_left.sans, true), Some(2));
        // The opponent left book first: not the user's leak.
        let opponent_left = line("e4 e6 d4", true, 1.0);
        assert_eq!(index.deviation(&opponent_left.sans, true), None);
        // Book exhausted without deviating.
        let in_book = line("e4 c5 Nf3 d6 d4 cxd4", true, 1.0);
        assert_eq!(index.deviation(&in_book.sans, true), None);
        // Repertoire for the other colour does not apply.
        assert_eq!(index.deviation(&user_left.sans, false), None);
    }

    #[test]
    fn index_matches_moves_after_for_every_prefix() {
        let mut rep = rep();
        rep.add_line(&["Nf3", "Nf6", "g3", "g6", "Bg2"]).unwrap();
        rep.add_line(&["g3", "g6", "Nf3", "Nf6", "Bg2"]).unwrap();
        rep.add_line(&["e4", "e6", "d4"]).unwrap();
        let index = RepertoireIndex::new(&rep);
        for moves in [
            "e4 c5 Nf3 d6 d4 cxd4",
            "e4 c5 Nc3 d6 Nf3",
            "g3 g6 Nf3 Nf6 Bg2 a6 d3",
            "Nf3 Nf6 g3 g6 Bg2+ a6",
            "e4 e6 d4 d5 e5",
            "e4 e6 Ke2 d5 Qx9 e5",
            "d4 d5",
        ] {
            let game = line(moves, true, 1.0);
            let walk = index.walk(&game.sans);
            for ply in 0..=game.sans.len() {
                let path = &game.sans[..ply];
                let expected: Option<Vec<&str>> = rep
                    .moves_after(path)
                    .map(|moves| moves.iter().map(|node| node.san.as_str()).collect());
                assert_eq!(walk.moves[ply].map(<[&str]>::to_vec), expected, "{path:?}");
                assert_eq!(walk.keys[ply], Repertoire::position_key(path), "{path:?}");
            }
        }
    }

    #[test]
    fn book_gaps_count_opponent_moves_past_the_end_of_book() {
        let mut rep = rep();
        rep.add_line(&["e4", "e6", "d4"]).unwrap();
        let games = [
            line("e4 e6 d4 a6 Nf3", true, 1.0),
            line("e4 e6 d4 a6 c4", true, 0.0),
            line("e4 e6 Nf3 d5", true, 0.0),
        ];
        let gaps = find_book_gaps(&rep, &games);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].games, 2);
        assert_eq!(gaps[0].path.join(" "), "e4 e6 d4 a6");
    }

    #[test]
    fn transposed_games_share_leak_and_gap_tallies() {
        let mut rep = Repertoire::new("r", true);
        rep.add_line(&["Nf3", "Nf6", "g3", "g6", "Bg2"]).unwrap();
        rep.add_line(&["g3", "g6", "Nf3", "Nf6", "Bg2"]).unwrap();
        let games = [
            line("Nf3 Nf6 g3 g6 d3", true, 0.0),
            line("g3 g6 Nf3 Nf6 d3", true, 1.0),
        ];
        let leaks = find_leaks(&rep, &games);
        assert_eq!(leaks.len(), 1);
        assert_eq!(leaks[0].games, 2);
        let games = [
            line("Nf3 Nf6 g3 g6 Bg2 a6", true, 0.0),
            line("g3 g6 Nf3 Nf6 Bg2 a6", true, 1.0),
        ];
        let gaps = find_book_gaps(&rep, &games);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].games, 2);
    }

    #[test]
    fn leaks_group_by_position_with_scores() {
        let rep = rep();
        let games = [
            line("e4 c5 Nc3 d6", true, 0.0),
            line("e4 c5 Nc3 Nc6", true, 1.0),
            line("e4 c5 c3 d5", true, 0.0),
            line("e4 c5 Nf3 d6 d4", true, 1.0),
            line("e4 c5 Nf3 e6", true, 0.5),
        ];
        let leaks = find_leaks(&rep, &games);
        assert_eq!(leaks.len(), 2);
        assert_eq!(leaks[0].played, "Nc3");
        assert_eq!(leaks[0].games, 2);
        assert!((leaks[0].score - 0.5).abs() < f32::EPSILON);
        assert_eq!(leaks[0].prepared.as_deref(), Some("Nf3"));
        assert!((leaks[0].prepared_score.unwrap() - 0.75).abs() < f32::EPSILON);
    }
}
