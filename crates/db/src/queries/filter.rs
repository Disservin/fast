//! The games table's filter and order, and the SQL they become.

use rusqlite::ToSql;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeClass {
    Bullet,
    Blitz,
    Rapid,
    Classical,
    Unknown,
}

impl TimeClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bullet => "bullet",
            Self::Blitz => "blitz",
            Self::Rapid => "rapid",
            Self::Classical => "classical",
            Self::Unknown => "unknown",
        }
    }

    /// Classifies a PGN TimeControl tag ("600+5") by estimated 40-move duration.
    pub fn from_time_control(control: &str) -> Self {
        let mut parts = control.split('+');
        let Some(Ok(base)) = parts.next().map(str::parse::<u32>) else {
            return Self::Unknown;
        };
        let increment = parts
            .next()
            .and_then(|inc| inc.parse::<u32>().ok())
            .unwrap_or(0);
        match base + 40 * increment {
            0..180 => Self::Bullet,
            180..480 => Self::Blitz,
            480..1500 => Self::Rapid,
            _ => Self::Classical,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideFilter {
    #[default]
    Any,
    White,
    Black,
}

/// A game result to filter by. With a player set it is that player's result;
/// otherwise Win is 1-0 and Loss is 0-1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultFilter {
    Win,
    Draw,
    Loss,
}

/// Reads a date bound typed as `2020`, `2020.05` or `2020.05.17` (dots or dashes) and
/// pads it to the stored `YYYY-MM-DD` form. A lower bound fills missing parts with the
/// smallest value; an upper bound with one above any digit or `?`, so `2020` up to
/// includes `2020-??-??`. Returns `None` for anything else.
pub fn date_bound(text: &str, upper: bool) -> Option<String> {
    let text = text.trim();
    let parts: Vec<&str> = text.split(['.', '-', '/']).collect();
    let valid = |part: &str, len: usize, range: std::ops::RangeInclusive<u32>| {
        part.len() == len
            && part
                .parse::<u32>()
                .is_ok_and(|value| range.contains(&value))
    };
    if parts.is_empty()
        || parts.len() > 3
        || !valid(parts[0], 4, 1000..=9999)
        || parts.get(1).is_some_and(|month| !valid(month, 2, 1..=12))
        || parts.get(2).is_some_and(|day| !valid(day, 2, 1..=31))
    {
        return None;
    }
    let fill = if upper { "~~" } else { "00" };
    let month = parts.get(1).copied().unwrap_or(fill);
    let day = parts.get(2).copied().unwrap_or(fill);
    Some(format!("{}-{month}-{day}", parts[0]))
}

/// Escapes `%`, `_` and `\` for a LIKE pattern that finds `text` anywhere.
pub(super) fn contains_pattern(text: &str) -> String {
    format!(
        "%{}%",
        text.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

/// A column the games table can be sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortKey {
    /// The order the games were imported in, which is their order in the file.
    FileOrder,
    White,
    Black,
    Result,
    Moves,
    #[default]
    Date,
    Source,
    Accuracy,
}

impl SortKey {
    pub const ALL: [Self; 8] = [
        Self::FileOrder,
        Self::White,
        Self::Black,
        Self::Result,
        Self::Moves,
        Self::Date,
        Self::Source,
        Self::Accuracy,
    ];

    /// The fixed SQL expression for this key, so user input never reaches the query.
    pub(super) fn sql(self) -> &'static str {
        match self {
            Self::FileOrder => "id",
            Self::White => "white COLLATE NOCASE",
            Self::Black => "black COLLATE NOCASE",
            Self::Result => "result",
            Self::Moves => "plies",
            Self::Date => "date",
            Self::Source => "source COLLATE NOCASE",
            Self::Accuracy => "accuracy",
        }
    }

    /// A stable name for saving the key in the config.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FileOrder => "file",
            Self::White => "white",
            Self::Black => "black",
            Self::Result => "result",
            Self::Moves => "moves",
            Self::Date => "date",
            Self::Source => "source",
            Self::Accuracy => "accuracy",
        }
    }

    /// The key saved under `name`, if there is one.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.as_str() == name)
    }
}

/// The games table's order: a column and its direction. Ties keep file order in the
/// same direction, so the order is stable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    pub descending: bool,
}

