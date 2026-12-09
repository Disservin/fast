//! The puzzle collection: Lichess puzzles, puzzle sets made from reviewed games in the
//! user's databases, every attempt and the user's puzzle rating, in one SQLite file.

use std::{io::BufRead, path::Path};

use rusqlite::{Connection, OptionalExtension, Row, params};
use trainer::{Puzzle, PuzzleRating, PuzzleSource};

use crate::{ImportControl, Result};

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS puzzles (
    id TEXT PRIMARY KEY,
    fen TEXT NOT NULL,
    moves TEXT NOT NULL,
    rating INTEGER,
    rating_dev INTEGER NOT NULL,
    popularity INTEGER NOT NULL,
    plays INTEGER NOT NULL,
    themes TEXT NOT NULL,
    openings TEXT NOT NULL,
    source INTEGER NOT NULL,
    game_url TEXT NOT NULL,
    game_db TEXT NOT NULL,
    game_id INTEGER NOT NULL,
    ply INTEGER NOT NULL,
    shuffle INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS puzzles_by_shuffle ON puzzles (source, shuffle);
CREATE TABLE IF NOT EXISTS attempts (
    id INTEGER PRIMARY KEY,
    puzzle_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    solved INTEGER NOT NULL,
    seconds INTEGER NOT NULL,
    rating_after REAL
);
CREATE INDEX IF NOT EXISTS attempts_by_puzzle ON attempts (puzzle_id);
CREATE TABLE IF NOT EXISTS cards (
    puzzle_id TEXT PRIMARY KEY,
    due_day INTEGER NOT NULL,
    card TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS only_moves (
    fen TEXT NOT NULL,
    setup TEXT NOT NULL,
    engine TEXT NOT NULL,
    -- The solution in UCI, separated by spaces; empty when there is none.
    best TEXT NOT NULL,
    PRIMARY KEY (fen, setup, engine)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS game_sets (
    database TEXT PRIMARY KEY,
    whose INTEGER NOT NULL,
    player TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
"#;

const LICHESS: i64 = 0;
const MY_GAMES: i64 = 1;
const COLUMNS: &str = "id, fen, moves, rating, rating_dev, popularity, plays, themes, openings, \
                       source, game_url, game_db, game_id, ply";

/// Which puzzles to pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PuzzleFilter {
    /// Lichess puzzles in a rating range, with any of the themes (all when empty), that the
    /// user has not tried yet.
    Lichess {
        min_rating: u32,
        max_rating: u32,
        themes: Vec<String>,
        /// Part of an opening tag, such as `Sicilian`; empty for any opening.
        opening: String,
    },
    /// Puzzles from games that were never tried, from one database's set or from all.
    Games { database: Option<String> },
    /// Puzzles from games that are due again, from one database's set or from all.
    Due {
        today: i64,
        database: Option<String>,
    },
}

/// Whose mistakes a puzzle set is made from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whose {
    /// The user's, by the player names in Settings.
    #[default]
    Mine,
    /// Both players' in every game.
    Everyone,
    /// One named player's.
    Player,
}

impl Whose {
    fn to_sql(self) -> i64 {
        match self {
            Self::Mine => 0,
            Self::Everyone => 1,
            Self::Player => 2,
        }
    }

    fn from_sql(value: i64) -> Self {
        match value {
            1 => Self::Everyone,
            2 => Self::Player,
            _ => Self::Mine,
        }
    }
}

/// Puzzles made from the reviewed games of one database, which can be made again when
/// the database or its reviews change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameSet {
    /// File name of the database in the databases folder.
    pub database: String,
    pub whose: Whose,
    /// The player's name when `whose` is `Player`.
    pub player: String,
    /// When the set was last made, in Unix seconds; 0 when never.
    pub updated_at: i64,
    pub puzzles: u64,
}

/// What making a set again changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SetChanges {
    pub added: usize,
    /// Puzzles whose answer or position changed, such as after a review with another engine.
    pub changed: usize,
    pub removed: usize,
}

