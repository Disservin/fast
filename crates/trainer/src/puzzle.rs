//! Tactics puzzles: the Lichess puzzle format, solving a puzzle move by move, and the
//! player's puzzle rating.

use chess_core::{
    Chess, Move, Position,
    shakmaty::{CastlingMode, Square, fen::Fen, uci::UciMove},
};
use serde::{Deserialize, Serialize};

/// Where a puzzle came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PuzzleSource {
    /// The Lichess puzzle database, with the game the puzzle was taken from.
    Lichess { game_url: String },
    /// A losing move of the user's own, found by game review.
    MyGame {
        /// File name of the database that holds the game.
        database: String,
        game_id: i64,
        /// Ply of the user's losing move in that game.
        ply: u32,
    },
}

/// One puzzle. As on Lichess, `moves[0]` is the opponent's move that sets the puzzle up;
/// the user then plays every other move from `moves[1]` on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Puzzle {
    pub id: String,
    /// The position before the opponent's setup move.
    pub fen: String,
    /// The setup move and the solution, in UCI.
    pub moves: Vec<String>,
    /// Puzzle rating; `None` for puzzles from the user's games, which are not rated.
    pub rating: Option<u32>,
    pub rating_dev: u32,
    pub popularity: i32,
    pub plays: u32,
    pub themes: Vec<String>,
    pub openings: Vec<String>,
    pub source: PuzzleSource,
}

/// The Lichess themes players filter by most, in the order the filter lists them.
pub const THEMES: &[&str] = &[
    "mateIn1",
    "mateIn2",
    "mateIn3",
    "mate",
    "fork",
    "pin",
    "skewer",
    "discoveredAttack",
    "doubleCheck",
    "sacrifice",
    "deflection",
    "attraction",
    "clearance",
    "interference",
    "intermezzo",
    "quietMove",
    "defensiveMove",
    "zugzwang",
    "trappedPiece",
    "hangingPiece",
    "capturingDefender",
    "xRayAttack",
    "exposedKing",
    "kingsideAttack",
    "queensideAttack",
    "backRankMate",
    "smotheredMate",
    "promotion",
    "underPromotion",
    "advancedPawn",
    "enPassant",
    "castling",
    "opening",
    "middlegame",
    "endgame",
    "pawnEndgame",
    "rookEndgame",
    "bishopEndgame",
    "knightEndgame",
    "queenEndgame",
    "oneMove",
    "short",
    "long",
    "veryLong",
    "crushing",
    "advantage",
    "equality",
];

impl Puzzle {
    /// Reads one line of the Lichess puzzle CSV:
    /// `PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags`.
    /// Returns `None` for the header and for lines that do not hold a puzzle.
    pub fn from_lichess_csv(line: &str) -> Option<Self> {
        let mut fields = line.trim_end_matches(['\r', '\n']).split(',');
        let id = fields.next()?.trim();
        let fen = fields.next()?.trim();
        let moves: Vec<String> = fields
            .next()?
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let rating = fields.next()?.trim().parse().ok()?;
        let rating_dev = fields.next()?.trim().parse().unwrap_or(0);
        let popularity = fields.next()?.trim().parse().unwrap_or(0);
        let plays = fields.next()?.trim().parse().unwrap_or(0);
        let themes = words(fields.next().unwrap_or_default());
        let game_url = fields.next().unwrap_or_default().trim().to_owned();
        let openings = words(fields.next().unwrap_or_default());
        if id.is_empty() || fen.is_empty() || moves.len() < 2 {
            return None;
        }
        Some(Self {
            id: id.to_owned(),
            fen: fen.to_owned(),
            moves,
            rating: Some(rating),
            rating_dev,
            popularity,
            plays,
            themes,
            openings,
            source: PuzzleSource::Lichess { game_url },
        })
    }

