//! Database: the database bar, then either the games of one database (filter column,
//! games table and preview) or all databases compared, with their actions.
//!
//! The screen's state is grouped by concern: `FilterForm` (the filter column),
//! `GameList` (the matching games and their order), `Preview` (the selected game),
//! `Jobs` (long tasks such as imports, downloads and reviews, shown in one strip) and
//! at most one open `Dialog`.

use std::{collections::HashMap, ops::Range, path::PathBuf};

use chess_core::{Chess, GameTree, Position, classify, position_hash};
use db::{
    Database, Filter, FilterStats, GameDetails, GameInfo, GameRow, ImportControl, ImportOptions,
    ImportProgress, ResultFilter, ReviewPosition, ReviewSummary, SideFilter, Sort, SortKey,
    TimeClass, date_bound, import_games,
};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, IntoElement, MouseButton, Render,
    ScrollStrategy, SharedString, Subscription, Task, UniformListScrollHandle, WeakEntity, Window,
    div, prelude::*, px, rgb, uniform_list,
};
use gpui_component::{
    input::{InputEvent, InputState},
    menu::{ContextMenuExt as _, PopupMenuItem},
    scroll::ScrollableElement as _,
    select::SelectEvent,
};
use ui::{
    BoardView, DisplayName, MONO, T,
    widgets::{
        Listen, StyleExt, badge, btn, check, col_heading, h_flex, icon_btn, mono, panel,
        section_label, stat, table_header, v_flex,
    },
};

use crate::format::{format_count, now_seconds};
use crate::{
    controls::{TextSelect, choice, field, new_input, new_select, select_el, text_input},
    game_download::{DownloadEvent, DownloadPhase, DownloadRequest, Endpoints, Site},
    model::{AppModel, ConfigExt as _, DbEntry, ModelEvent, ToastExt as _, pick_path},
    shell::Workspace,
};

use self::{
    databases_view::View,
    dialogs::Dialog,
    filters::FilterForm,
    jobs::{JobKind, Jobs},
    picker::Picker,
    preview::{Preview, leak_context},
    results::GameList,
    review_dialog::ReviewOptions,
};
use crate::review::{ReviewFinding, review_accuracy, review_findings};

mod actions;
mod add_database;
mod add_games;
mod catalog;
mod databases_view;
mod dialogs;
mod download;
mod editor;
mod filter_column;
mod filters;
mod import;
mod jobs;
mod maintenance;
mod picker;
mod preview;
mod public_sources;
mod results;
mod review;
mod review_dialog;
mod structure_index;
mod table;
mod transfer;

/// Below this window width the table needs the room, so the filter column and the
/// preview take turns instead of showing together.
const WIDE: f32 = 1320.;

pub struct DatabaseScreen {
    model: Entity<AppModel>,
    workspace: WeakEntity<Workspace>,
    /// The database shown, by file.
    selected_db: Option<PathBuf>,
    /// The shown database's list entry as of the last query.
    db_snapshot: Option<DbEntry>,
    picker: Picker,
    /// Whether the games or all databases are shown.
    view: View,
    /// Every database's figures, for the Databases view.
    catalog: catalog::Catalog,
    /// The selected database's description in the Databases view.
    description: Option<databases_view::DescriptionField>,
    /// The database being renamed in place of the picker, and the field for its name.
    renaming: Option<crate::controls::Rename<PathBuf>>,
    filters: FilterForm,
    filters_open: bool,
    /// Whether the preview is shown on a narrow window, in place of the filter column.
    preview_open: bool,
    list: GameList,
    preview: Preview,
    jobs: Jobs,
    review: ReviewOptions,
    dialog: Option<Dialog>,
    _subscriptions: Vec<Subscription>,
}

/// "1/2-1/2" as "½–½", "1-0" as "1–0".
fn result_text(result: &str) -> String {
    match result {
        "1/2-1/2" => "½–½".to_owned(),
        other => other.replace('-', "–"),
    }
}

impl Drop for DatabaseScreen {
    /// Stops this tab's imports, downloads, copies, index builds and reviews when it
    /// closes, since nothing would show their progress any more. Each keeps the games it
    /// finished.
    fn drop(&mut self) {
        self.jobs.cancel_all();
    }
}