impl Default for Sort {
    /// Newest first.
    fn default() -> Self {
        Self {
            key: SortKey::Date,
            descending: true,
        }
    }
}

impl Sort {
    /// File order, first game first: the default for a database imported from one file.
    pub const FILE: Self = Self {
        key: SortKey::FileOrder,
        descending: false,
    };

    /// The ORDER BY clause. With `filtered`, the sort column is written as `+column`
    /// so SQLite scans the table and sorts the matches, which is several times faster
    /// than walking the sort index and fetching every row to test it.
    /// With `custom`, file order follows the user's dragged order.
    pub(super) fn order_by(self, filtered: bool, custom: bool) -> String {
        let direction = if self.descending { "DESC" } else { "ASC" };
        let plus = if filtered { "+" } else { "" };
        match self.key {
            SortKey::FileOrder if custom => {
                format!("{} {direction}, id {direction}", crate::order::ORDER_KEY)
            }
            SortKey::FileOrder => format!("id {direction}"),
            key => format!("{plus}{} {direction}, id {direction}", key.sql()),
        }
    }
}

/// `?, ?, ?` for `count` values, for an SQL `IN` list.
pub(super) fn marks(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// Criteria for the games table. Unset fields do not restrict.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub player: String,
    /// Other names of the same player, such as their Lichess and Chess.com accounts,
    /// matched together with `player`.
    pub player_aliases: Vec<String>,
    pub side: SideFilter,
    pub eco_min: String,
    pub eco_max: String,
    pub min_opponent_rating: Option<i64>,
    pub time_classes: Vec<TimeClass>,
    /// Only games reaching this position.
    pub position: Option<u64>,
    /// Exact pawn arrangement and material counts, independent of side to move.
    pub pawn_structure: Option<u64>,
    pub material: Option<u64>,
    pub only_left_repertoire: bool,
    /// Only games with comments, NAGs or variations.
    pub only_annotated: bool,
    /// Earliest and latest date, in the stored form from [`date_bound`].
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    /// Text the event or site contains.
    pub event: String,
    pub result: Option<ResultFilter>,
    /// The player's rating range; without a player, both players' ratings.
    pub min_rating: Option<i64>,
    pub max_rating: Option<i64>,
    /// Game length in moves.
    pub min_moves: Option<i64>,
    pub max_moves: Option<i64>,
    /// The order of the results.
    pub sort: Sort,
}

impl Filter {
    /// The player's names: `player` and its aliases, trimmed, without empty ones.
    pub(super) fn player_names(&self) -> Vec<String> {
        let player = self.player.trim();
        if player.is_empty() {
            return Vec::new();
        }
        let mut names = vec![player.to_owned()];
        for alias in &self.player_aliases {
            let alias = alias.trim();
            if !alias.is_empty() && !names.iter().any(|name| name.eq_ignore_ascii_case(alias)) {
                names.push(alias.to_owned());
            }
        }
        names
    }

