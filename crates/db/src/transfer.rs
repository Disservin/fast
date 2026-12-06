//! Copying games from one database into another, for merging two collections or taking
//! some games out of one into another.

use std::path::Path;

use rusqlite::{TransactionBehavior, params};

use crate::{Database, ImportControl, Result};

/// Games copied per transaction: a cancel keeps the batches already finished, and
/// progress moves after each one.
const COPY_BATCH: usize = 10_000;

/// The stored columns of a game other than its id, which the copy is given anew.
const GAME_COLUMNS: &str = "white, black, white_elo, black_elo, result, date, eco, event, round,
    start_fen, chess960, annotated, site, source, time_class, plies, accuracy, left_rep, moves";

impl Database {
    /// Copies games from the database at `source` into this one, with their annotations
    /// and engine reviews: the games with `ids`, or every game when `ids` is `None`. The
    /// copies follow the games already here, in the source's order. Their positions are
    /// left for [`Database::update_position_index`]. Each batch is its own transaction, so
    /// a cancel keeps the games already copied. Reports games copied and the total, and
    /// returns the source ids of the games copied.
    pub fn copy_games_from(
        &mut self,
        source: &Path,
        ids: Option<&[i64]>,
        control: &ImportControl,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<Vec<i64>> {
        if source.canonicalize().ok() == self.path.canonicalize().ok() {
            return Err(
                std::io::Error::other("Games cannot be copied into their own database").into(),
            );
        }
        // Opening brings an older source to the current format, so every column exists.
        let ids = {
            let source = Database::open(source)?;
            match ids {
                Some(ids) => {
                    let mut ids = ids.to_vec();
                    ids.sort_unstable();
                    ids.dedup();
                    ids
                }
                None => source
                    .conn
                    .prepare("SELECT id FROM games ORDER BY id")?
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?,
            }
        };
        self.conn.execute(
            "ATTACH DATABASE ?1 AS source",
            params![source.to_string_lossy().into_owned()],
        )?;
        let copied = self.copy_attached(&ids, control, &mut progress);
        let _ = self.conn.execute_batch("DETACH DATABASE source");
        copied
    }

    /// Copies the games with `ids` from the attached `source` database, batch by batch.
    fn copy_attached(
        &mut self,
        ids: &[i64],
        control: &ImportControl,
        progress: &mut impl FnMut(u64, u64),
    ) -> Result<Vec<i64>> {
        let structure = self.has_structure_index()?;
        self.conn.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS copy_ids (source_id INTEGER PRIMARY KEY, id INTEGER NOT NULL);
             DELETE FROM temp.copy_ids;",
        )?;
        let total = ids.len() as u64;
        let mut copied = Vec::with_capacity(ids.len());
        progress(0, total);
        for batch in ids.chunks(COPY_BATCH) {
            if control.is_cancelled() {
                break;
            }
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            // New ids come after the position index's mark even when the last games were
            // deleted, so the index update finds every copy.
            let mut next: i64 = tx.query_row(
                "SELECT MAX(COALESCE((SELECT MAX(id) FROM games), 0), ?1) + 1",
                params![crate::positions::through(&tx)?],
                |row| row.get(0),
            )?;
            {
                let mut map = tx.prepare_cached(
                    "INSERT INTO temp.copy_ids (source_id, id)
                     SELECT id, ?2 FROM source.games WHERE id = ?1",
                )?;
                for &id in batch {
                    // A game deleted from the source since it was chosen is skipped.
                    if map.execute(params![id, next])? > 0 {
                        copied.push(id);
                        next += 1;
                    }
                }
            }
            tx.execute_batch(&format!(
                "INSERT INTO games (id, {GAME_COLUMNS})
                 SELECT c.id, {GAME_COLUMNS} FROM temp.copy_ids c JOIN source.games g ON g.id = c.source_id;
                 INSERT INTO review_positions (game_id, job_key, ply, fen, eval_cp, mate_distance, depth, pv)
                 SELECT c.id, r.job_key, r.ply, r.fen, r.eval_cp, r.mate_distance, r.depth, r.pv
                 FROM temp.copy_ids c JOIN source.review_positions r ON r.game_id = c.source_id;
                 INSERT INTO review_summaries (game_id, job_key, engine, search_limit,
                     white_accuracy, black_accuracy, updated_at)
                 SELECT c.id, r.job_key, r.engine, r.search_limit, r.white_accuracy,
                     r.black_accuracy, r.updated_at
                 FROM temp.copy_ids c JOIN source.review_summaries r ON r.game_id = c.source_id;"
            ))?;
            if structure {
                let games = tx
                    .prepare(
                        "SELECT g.id, g.start_fen, g.moves, g.chess960
                         FROM temp.copy_ids c JOIN games g ON g.id = c.id",
                    )?
                    .query_map([], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect::<rusqlite::Result<Vec<(i64, String, String, bool)>>>()?;
                for (id, fen, moves, chess960) in games {
                    crate::structure::index_game(
                        &tx,
                        id,
                        &fen,
                        &moves,
                        chess960,
                        &ImportControl::default(),
                    )?;
                }
            }
            tx.execute("DELETE FROM temp.copy_ids", [])?;
            tx.commit()?;
            progress(copied.len() as u64, total);
        }
        Ok(copied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImportOptions, ReviewPosition, ReviewSummary};
    use chess_core::Chess;

    const SOURCE: &str = "[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n\n1. e4 {Best by test} e5 1-0\n\n\
        [White \"Carol\"]\n[Black \"Dave\"]\n[Result \"0-1\"]\n\n1. d4 d5 0-1\n\n\
        [White \"Erin\"]\n[Black \"Frank\"]\n[Result \"*\"]\n\n1. c4 *\n";

    /// A target with one game of its own and a source with three, one of them reviewed.
    fn databases() -> (tempfile::TempDir, Database, Database) {
        let options = ImportOptions {
            keep_annotations: true,
            ..Default::default()
        };
        let (dir, target) = crate::test_db("1. Nf3 Nf6 *\n", &options);
        let source_path = dir.path().join("source.sqlite");
        crate::import_text(&source_path, SOURCE, &options);
        let source = Database::open(&source_path).unwrap();
        source
            .set_review_position(
                2,
                "job",
                &ReviewPosition {
                    ply: 0,
                    fen: String::new(),
                    eval_cp: 20,
                    mate_distance: None,
                    depth: 18,
                    pv: "d4".to_owned(),
                },
            )
            .unwrap();
        let summary = ReviewSummary {
            job_key: "job".to_owned(),
            engine: "Engine".to_owned(),
            search_limit: "Depth 18".to_owned(),
            white_accuracy: Some(90.),
            black_accuracy: Some(80.),
        };
        source.set_review_summary(2, "job", &summary, 1).unwrap();
        (dir, target, source)
    }

    #[test]
    fn copies_chosen_games_with_annotations_reviews_and_positions() {
        let (_dir, mut target, source) = databases();
        let copied = target
            .copy_games_from(
                source.path(),
                Some(&[3, 2]),
                &ImportControl::default(),
                |_, _| {},
            )
            .unwrap();
        assert_eq!(copied, vec![2, 3]);
        assert_eq!(target.game_count().unwrap(), 3);
        assert_eq!(source.game_count().unwrap(), 3);
        assert!(!target.position_index_ready().unwrap());
        target
            .update_position_index(&ImportControl::default(), |_, _| {})
            .unwrap();
        let start = target.moves_from(&Chess::default()).unwrap();
        assert_eq!(start.len(), 3);
        let reviewed = target.game(2).unwrap().unwrap();
        assert_eq!(reviewed.row.white, "Carol");
        assert_eq!(reviewed.review_positions.len(), 1);
    }

    #[test]
    fn copies_after_deleted_games_still_reach_the_position_index() {
        let (_dir, mut target, source) = databases();
        crate::import_text(target.path(), "1. g3 *\n", &ImportOptions::default());
        target.delete_games(&[2]).unwrap();
        target
            .copy_games_from(
                source.path(),
                Some(&[3]),
                &ImportControl::default(),
                |_, _| {},
            )
            .unwrap();
        target
            .update_position_index(&ImportControl::default(), |_, _| {})
            .unwrap();
        let start = target.moves_from(&Chess::default()).unwrap();
        assert!(start.iter().any(|stat| stat.san == "c4"));
    }
}
