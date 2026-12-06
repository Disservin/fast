//! The position index behind Explorer and position search: for each position of each
//! game, the game and the move played from it. Moves are stored as small codes rather
//! than SAN text, and a position that repeats within a game is stored once.
//!
//! The index can lag behind the games: `position_index_through` in `meta` is the last
//! game id indexed, and [`Database::update_position_index`] adds the rest. Files from
//! before this format keep their old `positions` table until the new index is complete.

use chess_core::{
    Chess, GameTree, Move, Position, position_hash,
    shakmaty::san::{San, SanPlus},
};
use rusqlite::{Connection, Statement, TransactionBehavior, params};

use crate::{Database, ImportControl, Result};

/// The file format version stored in `PRAGMA user_version`. Version 1 introduced the
/// compact `position_index` table.
pub(crate) const FORMAT_VERSION: i64 = 1;

/// The `meta` key holding the last game id in the position index.
const THROUGH_KEY: &str = "position_index_through";

/// Games replayed and written per transaction while updating the index, about four
/// million rows. Large batches matter: rows sorted across a whole batch go into the index
/// almost as appends, and an index built in a few large steps is written far less often.
const UPDATE_BATCH_GAMES: usize = 50_000;

/// Rows written by one statement: one statement step per row costs more than the row.
const ROWS_PER_INSERT: usize = 64;

/// A move as a number: from square, to square (the rook's square for castling) and
/// promotion piece. Decoded with [`move_san`] against the position it was played in.
pub(crate) fn move_code(mv: Move) -> u16 {
    let from = mv.from().unwrap_or(mv.to()).to_u32();
    let promotion = mv.promotion().map_or(0, u32::from);
    (from | mv.to().to_u32() << 6 | promotion << 12) as u16
}

/// The SAN, with check marks, of the legal move in `pos` that has this code.
pub(crate) fn move_san(pos: &Chess, code: u16) -> Option<String> {
    pos.legal_moves()
        .into_iter()
        .find(|mv| move_code(*mv) == code)
        .map(|mv| SanPlus::from_move(pos.clone(), mv).to_string())
}

/// One row of the position index, held until its batch is written.
pub(crate) struct PositionRow {
    pub(crate) hash: i64,
    pub(crate) game_id: i64,
    /// Only for ordering: the first time a position occurs in a game is the one kept.
    pub(crate) ply: u32,
    pub(crate) next_move: Option<u16>,
}

/// Writes rows in key order, so neighbouring rows share index pages, and clears `rows`.
pub(crate) fn insert_rows(conn: &Connection, rows: &mut Vec<PositionRow>) -> Result<()> {
    rows.sort_unstable_by_key(|row| (row.hash, row.game_id, row.ply));
    let (chunks, rest) = rows.as_chunks::<ROWS_PER_INSERT>();
    let mut insert = conn.prepare_cached(&insert_sql(ROWS_PER_INSERT))?;
    for chunk in chunks {
        bind_rows(&mut insert, chunk)?;
        insert.raw_execute()?;
    }
    if !rest.is_empty() {
        let mut insert = conn.prepare(&insert_sql(rest.len()))?;
        bind_rows(&mut insert, rest)?;
        insert.raw_execute()?;
    }
    rows.clear();
    Ok(())
}

/// An insert of `rows` index rows.
fn insert_sql(rows: usize) -> String {
    let mut sql =
        String::from("INSERT OR IGNORE INTO position_index (hash, game_id, next_move) VALUES ");
    for row in 0..rows {
        if row > 0 {
            sql.push(',');
        }
        sql.push_str("(?,?,?)");
    }
    sql
}

/// Binds `rows` to an insert from `insert_sql`.
fn bind_rows(insert: &mut Statement<'_>, rows: &[PositionRow]) -> Result<()> {
    for (index, row) in rows.iter().enumerate() {
        let at = index * 3;
        insert.raw_bind_parameter(at + 1, row.hash)?;
        insert.raw_bind_parameter(at + 2, row.game_id)?;
        insert.raw_bind_parameter(at + 3, row.next_move)?;
    }
    Ok(())
}

