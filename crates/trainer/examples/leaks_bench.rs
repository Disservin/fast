//! Measures leak and book-gap analysis for lines read from one PGN file.

use std::time::Instant;

use trainer::{GameLine, Repertoire, find_book_gaps, find_leaks};

/// Builds a partial mock repertoire from the PGN and measures both analysis passes.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: leaks_bench <file>")?;
    let text = std::fs::read_to_string(path)?;
    let trees = chess_core::parse_pgn(&text)?;
    let mut repertoire = Repertoire::new("PGN benchmark", true);
    for tree in trees.iter().take(30) {
        let line: Vec<String> = tree
            .mainline()
            .into_iter()
            .take(23)
            .map(|id| tree.node(id).san.clone())
            .collect();
        let refs: Vec<&str> = line.iter().map(String::as_str).collect();
        let _ = repertoire.add_line(&refs);
    }
    let games: Vec<GameLine> = trees
        .iter()
        .map(|tree| GameLine {
            sans: tree
                .mainline()
                .into_iter()
                .map(|id| tree.node(id).san.clone())
                .collect(),
            user_white: true,
            score: match tree.header("Result") {
                Some("1-0") => 1.0,
                Some("0-1") => 0.0,
                Some("1/2-1/2") => 0.5,
                _ => 0.5,
            },
        })
        .collect();
    eprintln!(
        "prepared {} games and {} repertoire roots",
        games.len(),
        repertoire.roots.len()
    );

    let iterations = 1;
    let started = Instant::now();
    let mut leak_count = 0;
    for _ in 0..iterations {
        leak_count += find_leaks(&repertoire, &games).len();
    }
    let leaks_elapsed = started.elapsed();

    let started = Instant::now();
    let mut gap_count = 0;
    for _ in 0..iterations {
        gap_count += find_book_gaps(&repertoire, &games).len();
    }
    let gaps_elapsed = started.elapsed();
    println!(
        "games={} repertoire_roots={} iterations={} leaks_checksum={} gaps_checksum={} leaks={:.3}s gaps={:.3}s total={:.3}s",
        games.len(),
        repertoire.roots.len(),
        iterations,
        leak_count,
        gap_count,
        leaks_elapsed.as_secs_f64(),
        gaps_elapsed.as_secs_f64(),
        leaks_elapsed.as_secs_f64() + gaps_elapsed.as_secs_f64(),
    );
    Ok(())
}
