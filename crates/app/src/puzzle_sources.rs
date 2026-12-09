//! Fills the puzzle collection: the Lichess puzzle database, downloaded or from a file, and
//! puzzle sets made from the reviewed games of the user's databases.

use anyhow::{Result, bail, ensure};
use chess_core::{GameTree, Position, shakmaty::san::San};
use db::{Database, GameSet, ImportControl, PuzzleStore, SetChanges, Whose};
use std::{
    fs::File,
    io::{BufReader, Read, Seek},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use trainer::{Puzzle, PuzzleSource};

use crate::database_sources::{InstallProgress, TrackedFile, download};

/// The Lichess puzzle database: about 5 million puzzles, 250 MB compressed.
pub const LICHESS_URL: &str = "https://database.lichess.org/lichess_db_puzzle.csv.zst";

/// Downloads the Lichess puzzle database and imports it into `store_path`. Returns the
/// number of puzzles.
pub fn download_lichess(
    store_path: &Path,
    control: &ImportControl,
    progress: &impl Fn(InstallProgress),
) -> Result<u64> {
    let file = download(LICHESS_URL, control, progress)?;
    import_file(store_path, file.path(), control, progress)
}

/// Imports a Lichess puzzle CSV, plain or compressed with zstd, into `store_path`.
pub fn import_file(
    store_path: &Path,
    path: &Path,
    control: &ImportControl,
    progress: &impl Fn(InstallProgress),
) -> Result<u64> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut magic = [0; 4];
    let read = file.read(&mut magic)?;
    file.rewind()?;
    let position = Arc::new(AtomicU64::new(0));
    let tracked = TrackedFile {
        file,
        position: position.clone(),
    };
    let report = |count: u64| {
        let done = position.load(Ordering::Relaxed);
        progress(InstallProgress {
            text: ui::i18n::tf(
                "app.puzzle_sources.imported_puzzles",
                &[&crate::format::format_count(count)],
            ),
            fraction: (size > 0).then(|| (done as f64 / size as f64).min(1.) as f32),
        });
    };
    let name = path.to_string_lossy().to_ascii_lowercase();
    let mut store = PuzzleStore::open(store_path)?;
    let count = if name.ends_with(".zst") || (read == 4 && magic == [0x28, 0xb5, 0x2f, 0xfd]) {
        let mut decoder = zstd::stream::read::Decoder::new(tracked)?;
        // Lichess compresses its dumps with long-distance matching.
        decoder.window_log_max(31)?;
        store.import_lichess(BufReader::new(decoder), control, report)
    } else if name.ends_with(".csv") {
        store.import_lichess(BufReader::new(tracked), control, report)
    } else {
        bail!(ui::i18n::t("app.puzzle_sources.choose_csv"));
    };
    ensure!(!control.is_cancelled(), "Cancelled");
    let count = count?;
    ensure!(
        count > 0,
        ui::i18n::t("app.puzzle_sources.no_puzzles_in_file")
    );
    Ok(count)
}

/// Makes the puzzle set for `set.database`, in `databases_dir`, again from the latest review
/// of each game, and stores it in `store_path`. Each `?` or `??` move of the chosen players
/// becomes a puzzle. A set of the user's moves needs `my_names`.
pub fn make_game_set(
    store_path: &Path,
    databases_dir: &Path,
    set: &GameSet,
    my_names: &[String],
) -> Result<SetChanges> {
    let names: Vec<String> = match set.whose {
        Whose::Mine => my_names.to_vec(),
        Whose::Player => vec![set.player.trim().to_owned()],
        Whose::Everyone => Vec::new(),
    };
    let path = databases_dir.join(&set.database);
    ensure!(
        path.exists(),
        ui::i18n::t("app.puzzle_sources.database_missing")
    );
    let database = Database::open(&path)?;
    let mut puzzles = Vec::new();
    for id in database.reviewed_game_ids()? {
        let Some(game) = database.game(id)? else {
            continue;
        };
        let Some(sides) = sides(&names, set.whose, &game.row.white, &game.row.black) else {
            continue;
        };
        for finding in crate::review::review_findings(&game) {
            // Only ? and ?? moves: inaccuracies rarely have one clear answer.
            if finding.nag != 2 && finding.nag != 4 {
                continue;
            }
            let Some(puzzle) = puzzle_from_mistake(&game, finding.ply, &set.database) else {
                continue;
            };
            let white = puzzle.user_color().is_some_and(|color| color.is_white());
            if !costs_the_game(&game.review_positions, finding.ply, white) {
                continue;
            }
            if (white && sides.0) || (!white && sides.1) {
                puzzles.push(puzzle);
            }
        }
    }
    Ok(PuzzleStore::open(store_path)?.replace_game_set(set, &puzzles)?)
}