/// The start position of a game stored with `start_fen` (empty for the normal start).
fn start_position(start_fen: &str) -> Option<Chess> {
    if start_fen.is_empty() {
        return Some(Chess::default());
    }
    GameTree::from_fen(start_fen)
        .ok()
        .map(|tree| tree.node(GameTree::ROOT).pos.clone())
}

/// The index rows of a game stored as space-separated SAN `moves`: every position up
/// to the first move that cannot be played, each with the move played from it.
pub(crate) fn line_rows(game_id: i64, start_fen: &str, moves: &str) -> Vec<PositionRow> {
    let Some(mut pos) = start_position(start_fen) else {
        return Vec::new();
    };
    let mut rows = Vec::with_capacity(moves.len() / 4 + 1);
    let mut ply = 0;
    for san in moves.split_ascii_whitespace() {
        let Some(mv) = san
            .parse::<San>()
            .ok()
            .and_then(|san| san.to_move(&pos).ok())
        else {
            break;
        };
        rows.push(PositionRow {
            hash: position_hash(&pos) as i64,
            game_id,
            ply,
            next_move: Some(move_code(mv)),
        });
        pos.play_unchecked(mv);
        ply += 1;
    }
    rows.push(PositionRow {
        hash: position_hash(&pos) as i64,
        game_id,
        ply,
        next_move: None,
    });
    rows
}

/// Replays `games` (id, start FEN, moves) on several threads into index rows.
fn replay(games: &[(i64, String, String)]) -> Vec<PositionRow> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let chunk = games.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let handles: Vec<_> = games
            .chunks(chunk)
            .map(|games| {
                scope.spawn(move || {
                    games
                        .iter()
                        .flat_map(|(id, fen, moves)| line_rows(*id, fen, moves))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("replaying games panicked"))
            .collect()
    })
}

/// Brings a file to the current format when it is opened. An older file gets an empty
/// new index, which [`Database::update_position_index`] then fills.
pub(crate) fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version >= FORMAT_VERSION {
        return Ok(());
    }
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let migrated = (|| {
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < FORMAT_VERSION {
            crate::set_meta(conn, THROUGH_KEY, "0")?;
            conn.execute_batch(&format!("PRAGMA user_version = {FORMAT_VERSION}"))?;
        }
        Ok(())
    })();
    conn.execute_batch(if migrated.is_ok() {
        "COMMIT"
    } else {
        "ROLLBACK"
    })?;
    migrated
}

/// The last game id in the position index.
pub(crate) fn through(conn: &Connection) -> Result<i64> {
    Ok(crate::meta(conn, THROUGH_KEY)?
        .and_then(|value| value.parse().ok())
        .unwrap_or(0))
}

/// Records that every game up to `id` is in the position index.
pub(crate) fn set_through(conn: &Connection, id: i64) -> Result<()> {
    crate::set_meta(conn, THROUGH_KEY, &id.to_string())
}