    /// The side the user plays: the one that does not make the setup move.
    pub fn user_color(&self) -> Option<chess_core::Color> {
        Some(!parse_fen(&self.fen)?.turn())
    }
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

fn parse_fen(fen: &str) -> Option<Chess> {
    Fen::from_ascii(fen.as_bytes())
        .ok()?
        .into_position(CastlingMode::Standard)
        .ok()
}

/// What happened when the user played a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Right, and the opponent answers with `reply`.
    Correct { reply: Move },
    /// Right, and that was the last move: the puzzle is solved.
    Solved,
    /// Not the solution. The position is unchanged so the user can try again.
    Wrong,
}

/// Plays through one puzzle: checks the user's moves and answers for the opponent.
#[derive(Clone, Debug)]
pub struct Solver {
    position: Chess,
    moves: Vec<Move>,
    /// Index into `moves` of the next move to be played.
    next: usize,
}

impl Solver {
    /// Sets up a puzzle at its starting position, before the setup move. Returns `None` if
    /// the FEN or any move is illegal.
    pub fn new(puzzle: &Puzzle) -> Option<Self> {
        let start = parse_fen(&puzzle.fen)?;
        let mut position = start.clone();
        let mut moves = Vec::with_capacity(puzzle.moves.len());
        for uci in &puzzle.moves {
            let mv = uci.parse::<UciMove>().ok()?.to_move(&position).ok()?;
            position.play_unchecked(mv);
            moves.push(mv);
        }
        if moves.len() < 2 {
            return None;
        }
        Some(Self {
            position: start,
            moves,
            next: 0,
        })
    }

    /// Plays the opponent's setup move and returns it. Does nothing after the first call.
    pub fn setup(&mut self) -> Option<Move> {
        if self.next != 0 {
            return None;
        }
        let mv = self.moves[0];
        self.position.play_unchecked(mv);
        self.next = 1;
        Some(mv)
    }

    /// The current position.
    pub fn position(&self) -> &Chess {
        &self.position
    }

    /// Whether every solution move has been played.
    pub fn is_solved(&self) -> bool {
        self.next >= self.moves.len()
    }

    /// The move the user should play now.
    pub fn expected(&self) -> Option<Move> {
        (self.next > 0).then(|| self.moves.get(self.next).copied())?
    }

    /// The square of the piece to move, for a hint.
    pub fn hint(&self) -> Option<Square> {
        self.expected()?.from()
    }

    /// Checks the user's move. Any move that gives checkmate counts, as on Lichess.
    pub fn play(&mut self, mv: Move) -> Step {
        let Some(expected) = self.expected() else {
            return Step::Wrong;
        };
        let mut after = self.position.clone();
        after.play_unchecked(mv);
        if mv != expected && !after.is_checkmate() {
            return Step::Wrong;
        }
        self.position = after;
        self.next += 1;
        if mv != expected || self.is_solved() {
            // An alternative mate ends the puzzle: the rest of the line no longer applies.
            self.next = self.moves.len();
            return Step::Solved;
        }
        let reply = self.moves[self.next];
        self.position.play_unchecked(reply);
        self.next += 1;
        if self.is_solved() {
            Step::Solved
        } else {
            Step::Correct { reply }
        }
    }

    /// Plays the expected move for the user, and the reply, as Show solution does.
    /// Returns the moves played.
    pub fn reveal_step(&mut self) -> Vec<Move> {
        let Some(expected) = self.expected() else {
            return Vec::new();
        };
        match self.play(expected) {
            Step::Correct { reply } => vec![expected, reply],
            _ => vec![expected],
        }
    }
}

/// A Glicko-2 rating, as Lichess uses for puzzles.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PuzzleRating {
    pub rating: f64,
    pub deviation: f64,
    pub volatility: f64,
}

impl Default for PuzzleRating {
    fn default() -> Self {
        Self {
            rating: 1500.0,
            deviation: 350.0,
            volatility: 0.06,
        }
    }
}

const GLICKO_SCALE: f64 = 173.7178;
const TAU: f64 = 0.75;
const MIN_DEVIATION: f64 = 45.0;
const MAX_DEVIATION: f64 = 350.0;

