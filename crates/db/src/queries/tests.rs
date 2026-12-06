//! Tests of filtering, sorting, rows, reviews and figures.

use super::*;
use crate::Database;
use crate::ImportOptions;
use chess_core::{Chess, Position, position_hash, shakmaty::san::San};

const GAMES: &str = r#"[White "me"]
[Black "alice"]
[WhiteElo "2000"]
[BlackElo "1950"]
[Result "1-0"]
[Date "2026.01.02"]
[ECO "B90"]
[TimeControl "600+5"]

1. e4 c5 2. Nf3 d6 1-0

[White "bob"]
[Black "me"]
[WhiteElo "1800"]
[BlackElo "2000"]
[Result "1/2-1/2"]
[Date "2026.01.03"]
[ECO "C50"]
[TimeControl "180+0"]

1. e4 e5 2. Nf3 Nc6 1/2-1/2

[White "me"]
[Black "carol"]
[WhiteElo "2010"]
[BlackElo "2200"]
[Result "0-1"]
[Date "2026.01.01"]
[ECO "B99"]
[TimeControl "5400+30"]
[Site "https://lichess.org/abc"]

1. e4 c5 2. c3 d5 0-1
"#;

fn database() -> (tempfile::TempDir, Database) {
    crate::test_db(GAMES, &ImportOptions::default())
}

fn hash_after(moves: &[&str]) -> u64 {
    position_hash(&pos_after(moves))
}

fn pos_after(moves: &[&str]) -> Chess {
    let mut pos = Chess::default();
    for san in moves {
        let mv = san.parse::<San>().unwrap().to_move(&pos).unwrap();
        pos.play_unchecked(mv);
    }
    pos
}

/// Global search accepts partial names and opening codes without treating wildcards as input syntax.
#[test]
fn global_search_matches_partial_names_and_codes() {
    let (_dir, db) = database();
    assert_eq!(db.search_games("ALI", 8).unwrap()[0].black, "alice");
    assert_eq!(db.search_games("B9", 8).unwrap().len(), 2);
    assert_eq!(db.search_games("me", 1).unwrap().len(), 1);
    assert!(db.search_games("%", 8).unwrap().is_empty());
    assert!(db.search_games("_", 8).unwrap().is_empty());
    assert!(db.search_games("  ", 8).unwrap().is_empty());
    assert!(db.search_games("me", 0).unwrap().is_empty());
}

#[test]
fn newest_first_and_pages_keep_order() {
    let (_dir, db) = database();
    let ids = db.filtered_ids(&Filter::default()).unwrap();
    assert_eq!(ids.len(), 3);
    let rows = db.rows_by_ids(&ids).unwrap();
    assert_eq!(rows[0].white, "bob");
    assert_eq!(rows[1].black, "alice");
    assert_eq!(rows[2].source, "Online");
    assert_eq!(rows[1].source, "OTB");
    assert_eq!(rows[1].moves_count(), 2);
}

#[test]
fn filters_combine() {
    let (_dir, db) = database();
    let count = |filter: Filter| db.filtered_ids(&filter).unwrap().len();
    let me = Filter {
        player: "ME".to_owned(),
        ..Default::default()
    };
    assert_eq!(count(me.clone()), 3);
    assert_eq!(
        count(Filter {
            side: SideFilter::White,
            ..me.clone()
        }),
        2
    );
    assert_eq!(
        count(Filter {
            side: SideFilter::Black,
            ..me.clone()
        }),
        1
    );
    assert_eq!(
        count(Filter {
            min_opponent_rating: Some(1900),
            ..me.clone()
        }),
        2
    );
    let aliases = Filter {
        player: "alice".to_owned(),
        player_aliases: vec!["Bob".to_owned(), " ".to_owned()],
        ..Default::default()
    };
    assert_eq!(count(aliases.clone()), 2);
    assert_eq!(
        count(Filter {
            side: SideFilter::White,
            ..aliases.clone()
        }),
        1
    );
    let stats = db.stats(&aliases).unwrap();
    assert!((stats.score_percent - 25.0).abs() < 0.01);
    assert_eq!(
        count(Filter {
            eco_min: "B90".to_owned(),
            eco_max: "B99".to_owned(),
            ..Default::default()
        }),
        2
    );
    assert_eq!(
        count(Filter {
            time_classes: vec![TimeClass::Rapid, TimeClass::Classical],
            ..Default::default()
        }),
        2
    );
    assert_eq!(
        count(Filter {
            position: Some(hash_after(&["e4", "c5"])),
            ..Default::default()
        }),
        2
    );
}

