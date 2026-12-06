//! Game rows and full games: listing, searching and loading them.

use std::{
    fs::File,
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
};

use rusqlite::{OptionalExtension, Row, params, params_from_iter};

use super::filter::Filter;
use crate::{Database, Result};

/// One row of the games table.
#[derive(Clone, Debug, PartialEq)]
pub struct GameRow {
    pub id: i64,
    pub white: String,
    pub black: String,
    pub white_elo: Option<i64>,
    pub black_elo: Option<i64>,
    pub result: String,
    pub date: String,
    pub eco: String,
    pub event: String,
    pub round: String,
    pub source: String,
    pub plies: i64,
    pub accuracy: Option<f64>,
    pub left_rep: Option<String>,
    /// The game has comments, NAGs or variations.
    pub annotated: bool,
}

impl GameRow {
    pub fn moves_count(&self) -> i64 {
        (self.plies + 1) / 2
    }

    pub(super) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            white: row.get(1)?,
            black: row.get(2)?,
            white_elo: row.get(3)?,
            black_elo: row.get(4)?,
            result: row.get(5)?,
            date: row.get(6)?,
            eco: row.get(7)?,
            event: row.get(8)?,
            round: row.get(9)?,
            source: row.get(10)?,
            plies: row.get(11)?,
            accuracy: row.get(12)?,
            left_rep: row.get(13)?,
            annotated: row.get(14)?,
        })
    }
}

pub(super) const ROW_COLUMNS: &str = "id, white, black, white_elo, black_elo, result, date, eco, event, round, source, plies, accuracy, left_rep, annotated IS NOT NULL";