/// The least share of the expected score a move must give away to become a puzzle, the
/// same as a mistake on Lichess.
const PUZZLE_WIN_DROP: f64 = 0.2;

/// White's expected score, from 0 to 1, for an evaluation in centipawns, by Lichess'
/// formula. Mates are stored as a very large score, so they come out at 0 or 1.
fn white_win_chance(eval_cp: i32) -> f64 {
    1.0 / (1.0 + (-0.003_682_08 * f64::from(eval_cp)).exp())
}

/// Whether the move at `ply` changed the game's outcome enough to be worth a puzzle: not
/// a lost position becoming a faster loss, nor a won one becoming a smaller win.
fn costs_the_game(positions: &[db::ReviewPosition], ply: usize, white: bool) -> bool {
    let eval_at = |ply: usize| {
        positions
            .iter()
            .find(|position| position.ply as usize == ply)
            .map(|position| position.eval_cp)
    };
    let (Some(before), Some(after)) = (eval_at(ply), eval_at(ply + 1)) else {
        return false;
    };
    let chance = |cp: i32| {
        let white_chance = white_win_chance(cp);
        if white {
            white_chance
        } else {
            1.0 - white_chance
        }
    };
    chance(before) - chance(after) >= PUZZLE_WIN_DROP
}

/// Whether White's and Black's moves in a game count, or `None` to skip it. The user's
/// names must match a player exactly, as in the games table; a typed player name may be
/// part of the stored one, such as "Carlsen" in "Carlsen, Magnus". A game where the names
/// match both players is skipped, since it is not clear which side is meant.
fn sides(names: &[String], whose: Whose, white: &str, black: &str) -> Option<(bool, bool)> {
    let matches = |name: &str| {
        let name = name.trim().to_lowercase();
        names.iter().any(|wanted| {
            let wanted = wanted.to_lowercase();
            match whose {
                Whose::Player => !wanted.is_empty() && name.contains(&wanted),
                _ => name == wanted,
            }
        })
    };
    match whose {
        Whose::Everyone => Some((true, true)),
        Whose::Mine | Whose::Player => match (matches(white), matches(black)) {
            (true, false) => Some((true, false)),
            (false, true) => Some((false, true)),
            _ => None,
        },
    }
}

