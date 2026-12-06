//! The Databases view: every database side by side with its figures and indexes, and
//! a panel with all actions on the selected one.

use gpui::Div;

use super::*;
use catalog::CatalogSort;

/// Which view of the Database tab is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum View {
    /// The games of one database, with filters and the preview.
    #[default]
    Games,
    /// All databases compared, with their actions.
    Databases,
}

// Fixed column widths of the Databases table.
const W_COUNT: f32 = 84.;
const W_SIZE: f32 = 84.;
const W_INDEX: f32 = 144.;
const ROW_H: f32 = 40.;

/// The description field of the selected database, saved on Enter or when it loses
/// focus.
pub(super) struct DescriptionField {
    path: PathBuf,
    input: Entity<InputState>,
    _subscription: Subscription,
}

impl DatabaseScreen {
    /// Shows the Games or the Databases view.
    pub(super) fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.renaming = None;
        if view == View::Databases {
            self.refresh_catalog(cx);
        }
        cx.notify();
    }

    /// Keeps the description field on the selected database once its figures are in.
    fn sync_description(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.selected_db.clone() else {
            self.description = None;
            return;
        };
        if self
            .description
            .as_ref()
            .is_some_and(|field| field.path == path)
        {
            return;
        }
        let Some(figures) = self.catalog.get(&path) else {
            self.description = None;
            return;
        };
        let input = new_input(
            figures.description.clone(),
            "database.databases.no_description",
            window,
            cx,
        );
        let subscription = cx.subscribe_in(&input, window, |this, input, event, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let text = input.read(cx).value().trim().to_owned();
                this.save_description(text, cx);
            }
        });
        self.description = Some(DescriptionField {
            path,
            input,
            _subscription: subscription,
        });
    }

    /// Stores the selected database's description when it changed.
    fn save_description(&mut self, description: String, cx: &mut Context<Self>) {
        let Some(path) = self.description.as_ref().map(|field| field.path.clone()) else {
            return;
        };
        if self
            .catalog
            .get(&path)
            .is_none_or(|figures| figures.description == description)
        {
            return;
        }
        self.catalog.set_description(&path, description.clone());
        self.change_database(
            path,
            cx,
            move |database| {
                let name = database.name()?;
                Ok(database.set_details(&name, &description)?)
            },
            |screen, result, cx| {
                if let Err(err) = result {
                    screen.model.toast(err.to_string(), cx);
                }
            },
        );
    }

    /// The table of all databases beside the selected database's panel.
    pub(super) fn render_databases_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.sync_description(window, cx);
        h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_start()
            .p(px(24.))
            .gap(px(16.))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap(px(16.))
                    .children(self.render_jobs(cx))
                    .child(self.render_catalog_table(cx)),
            )
            .children(
                self.selected_db
                    .clone()
                    .map(|path| self.render_database_panel(path, cx)),
            )
            .into_any_element()
    }

    /// A sortable column heading of the Databases table.
    fn catalog_heading(
        &self,
        sort: CatalogSort,
        label: &str,
        width: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Div {
        let sorted = (self.catalog.sort == sort).then_some(self.catalog.descending);
        let heading = ui::widgets::sort_heading(
            ("catalog-sort", sort as usize),
            label,
            sorted,
            cx.entity()
                .listen(move |screen, _, cx| screen.sort_catalog(sort, cx)),
        );
        let cell = div().flex_none().pr(px(10.));
        match width {
            Some(width) => cell.w(px(width)).child(heading),
            None => cell.flex_1().min_w_0().child(heading),
        }
    }

    /// Every database with its games, players, events, size and both indexes.
    fn render_catalog_table(&self, cx: &mut Context<Self>) -> Div {
        let header = table_header()
            .h(px(35.))
            .px(px(12.))
            .child(self.catalog_heading(CatalogSort::Name, "common.name", None, cx))
            .child(self.catalog_heading(CatalogSort::Games, "common.games", Some(W_COUNT), cx))
            .child(self.catalog_heading(
                CatalogSort::Players,
                "database.management.players",
                Some(W_COUNT),
                cx,
            ))
            .child(self.catalog_heading(
                CatalogSort::Events,
                "database.management.events",
                Some(W_COUNT),
                cx,
            ))
            .child(self.catalog_heading(CatalogSort::Size, "common.size", Some(W_SIZE), cx))
            .child(div().col_w(W_INDEX).pr(px(10.)).child(col_heading(
                px(W_INDEX - 10.),
                "database.properties.position_index",
            )))
            .child(div().col_w(W_INDEX).pr(px(10.)).child(col_heading(
                px(W_INDEX - 10.),
                "database.properties.structure_index",
            )));
        let mut rows = v_flex()
            .id("catalog-rows")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        for (index, entry) in self.catalog_entries(cx).into_iter().enumerate() {
            rows = rows.child(self.render_catalog_row(index, entry, cx));
        }
        panel()
            .flex()
            .flex_col()
            .max_h_full()
            .overflow_hidden()
            .child(header)
            .child(rows)
    }

    /// One database in the table; a click selects it and a double click shows its games.
    fn render_catalog_row(&self, index: usize, entry: DbEntry, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let selected = self.selected_db.as_ref() == Some(&entry.path);
        let figures = self.catalog.get(&entry.path);
        let loading = self.catalog.loading(&entry.path);
        let reference = self.model.read(cx).config.explorer_default.as_ref() == Some(&entry.path);
        let figure = |value: Option<u64>, width: f32| {
            mono(value.map_or_else(
                || {
                    if loading {
                        "…".to_owned()
                    } else {
                        "—".to_owned()
                    }
                },
                format_count,
            ))
            .col_w(width)
            .pr(px(10.))
            .whitespace_nowrap()
            .text_as(13., T.fg_2)
        };
        let path = entry.path.clone();
        div().child(
            h_flex()
                .id(("catalog-row", index))
                .relative()
                .h(px(ROW_H))
                .px(px(12.))
                .cursor_pointer()
                .border_b_as(T.divider)
                .text_size(px(13.))
                .when(selected, |row| row.bg(rgb(T.selected)))
                .when(!selected, |row| row.hover(|style| style.bg(rgb(T.hover))))
                .on_click(
                    this.listen_event(move |screen, event: &gpui::ClickEvent, _, cx| {
                        screen.select_database(path.clone(), cx);
                        if event.click_count() == 2 {
                            screen.set_view(View::Games, cx);
                        }
                    }),
                )
                .when(selected, |row| {
                    row.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(3.))
                            .bg(rgb(T.accent)),
                    )
                })
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .pr(px(10.))
                        .gap(px(8.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(T.fg))
                                .child(entry.name.clone()),
                        )
                        .when(reference, |cell| {
                            cell.child(badge(ui::i18n::t("database.databases.reference")))
                        }),
                )
                .child(figure(Some(entry.games), W_COUNT))
                .child(figure(figures.map(|f| f.stats.players), W_COUNT))
                .child(figure(figures.map(|f| f.stats.events), W_COUNT))
                .child(
                    mono(
                        figures.map_or_else(
                            || "—".to_owned(),
                            |f| crate::format::format_bytes(f.bytes),
                        ),
                    )
                    .col_w(W_SIZE)
                    .pr(px(10.))
                    .whitespace_nowrap()
                    .text_as(13., T.fg_2),
                )
                .child(self.position_index_cell(&entry, cx))
                .child(self.structure_index_cell(&entry.path)),
        )
    }

    /// Whether the position index is complete, being updated, or waiting its turn.
    fn position_index_cell(&self, entry: &DbEntry, cx: &gpui::App) -> Div {
        let running = self
            .model
            .read(cx)
            .position_indexing
            .as_ref()
            .filter(|running| running.path == entry.path);
        let (text, colour) = match running {
            Some(running) => (
                ui::i18n::tf(
                    "database.databases.updating_percent",
                    &[&percent(running.done, running.total)],
                ),
                T.warn,
            ),
            None if !entry.positions_ready
                && self
                    .model
                    .read(cx)
                    .position_index_paused
                    .contains(&entry.path) =>
            {
                (
                    ui::i18n::t("database.databases.stopped").to_owned(),
                    T.muted,
                )
            }
            None if !entry.positions_ready => {
                (ui::i18n::t("database.databases.waiting").to_owned(), T.warn)
            }
            None => (ui::i18n::t("database.properties.ready").to_owned(), T.good),
        };
        index_cell(text, colour)
    }

    /// Whether the structure index is built, being built, or missing.
    fn structure_index_cell(&self, path: &std::path::Path) -> Div {
        let (text, colour) = match self.jobs.progress_on(JobKind::StructureIndex, path) {
            Some(fraction) => (
                match fraction {
                    Some(fraction) => ui::i18n::tf(
                        "database.databases.building_percent",
                        &[&format!("{:.0}", fraction * 100.)],
                    ),
                    None => ui::i18n::t("database.properties.building").to_owned(),
                },
                T.warn,
            ),
            None => match self.catalog.get(path) {
                Some(figures) if figures.stats.structure_indexed => {
                    (ui::i18n::t("database.properties.ready").to_owned(), T.good)
                }
                Some(_) => (
                    ui::i18n::t("database.properties.not_built").to_owned(),
                    T.muted,
                ),
                None => ("—".to_owned(), T.muted),
            },
        };
        index_cell(text, colour)
    }

    /// The selected database's name, description and reference choice, then every
    /// action on it in groups: its games, its indexes, its upkeep and removing it.
    fn render_database_panel(&self, path: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let entry = self
            .model
            .read(cx)
            .databases
            .iter()
            .find(|entry| entry.path == path)
            .cloned();
        let my_games = self.is_my_games(&path, cx);
        let blocked = self.jobs.blocks(&path);
        let reference = self.model.read(cx).config.explorer_default.as_ref() == Some(&path);
        let name: AnyElement = match &self.renaming {
            Some(rename) if rename.key == path => div()
                .on_key_down(
                    this.listen_event(|screen, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            screen.finish_rename(false, window, cx)
                        }
                    }),
                )
                .child(text_input(&rename.input))
                .into_any_element(),
            _ => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.database_name(&path, cx))
                .into_any_element(),
        };
        let header = h_flex()
            .h(px(44.))
            .px(px(16.))
            .gap(px(8.))
            .border_b_as(T.border)
            .child(div().flex_1().min_w_0().child(name))
            .child(
                icon_btn("rename-database", "icons/pencil.svg")
                    .mini()
                    .square()
                    .disabled(my_games)
                    .tooltip(ui::i18n::t("database.table.rename_database"))
                    .on_click(this.listen({
                        let path = path.clone();
                        move |screen, window, cx| screen.start_rename(path.clone(), window, cx)
                    })),
            );
        let source = entry.as_ref().and_then(|entry| entry.source_file.clone());
        let mut body = v_flex()
            .px(px(16.))
            .py(px(14.))
            .gap(px(14.))
            .children(source.as_ref().map(|file| {
                div().text_as(12., T.muted).truncate().child(ui::i18n::tf(
                    "database.databases.imported_from",
                    &[&file.display().to_string()],
                ))
            }))
            .child(match &self.description {
                Some(field) if field.path == path => {
                    field_box("database.management.description", text_input(&field.input))
                }
                _ => field_box(
                    "database.management.description",
                    div()
                        .text_as(13., T.muted)
                        .child(ui::i18n::t("common.loading")),
                ),
            })
            .child(
                check(
                    "reference-database",
                    reference,
                    "database.management.use_reference_database",
                )
                .text(13.)
                .on_change(this.listen_with({
                    let path = path.clone();
                    move |screen, value, _, cx| {
                        let path = path.clone();
                        screen.model.edit_config(cx, |config| {
                            if value {
                                config.explorer_default = Some(path);
                            } else if config.explorer_default.as_ref() == Some(&path) {
                                config.explorer_default = None;
                            }
                        });
                        cx.notify();
                    }
                })),
            );
        body = body
            .child(self.render_games_actions(&path, blocked, cx))
            .child(self.render_upkeep_actions(&path, entry.as_ref(), blocked, cx))
            .child(div().h(px(1.)).bg(rgb(T.divider_soft)))
            .child(
                h_flex().child(
                    btn("remove-database", "database.picker.remove_database")
                        .compact()
                        .disabled(my_games || blocked)
                        .tooltip(ui::i18n::t("common.move_removed_folder"))
                        .on_click(this.listen({
                            let path = path.clone();
                            move |screen, _, cx| {
                                screen.open_dialog(Dialog::ConfirmRemove(path.clone()), cx)
                            }
                        })),
                ),
            );
        panel()
            .col_w(340.)
            .max_h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("database-panel")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }

    /// Show games, adding games from a file or a site, and updating linked accounts.
    fn render_games_actions(
        &self,
        path: &std::path::Path,
        blocked: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let this = cx.entity();
        let accounts: Vec<_> = self
            .model
            .read(cx)
            .config
            .accounts
            .iter()
            .enumerate()
            .filter(|(_, account)| account.database == path)
            .map(|(index, account)| (index, account.site, account.name.clone()))
            .collect();
        let sources = [
            (add_games::ImportSource::File, "database.import.pgn_file"),
            (
                add_games::ImportSource::Site(Site::Lichess),
                Site::Lichess.name(),
            ),
            (
                add_games::ImportSource::Site(Site::ChessCom),
                Site::ChessCom.name(),
            ),
        ];
        v_flex()
            .gap(px(8.))
            .child(section_label("common.games"))
            .child(
                h_flex().child(
                    btn("show-games", "database.databases.show_games")
                        .compact()
                        .primary()
                        .on_click(this.listen(|screen, _, cx| screen.set_view(View::Games, cx))),
                ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_as(13., T.muted)
                            .child(ui::i18n::t("database.databases.add_from")),
                    )
                    .children(
                        sources
                            .into_iter()
                            .enumerate()
                            .map(|(index, (source, label))| {
                                btn(("add-games-from", index), label)
                                    .compact()
                                    .disabled(blocked)
                                    .on_click(this.listen(move |screen, window, cx| {
                                        screen.open_add_games(source, window, cx)
                                    }))
                            }),
                    ),
            )
            .children(accounts.into_iter().map(|(index, site, name)| {
                h_flex().child(
                    btn(
                        ("update-account", index),
                        ui::i18n::tf("database.table.update", &[&name, site.name()]),
                    )
                    .compact()
                    .disabled(blocked)
                    .on_click(this.listen(move |screen, _, cx| screen.update_account(index, cx))),
                )
            }))
    }

    /// Cleaning up, merging, duplicating, exporting, re-importing and the structure
    /// index.
    fn render_upkeep_actions(
        &self,
        path: &std::path::Path,
        entry: Option<&DbEntry>,
        blocked: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let this = cx.entity();
        let indexed = self
            .catalog
            .get(path)
            .is_some_and(|figures| figures.stats.structure_indexed);
        let reimport =
            entry.and_then(|entry| Some((entry.path.clone(), entry.source_file.clone()?)));
        let path = path.to_path_buf();
        let action = |id: &'static str, label: &'static str, disabled: bool| {
            btn(id, label).compact().disabled(disabled)
        };
        v_flex()
            .gap(px(8.))
            .child(section_label("database.databases.upkeep"))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        action("clean-up", "database.picker.clean_up", blocked).on_click(
                            this.listen(|screen, window, cx| screen.open_clean_up(window, cx)),
                        ),
                    )
                    .child(
                        action("merge-database", "database.picker.merge_database", blocked)
                            .on_click(
                                this.listen(|screen, window, cx| screen.open_merge(window, cx)),
                            ),
                    )
                    .when_some(reimport, |row, (database, file)| {
                        row.child(
                            action("re-import", "database.table.re_import_file", blocked).on_click(
                                this.listen(move |screen, _, cx| {
                                    screen.open_dialog(
                                        Dialog::ConfirmReimport {
                                            database: database.clone(),
                                            file: file.clone(),
                                        },
                                        cx,
                                    )
                                }),
                            ),
                        )
                    })
                    .child(
                        action(
                            "duplicate-database",
                            "database.table.duplicate_database",
                            false,
                        )
                        .on_click(this.listen({
                            let path = path.clone();
                            move |screen, _, cx| screen.duplicate_db(path.clone(), cx)
                        })),
                    )
                    .child(
                        action("export-all", "database.picker.export_all", false)
                            .on_click(this.listen(|screen, _, cx| screen.export_games(None, cx))),
                    )
                    .child(
                        action(
                            "structure-index",
                            if indexed {
                                "database.management.rebuild_structure_index"
                            } else {
                                "database.build_structure_index"
                            },
                            blocked,
                        )
                        .on_click(this.listen({
                            let path = path.clone();
                            move |screen, _, cx| screen.build_structure_index(path.clone(), cx)
                        })),
                    ),
            )
    }
}

/// "45" for 45 of 100, for a share shown in percent.
fn percent(done: u64, total: u64) -> String {
    format!("{:.0}", done as f64 * 100. / total.max(1) as f64)
}

/// An index state in its fixed-width column, in the colour of its state.
fn index_cell(text: String, colour: u32) -> Div {
    div()
        .col_w(W_INDEX)
        .pr(px(10.))
        .whitespace_nowrap()
        .truncate()
        .text_as(13., colour)
        .child(text)
}

/// A label above a control, as in the dialogs.
fn field_box(label: &str, control: impl IntoElement) -> Div {
    field(label.to_owned(), control)
}