/// Row data plus the move list, for preview and opening a game.
#[derive(Clone, Debug, PartialEq)]
pub struct GameDetails {
    pub row: GameRow,
    /// Empty means the standard initial position for databases created before custom
    /// starting positions were retained.
    pub start_fen: String,
    /// Whether engine searches and PGN export use Chess960 castling rules.
    pub chess960: bool,
    pub sans: Vec<String>,
    /// The movetext with comments, variations and NAGs, without the result. Set when
    /// the game was imported with them or saved from Analyse; plain games keep `None`.
    pub annotated: Option<String>,
    pub review_summary: Option<ReviewSummary>,
    pub review_positions: Vec<ReviewPosition>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReviewSummary {
    pub job_key: String,
    pub engine: String,
    pub search_limit: String,
    pub white_accuracy: Option<f64>,
    pub black_accuracy: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewPosition {
    pub ply: u32,
    pub fen: String,
    pub eval_cp: i32,
    pub mate_distance: Option<i32>,
    pub depth: u32,
    pub pv: String,
}

impl GameDetails {
    /// A minimal PGN of the stored game.
    pub fn to_pgn(&self) -> String {
        let row = &self.row;
        let mut out = String::new();
        let mut tag = |name: &str, value: &str| {
            out.push_str(&format!("[{name} \"{}\"]\n", value.replace('"', "'")));
        };
        tag(
            "Event",
            if row.event.is_empty() {
                "?"
            } else {
                &row.event
            },
        );
        tag("Date", &row.date.replace('-', "."));
        tag(
            "Round",
            if row.round.is_empty() {
                "?"
            } else {
                &row.round
            },
        );
        tag("White", &row.white);
        tag("Black", &row.black);
        tag("Result", &row.result);
        if self.chess960 {
            tag("Variant", "Chess960");
        }
        if !self.start_fen.is_empty() {
            tag("SetUp", "1");
            tag("FEN", &self.start_fen);
        }
        if let Some(elo) = row.white_elo {
            tag("WhiteElo", &elo.to_string());
        }
        if let Some(elo) = row.black_elo {
            tag("BlackElo", &elo.to_string());
        }
        if !row.eco.is_empty() {
            tag("ECO", &row.eco);
        }
        out.push('\n');
        if let Some(movetext) = &self.annotated {
            out.push_str(movetext);
            out.push(' ');
            out.push_str(&row.result);
            out.push('\n');
            return out;
        }
        for (ply, san) in self.sans.iter().enumerate() {
            if ply % 2 == 0 {
                out.push_str(&format!("{}. ", ply / 2 + 1));
            }
            out.push_str(san);
            out.push(' ');
        }
        out.push_str(&row.result);
        out.push('\n');
        out
    }
}

impl Database {
    /// Ids matching the filter, in the filter's sort order. Cheap enough for 1M+ rows
    /// and lets the table virtualize by fetching row data only for the visible range.
    pub fn filtered_ids(&self, filter: &Filter) -> Result<Vec<i64>> {
        self.check_position_search(filter)?;
        let (clause, values) = filter.sql();
        let order = filter
            .sort
            .order_by(!clause.is_empty(), self.has_custom_order()?);
        let mut statement = self
            .conn
            .prepare(&format!("SELECT id FROM games{clause} ORDER BY {order}"))?;
        let rows = statement.query_map(params_from_iter(values.iter()), |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Player names containing `query`, for suggestions while typing a player filter.
    /// Names starting with it come first, then the names with the most games. Each name
    /// comes with its game count.
    pub fn player_names(&self, query: &str, limit: usize) -> Result<Vec<(String, u64)>> {
        let query = query.trim();
        if query.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let escaped = query
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let mut statement = self.conn.prepare(
            "SELECT name, COUNT(*) AS games FROM (
                SELECT white AS name FROM games WHERE white LIKE ?1 ESCAPE '\\'
                UNION ALL
                SELECT black FROM games WHERE black LIKE ?1 ESCAPE '\\'
             )
             GROUP BY name COLLATE NOCASE
             ORDER BY name LIKE ?2 ESCAPE '\\' DESC, games DESC, name
             LIMIT ?3",
        )?;
        let rows = statement.query_map(
            params![format!("%{escaped}%"), format!("{escaped}%"), limit as i64],
            |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as u64)),
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Finds a small set of games by player, event or opening code for global search.
    pub fn search_games(&self, query: &str, limit: usize) -> Result<Vec<GameRow>> {
        if query.trim().is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let pattern = format!(
            "%{}%",
            query
                .trim()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut statement = self.conn.prepare(&format!(
            "SELECT {ROW_COLUMNS} FROM games
             WHERE white LIKE ?1 ESCAPE '\\' OR black LIKE ?1 ESCAPE '\\'
                OR event LIKE ?1 ESCAPE '\\' OR eco LIKE ?1 ESCAPE '\\'
             ORDER BY date DESC, id DESC LIMIT ?2"
        ))?;
        Ok(statement
            .query_map(params![pattern, limit as i64], GameRow::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn rows_by_ids(&self, ids: &[i64]) -> Result<Vec<GameRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; ids.len()].join(",");
        let mut statement = self.conn.prepare(&format!(
            "SELECT {ROW_COLUMNS} FROM games WHERE id IN ({marks})"
        ))?;
        let mut found: Vec<GameRow> = statement
            .query_map(params_from_iter(ids.iter()), GameRow::from_row)?
            .collect::<rusqlite::Result<_>>()?;
        // Preserve the caller's order.
        found.sort_by_key(|row| ids.iter().position(|&id| id == row.id));
        Ok(found)
    }

    pub fn game(&self, id: i64) -> Result<Option<GameDetails>> {
        let mut found = self
            .conn
            .query_row(
                &format!(
                    "SELECT {ROW_COLUMNS}, moves, start_fen, annotated, chess960 FROM games WHERE id = ?1"
                ),
                params![id],
                |row| {
                    let moves: String = row.get(15)?;
                    let start_fen: String = row.get(16)?;
                    let annotated: Option<String> = row.get(17)?;
                    Ok(GameDetails {
                        row: GameRow::from_row(row)?,
                        start_fen,
                        chess960: row.get(18)?,
                        annotated,
                        sans: moves.split_ascii_whitespace().map(str::to_owned).collect(),
                        review_summary: None,
                        review_positions: Vec::new(),
                    })
                },
            )
            .optional()?;
        if let Some(game) = &mut found {
            game.review_summary = self.review_summary(id)?;
            if let Some(summary) = &game.review_summary {
                game.review_positions = self.review_positions(id, &summary.job_key)?;
            }
        }
        Ok(found)
    }

    /// Writes the games with these ids to `destination` as PGN, in the order given, and
    /// returns how many were written. The file appears only once it is complete, so a
    /// failed export never leaves half a file, and the database itself is never overwritten.
    pub fn export_pgn(&self, ids: &[i64], destination: &Path) -> Result<usize> {
        if destination.canonicalize().ok() == self.path().canonicalize().ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "choose a different file for the PGN export",
            )
            .into());
        }
        let mut partial = destination.as_os_str().to_owned();
        partial.push(".part");
        let partial = PathBuf::from(partial);
        let written = (|| {
            let mut out = BufWriter::new(File::create(&partial)?);
            let mut count = 0;
            for &id in ids {
                if let Some(game) = self.game(id)? {
                    writeln!(out, "{}", game.to_pgn())?;
                    count += 1;
                }
            }
            out.flush()?;
            Ok(count)
        })();
        match written {
            Ok(count) => {
                std::fs::rename(&partial, destination)?;
                Ok(count)
            }
            Err(err) => {
                let _ = std::fs::remove_file(&partial);
                Err(err)
            }
        }
    }
}
