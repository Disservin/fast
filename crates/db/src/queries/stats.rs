//! Figures over a filtered set and the moves played from a position.

use rusqlite::{OptionalExtension, Row, ToSql, params, params_from_iter};

use chess_core::Chess;

use super::filter::{Filter, marks};
use crate::{Database, DbError, Result};

/// A game for repertoire analysis: id, moves, whether the player had White, their score.
pub type PlayerLine = (i64, Vec<String>, bool, f32);

/// Aggregate of a move played from a position.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveStat {
    pub san: String,
    pub games: u64,
    pub white_wins: u64,
    pub draws: u64,
    pub black_wins: u64,
    /// The players' average rating over the games where both ratings are known.
    pub avg_elo: Option<u32>,
}

impl MoveStat {
    /// Score percentage for the given side.
    pub fn score_percent(&self, for_white: bool) -> f32 {
        let wins = if for_white {
            self.white_wins
        } else {
            self.black_wins
        };
        (wins as f32 + self.draws as f32 / 2.0) * 100.0 / self.games.max(1) as f32
    }
}

/// Headline numbers for a filtered set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilterStats {
    pub games: u64,
    /// Score for the filtered player, or for White if no player is set.
    pub score_percent: f32,
    /// Most frequent deviation (`left_rep` value) and its count.
    pub top_leak: Option<(String, u64)>,
}

