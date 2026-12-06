//! Measures PGN import speed on generated random legal games.
//! Run with `cargo run --release -p db --example import_bench [GAMES]`. Set SCRATCH=1
//! to import the way a new collection is built, without the write-ahead log.
use chess_core::shakmaty::san::San;
use chess_core::{Chess, Position};
use db::{ImportControl, ImportOptions, import_games};
use std::{fmt::Write as _, time::Instant};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Writes `games` random games of up to 120 plies as PGN, the same every run.
fn random_pgn(games: usize) -> String {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut pgn = String::new();
    for game in 0..games {
        let _ = write!(
            pgn,
            "[Event \"Bench\"]\n[White \"W{}\"]\n[Black \"B{}\"]\n[Result \"*\"]\n\n",
            game % 500,
            game % 700
        );
        let mut position = Chess::default();
        for ply in 0..(40 + next() % 80) {
            let moves = position.legal_moves();
            if moves.is_empty() {
                break;
            }
            let chosen = moves[(next() % moves.len() as u64) as usize];
            if ply % 2 == 0 {
                let _ = write!(pgn, "{}. ", ply / 2 + 1);
            }
            let _ = write!(pgn, "{} ", San::from_move(&position, chosen));
            position.play_unchecked(chosen);
        }
        pgn.push_str("*\n\n");
    }
    pgn
}

/// Imports the generated games into a new database and prints the time taken.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let games = std::env::args()
        .nth(1)
        .map_or(Ok(50_000), |arg| arg.parse())?;
    let pgn = random_pgn(games);
    let dir = std::env::temp_dir().join(format!("fast-import-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("bench.sqlite");
    let start = Instant::now();
    let scratch_file = std::env::var_os("SCRATCH").is_some();
    let mut stored = None;
    let summary = import_games(
        &path,
        pgn.as_bytes(),
        &ImportOptions {
            scratch_file,
            ..Default::default()
        },
        &ImportControl::default(),
        |progress| {
            if progress.indexing.is_some() && stored.is_none() {
                stored = Some(start.elapsed().as_secs_f64());
            }
        },
    )?;
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "{} games, {:.1} MB in {seconds:.2}s: {:.0} games/s, games listed after {:.2}s",
        summary.games,
        pgn.len() as f64 / 1e6,
        summary.games as f64 / seconds,
        stored.unwrap_or(seconds)
    );
    let size = std::fs::metadata(&path)?.len();
    let io = std::fs::read_to_string("/proc/self/io").unwrap_or_default();
    let written = io
        .lines()
        .find_map(|line| line.strip_prefix("wchar: "))
        .unwrap_or("?");
    println!(
        "database {:.1} MB, bytes written {written}",
        size as f64 / 1e6
    );
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