/// The puzzle for the mistake at `ply`: it starts before the opponent's previous move and
/// asks for the engine's best move instead of the one played.
fn puzzle_from_mistake(game: &db::GameDetails, ply: usize, database: &str) -> Option<Puzzle> {
    let setup_ply = ply.checked_sub(1)?;
    let position_at = |ply: usize| game.review_positions.iter().find(|p| p.ply as usize == ply);
    let start = position_at(setup_ply)?;
    let before = position_at(ply)?;
    let tree = GameTree::from_fen(&start.fen).ok()?;
    let pos = tree.node(GameTree::ROOT).pos.clone();
    let setup = game
        .sans
        .get(setup_ply)?
        .parse::<San>()
        .ok()?
        .to_move(&pos)
        .ok()?;
    let best = before.pv.split_ascii_whitespace().next()?.to_owned();
    let mut after = pos.clone();
    after.play_unchecked(setup);
    let played = game
        .sans
        .get(ply)?
        .parse::<San>()
        .ok()?
        .to_move(&after)
        .ok()?;
    if trainer::puzzle::uci(played) == best {
        return None;
    }
    Some(Puzzle {
        id: format!("g:{database}:{}:{ply}", game.row.id),
        fen: start.fen.clone(),
        moves: vec![trainer::puzzle::uci(setup), best],
        rating: None,
        rating_dev: 0,
        popularity: 0,
        plays: 0,
        themes: Vec::new(),
        openings: Vec::new(),
        source: PuzzleSource::MyGame {
            database: database.to_owned(),
            game_id: game.row.id,
            ply: ply as u32,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chess_core::{
        Chess,
        shakmaty::{EnPassantMode, fen::Fen},
    };
    use db::{ImportOptions, ReviewPosition, ReviewSummary, import_games};

    const PGN: &str = "[White \"Someone\"]\n[Black \"me\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n";

    /// A reviewed game in which the user, as Black, walks into mate with 3...Nf6.
    fn reviewed_game(dir: &Path) -> std::path::PathBuf {
        let path = dir.join("my_games.sqlite");
        import_games(
            &path,
            PGN.as_bytes(),
            &ImportOptions::default(),
            &ImportControl::default(),
            |_| {},
        )
        .unwrap();
        let database = Database::open(&path).unwrap();
        let sans = ["e4", "e5", "Qh5", "Nc6", "Bc4", "Nf6", "Qxf7#"];
        let mut pos = Chess::default();
        for (ply, san) in sans.iter().enumerate() {
            let (eval_cp, mate_distance, pv) = match ply {
                5 => (0, None, "g7g6"),
                6 => (3000, Some(1), "h5f7"),
                _ => (20, None, ""),
            };
            let fen = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
            let position = ReviewPosition {
                ply: ply as u32,
                fen,
                eval_cp,
                mate_distance,
                depth: 18,
                pv: pv.to_owned(),
            };
            database.set_review_position(1, "job", &position).unwrap();
            let mv = san.parse::<San>().unwrap().to_move(&pos).unwrap();
            pos.play_unchecked(mv);
        }
        let summary = ReviewSummary {
            job_key: "job".into(),
            engine: "Stockfish".into(),
            search_limit: "Depth 18".into(),
            white_accuracy: None,
            black_accuracy: None,
        };
        database.set_review_summary(1, "job", &summary, 1).unwrap();
        path
    }

    fn set(whose: Whose, player: &str) -> GameSet {
        GameSet {
            database: "my_games.sqlite".into(),
            whose,
            player: player.into(),
            ..GameSet::default()
        }
    }

    #[test]
    fn a_blunder_becomes_a_puzzle_once() {
        let dir = tempfile::tempdir().unwrap();
        reviewed_game(dir.path());
        let store_path = dir.path().join("puzzles.sqlite");
        let names = vec!["Me".to_owned()];
        let make = |set: &GameSet| make_game_set(&store_path, dir.path(), set, &names).unwrap();
        assert_eq!(make(&set(Whose::Mine, "")).added, 1);
        assert_eq!(make(&set(Whose::Mine, "")), SetChanges::default());
        let store = PuzzleStore::open(&store_path).unwrap();
        let puzzle = store
            .next(&db::PuzzleFilter::Games { database: None }, 0, 10)
            .unwrap()
            .remove(0);
        assert_eq!(puzzle.moves, ["f1c4", "g7g6"]);
        assert_eq!(puzzle.user_color(), Some(chess_core::Color::Black));
        assert!(trainer::Solver::new(&puzzle).is_some());
        // White made no mistake, so White's moves alone give nothing and remove the puzzle.
        assert_eq!(make(&set(Whose::Player, "someone")).removed, 1);
        assert_eq!(make(&set(Whose::Everyone, "")).added, 1);
        assert_eq!(make(&set(Whose::Player, "nobody")).removed, 1);
    }

    #[test]
    fn only_moves_that_cost_the_game_count() {
        let mate = chess_core::annotation::MATE_CP;
        let costs = |before: i32, after: i32, white: bool| {
            let positions: Vec<ReviewPosition> = [(0, before), (1, after)]
                .into_iter()
                .map(|(ply, eval_cp)| ReviewPosition {
                    ply,
                    fen: String::new(),
                    eval_cp,
                    mate_distance: None,
                    depth: 18,
                    pv: String::new(),
                })
                .collect();
            costs_the_game(&positions, 0, white)
        };
        // Equal to lost, and winning to equal.
        assert!(costs(0, -400, true));
        assert!(costs(-300, 300, false));
        // Already lost: being mated sooner changes nothing.
        assert!(!costs(-1000, -mate, true));
        // Still winning after the slip, or a small slip.
        assert!(!costs(1000, 500, true));
        assert!(!costs(0, -50, true));
    }

    #[test]
    fn player_names_pick_the_sides() {
        let me = ["Carlsen".to_owned()];
        assert_eq!(
            sides(&me, Whose::Player, "Carlsen, Magnus", "Nepo"),
            Some((true, false))
        );
        assert_eq!(sides(&me, Whose::Mine, "Carlsen, Magnus", "Nepo"), None);
        assert_eq!(
            sides(&me, Whose::Mine, "Nepo", " carlsen "),
            Some((false, true))
        );
        assert_eq!(sides(&me, Whose::Player, "Carlsen", "Carlsen"), None);
        assert_eq!(sides(&[], Whose::Everyone, "a", "b"), Some((true, true)));
    }

    #[test]
    fn importing_a_plain_csv_and_rejecting_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let csv = dir.path().join("puzzles.csv");
        std::fs::write(&csv, "PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags\n0000D,5rk1/1p3ppp/pq3b2/8/8/1P1Q1N2/P4PPP/3R2K1 w - - 2 27,d3d6 f8d8 d6d8 f6d8,1500,74,96,40000,advantage endgame short,https://lichess.org/F8M8OS71#53,\n").unwrap();
        let store = dir.path().join("store.sqlite");
        let control = ImportControl::default();
        assert_eq!(import_file(&store, &csv, &control, &|_| {}).unwrap(), 1);
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, "hello").unwrap();
        assert!(import_file(&store, &text, &control, &|_| {}).is_err());
    }
}