impl Database {
    pub fn stats(&self, filter: &Filter) -> Result<FilterStats> {
        self.check_position_search(filter)?;
        let (clause, values) = filter.sql();
        let names = filter.player_names();
        // Score from the filtered player's perspective, else White's.
        let (expression, player_values) = if names.is_empty() {
            (
                "SUM(CASE result WHEN '1-0' THEN 1.0 WHEN '1/2-1/2' THEN 0.5 ELSE 0.0 END)"
                    .to_owned(),
                vec![],
            )
        } else {
            let list = marks(names.len());
            (
                format!(
                    "SUM(CASE WHEN result = '1/2-1/2' THEN 0.5
                          WHEN result = '1-0' AND white COLLATE NOCASE IN ({list}) THEN 1.0
                          WHEN result = '0-1' AND black COLLATE NOCASE IN ({list}) THEN 1.0
                          ELSE 0.0 END)"
                ),
                names.iter().chain(names.iter()).cloned().collect(),
            )
        };
        let mut all: Vec<&dyn ToSql> = player_values.iter().map(|v| v as &dyn ToSql).collect();
        all.extend(values.iter().map(AsRef::as_ref));
        let (games, score): (i64, Option<f64>) = self.conn.query_row(
            &format!("SELECT COUNT(*), {expression} FROM games{clause}"),
            params_from_iter(all.iter()),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let joiner = if clause.is_empty() { " WHERE" } else { " AND" };
        let games = games as u64;
        let top_leak = self
            .conn
            .query_row(
                &format!(
                    "SELECT left_rep, COUNT(*) AS n FROM games{clause}{joiner} left_rep IS NOT NULL
                     GROUP BY left_rep ORDER BY n DESC, left_rep LIMIT 1"
                ),
                params_from_iter(values.iter()),
                |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as u64)),
            )
            .optional()?;
        Ok(FilterStats {
            games,
            score_percent: (score.unwrap_or(0.0) * 100.0 / games.max(1) as f64) as f32,
            top_leak,
        })
    }

    /// Fails with [`DbError::PositionIndexUpdating`] when `filter` searches for a
    /// position the index may not hold yet.
    pub(super) fn check_position_search(&self, filter: &Filter) -> Result<()> {
        if filter.position.is_some() && !self.position_index_ready()? {
            return Err(DbError::PositionIndexUpdating);
        }
        Ok(())
    }

    /// Moves played from a position, most popular first.
    pub fn moves_from(&self, pos: &Chess) -> Result<Vec<MoveStat>> {
        self.moves_from_filtered(pos, &[])
    }

    /// Like [`Self::moves_from`] but only counting games where one of `players` (names
    /// of the same person) took part.
    pub fn moves_from_players(&self, pos: &Chess, players: &[String]) -> Result<Vec<MoveStat>> {
        self.moves_from_filtered(pos, players)
    }

    fn moves_from_filtered(&self, pos: &Chess, players: &[String]) -> Result<Vec<MoveStat>> {
        if !self.position_index_ready()? {
            return Err(DbError::PositionIndexUpdating);
        }
        let list = (2..players.len() + 2)
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let player_clause = if players.is_empty() {
            String::new()
        } else {
            format!(
                "AND (g.white COLLATE NOCASE IN ({list}) OR g.black COLLATE NOCASE IN ({list}))"
            )
        };
        let sql = format!(
            "SELECT p.next_move, COUNT(*) AS n,
                    SUM(g.result = '1-0'), SUM(g.result = '1/2-1/2'), SUM(g.result = '0-1'),
                    AVG(CASE WHEN g.white_elo > 0 AND g.black_elo > 0
                        THEN (g.white_elo + g.black_elo) / 2.0 END)
             FROM position_index p JOIN games g ON g.id = p.game_id
             WHERE p.hash = ?1 AND p.next_move IS NOT NULL {player_clause}
             GROUP BY p.next_move"
        );
        let mut statement = self.conn.prepare(&sql)?;
        // A code that is no legal move here comes from a hash collision and is left out.
        let map = |row: &Row<'_>| {
            Ok(
                crate::positions::move_san(pos, row.get(0)?).map(|san| MoveStat {
                    san,
                    games: row.get::<_, i64>(1).unwrap_or(0) as u64,
                    white_wins: row.get::<_, i64>(2).unwrap_or(0) as u64,
                    draws: row.get::<_, i64>(3).unwrap_or(0) as u64,
                    black_wins: row.get::<_, i64>(4).unwrap_or(0) as u64,
                    avg_elo: row
                        .get::<_, Option<f64>>(5)
                        .ok()
                        .flatten()
                        .map(|elo| elo.round() as u32),
                }),
            )
        };
        let mut values: Vec<&dyn ToSql> = Vec::new();
        let hash = chess_core::position_hash(pos) as i64;
        values.push(&hash);
        for player in players {
            values.push(player);
        }
        let mut moves = statement
            .query_map(params_from_iter(values.iter()), map)?
            .filter_map(|row| row.transpose())
            .collect::<rusqlite::Result<Vec<MoveStat>>>()?;
        moves.sort_by(|a, b| b.games.cmp(&a.games).then_with(|| a.san.cmp(&b.san)));
        Ok(moves)
    }

    pub fn set_left_rep(&self, id: i64, left_rep: Option<&str>) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET left_rep = ?2 WHERE id = ?1",
            params![id, left_rep],
        )?;
        Ok(())
    }

    /// The moves of any game with this deviation, to show the leak in context.
    pub fn sample_with_left_rep(&self, left_rep: &str) -> Result<Option<Vec<String>>> {
        let moves: Option<String> = self
            .conn
            .query_row(
                "SELECT moves FROM games WHERE left_rep = ?1 LIMIT 1",
                params![left_rep],
                |row| row.get(0),
            )
            .optional()?;
        Ok(moves.map(|moves| moves.split_ascii_whitespace().map(str::to_owned).collect()))
    }

    /// Every game's id, moves and colour relative to the player, for repertoire
    /// analysis. `players` are names of the same person.
    pub fn player_lines(&self, players: &[String]) -> Result<Vec<PlayerLine>> {
        if players.is_empty() {
            return Ok(Vec::new());
        }
        let list = marks(players.len());
        let mut statement = self.conn.prepare(&format!(
            "SELECT id, moves, white COLLATE NOCASE IN ({list}), result FROM games
             WHERE white COLLATE NOCASE IN ({list}) OR black COLLATE NOCASE IN ({list})"
        ))?;
        let values: Vec<&String> = players.iter().chain(players).chain(players).collect();
        let rows = statement.query_map(params_from_iter(values), |row| {
            let id: i64 = row.get(0)?;
            let moves: String = row.get(1)?;
            let white: bool = row.get(2)?;
            let result: String = row.get(3)?;
            let score = match (result.as_str(), white) {
                ("1-0", true) | ("0-1", false) => 1.0,
                ("1/2-1/2", _) => 0.5,
                _ => 0.0,
            };
            let sans = moves.split_ascii_whitespace().map(str::to_owned).collect();
            Ok((id, sans, white, score))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
