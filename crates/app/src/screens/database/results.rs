//! The games matching the filter: running the query, loading rows page by page as
//! the table scrolls, the order, and the selected game.

use super::*;

/// Rows fetched per page as the table scrolls.
pub(super) const PAGE: usize = 200;

/// The matching games and what is known about them.
#[derive(Default)]
pub(super) struct GameList {
    /// The filter the shown games match.
    pub applied: Filter,
    /// The table's order, remembered per database.
    pub sort: Sort,
    /// A query is running; the current rows stay until its results arrive.
    pub querying: bool,
    /// Every matching game's id, in table order.
    pub ids: Vec<i64>,
    /// The rows loaded so far, by id.
    pub rows: HashMap<i64, GameRow>,
    requested_pages: std::collections::HashSet<usize>,
    pub stats: FilterStats,
    /// The most common way out of the repertoire, with the moves before it.
    pub leak: Option<String>,
    pub selected: Option<i64>,
    pub scroll: UniformListScrollHandle,
    /// Whether the shown database has its structure index, for pawn and material search.
    pub structure_indexed: bool,
    task: Option<Task<()>>,
}

impl DatabaseScreen {
    /// Runs the filter on the shown database. The rows on screen stay until the new
    /// ones arrive.
    pub(super) fn run_query(&mut self, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let entries = model.databases.clone();
        // A database created a moment ago may not be listed until the re-scan finishes.
        let missing = self
            .selected_db
            .as_ref()
            .is_none_or(|path| !entries.iter().any(|e| &e.path == path));
        if missing && (self.selected_db.is_none() || !model.scanning_databases()) {
            self.selected_db = entries.first().map(|entry| entry.path.clone());
        }
        self.db_snapshot = self
            .selected_db
            .as_ref()
            .and_then(|path| entries.iter().find(|entry| &entry.path == path).cloned());
        self.list.sort = self.saved_sort(cx);
        let filter = self.build_filter(cx);
        self.list.applied = filter.clone();
        let Some(path) = self.selected_db.clone() else {
            let list = &mut self.list;
            list.ids.clear();
            list.rows.clear();
            list.stats = FilterStats::default();
            list.querying = false;
            list.task = None;
            cx.notify();
            return;
        };
        self.list.querying = true;
        self.list.task = Some(crate::event_reader::spawn_job(
            cx,
            move || {
                let db = Database::open(path)?;
                let indexed = db.has_structure_index()?;
                let ids = db.filtered_ids(&filter)?;
                let stats = db.stats(&filter)?;
                let leak = stats.top_leak.as_ref().and_then(|(left, _)| {
                    let sans = db.sample_with_left_rep(left).ok()??;
                    Some(leak_context(left, &sans))
                });
                Ok::<_, db::DbError>((ids, stats, leak, indexed))
            },
            move |this, result, cx| {
                this.list.querying = false;
                match result {
                    Ok((ids, stats, leak, indexed)) => {
                        let list = &mut this.list;
                        list.structure_indexed = indexed;
                        list.ids = ids;
                        list.stats = stats;
                        list.leak = leak;
                        list.rows.clear();
                        list.requested_pages.clear();
                        // Edits and deletions re-run the query; stay on the same game.
                        let kept = list
                            .selected
                            .and_then(|id| list.ids.iter().position(|&other| other == id));
                        let shown = match kept {
                            Some(index) => {
                                list.scroll.scroll_to_item(index, ScrollStrategy::Center);
                                Some(list.ids[index])
                            }
                            None => {
                                list.scroll.scroll_to_item(0, ScrollStrategy::Top);
                                list.ids.first().copied()
                            }
                        };
                        this.select_game(shown, cx);
                        this.ensure_rows(0..PAGE.min(this.list.ids.len()), cx);
                    }
                    Err(db::DbError::PositionIndexUpdating) => {
                        this.model.toast("common.updating_position_index", cx)
                    }
                    Err(err) => this.model.toast(
                        ui::i18n::tf("database.results.query_failed", &[&err.to_string()]),
                        cx,
                    ),
                }
            },
        ));
    }

    /// Fetches any pages in `range` not loaded yet, off the UI thread.
    pub(super) fn ensure_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let Some(path) = self.selected_db.clone() else {
            return;
        };
        let first_page = range.start / PAGE;
        let last_page = range.end.saturating_sub(1) / PAGE;
        for page in first_page..=last_page {
            if !self.list.requested_pages.insert(page) {
                continue;
            }
            let start = page * PAGE;
            let end = (start + PAGE).min(self.list.ids.len());
            if start >= end {
                continue;
            }
            let ids = self.list.ids[start..end].to_vec();
            let path = path.clone();
            crate::event_reader::spawn_job(
                cx,
                move || Database::open(path).and_then(|db| db.rows_by_ids(&ids)),
                |this, rows, _| {
                    for row in rows.into_iter().flatten() {
                        this.list.rows.insert(row.id, row);
                    }
                },
            )
            .detach();
        }
    }

    /// The order saved for the shown database: its own, else file order for a database
    /// imported from a file, else newest first.
    pub(super) fn saved_sort(&self, cx: &gpui::App) -> Sort {
        let Some(entry) = &self.db_snapshot else {
            return Sort::default();
        };
        let key = entry.path.to_string_lossy().into_owned();
        let saved = self
            .model
            .read(cx)
            .config
            .database_sorts
            .get(&key)
            .and_then(|saved| {
                Some(Sort {
                    key: SortKey::from_name(&saved.key)?,
                    descending: saved.descending,
                })
            });
        saved.unwrap_or(if entry.source_file.is_some() {
            Sort::FILE
        } else {
            Sort::default()
        })
    }

    /// Sorts the table by `key`, reversing it when it is already sorted by that key,
    /// and remembers the choice for this database.
    pub(super) fn sort_by(&mut self, key: SortKey, cx: &mut Context<Self>) {
        let descending = if self.list.sort.key == key {
            !self.list.sort.descending
        } else {
            // Names read A to Z; numbers, dates and accuracy biggest or newest first.
            matches!(key, SortKey::Moves | SortKey::Date | SortKey::Accuracy)
        };
        if let Some(entry) = &self.db_snapshot {
            self.save_sort(&entry.path.clone(), key, descending, cx);
        }
        self.apply_filter(cx);
    }

    /// Remembers the order of the database at `path`.
    pub(super) fn save_sort(
        &self,
        path: &std::path::Path,
        key: SortKey,
        descending: bool,
        cx: &mut Context<Self>,
    ) {
        let path = path.to_string_lossy().into_owned();
        self.model.edit_config(cx, |config| {
            config.database_sorts.insert(
                path,
                crate::config::SavedSort {
                    key: key.as_str().to_owned(),
                    descending,
                },
            );
        });
    }

    /// Shows all games of a database, newest first, as after a download.
    pub(super) fn show_newest(
        &mut self,
        database: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.filters.clear(window, cx);
        self.sync_result_labels(window, cx);
        self.list.selected = None;
        self.save_sort(&database, SortKey::Date, true, cx);
        self.select_database(database, cx);
    }
}