impl Database {
    /// Whether every game is in the position index, so Explorer and position search see
    /// them all.
    pub fn position_index_ready(&self) -> Result<bool> {
        let pending: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM games WHERE id > ?1)",
            params![through(&self.conn)?],
            |row| row.get(0),
        )?;
        Ok(!pending)
    }

    /// Adds the games not yet in the position index, oldest first. Each batch is its own
    /// transaction, so the work survives a cancel or a crash and resumes where it
    /// stopped. Reports games done and the total. Returns false when cancelled.
    pub fn update_position_index(
        &mut self,
        control: &ImportControl,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<bool> {
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM games WHERE id > ?1",
            params![through(&self.conn)?],
            |row| row.get(0),
        )?;
        let total = total as u64;
        let mut done = 0u64;
        let mut rows = Vec::new();
        progress(0, total);
        loop {
            if control.is_cancelled() {
                return Ok(false);
            }
            // Immediate, so another writer makes this wait instead of failing.
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let games = {
                let mut select = tx.prepare_cached(
                    "SELECT id, start_fen, moves FROM games WHERE id > ?1 ORDER BY id LIMIT ?2",
                )?;
                select
                    .query_map(params![through(&tx)?, UPDATE_BATCH_GAMES as i64], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                    })?
                    .collect::<rusqlite::Result<Vec<(i64, String, String)>>>()?
            };
            let Some(&(last, _, _)) = games.last() else {
                // Complete: the old format's table is no longer needed.
                tx.execute_batch("DROP TABLE IF EXISTS positions")?;
                tx.commit()?;
                progress(total, total);
                return Ok(true);
            };
            rows.extend(replay(&games));
            insert_rows(&tx, &mut rows)?;
            set_through(&tx, last)?;
            tx.commit()?;
            done = (done + games.len() as u64).min(total);
            progress(done, total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImportOptions;

    #[test]
    fn move_codes_round_trip_through_san() {
        let mut pos = Chess::default();
        for san in ["e4", "e5", "Nf3", "Nc6", "Bc4", "Bc5", "O-O"] {
            let mv = san.parse::<San>().unwrap().to_move(&pos).unwrap();
            assert_eq!(move_san(&pos, move_code(mv)).as_deref(), Some(san));
            pos.play_unchecked(mv);
        }
        let promotion = GameTree::from_fen("8/P6k/8/8/8/8/8/K7 w - - 0 1").unwrap();
        let pos = promotion.node(GameTree::ROOT).pos.clone();
        let queen = "a8=Q".parse::<San>().unwrap().to_move(&pos).unwrap();
        let knight = "a8=N".parse::<San>().unwrap().to_move(&pos).unwrap();
        assert_ne!(move_code(queen), move_code(knight));
        assert_eq!(move_san(&pos, move_code(knight)).as_deref(), Some("a8=N"));
    }

    #[test]
    fn an_old_file_is_rebuilt_and_resumes_after_a_cancel() {
        let (dir, db) = crate::test_db(
            "1. e4 e5 2. Nf3 *\n\n1. d4 d5 *\n\n1. e4 c5 *\n",
            &ImportOptions::default(),
        );
        // Make it look like a file from before the new index.
        db.conn
            .execute_batch(
                "DELETE FROM position_index; PRAGMA user_version = 0;
                 CREATE TABLE positions (hash INTEGER, game_id INTEGER, ply INTEGER, next_san TEXT);",
            )
            .unwrap();
        drop(db);
        let mut db = Database::open(dir.path().join("games.sqlite")).unwrap();
        assert!(!db.position_index_ready().unwrap());
        let control = ImportControl::default();
        control.cancel();
        assert!(!db.update_position_index(&control, |_, _| {}).unwrap());
        let mut seen = Vec::new();
        assert!(
            db.update_position_index(&ImportControl::default(), |done, total| seen
                .push((done, total)))
                .unwrap()
        );
        assert_eq!(seen.last(), Some(&(3, 3)));
        assert!(db.position_index_ready().unwrap());
        let start = db.moves_from(&Chess::default()).unwrap();
        assert_eq!((start[0].san.as_str(), start[0].games), ("e4", 2));
        let old_table: bool = db
            .conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'positions')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!old_table);
    }

    #[test]
    fn a_repeated_position_counts_once_per_game() {
        let (_dir, db) =
            crate::test_db("1. Nf3 Nf6 2. Ng1 Ng8 3. e4 *\n", &ImportOptions::default());
        let start = db.moves_from(&Chess::default()).unwrap();
        assert_eq!((start[0].san.as_str(), start[0].games), ("Nf3", 1));
    }
}
