//! Fills the puzzle collection: the Lichess puzzle database, downloaded or from a file, and
//! puzzles made from the user's own reviewed games.

use anyhow::{Result, bail, ensure};
use chess_core::{GameTree, Position, shakmaty::san::San};
use db::{Database, ImportControl, PuzzleStore};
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

/// Turns the user's serious mistakes in reviewed games of `games_path` into puzzles in
/// `store_path`. Returns how many puzzles were new.
pub fn mine_my_games(store_path: &Path, games_path: &Path, my_names: &[String]) -> Result<usize> {
    if my_names.is_empty() || !games_path.exists() {
        return Ok(0);
    }
    let database = Database::open(games_path)?;
    let file_name = games_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_me = |name: &str| {
        my_names
            .iter()
            .any(|me| me.eq_ignore_ascii_case(name.trim()))
    };
    let mut puzzles = Vec::new();
    for id in database.reviewed_game_ids()? {
        let Some(game) = database.game(id)? else {
            continue;
        };
        let (white, black) = (is_me(&game.row.white), is_me(&game.row.black));
        if white == black {
            continue;
        }
        for finding in crate::review::review_findings(&game) {
            // Only ? and ?? moves: inaccuracies rarely have one clear answer.
            if finding.nag != 2 && finding.nag != 4 {
                continue;
            }
            if let Some(puzzle) = puzzle_from_mistake(&game, finding.ply, white, &file_name) {
                puzzles.push(puzzle);
            }
        }
    }
    Ok(PuzzleStore::open(store_path)?.add_my_games(&puzzles)?)
}

/// The puzzle for the user's mistake at `ply`: it starts before the opponent's previous move
/// and asks for the engine's best move instead of the one played.
fn puzzle_from_mistake(
    game: &db::GameDetails,
    ply: usize,
    user_white: bool,
    database: &str,
) -> Option<Puzzle> {
    let setup_ply = ply.checked_sub(1)?;
    let position_at = |ply: usize| game.review_positions.iter().find(|p| p.ply as usize == ply);
    let start = position_at(setup_ply)?;
    let before = position_at(ply)?;
    let tree = GameTree::from_fen(&start.fen).ok()?;
    let pos = tree.node(GameTree::ROOT).pos.clone();
    // The mover at `ply` must be the user, so the setup move is the opponent's.
    if pos.turn().is_white() == user_white {
        return None;
    }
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

    #[test]
    fn a_blunder_in_my_game_becomes_a_puzzle_once() {
        let dir = tempfile::tempdir().unwrap();
        let games = reviewed_game(dir.path());
        let store_path = dir.path().join("puzzles.sqlite");
        let names = vec!["Me".to_owned()];
        assert_eq!(mine_my_games(&store_path, &games, &names).unwrap(), 1);
        assert_eq!(mine_my_games(&store_path, &games, &names).unwrap(), 0);
        let store = PuzzleStore::open(&store_path).unwrap();
        let puzzle = store
            .next(&db::PuzzleFilter::MyGames, 0, 10)
            .unwrap()
            .remove(0);
        assert_eq!(puzzle.moves, ["f1c4", "g7g6"]);
        assert_eq!(puzzle.user_color(), Some(chess_core::Color::Black));
        assert!(trainer::Solver::new(&puzzle).is_some());
        // Someone else's games give nothing.
        let other = dir.path().join("other.sqlite");
        assert_eq!(
            mine_my_games(&other, &games, &["Nobody".to_owned()]).unwrap(),
            0
        );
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
