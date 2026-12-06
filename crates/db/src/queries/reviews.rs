//! Stored engine reviews: per-position evaluations, summaries and accuracy.

use rusqlite::{OptionalExtension, params};

use super::games::{ReviewPosition, ReviewSummary};
use crate::{Database, Result};

impl Database {
    /// Games with a finished engine review, oldest first.
    pub fn reviewed_game_ids(&self) -> Result<Vec<i64>> {
        let mut statement = self
            .conn
            .prepare("SELECT DISTINCT game_id FROM review_summaries ORDER BY game_id")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn review_positions(&self, game_id: i64, job_key: &str) -> Result<Vec<ReviewPosition>> {
        let mut statement = self.conn.prepare(
            "SELECT ply,fen,eval_cp,mate_distance,depth,pv FROM review_positions
             WHERE game_id=?1 AND job_key=?2 ORDER BY ply",
        )?;
        let rows = statement.query_map(params![game_id, job_key], |row| {
            Ok(ReviewPosition {
                ply: row.get::<_, i64>(0)? as u32,
                fen: row.get(1)?,
                eval_cp: row.get(2)?,
                mate_distance: row.get(3)?,
                depth: row.get::<_, i64>(4)? as u32,
                pv: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn set_review_position(
        &self,
        game_id: i64,
        job_key: &str,
        result: &ReviewPosition,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO review_positions(game_id,job_key,ply,fen,eval_cp,mate_distance,depth,pv)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(game_id,job_key,ply) DO UPDATE SET
             fen=excluded.fen,eval_cp=excluded.eval_cp,mate_distance=excluded.mate_distance,
             depth=excluded.depth,pv=excluded.pv",
            params![
                game_id,
                job_key,
                result.ply as i64,
                result.fen,
                result.eval_cp,
                result.mate_distance,
                result.depth as i64,
                result.pv
            ],
        )?;
        Ok(())
    }

    pub fn set_review_summary(
        &self,
        game_id: i64,
        job_key: &str,
        summary: &ReviewSummary,
        updated_at: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO review_summaries(game_id,job_key,engine,search_limit,
             white_accuracy,black_accuracy,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(game_id,job_key) DO UPDATE SET
             engine=excluded.engine,search_limit=excluded.search_limit,
             white_accuracy=excluded.white_accuracy,black_accuracy=excluded.black_accuracy,updated_at=excluded.updated_at",
            params![
                game_id,
                job_key,
                summary.engine,
                summary.search_limit,
                summary.white_accuracy,
                summary.black_accuracy,
                updated_at
            ],
        )?;
        Ok(())
    }

    pub(super) fn review_summary(&self, game_id: i64) -> Result<Option<ReviewSummary>> {
        Ok(self
            .conn
            .query_row(
                "SELECT job_key,engine,search_limit,white_accuracy,black_accuracy FROM review_summaries
             WHERE game_id=?1 ORDER BY updated_at DESC LIMIT 1",
                [game_id],
                |row| {
                    Ok(ReviewSummary {
                        job_key: row.get(0)?,
                        engine: row.get(1)?,
                        search_limit: row.get(2)?,
                        white_accuracy: row.get(3)?,
                        black_accuracy: row.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn set_accuracy(&self, id: i64, accuracy: f64) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET accuracy = ?2 WHERE id = ?1",
            params![id, accuracy],
        )?;
        Ok(())
    }
}