impl DatabaseScreen {
    pub fn new(
        model: Entity<AppModel>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let preview_board = cx.new(|_| BoardView::new("preview-board").read_only());
        let prefs = model.read(cx).config.board.prefs();
        preview_board.update(cx, |board, cx| board.set_prefs(prefs, cx));
        let selected_db = model
            .read(cx)
            .databases
            .first()
            .map(|entry| entry.path.clone());
        let config = model.read(cx).config.clone();
        let review = ReviewOptions::new(&config, window, cx);
        let mut this = Self {
            filters: FilterForm::new(&model, window, cx),
            picker: Picker::new(window, cx),
            model,
            workspace,
            selected_db,
            db_snapshot: None,
            view: View::default(),
            catalog: catalog::Catalog::default(),
            description: None,
            renaming: None,
            filters_open: true,
            preview_open: false,
            list: GameList::default(),
            preview: Preview::new(preview_board),
            jobs: Jobs::default(),
            review,
            dialog: None,
            _subscriptions: Vec::new(),
        };
        this.subscribe(window, cx);
        this.sync_result_labels(window, cx);
        this.apply_filter(cx);
        this
    }

    /// Follows the database picker, the filter fields and the model's databases,
    /// repertoire and board settings.
    fn subscribe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut subscriptions = self.subscribe_filters(window, cx);
        subscriptions.push(self.subscribe_picker(cx));
        subscriptions.push(cx.subscribe_in(
            &self.model,
            window,
            |this, _, event, _, cx| match event {
                ModelEvent::BoardPrefs => {
                    let prefs = this.model.read(cx).config.board.prefs();
                    this.preview
                        .board
                        .update(cx, |board, cx| board.set_prefs(prefs, cx));
                }
                ModelEvent::Databases => {
                    this.apply_filter(cx);
                    if this.view == View::Databases {
                        this.refresh_catalog(cx);
                    }
                }
                ModelEvent::Repertoire => this.apply_filter(cx),
                ModelEvent::Engines
                | ModelEvent::Restored
                | ModelEvent::Notes
                | ModelEvent::Puzzles
                | ModelEvent::PuzzleSetProgress => {}
            },
        ));
        self._subscriptions = subscriptions;
    }

    /// Engines are reviewing games in this tab.
    pub fn is_reviewing(&self) -> bool {
        self.jobs.reviewing()
    }

    /// The shown database's name, for the top bar.
    pub fn breadcrumb(&self) -> SharedString {
        self.db_snapshot.as_ref().map_or_else(
            || ui::i18n::t("database.no_database").into(),
            |entry| entry.name.clone(),
        )
    }

    /// The shown database's display name, or a stand-in while the list catches up.
    fn database_name(&self, path: &std::path::Path, cx: &gpui::App) -> String {
        self.model
            .read(cx)
            .databases
            .iter()
            .find(|entry| entry.path == path)
            .map_or_else(
                || ui::i18n::t("database.collections.new_database").to_owned(),
                |entry| entry.name.to_string(),
            )
    }

    /// Shows another database, keeping the filters.
    fn select_database(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.selected_db.as_ref() != Some(&path) {
            self.list.selected = None;
        }
        self.selected_db = Some(path);
        self.apply_filter(cx);
    }
}

impl Render for DatabaseScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = window.viewport_size().width >= px(WIDE);
        // On a narrow window the table keeps its fixed columns by showing the filter
        // column or the preview, not both.
        let show_filters = self.filters_open && (wide || !self.preview_open);
        let show_preview = wide || (self.preview_open && !self.filters_open);
        self.sync_picker(window, cx);
        let bar = self.render_database_bar(cx);
        if self.view == View::Databases {
            let view = self.render_databases_view(window, cx);
            let dialog = self.render_dialog(cx);
            return v_flex()
                .relative()
                .size_full()
                .child(bar)
                .child(view)
                .children(dialog)
                .into_any_element();
        }
        let filters = show_filters.then(|| self.render_filter_column(cx));
        let header = self.render_results_header(wide, cx);
        let jobs = self.render_jobs(cx);
        let summary = self.render_summary();
        let table = self.render_table(cx);
        let preview = show_preview.then(|| self.render_preview(window.scale_factor(), cx));
        let dialog = self.render_dialog(cx);
        v_flex()
            .relative()
            .size_full()
            .capture_key_down(cx.listener(|screen, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && screen.filters.suggestions_open() {
                    screen.close_suggestions(cx);
                    cx.stop_propagation();
                }
            }))
            .child(bar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_start()
                    .children(filters)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .px(px(24.))
                            .pt(px(24.))
                            .pb(px(16.))
                            .gap(px(16.))
                            .child(header)
                            .children(jobs)
                            .children(summary)
                            .child(
                                h_flex()
                                    .items_start()
                                    .flex_1()
                                    .min_h_0()
                                    .gap(px(16.))
                                    .child(div().flex_1().min_w_0().h_full().child(table))
                                    .children(
                                        preview.map(|preview| panel().col_w(293.).child(preview)),
                                    ),
                            ),
                    ),
            )
            .children(dialog)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_use_typographic_dashes_and_halves() {
        assert_eq!(result_text("1/2-1/2"), "½–½");
        assert_eq!(result_text("1-0"), "1–0");
    }
}