    pub(super) fn sql(&self) -> (String, Vec<Box<dyn ToSql>>) {
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<Box<dyn ToSql>> = Vec::new();
        let mut pattern_clauses = Vec::new();
        for (column, value) in [
            ("pawn_hash", self.pawn_structure),
            ("material", self.material),
        ] {
            if let Some(value) = value {
                pattern_clauses.push(format!("{column} = ?"));
                values.push(Box::new(value as i64));
            }
        }
        if !pattern_clauses.is_empty() {
            clauses.push(format!(
                "id IN (SELECT game_id FROM structure_positions WHERE {})",
                pattern_clauses.join(" AND ")
            ));
        }
        let names = self.player_names();
        let push_names = |values: &mut Vec<Box<dyn ToSql>>| {
            for name in &names {
                values.push(Box::new(name.clone()));
            }
        };
        if !names.is_empty() {
            let list = marks(names.len());
            let white = format!("white COLLATE NOCASE IN ({list})");
            let black = format!("black COLLATE NOCASE IN ({list})");
            match self.side {
                SideFilter::Any => {
                    clauses.push(format!("({white} OR {black})"));
                    push_names(&mut values);
                    push_names(&mut values);
                }
                SideFilter::White => {
                    clauses.push(white);
                    push_names(&mut values);
                }
                SideFilter::Black => {
                    clauses.push(black);
                    push_names(&mut values);
                }
            }
            if let Some(rating) = self.min_opponent_rating {
                clauses.push(format!(
                    "CASE WHEN white COLLATE NOCASE IN ({list}) THEN COALESCE(black_elo, 0)
                          ELSE COALESCE(white_elo, 0) END >= ?"
                ));
                push_names(&mut values);
                values.push(Box::new(rating));
            }
        } else if let Some(rating) = self.min_opponent_rating {
            clauses.push("MIN(COALESCE(white_elo, 0), COALESCE(black_elo, 0)) >= ?".to_owned());
            values.push(Box::new(rating));
        }
        if !self.eco_min.is_empty() {
            clauses.push("eco >= ?".to_owned());
            values.push(Box::new(self.eco_min.clone()));
        }
        if !self.eco_max.is_empty() {
            clauses.push("eco <= ?".to_owned());
            values.push(Box::new(self.eco_max.clone()));
        }
        if !self.time_classes.is_empty() {
            let marks = vec!["?"; self.time_classes.len()].join(", ");
            clauses.push(format!("time_class IN ({marks})"));
            for class in &self.time_classes {
                values.push(Box::new(class.as_str()));
            }
        }
        if let Some(hash) = self.position {
            clauses.push("id IN (SELECT game_id FROM position_index WHERE hash = ?)".to_owned());
            values.push(Box::new(hash as i64));
        }
        if self.only_left_repertoire {
            clauses.push("left_rep IS NOT NULL".to_owned());
        }
        if self.only_annotated {
            clauses.push("annotated IS NOT NULL".to_owned());
        }
        if let Some(from) = &self.date_from {
            clauses.push("date >= ?".to_owned());
            values.push(Box::new(from.clone()));
        }
        if let Some(to) = &self.date_to {
            clauses.push("date <= ?".to_owned());
            values.push(Box::new(to.clone()));
        }
        let event = self.event.trim();
        if !event.is_empty() {
            clauses.push("(event LIKE ? ESCAPE '\\' OR site LIKE ? ESCAPE '\\')".to_owned());
            values.push(Box::new(contains_pattern(event)));
            values.push(Box::new(contains_pattern(event)));
        }
        let list = marks(names.len());
        if let Some(result) = self.result {
            if names.is_empty() {
                let stored = match result {
                    ResultFilter::Win => "1-0",
                    ResultFilter::Draw => "1/2-1/2",
                    ResultFilter::Loss => "0-1",
                };
                clauses.push("result = ?".to_owned());
                values.push(Box::new(stored));
            } else if result == ResultFilter::Draw {
                clauses.push("result = '1/2-1/2'".to_owned());
            } else {
                let (as_white, as_black) = if result == ResultFilter::Win {
                    ("1-0", "0-1")
                } else {
                    ("0-1", "1-0")
                };
                clauses.push(format!(
                    "((white COLLATE NOCASE IN ({list}) AND result = '{as_white}')
                      OR (black COLLATE NOCASE IN ({list}) AND result = '{as_black}'))"
                ));
                push_names(&mut values);
                push_names(&mut values);
            }
        }
        if self.min_rating.is_some() || self.max_rating.is_some() {
            let (low, high) = if names.is_empty() {
                (
                    "MIN(COALESCE(white_elo, 0), COALESCE(black_elo, 0))".to_owned(),
                    "MAX(COALESCE(white_elo, 0), COALESCE(black_elo, 0))".to_owned(),
                )
            } else {
                let own = format!(
                    "(CASE WHEN white COLLATE NOCASE IN ({list}) THEN COALESCE(white_elo, 0)
                           ELSE COALESCE(black_elo, 0) END)"
                );
                (own.clone(), own)
            };
            if let Some(min) = self.min_rating {
                clauses.push(format!("{low} >= ?"));
                if !names.is_empty() {
                    push_names(&mut values);
                }
                values.push(Box::new(min));
            }
            if let Some(max) = self.max_rating {
                clauses.push(format!("{high} <= ?"));
                if !names.is_empty() {
                    push_names(&mut values);
                }
                values.push(Box::new(max));
            }
        }
        if let Some(min) = self.min_moves {
            clauses.push("(plies + 1) / 2 >= ?".to_owned());
            values.push(Box::new(min));
        }
        if let Some(max) = self.max_moves {
            clauses.push("(plies + 1) / 2 <= ?".to_owned());
            values.push(Box::new(max));
        }
        let clause = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        (clause, values)
    }
}