#[test]
fn position_search_finds_transpositions_and_next_moves() {
    let (_dir, db) = database();
    let moves = db.moves_from(&pos_after(&["e4", "c5"])).unwrap();
    assert_eq!(moves.len(), 2);
    let nf3 = moves.iter().find(|stat| stat.san == "Nf3").unwrap();
    assert_eq!(
        (nf3.games, nf3.white_wins, nf3.draws, nf3.black_wins),
        (1, 1, 0, 0)
    );
    assert!((nf3.score_percent(true) - 100.0).abs() < f32::EPSILON);
    let start = db.moves_from(&pos_after(&[])).unwrap();
    assert_eq!(start[0].san, "e4");
    assert_eq!(start[0].games, 3);
    assert!((start[0].score_percent(true) - 50.0).abs() < f32::EPSILON);
    let bob = db
        .moves_from_players(&pos_after(&[]), &["bob".to_owned()])
        .unwrap();
    assert_eq!(bob[0].games, 1);
    let both = db
        .moves_from_players(&pos_after(&[]), &["bob".to_owned(), "CAROL".to_owned()])
        .unwrap();
    assert_eq!(both[0].games, 2);
}

#[test]
fn stats_are_from_the_players_perspective() {
    let (_dir, db) = database();
    let stats = db
        .stats(&Filter {
            player: "me".to_owned(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(stats.games, 3);
    assert!((stats.score_percent - 50.0).abs() < 0.01);
    assert_eq!(stats.top_leak, None);
    let ids = db.filtered_ids(&Filter::default()).unwrap();
    db.set_left_rep(ids[0], Some("14.h4")).unwrap();
    db.set_left_rep(ids[1], Some("14.h4")).unwrap();
    let stats = db.stats(&Filter::default()).unwrap();
    assert_eq!(stats.top_leak, Some(("14.h4".to_owned(), 2)));
    let only = Filter {
        only_left_repertoire: true,
        ..Default::default()
    };
    assert_eq!(db.filtered_ids(&only).unwrap().len(), 2);
}

#[test]
fn game_details_round_trip_to_pgn() {
    let (_dir, db) = database();
    let ids = db.filtered_ids(&Filter::default()).unwrap();
    let details = db.game(ids[0]).unwrap().unwrap();
    assert_eq!(details.sans, vec!["e4", "e5", "Nf3", "Nc6"]);
    let tree = chess_core::parse_pgn(&details.to_pgn()).unwrap().remove(0);
    assert_eq!(tree.header("White"), Some("bob"));
    assert_eq!(tree.mainline().len(), 4);
    assert!(db.game(9_999).unwrap().is_none());
}

#[test]
fn player_names_suggest_prefixes_first_with_counts() {
    let (_dir, db) = database();
    let names = db.player_names("a", 10).unwrap();
    assert_eq!(names[0], ("alice".to_owned(), 1));
    assert!(names.contains(&("carol".to_owned(), 1)));
    assert!(!names.iter().any(|(name, _)| name == "bob"));
    assert_eq!(
        db.player_names("ME", 10).unwrap(),
        vec![("me".to_owned(), 3)]
    );
    assert!(db.player_names("%", 10).unwrap().is_empty());
    assert!(db.player_names("  ", 10).unwrap().is_empty());
}

#[test]
fn player_lines_report_colour_and_score() {
    let (_dir, db) = database();
    let mut lines = db.player_lines(&["me".to_owned()]).unwrap();
    lines.sort_by_key(|(id, ..)| *id);
    assert!(lines[0].2);
    assert_eq!(lines[0].3, 1.0);
    assert!(!lines[1].2);
    assert_eq!(lines[1].3, 0.5);
}

#[test]
fn date_bounds_pad_partial_dates() {
    assert_eq!(date_bound("2020", false).as_deref(), Some("2020-00-00"));
    assert_eq!(date_bound("2020", true).as_deref(), Some("2020-~~-~~"));
    assert_eq!(date_bound("2020.05", true).as_deref(), Some("2020-05-~~"));
    assert_eq!(
        date_bound("2020-05-17", false).as_deref(),
        Some("2020-05-17")
    );
    for bad in [
        "",
        "20",
        "2020.5",
        "2020.13",
        "2020.05.32",
        "abc",
        "2020.01.01.01",
    ] {
        assert_eq!(date_bound(bad, false), None, "{bad}");
    }
}

#[test]
fn metadata_filters_alone_and_combined() {
    let (_dir, db) = database();
    let count = |filter: Filter| db.filtered_ids(&filter).unwrap().len();
    let dates = |from: &str, to: &str| Filter {
        date_from: date_bound(from, false),
        date_to: date_bound(to, true),
        ..Default::default()
    };
    assert_eq!(count(dates("2026.01.02", "2026")), 2);
    assert_eq!(count(dates("2025", "2026.01.01")), 1);
    assert_eq!(count(dates("2027", "2027")), 0);
    assert_eq!(
        count(Filter {
            event: "LICHESS".to_owned(),
            ..Default::default()
        }),
        1
    );
    assert_eq!(
        count(Filter {
            event: "%".to_owned(),
            ..Default::default()
        }),
        0
    );
    let me = |result| Filter {
        player: "me".to_owned(),
        result: Some(result),
        ..Default::default()
    };
    // "me" won with White, drew with Black and lost with White.
    assert_eq!(db.filtered_ids(&me(ResultFilter::Win)).unwrap(), vec![1]);
    assert_eq!(db.filtered_ids(&me(ResultFilter::Draw)).unwrap(), vec![2]);
    assert_eq!(db.filtered_ids(&me(ResultFilter::Loss)).unwrap(), vec![3]);
    let bob_loss = Filter {
        player: "bob".to_owned(),
        result: Some(ResultFilter::Loss),
        ..Default::default()
    };
    assert_eq!(count(bob_loss), 0);
    let white_wins = Filter {
        result: Some(ResultFilter::Win),
        ..Default::default()
    };
    assert_eq!(db.filtered_ids(&white_wins).unwrap(), vec![1]);
    assert_eq!(
        count(Filter {
            player: "me".to_owned(),
            min_rating: Some(2005),
            ..Default::default()
        }),
        1
    );
    assert_eq!(
        count(Filter {
            min_rating: Some(1900),
            max_rating: Some(2100),
            ..Default::default()
        }),
        1
    );
    assert_eq!(
        count(Filter {
            min_moves: Some(2),
            max_moves: Some(2),
            ..Default::default()
        }),
        3
    );
    assert_eq!(
        count(Filter {
            max_moves: Some(1),
            ..Default::default()
        }),
        0
    );
    let combined = Filter {
        player: "me".to_owned(),
        side: SideFilter::White,
        result: Some(ResultFilter::Loss),
        date_from: date_bound("2026", false),
        event: "lichess".to_owned(),
        ..Default::default()
    };
    assert_eq!(db.filtered_ids(&combined).unwrap(), vec![3]);
    assert_eq!(db.stats(&combined).unwrap().games, 1);
}

#[test]
fn unknown_date_parts_fall_inside_a_year() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q.sqlite");
    let pgn = "[Date \"2019.??.??\"]\n\n1. e4 *\n\n[Date \"????.??.??\"]\n\n1. d4 *\n";
    crate::import_text(&path, pgn, &ImportOptions::default());
    let db = Database::open(&path).unwrap();
    let year = Filter {
        date_from: date_bound("2019", false),
        date_to: date_bound("2019", true),
        ..Default::default()
    };
    assert_eq!(db.filtered_ids(&year).unwrap(), vec![1]);
}

#[test]
fn every_sort_key_orders_both_ways_with_ties_by_id() {
    let (_dir, db) = database();
    let ids = |key: SortKey, descending: bool| {
        db.filtered_ids(&Filter {
            sort: Sort { key, descending },
            ..Default::default()
        })
        .unwrap()
    };
    let mut file = ids(SortKey::FileOrder, false);
    assert_eq!(file, vec![1, 2, 3]);
    file.reverse();
    assert_eq!(ids(SortKey::FileOrder, true), file);
    let white = |ids: Vec<i64>| -> Vec<String> {
        db.rows_by_ids(&ids)
            .unwrap()
            .into_iter()
            .map(|row| row.white)
            .collect()
    };
    assert_eq!(white(ids(SortKey::White, false)), ["bob", "me", "me"]);
    // "me" ties: file order, reversed when descending.
    assert_eq!(ids(SortKey::White, false), vec![2, 1, 3]);
    assert_eq!(ids(SortKey::White, true), vec![3, 1, 2]);
    assert_eq!(ids(SortKey::Black, false), vec![1, 3, 2]);
    assert_eq!(ids(SortKey::Result, false), vec![3, 1, 2]);
    assert_eq!(ids(SortKey::Date, false), vec![3, 1, 2]);
    assert_eq!(ids(SortKey::Date, true), vec![2, 1, 3]);
    assert_eq!(ids(SortKey::Source, true), vec![2, 1, 3]);
    assert_eq!(ids(SortKey::Moves, false), vec![1, 2, 3]);
    assert_eq!(ids(SortKey::Moves, true), vec![3, 2, 1]);
    db.set_accuracy(2, 91.0).unwrap();
    db.set_accuracy(3, 75.0).unwrap();
    // Games without accuracy come first ascending and last descending.
    assert_eq!(ids(SortKey::Accuracy, false), vec![1, 3, 2]);
    assert_eq!(ids(SortKey::Accuracy, true), vec![2, 3, 1]);
    for key in SortKey::ALL {
        assert_eq!(SortKey::from_name(key.as_str()), Some(key));
        assert_eq!(ids(key, false).len(), 3);
        assert_eq!(ids(key, true).len(), 3);
    }
}

#[test]
fn time_classes() {
    assert_eq!(TimeClass::from_time_control("60+0"), TimeClass::Bullet);
    assert_eq!(TimeClass::from_time_control("180+2"), TimeClass::Blitz);
    assert_eq!(TimeClass::from_time_control("600+5"), TimeClass::Rapid);
    assert_eq!(
        TimeClass::from_time_control("5400+30"),
        TimeClass::Classical
    );
    assert_eq!(TimeClass::from_time_control("-"), TimeClass::Unknown);
}

#[test]
fn export_writes_the_chosen_games_and_refuses_the_database_file() {
    let (dir, db) = database();
    let ids = db.filtered_ids(&Filter::default()).unwrap();
    let out = dir.path().join("out.pgn");
    assert_eq!(db.export_pgn(&ids[..2], &out).unwrap(), 2);
    let text = std::fs::read_to_string(&out).unwrap();
    assert_eq!(text.matches("[White ").count(), 2);
    assert!(!dir.path().join("out.pgn.part").exists());
    assert!(db.export_pgn(&ids, db.path()).is_err());
}
