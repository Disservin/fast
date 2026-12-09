//! Demo puzzles: a few Lichess puzzles, one from the demo user's games, and a short
//! history of attempts for the rating panel.

use std::path::Path;

use db::{ImportControl, PuzzleStore};
use trainer::{Puzzle, PuzzleRating, PuzzleSource};

/// Lines in the Lichess puzzle CSV format.
const LICHESS: &str = "PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags
00008,r6k/pp2r2p/4Rp1Q/3p4/8/1N1P2R1/PqP2bPP/7K b - - 0 24,f2g3 e6e7 b2b1 b3c1 b1c1 h6c1,1913,75,94,6230,crushing hangingPiece long middlegame,https://lichess.org/787zsVup/black#47,
0000D,5rk1/1p3ppp/pq3b2/8/8/1P1Q1N2/P4PPP/3R2K1 w - - 2 27,d3d6 f8d8 d6d8 f6d8,1500,74,96,40000,advantage endgame short,https://lichess.org/F8M8OS71#53,
0009B,r2qr1k1/b1p2ppp/pp4n1/P1P1p3/4P1n1/B2P2Pb/3NBP1P/RN1QR1K1 b - - 1 16,b6c5 e2g4 h3g4 d1g4,1100,76,91,500,advantage middlegame short,https://lichess.org/4MWQCxQ6/black#32,Kings_Pawn_Game Kings_Pawn_Game_Leonardis_Variation
000aY,r4rk1/pp3ppp/2n1b3/q1pp2B1/8/P1Q2NP1/1PP1PP1P/2KR3R w - - 0 15,g5e7 a5c3 b2c3 c6e7,1500,500,0,0,advantage master middlegame short,https://lichess.org/iihZGl6t#29,Benoni_Defense Benoni_Defense_Benoni-Indian_Defense
00sHx,q3k1nr/1pp1nQpp/3p4/1P2p3/4P3/B1PP1b2/B5PP/5K2 b k - 0 17,e8d7 a2e6 d7d8 f7f8,1760,80,83,72,mate mateIn2 middlegame short,https://lichess.org/yyznGmXs/black#34,Italian_Game Italian_Game_Classical_Variation
d0001,6k1/5ppp/8/8/8/8/n7/RR4K1 b - - 0 1,a2c3 a1a8,1250,80,90,1000,backRankMate mate mateIn1 endgame oneMove,,
d0002,k7/8/1K6/8/8/8/8/7Q b - - 0 1,a8b8 h1h8,1650,80,90,1000,mate mateIn1 endgame oneMove,,
";

/// The demo user's 3...Nf6?? walking into Scholar's mate, as a puzzle from their games.
fn my_game_puzzle() -> Puzzle {
    Puzzle {
        id: "g:my_games.sqlite:1:5".to_owned(),
        fen: "r1bqkbnr/pppp1ppp/2n5/4p2Q/4P3/8/PPPP1PPP/RNB1KBNR w KQkq - 2 3".to_owned(),
        moves: vec!["f1c4".to_owned(), "g7g6".to_owned()],
        rating: None,
        rating_dev: 0,
        popularity: 0,
        plays: 0,
        themes: Vec::new(),
        openings: Vec::new(),
        source: PuzzleSource::MyGame {
            database: "my_games.sqlite".to_owned(),
            game_id: 1,
            ply: 5,
        },
    }
}

/// Writes the demo puzzle collection.
pub fn write(path: &Path) {
    let result = (|| -> db::Result<()> {
        let mut store = PuzzleStore::open(path)?;
        store.import_lichess(LICHESS.as_bytes(), &ImportControl::default(), |_| {})?;
        let set = db::GameSet {
            database: "my_games.sqlite".to_owned(),
            ..db::GameSet::default()
        };
        store.replace_game_set(&set, &[my_game_puzzle()])?;
        let mut rating = PuzzleRating::default();
        for (id, puzzle_rating, solved, seconds) in [
            ("00008", 1913., false, 74),
            ("0009B", 1100., true, 21),
            ("000aY", 1500., true, 38),
            ("d0001", 1250., true, 9),
        ] {
            rating = rating.after(puzzle_rating, 80., solved);
            store.record_attempt(id, solved, seconds, Some(rating))?;
        }
        Ok(())
    })();
    if let Err(err) = result {
        log::error!("demo puzzles failed: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trainer::{Solver, Step};

    /// Every demo puzzle can be solved by playing its own solution.
    #[test]
    fn demo_puzzles_are_legal_and_solvable() {
        let mut puzzles: Vec<Puzzle> = LICHESS
            .lines()
            .filter_map(Puzzle::from_lichess_csv)
            .collect();
        assert_eq!(puzzles.len(), 7);
        puzzles.push(my_game_puzzle());
        for puzzle in puzzles {
            let mut solver = Solver::new(&puzzle).unwrap_or_else(|| panic!("{}", puzzle.id));
            solver.setup();
            let mut last = Step::Wrong;
            while let Some(mv) = solver.expected() {
                last = solver.play(mv);
            }
            assert_eq!(last, Step::Solved, "{}", puzzle.id);
        }
    }
}