impl PuzzleRating {
    /// The rating after one puzzle with the given rating and deviation, solved or not.
    pub fn after(self, puzzle_rating: f64, puzzle_deviation: f64, solved: bool) -> Self {
        let score = if solved { 1.0 } else { 0.0 };
        let mut next = self.rated_period(&[(puzzle_rating, puzzle_deviation, score)]);
        next.deviation = next.deviation.clamp(MIN_DEVIATION, MAX_DEVIATION);
        next
    }

    /// One Glicko-2 rating period against `(rating, deviation, score)` results.
    fn rated_period(self, results: &[(f64, f64, f64)]) -> Self {
        let mu = (self.rating - 1500.0) / GLICKO_SCALE;
        let phi = self.deviation / GLICKO_SCALE;
        let g =
            |phi_j: f64| 1.0 / (1.0 + 3.0 * phi_j * phi_j / std::f64::consts::PI.powi(2)).sqrt();
        let expected = |mu_j: f64, phi_j: f64| 1.0 / (1.0 + (-g(phi_j) * (mu - mu_j)).exp());
        let mut v_inv = 0.0;
        let mut delta_sum = 0.0;
        for &(rating, deviation, score) in results {
            let (mu_j, phi_j) = ((rating - 1500.0) / GLICKO_SCALE, deviation / GLICKO_SCALE);
            let e = expected(mu_j, phi_j);
            v_inv += g(phi_j).powi(2) * e * (1.0 - e);
            delta_sum += g(phi_j) * (score - e);
        }
        let v = 1.0 / v_inv;
        let delta = v * delta_sum;
        let sigma = self.new_volatility(phi, v, delta);
        let phi_star = (phi * phi + sigma * sigma).sqrt();
        let phi_new = 1.0 / (1.0 / (phi_star * phi_star) + 1.0 / v).sqrt();
        let mu_new = mu + phi_new * phi_new * delta_sum;
        Self {
            rating: mu_new * GLICKO_SCALE + 1500.0,
            deviation: phi_new * GLICKO_SCALE,
            volatility: sigma,
        }
    }

    /// Step 5 of Glicko-2: the new volatility, by the Illinois algorithm.
    fn new_volatility(self, phi: f64, v: f64, delta: f64) -> f64 {
        let a = (self.volatility * self.volatility).ln();
        let f = |x: f64| {
            let ex = x.exp();
            let d = phi * phi + v + ex;
            ex * (delta * delta - d + ex) / (2.0 * d * d) - (x - a) / (TAU * TAU)
        };
        let mut big_a = a;
        let mut big_b = if delta * delta > phi * phi + v {
            (delta * delta - phi * phi - v).ln()
        } else {
            let mut k = 1.0;
            while f(a - k * TAU) < 0.0 {
                k += 1.0;
            }
            a - k * TAU
        };
        let (mut f_a, mut f_b) = (f(big_a), f(big_b));
        let mut rounds = 0;
        while (big_b - big_a).abs() > 1e-6 && rounds < 100 {
            let c = big_a + (big_a - big_b) * f_a / (f_b - f_a);
            let f_c = f(c);
            if f_c * f_b <= 0.0 {
                big_a = big_b;
                f_a = f_b;
            } else {
                f_a /= 2.0;
            }
            big_b = c;
            f_b = f_c;
            rounds += 1;
        }
        (big_a / 2.0).exp()
    }
}