/// One attempt, for the rating history.
#[derive(Clone, Debug, PartialEq)]
pub struct PuzzleAttempt {
    pub puzzle_id: String,
    /// Unix time in seconds.
    pub at: i64,
    pub solved: bool,
    pub seconds: u32,
    /// The user's rating after a rated attempt.
    pub rating_after: Option<f64>,
    pub puzzle_rating: Option<u32>,
}

/// How many puzzles the collection holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PuzzleCounts {
    pub lichess: u64,
    /// Puzzles from games, in every set.
    pub games: u64,
    pub due: u64,
    pub attempts: u64,
}

/// The puzzle collection file.
pub struct PuzzleStore {
    conn: Connection,
}

impl PuzzleStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = crate::open_sqlite(path.as_ref())?;
        conn.execute_batch(SCHEMA)?;
        // Puzzles from My games made before sets existed become a set of the user's moves.
        conn.execute(
            "INSERT OR IGNORE INTO game_sets (database, whose, player, updated_at) \
             SELECT DISTINCT game_db, 0, '', 0 FROM puzzles WHERE source = ?1",
            [MY_GAMES],
        )?;
        Ok(Self { conn })
    }

    /// Replaces the Lichess puzzles with the CSV in `reader`, keeping attempts and the rating.
    /// Cancelling keeps the previous puzzles. `progress` gets the number of puzzles read.
    pub fn import_lichess(
        &mut self,
        reader: impl BufRead,
        control: &ImportControl,
        mut progress: impl FnMut(u64),
    ) -> Result<u64> {
        let tx = self.conn.transaction()?;
        // Building the index once at the end is much faster than keeping it up to date.
        tx.execute_batch("DROP INDEX IF EXISTS puzzles_by_shuffle")?;
        tx.execute("DELETE FROM puzzles WHERE source = ?1", [LICHESS])?;
        let mut count = 0u64;
        {
            let mut insert = tx.prepare(&insert_sql("INSERT OR REPLACE"))?;
            for line in reader.lines() {
                let line = line?;
                let Some(puzzle) = Puzzle::from_lichess_csv(&line) else {
                    continue;
                };
                insert_puzzle(&mut insert, &puzzle)?;
                count += 1;
                if count.is_multiple_of(20_000) {
                    if control.is_cancelled() {
                        return Err(crate::DbError::Io(std::io::Error::other("Cancelled")));
                    }
                    progress(count);
                }
            }
        }
        tx.execute_batch(
            "CREATE INDEX IF NOT EXISTS puzzles_by_shuffle ON puzzles (source, shuffle)",
        )?;
        set_meta(&tx, "lichess_imported_at", &unix_now().to_string())?;
        tx.commit()?;
        progress(count);
        Ok(count)
    }

    /// Removes every Lichess puzzle and gives the space back.
    pub fn clear_lichess(&self) -> Result<()> {
        self.conn
            .execute("DELETE FROM puzzles WHERE source = ?1", [LICHESS])?;
        self.conn
            .execute("DELETE FROM meta WHERE key = 'lichess_imported_at'", [])?;
        self.conn.execute_batch("VACUUM")?;
        Ok(())
    }

    /// When the Lichess puzzles were imported, in Unix seconds.
    pub fn lichess_imported_at(&self) -> Result<Option<i64>> {
        Ok(get_meta(&self.conn, "lichess_imported_at")?.and_then(|text| text.parse().ok()))
    }

    /// The puzzle sets made from databases, by database file name.
    pub fn game_sets(&self) -> Result<Vec<GameSet>> {
        let mut statement = self.conn.prepare(
            "SELECT s.database, s.whose, s.player, s.updated_at, \
             (SELECT count(*) FROM puzzles p WHERE p.source = ?1 AND p.game_db = s.database) \
             FROM game_sets s ORDER BY s.database",
        )?;
        let rows = statement.query_map([MY_GAMES], |row| {
            Ok(GameSet {
                database: row.get(0)?,
                whose: Whose::from_sql(row.get(1)?),
                player: row.get(2)?,
                updated_at: row.get(3)?,
                puzzles: row.get::<_, i64>(4)?.max(0) as u64,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The set made from `database`, if there is one.
    pub fn game_set(&self, database: &str) -> Result<Option<GameSet>> {
        Ok(self
            .game_sets()?
            .into_iter()
            .find(|set| set.database == database))
    }

    /// Makes the set for `set.database` hold exactly `puzzles`: new ones are added, ones
    /// whose position or answer changed are updated and keep their attempts and repetition,
    /// and ones no longer found are removed.
    pub fn replace_game_set(&mut self, set: &GameSet, puzzles: &[Puzzle]) -> Result<SetChanges> {
        let tx = self.conn.transaction()?;
        let mut changes = SetChanges::default();
        let old: std::collections::HashMap<String, (String, String)> = {
            let mut statement = tx
                .prepare("SELECT id, fen, moves FROM puzzles WHERE source = ?1 AND game_db = ?2")?;
            let rows = statement.query_map(params![MY_GAMES, set.database], |row| {
                Ok((row.get(0)?, (row.get(1)?, row.get(2)?)))
            })?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        {
            let mut insert = tx.prepare(&insert_sql("INSERT OR REPLACE"))?;
            for puzzle in puzzles {
                match old.get(&puzzle.id) {
                    None => changes.added += insert_puzzle(&mut insert, puzzle)?,
                    Some((fen, moves))
                        if *fen != puzzle.fen || *moves != puzzle.moves.join(" ") =>
                    {
                        changes.changed += insert_puzzle(&mut insert, puzzle)?;
                    }
                    Some(_) => {}
                }
            }
        }
        let kept: std::collections::HashSet<&str> =
            puzzles.iter().map(|puzzle| puzzle.id.as_str()).collect();
        for id in old.keys().filter(|id| !kept.contains(id.as_str())) {
            tx.execute("DELETE FROM puzzles WHERE id = ?1", [id])?;
            tx.execute("DELETE FROM cards WHERE puzzle_id = ?1", [id])?;
            changes.removed += 1;
        }
        tx.execute(
            "INSERT OR REPLACE INTO game_sets (database, whose, player, updated_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![set.database, set.whose.to_sql(), set.player, unix_now()],
        )?;
        tx.commit()?;
        Ok(changes)
    }

    /// A saved verdict of whether the position after `setup` from `fen` has one clearly
    /// best move, by the engine `engine`: `None` when never checked, `Some(None)` when it has
    /// no single best move, and `Some(Some(solution))` with the solution's UCI moves,
    /// separated by spaces, when it has.
    pub fn only_move(
        &self,
        fen: &str,
        setup: &str,
        engine: &str,
    ) -> Result<Option<Option<String>>> {
        let best: Option<String> = self
            .conn
            .query_row(
                "SELECT best FROM only_moves WHERE fen = ?1 AND setup = ?2 AND engine = ?3",
                params![fen, setup, engine],
                |row| row.get(0),
            )
            .optional()?;
        Ok(best.map(|best| (!best.is_empty()).then_some(best)))
    }

    /// Saves the verdict of `only_move`, so making a set again does not search it again.
    pub fn set_only_move(
        &self,
        fen: &str,
        setup: &str,
        engine: &str,
        best: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO only_moves (fen, setup, engine, best) VALUES (?1, ?2, ?3, ?4)",
            params![fen, setup, engine, best.unwrap_or("")],
        )?;
        Ok(())
    }

    /// Removes the set made from `database` and its puzzles. Attempts stay in the history.
    pub fn remove_game_set(&mut self, database: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM cards WHERE puzzle_id IN \
             (SELECT id FROM puzzles WHERE source = ?1 AND game_db = ?2)",
            params![MY_GAMES, database],
        )?;
        tx.execute(
            "DELETE FROM puzzles WHERE source = ?1 AND game_db = ?2",
            params![MY_GAMES, database],
        )?;
        tx.execute("DELETE FROM game_sets WHERE database = ?1", [database])?;
        tx.commit()?;
        Ok(())
    }

    /// Up to `limit` puzzles for `filter`, starting at `seed` in the shuffled order so each
    /// session gets different puzzles. Walking the shuffled order and stopping at `limit`
    /// matches is fast for any filter that matches a fair share of the puzzles; sorting a
    /// rating band instead would read hundreds of thousands of rows each time.
    pub fn next(&self, filter: &PuzzleFilter, seed: u32, limit: usize) -> Result<Vec<Puzzle>> {
        let untried = "NOT EXISTS (SELECT 1 FROM attempts a WHERE a.puzzle_id = puzzles.id)";
        let (mut sql, mut args): (String, Vec<rusqlite::types::Value>) = match filter {
            PuzzleFilter::Lichess {
                min_rating,
                max_rating,
                themes,
                opening,
            } => {
                let mut sql = format!(
                    "SELECT {COLUMNS} FROM puzzles INDEXED BY puzzles_by_shuffle \
                     WHERE source = {LICHESS} \
                     AND rating BETWEEN ?1 AND ?2 AND {untried}"
                );
                let mut args = vec![(*min_rating as i64).into(), (*max_rating as i64).into()];
                if !themes.is_empty() {
                    let any: Vec<String> = themes
                        .iter()
                        .map(|theme| {
                            args.push(format!(" {theme} ").into());
                            format!("instr(themes, ?{}) > 0", args.len())
                        })
                        .collect();
                    sql += &format!(" AND ({})", any.join(" OR "));
                }
                if !opening.trim().is_empty() {
                    args.push(format!("%{}%", opening.trim().replace(' ', "_")).into());
                    sql += &format!(" AND openings LIKE ?{}", args.len());
                }
                (sql, args)
            }
            PuzzleFilter::Games { database } => {
                let mut sql = format!(
                    "SELECT {COLUMNS} FROM puzzles INDEXED BY puzzles_by_shuffle \
                     WHERE source = {MY_GAMES} AND {untried}"
                );
                let mut args = Vec::new();
                if let Some(database) = database {
                    args.push(database.clone().into());
                    sql += " AND game_db = ?1";
                }
                (sql, args)
            }
            PuzzleFilter::Due { today, database } => {
                let sql = format!(
                    "SELECT {COLUMNS} FROM puzzles JOIN cards ON cards.puzzle_id = puzzles.id \
                     WHERE source = {MY_GAMES} AND cards.due_day <= ?1 \
                     AND (?2 IS NULL OR game_db = ?2) ORDER BY cards.due_day, ply \
                     LIMIT {limit}"
                );
                return self.query_puzzles(&sql, &[(*today).into(), database.clone().into()]);
            }
        };
        args.push((seed as i64).into());
        let seed_arg = args.len();
        let mut found = self.query_puzzles(
            &format!("{sql} AND shuffle >= ?{seed_arg} ORDER BY shuffle LIMIT {limit}"),
            &args,
        )?;
        if found.len() < limit {
            // Wrap around to the start of the shuffled order.
            sql += &format!(
                " AND shuffle < ?{seed_arg} ORDER BY shuffle LIMIT {}",
                limit - found.len()
            );
            found.extend(self.query_puzzles(&sql, &args)?);
        }
        Ok(found)
    }

    fn query_puzzles(&self, sql: &str, args: &[rusqlite::types::Value]) -> Result<Vec<Puzzle>> {
        let mut statement = self.conn.prepare(sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(args), read_puzzle)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// One puzzle by id.
    pub fn puzzle(&self, id: &str) -> Result<Option<Puzzle>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM puzzles WHERE id = ?1"),
                [id],
                read_puzzle,
            )
            .optional()?)
    }

    /// Saves an attempt, and the new rating when it was rated.
    pub fn record_attempt(
        &mut self,
        puzzle_id: &str,
        solved: bool,
        seconds: u32,
        rating: Option<PuzzleRating>,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO attempts (puzzle_id, at, solved, seconds, rating_after) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                puzzle_id,
                unix_now(),
                solved,
                seconds,
                rating.map(|r| r.rating)
            ],
        )?;
        if let Some(rating) = rating {
            set_meta(
                &tx,
                "rating",
                &format!(
                    "{} {} {}",
                    rating.rating, rating.deviation, rating.volatility
                ),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The user's puzzle rating; a new player's when there is none yet.
    pub fn rating(&self) -> Result<PuzzleRating> {
        let parsed = get_meta(&self.conn, "rating")?.and_then(|text| {
            let mut parts = text.split(' ').map(|part| part.parse::<f64>().ok());
            Some(PuzzleRating {
                rating: parts.next()??,
                deviation: parts.next()??,
                volatility: parts.next()??,
            })
        });
        Ok(parsed.unwrap_or_default())
    }

    /// The latest attempts, newest first.
    pub fn history(&self, limit: usize) -> Result<Vec<PuzzleAttempt>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT a.puzzle_id, a.at, a.solved, a.seconds, a.rating_after, p.rating \
             FROM attempts a LEFT JOIN puzzles p ON p.id = a.puzzle_id \
             ORDER BY a.id DESC LIMIT {limit}"
        ))?;
        let rows = statement.query_map([], |row| {
            Ok(PuzzleAttempt {
                puzzle_id: row.get(0)?,
                at: row.get(1)?,
                solved: row.get(2)?,
                seconds: row.get(3)?,
                rating_after: row.get(4)?,
                puzzle_rating: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The repetition card of a puzzle from the user's games, as JSON.
    pub fn card(&self, puzzle_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT card FROM cards WHERE puzzle_id = ?1",
                [puzzle_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Saves the repetition card of a puzzle from the user's games.
    pub fn set_card(&self, puzzle_id: &str, due_day: i64, card_json: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO cards (puzzle_id, due_day, card) VALUES (?1, ?2, ?3)",
            params![puzzle_id, due_day, card_json],
        )?;
        Ok(())
    }

    /// How many puzzles there are of each kind, and how many are due today.
    pub fn counts(&self, today: i64) -> Result<PuzzleCounts> {
        let count = |sql: &str, args: &[i64]| -> Result<u64> {
            let value: i64 = self
                .conn
                .query_row(sql, rusqlite::params_from_iter(args), |row| row.get(0))?;
            Ok(value.max(0) as u64)
        };
        Ok(PuzzleCounts {
            lichess: count("SELECT count(*) FROM puzzles WHERE source = ?1", &[LICHESS])?,
            games: count(
                "SELECT count(*) FROM puzzles WHERE source = ?1",
                &[MY_GAMES],
            )?,
            due: count("SELECT count(*) FROM cards WHERE due_day <= ?1", &[today])?,
            attempts: count("SELECT count(*) FROM attempts", &[])?,
        })
    }
}

fn insert_sql(verb: &str) -> String {
    format!(
        "{verb} INTO puzzles ({COLUMNS}, shuffle) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)"
    )
}

fn insert_puzzle(insert: &mut rusqlite::Statement<'_>, puzzle: &Puzzle) -> Result<usize> {
    let (source, game_url, game_db, game_id, ply) = match &puzzle.source {
        PuzzleSource::Lichess { game_url } => (LICHESS, game_url.as_str(), "", 0, 0),
        PuzzleSource::MyGame {
            database,
            game_id,
            ply,
        } => (MY_GAMES, "", database.as_str(), *game_id, *ply),
    };
    Ok(insert.execute(params![
        puzzle.id,
        puzzle.fen,
        puzzle.moves.join(" "),
        puzzle.rating,
        puzzle.rating_dev,
        puzzle.popularity,
        puzzle.plays,
        // Spaces at both ends let a theme be found with `instr(themes, ' fork ')`.
        format!(" {} ", puzzle.themes.join(" ")),
        puzzle.openings.join(" "),
        source,
        game_url,
        game_db,
        game_id,
        ply,
        shuffle(&puzzle.id),
    ])?)
}

fn read_puzzle(row: &Row<'_>) -> rusqlite::Result<Puzzle> {
    let split =
        |text: String| -> Vec<String> { text.split_whitespace().map(str::to_owned).collect() };
    let source: i64 = row.get(9)?;
    Ok(Puzzle {
        id: row.get(0)?,
        fen: row.get(1)?,
        moves: split(row.get(2)?),
        rating: row.get(3)?,
        rating_dev: row.get(4)?,
        popularity: row.get(5)?,
        plays: row.get(6)?,
        themes: split(row.get(7)?),
        openings: split(row.get(8)?),
        source: if source == MY_GAMES {
            PuzzleSource::MyGame {
                database: row.get(11)?,
                game_id: row.get(12)?,
                ply: row.get(13)?,
            }
        } else {
            PuzzleSource::Lichess {
                game_url: row.get(10)?,
            }
        },
    })
}

/// A well-spread number from the id (FNV-1a), so puzzles of one rating are not picked in
/// file order.
fn shuffle(id: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in id.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

fn get_meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?)
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
        params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags
00008,r6k/pp2r2p/4Rp1Q/3p4/8/1N1P2R1/PqP2bPP/7K b - - 0 24,f2g3 e6e7 b2b1 b3c1 b1c1 h6c1,1913,75,94,6230,crushing hangingPiece long middlegame,https://lichess.org/787zsVup/black#47,
0000D,5rk1/1p3ppp/pq3b2/8/8/1P1Q1N2/P4PPP/3R2K1 w - - 2 27,d3d6 f8d8 d6d8 f6d8,1500,74,96,40000,advantage endgame short,https://lichess.org/F8M8OS71#53,
0009B,r2qr1k1/b1p2ppp/pp4n1/P1P1p3/4P1n1/B2P2Pb/3NBP1P/RN1QR1K1 b - - 1 16,b6c5 e2g4 h3g4 d1g4,1100,76,91,500,advantage middlegame short,https://lichess.org/4MWQCxQ6/black#32,Kings_Pawn_Game Kings_Pawn_Game_Leonardis_Variation
broken line
";

    fn store() -> (tempfile::TempDir, PuzzleStore) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = PuzzleStore::open(dir.path().join("puzzles.sqlite")).unwrap();
        let count = store
            .import_lichess(CSV.as_bytes(), &ImportControl::default(), |_| {})
            .unwrap();
        assert_eq!(count, 3);
        (dir, store)
    }

    fn lichess(min: u32, max: u32, themes: &[&str], opening: &str) -> PuzzleFilter {
        PuzzleFilter::Lichess {
            min_rating: min,
            max_rating: max,
            themes: themes.iter().map(|t| t.to_string()).collect(),
            opening: opening.to_owned(),
        }
    }

    fn ids(puzzles: Vec<Puzzle>) -> Vec<String> {
        let mut ids: Vec<String> = puzzles.into_iter().map(|p| p.id).collect();
        ids.sort();
        ids
    }

    #[test]
    fn filters_by_rating_theme_and_opening() {
        let (_dir, store) = store();
        assert_eq!(
            ids(store.next(&lichess(0, 3000, &[], ""), 0, 10).unwrap()).len(),
            3
        );
        assert_eq!(
            ids(store.next(&lichess(1400, 2000, &[], ""), 0, 10).unwrap()),
            ["00008", "0000D"]
        );
        assert_eq!(
            ids(store
                .next(&lichess(0, 3000, &["endgame", "hangingPiece"], ""), 7, 10)
                .unwrap()),
            ["00008", "0000D"]
        );
        assert_eq!(
            ids(store.next(&lichess(0, 3000, &["end"], ""), 0, 10).unwrap()),
            Vec::<String>::new()
        );
        assert_eq!(
            ids(store
                .next(&lichess(0, 3000, &[], "Kings Pawn"), 0, 10)
                .unwrap()),
            ["0009B"]
        );
        // Any seed still finds every puzzle by wrapping around.
        assert_eq!(
            store
                .next(&lichess(0, 3000, &[], ""), u32::MAX, 10)
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn tried_puzzles_are_skipped_and_reimport_keeps_attempts() {
        let (_dir, mut store) = store();
        let rating = PuzzleRating::default().after(1500.0, 74.0, true);
        store
            .record_attempt("0000D", true, 12, Some(rating))
            .unwrap();
        assert_eq!(store.rating().unwrap(), rating);
        assert_eq!(
            store.next(&lichess(0, 3000, &[], ""), 0, 10).unwrap().len(),
            2
        );
        store
            .import_lichess(CSV.as_bytes(), &ImportControl::default(), |_| {})
            .unwrap();
        let history = store.history(10).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].puzzle_rating, Some(1500));
        assert_eq!(store.counts(0).unwrap().lichess, 3);
    }

    #[test]
    fn cancelling_an_import_keeps_the_old_puzzles() {
        let (_dir, mut store) = store();
        let big: String = (0..25_000)
            .map(|i| {
                CSV.lines()
                    .nth(2)
                    .unwrap()
                    .replacen("0000D", &format!("x{i}"), 1)
                    + "\n"
            })
            .collect();
        let control = ImportControl::default();
        control.cancel();
        assert!(
            store
                .import_lichess(big.as_bytes(), &control, |_| {})
                .is_err()
        );
        assert_eq!(store.counts(0).unwrap().lichess, 3);
    }

    /// Import speed and puzzle picking at the size of the Lichess file. Run with
    /// `cargo test -p db --release -- --ignored puzzle_scale --nocapture`.
    #[test]
    #[ignore]
    fn puzzle_scale() {
        const ROWS: u32 = 5_000_000;
        let themes = [
            "fork middlegame short",
            "mate mateIn2 endgame",
            "pin advantage long",
        ];
        let csv: String = (0..ROWS)
            .map(|i| {
                format!(
                    "p{i},5rk1/1p3ppp/pq3b2/8/8/1P1Q1N2/P4PPP/3R2K1 w - - 2 27,d3d6 f8d8 d6d8 f6d8,{},74,96,400,{},,Sicilian_Defense\n",
                    600 + (i * 7919) % 2400,
                    themes[i as usize % themes.len()],
                )
            })
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("puzzles.sqlite");
        let mut store = PuzzleStore::open(&path).unwrap();
        let started = std::time::Instant::now();
        store
            .import_lichess(csv.as_bytes(), &ImportControl::default(), |_| {})
            .unwrap();
        eprintln!("import: {:?}", started.elapsed());
        eprintln!(
            "size: {} MB",
            std::fs::metadata(&path).unwrap().len() / 1_000_000
        );
        for filter in [
            lichess(1500, 1800, &[], ""),
            lichess(1500, 1800, &["mateIn2"], ""),
            lichess(1500, 1800, &["fork", "pin"], "Sicilian"),
        ] {
            let started = std::time::Instant::now();
            assert_eq!(store.next(&filter, 123_456_789, 20).unwrap().len(), 20);
            eprintln!("{filter:?}: {:?}", started.elapsed());
        }
    }

    /// A puzzle from game `game` of `database`, built on a Lichess puzzle's position.
    fn game_puzzle(store: &PuzzleStore, database: &str, game: i64) -> Puzzle {
        Puzzle {
            id: format!("g:{database}:{game}:21"),
            rating: None,
            source: PuzzleSource::MyGame {
                database: database.into(),
                game_id: game,
                ply: 21,
            },
            ..store.puzzle("0000D").unwrap().unwrap()
        }
    }

    fn set(database: &str) -> GameSet {
        GameSet {
            database: database.into(),
            whose: Whose::Everyone,
            ..GameSet::default()
        }
    }

    #[test]
    fn game_puzzles_come_back_when_due() {
        let (_dir, mut store) = store();
        let puzzle = game_puzzle(&store, "my_games.sqlite", 4);
        let other = game_puzzle(&store, "masters.sqlite", 1);
        store
            .replace_game_set(&set("my_games.sqlite"), std::slice::from_ref(&puzzle))
            .unwrap();
        store
            .replace_game_set(&set("masters.sqlite"), std::slice::from_ref(&other))
            .unwrap();
        let mine = Some("my_games.sqlite".to_owned());
        assert_eq!(
            store
                .next(
                    &PuzzleFilter::Games {
                        database: mine.clone()
                    },
                    0,
                    10
                )
                .unwrap(),
            std::slice::from_ref(&puzzle)
        );
        assert_eq!(
            store
                .next(&PuzzleFilter::Games { database: None }, 0, 10)
                .unwrap()
                .len(),
            2
        );
        store.set_card(&puzzle.id, 5, "{}").unwrap();
        let due = |today, database: &Option<String>| {
            store
                .next(
                    &PuzzleFilter::Due {
                        today,
                        database: database.clone(),
                    },
                    0,
                    10,
                )
                .unwrap()
                .len()
        };
        assert_eq!(due(4, &None), 0);
        assert_eq!(due(5, &None), 1);
        assert_eq!(due(5, &Some("masters.sqlite".into())), 0);
        store.clear_lichess().unwrap();
        assert_eq!(
            store.counts(5).unwrap(),
            PuzzleCounts {
                lichess: 0,
                games: 2,
                due: 1,
                attempts: 0
            }
        );
    }

    #[test]
    fn making_a_set_again_adds_updates_and_removes() {
        let (_dir, mut store) = store();
        let first = game_puzzle(&store, "db.sqlite", 1);
        let second = game_puzzle(&store, "db.sqlite", 2);
        let made = store
            .replace_game_set(&set("db.sqlite"), &[first.clone(), second.clone()])
            .unwrap();
        assert_eq!(made.added, 2);
        store.set_card(&first.id, 5, "{}").unwrap();
        store.set_card(&second.id, 5, "{}").unwrap();
        // Another engine finds a different answer to the first; the second game is gone
        // and a third was added.
        let changed = Puzzle {
            moves: vec!["d3d6".into(), "f8e8".into()],
            ..first.clone()
        };
        let third = game_puzzle(&store, "db.sqlite", 3);
        let again = store
            .replace_game_set(&set("db.sqlite"), &[changed.clone(), third])
            .unwrap();
        assert_eq!(
            again,
            SetChanges {
                added: 1,
                changed: 1,
                removed: 1
            }
        );
        assert_eq!(store.puzzle(&first.id).unwrap(), Some(changed));
        assert!(store.card(&first.id).unwrap().is_some());
        assert!(store.card(&second.id).unwrap().is_none());
        let sets = store.game_sets().unwrap();
        assert_eq!(sets.len(), 1);
        assert_eq!(sets[0].puzzles, 2);
        assert_eq!(sets[0].whose, Whose::Everyone);
        assert!(sets[0].updated_at > 0);
        store.remove_game_set("db.sqlite").unwrap();
        assert!(store.game_sets().unwrap().is_empty());
        assert_eq!(store.counts(5).unwrap().games, 0);
        assert_eq!(store.counts(5).unwrap().due, 0);
    }
}
