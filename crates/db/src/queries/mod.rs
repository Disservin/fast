//! Reading and annotating stored games: filters, rows, reviews and figures.

mod filter;
mod games;
mod reviews;
mod stats;
#[cfg(test)]
mod tests;

pub use filter::{Filter, ResultFilter, SideFilter, Sort, SortKey, TimeClass, date_bound};
pub use games::{GameDetails, GameRow, ReviewPosition, ReviewSummary};
pub use stats::{FilterStats, MoveStat, PlayerLine};

use crate::{Database, Result};

impl Database {
    /// Runs `body` in a single transaction; fast path for bulk updates.
    pub fn in_transaction<T>(&mut self, body: impl FnOnce(&Database) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN")?;
        match body(self) {
            Ok(value) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(value)
            }
            Err(err) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(err)
            }
        }
    }
}