/// The UCI text of a move, as the puzzle format stores it.
pub fn uci(mv: Move) -> String {
    UciMove::from_move(mv, CastlingMode::Standard).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "00sHx,q3k1nr/1pp1nQpp/3p4/1P2p3/4P3/B1PP1b2/B5PP/5K2 b k - 0 17,e8d7 a2e6 d7d8 f7f8,1760,80,83,72,mate mateIn2 middlegame short,https://lichess.org/yyznGmXs/black#34,Italian_Game Italian_Game_Classical_Variation";

    fn puzzle() -> Puzzle {
        Puzzle::from_lichess_csv(LINE).unwrap()
    }

    #[test]
    fn reads_a_csv_line_and_skips_the_header_and_junk() {
        let puzzle = puzzle();
        assert_eq!(puzzle.id, "00sHx");
        assert_eq!(puzzle.moves.len(), 4);
        assert_eq!(puzzle.rating, Some(1760));
        assert_eq!(puzzle.themes, ["mate", "mateIn2", "middlegame", "short"]);
        assert_eq!(puzzle.openings.len(), 2);
        assert_eq!(puzzle.user_color(), Some(chess_core::Color::White));
        assert!(Puzzle::from_lichess_csv("PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags").is_none());
        assert!(Puzzle::from_lichess_csv("").is_none());
        assert!(Puzzle::from_lichess_csv("x,fen,e2e4,1500").is_none());
    }

    fn mv(solver: &Solver, uci: &str) -> Move {
        uci.parse::<UciMove>()
            .unwrap()
            .to_move(solver.position())
            .unwrap()
    }

    #[test]
    fn solves_move_by_move() {
        let mut solver = Solver::new(&puzzle()).unwrap();
        assert!(solver.expected().is_none());
        solver.setup().unwrap();
        assert_eq!(solver.hint(), Some(Square::A2));
        let wrong = mv(&solver, "f7g7");
        assert_eq!(solver.play(wrong), Step::Wrong);
        let right = mv(&solver, "a2e6");
        assert!(matches!(solver.play(right), Step::Correct { .. }));
        let mate = mv(&solver, "f7f8");
        assert_eq!(solver.play(mate), Step::Solved);
        assert!(solver.is_solved());
    }

    #[test]
    fn accepts_another_mate() {
        // White mates with either rook on the back rank: Ra8# is the line, Rb8# also mates.
        let puzzle = Puzzle {
            moves: vec!["a2c3".into(), "a1a8".into()],
            fen: "6k1/5ppp/8/8/8/8/n7/RR4K1 b - - 0 1".into(),
            ..puzzle()
        };
        let mut solver = Solver::new(&puzzle).unwrap();
        solver.setup();
        let other = mv(&solver, "b1b8");
        assert_eq!(solver.play(other), Step::Solved);
    }

    #[test]
    fn shows_the_solution_step_by_step() {
        let mut solver = Solver::new(&puzzle()).unwrap();
        solver.setup();
        assert_eq!(solver.reveal_step().len(), 2);
        assert_eq!(solver.reveal_step().len(), 1);
        assert!(solver.is_solved());
        assert!(solver.reveal_step().is_empty());
    }

    #[test]
    fn rejects_illegal_puzzles() {
        let bad = Puzzle {
            moves: vec!["e2e4".into(), "e7e5".into()],
            ..puzzle()
        };
        assert!(Solver::new(&bad).is_none());
    }

    #[test]
    fn glicko2_matches_the_paper() {
        // Glickman's worked example in "Example of the Glicko-2 system".
        let player = PuzzleRating {
            rating: 1500.0,
            deviation: 200.0,
            volatility: 0.06,
        };
        let next = player.rated_period(&[
            (1400.0, 30.0, 1.0),
            (1550.0, 100.0, 0.0),
            (1700.0, 300.0, 0.0),
        ]);
        // The paper uses tau 0.5; the rating and deviation barely depend on it.
        assert!((next.rating - 1464.06).abs() < 0.1, "{}", next.rating);
        assert!((next.deviation - 151.52).abs() < 0.1, "{}", next.deviation);
    }

    #[test]
    fn solving_raises_and_failing_lowers_the_rating() {
        let start = PuzzleRating::default();
        assert!(start.after(1500.0, 80.0, true).rating > 1500.0);
        assert!(start.after(1500.0, 80.0, false).rating < 1500.0);
        let settled = PuzzleRating {
            rating: 1800.0,
            deviation: 45.0,
            volatility: 0.06,
        };
        assert!(settled.after(1800.0, 80.0, true).deviation >= MIN_DEVIATION);
    }

    #[test]
    fn writes_uci() {
        let solver = Solver::new(&puzzle()).unwrap();
        assert_eq!(uci(mv(&solver, "e8d7")), "e8d7");
    }
}
