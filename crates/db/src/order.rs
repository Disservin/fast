//! The user's own order of games in a database, set by dragging rows in the games table.
//! Games keep their file order until one is moved; a moved game gets an `ord` key that
//! sorts it between its new neighbours.

use rusqlite::{OptionalExtension, params};

use crate::{Database, Result, meta, set_meta};

/// The SQL expression games sort by in file order once any game has been moved.
pub(crate) const ORDER_KEY: &str = "COALESCE(ord, id)";

impl Database {
    /// Whether any game in this database has been moved out of its file order.
    pub(crate) fn has_custom_order(&self) -> Result<bool> {
        Ok(meta(&self.conn, "custom_order")?.is_some())
    }

    /// Moves game `id` to just before or just after game `target` in file order.
    pub fn move_game(&self, id: i64, target: i64, after: bool) -> Result<()> {
        if id == target {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        if !self.has_custom_order()? {
            set_meta(&self.conn, "custom_order", "1")?;
            self.conn.execute(
                &format!("CREATE INDEX IF NOT EXISTS games_order ON games ({ORDER_KEY}, id)"),
                [],
            )?;
        }
        for attempt in 0..2 {
            if let Some(key) = self.slot(id, target, after)? {
                self.conn
                    .execute("UPDATE games SET ord = ?1 WHERE id = ?2", params![key, id])?;
                break;
            }
            // The keys around the target are too close to split: number every game again.
            if attempt == 0 {
                self.conn.execute(
                    &format!(
                        "UPDATE games SET ord = (SELECT n FROM (SELECT id AS gid,
                            ROW_NUMBER() OVER (ORDER BY {ORDER_KEY}, id) AS n FROM games)
                            WHERE gid = games.id)"
                    ),
                    [],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// A key between the target and its neighbour on the chosen side, ignoring the game
    /// being moved. `None` when the two keys are too close to put a game between them.
    fn slot(&self, id: i64, target: i64, after: bool) -> Result<Option<f64>> {
        let Some(key): Option<f64> = self
            .conn
            .query_row(
                &format!("SELECT {ORDER_KEY} FROM games WHERE id = ?1"),
                [target],
                |row| row.get(0),
            )
            .optional()?
        else {
            return Ok(Some(f64::MAX));
        };
        let (neighbour, fallback) = if after {
            ("MIN", key + 2.)
        } else {
            ("MAX", key - 2.)
        };
        let op = if after { ">" } else { "<" };
        let other: Option<f64> = self.conn.query_row(
            &format!(
                "SELECT {neighbour}({ORDER_KEY}) FROM games
                 WHERE {ORDER_KEY} {op} ?1 AND id != ?2"
            ),
            params![key, id],
            |row| row.get(0),
        )?;
        let other = other.unwrap_or(fallback);
        let middle = (key + other) / 2.;
        Ok((middle != key && middle != other).then_some(middle))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Filter, Sort};

    /// Moving games keeps the order the user dragged them into, even after many moves
    /// into the same gap.
    #[test]
    fn moved_games_keep_their_place() {
        let mut pgn = String::new();
        for n in 1..=4 {
            pgn.push_str(&format!(
                "[White \"W{n}\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 *\n\n"
            ));
        }
        let (_dir, db) = crate::test_db(&pgn, &crate::ImportOptions::default());
        let filter = Filter {
            sort: Sort::FILE,
            ..Filter::default()
        };
        let ids = db.filtered_ids(&filter).unwrap();
        db.move_game(ids[3], ids[0], false).unwrap();
        db.move_game(ids[0], ids[2], true).unwrap();
        assert_eq!(
            db.filtered_ids(&filter).unwrap(),
            vec![ids[3], ids[1], ids[2], ids[0]]
        );
        for _ in 0..80 {
            db.move_game(ids[2], ids[1], false).unwrap();
            db.move_game(ids[1], ids[2], false).unwrap();
        }
        assert_eq!(
            db.filtered_ids(&filter).unwrap(),
            vec![ids[3], ids[1], ids[2], ids[0]]
        );
    }
}
