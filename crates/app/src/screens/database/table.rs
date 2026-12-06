//! The game table, its header and the summary above it.

use super::*;

/// A game row being dragged to a new place in file order.
#[derive(Clone)]
pub(super) struct DraggedGame {
    id: i64,
    label: SharedString,
}

impl Render for DraggedGame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(12.))
            .py(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(T.accent))
            .bg(rgb(T.selected))
            .text_as(13., T.fg)
            .child(self.label.clone())
    }
}

/// Fixed column widths of the games table.
const ROW_H: f32 = 37.5;
const W_NUMBER: f32 = 48.;
const W_RESULT: f32 = 82.;
const W_LEFT: f32 = 99.;
const W_MOVES: f32 = 78.;
const W_DATE: f32 = 116.;
const W_SOURCE: f32 = 87.;
const W_ACC: f32 = 44.;

impl DatabaseScreen {
    /// The count of matching games with the Filters toggle and Clear filters on the
    /// left, and on the right the Preview toggle on narrow windows and the menu of
    /// actions on the matching games.
    pub(super) fn render_results_header(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity();
        let filtered = self.filters.set_count(cx);
        h_flex()
            .flex_wrap()
            .justify_between()
            .gap(px(8.))
            .min_h(px(28.))
            .child(
                h_flex()
                    .gap(px(10.))
                    .child(
                        mono(ui::i18n::tf(
                            "database.table.matching_games",
                            &[&format_count(self.list.stats.games)],
                        ))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child({
                        btn(
                            "toggle-filters",
                            if filtered > 0 {
                                ui::i18n::tf(
                                    "database.table.filters_count",
                                    &[&filtered.to_string()],
                                )
                            } else {
                                ui::i18n::t("database.table.filters").to_owned()
                            },
                        )
                        .compact()
                        .selected(self.filters_open && (wide || !self.preview_open))
                        .on_click(this.listen(move |screen, _, cx| {
                            screen.filters_open = !screen.filters_open;
                            if screen.filters_open {
                                screen.preview_open = false;
                            }
                            cx.notify();
                        }))
                    })
                    .when(filtered > 0, |row| {
                        row.child(
                            btn("clear-filters", "database.table.clear_filters")
                                .compact()
                                .on_click(this.listen(move |screen, window, cx| {
                                    screen.clear_filters(window, cx)
                                })),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap(px(6.))
                    .when(!wide, |row| {
                        row.child(
                            btn("toggle-preview", "common.preview")
                                .compact()
                                .selected(self.preview_open && !self.filters_open)
                                .on_click(this.listen(move |screen, _, cx| {
                                    screen.preview_open =
                                        !screen.preview_open || screen.filters_open;
                                    if screen.preview_open {
                                        screen.filters_open = false;
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    .child(self.render_games_menu(cx)),
            )
    }

    /// The menu of actions on the matching games: engine review, PGN export, copying or
    /// moving them, and deleting them.
    fn render_games_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        use gpui_component::{Disableable as _, menu::DropdownMenu as _};
        let this = cx.entity();
        let count = self.list.ids.len();
        let blocked = self
            .selected_db
            .as_deref()
            .is_none_or(|path| self.jobs.blocks(path));
        let reviewing = self.jobs.reviewing();
        picker::menu_button("games-menu", "database.table.games_menu")
            .disabled(self.selected_db.is_none())
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &str| PopupMenuItem::new(ui::i18n::t(label));
                menu.item(
                    item("database.table.review_games")
                        .disabled(count == 0 || blocked || reviewing)
                        .on_click(this.listen_event(|screen, _, _, cx| {
                            screen.open_dialog(Dialog::Review, cx)
                        })),
                )
                .item(
                    item("database.table.export_matching_games")
                        .disabled(count == 0)
                        .on_click(this.listen_event(|screen, _, _, cx| {
                            let ids = screen.list.ids.clone();
                            screen.export_games(Some(ids), cx)
                        })),
                )
                .item(
                    item("database.table.copy_matching_games")
                        .disabled(count == 0)
                        .on_click(this.listen_event(|screen, _, window, cx| {
                            let ids = screen.list.ids.clone();
                            screen.open_copy_games(ids, window, cx)
                        })),
                )
                .separator()
                .item(
                    PopupMenuItem::new(ui::i18n::tf(
                        "database.table.delete_matching_games",
                        &[&format_count(count as u64)],
                    ))
                    .disabled(count == 0 || blocked)
                    .on_click(this.listen_event(|screen, _, _, cx| {
                        let ids = screen.list.ids.clone();
                        screen.ask_delete(ids, cx)
                    })),
                )
            })
    }

    /// The player's score and most common way out of the repertoire, when a player is
    /// set, since both are counted from that player's side.
    pub(super) fn render_summary(&self) -> Option<impl IntoElement + use<>> {
        if self.list.applied.player.trim().is_empty() {
            return None;
        }
        let stats = &self.list.stats;
        Some(
            h_flex()
                .flex_wrap()
                .flex_none()
                .gap(px(16.))
                .text_size(px(13.))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(section_label("common.score"))
                        .child(mono(if stats.games == 0 {
                            "—".to_owned()
                        } else {
                            format!("{:.1}%", stats.score_percent)
                        })),
                )
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(px(8.))
                        .child(section_label("database.table.most_common_leak"))
                        .child(
                            mono(self.list.leak.clone().unwrap_or_else(|| "—".to_owned()))
                                .text_color(rgb(T.warn)),
                        ),
                ),
        )
    }

    /// A column heading that sorts the table by its column. The sorted one is `fg`
    /// with an arrow in `accent`; the arrow's space is kept on every heading so
    /// widths never change.
    pub(super) fn sort_heading(
        &self,
        key: SortKey,
        label: &str,
        width: Option<f32>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity();
        let sorted = (self.list.sort.key == key).then_some(self.list.sort.descending);
        let heading = ui::widgets::sort_heading(
            ("sort", key as usize),
            label,
            sorted,
            this.listen(move |screen, _, cx| screen.sort_by(key, cx)),
        );
        let cell = div().flex_none().pr(px(10.));
        match width {
            Some(width) => cell.w(px(width)).child(heading),
            None => cell.flex_1().min_w_0().child(heading),
        }
    }

    pub(super) fn render_table(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let busy = self.list.querying.then(|| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(-1.))
                .child(ui::widgets::busy_bar("games-query"))
        });
        let header = table_header()
            .relative()
            .h(px(35.))
            .px(px(12.))
            .children(busy)
            .child(self.sort_heading(SortKey::FileOrder, "#", Some(W_NUMBER), cx))
            .child(self.sort_heading(SortKey::White, "common.white", None, cx))
            .child(self.sort_heading(SortKey::Black, "common.black", None, cx))
            .child(self.sort_heading(SortKey::Result, "common.result", Some(W_RESULT), cx))
            .child(col_heading(px(W_LEFT), "database.table.left_rep"))
            .child(self.sort_heading(SortKey::Moves, "common.moves", Some(W_MOVES), cx))
            .child(self.sort_heading(SortKey::Date, "common.date", Some(W_DATE), cx))
            .child(self.sort_heading(SortKey::Source, "common.source", Some(W_SOURCE), cx))
            .child(self.sort_heading(SortKey::Accuracy, "database.table.acc", Some(W_ACC), cx));
        let count = self.list.ids.len();
        let list = uniform_list(
            "games-table",
            count,
            cx.processor(|this, range: Range<usize>, _window, cx| {
                this.ensure_rows(range.clone(), cx);
                range
                    .map(|index| this.render_row(index, cx).into_any_element())
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.list.scroll)
        .size_full();
        let list = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(list)
            .vertical_scrollbar(&self.list.scroll);
        let rows_height = (count as f32 * ROW_H).min(450.) + 35.;
        panel()
            .flex()
            .flex_col()
            .max_h(px(rows_height + 2.))
            .h_full()
            .overflow_hidden()
            .child(header)
            .child(list)
    }

    pub(super) fn render_row(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = self.list.ids[index];
        let selected = self.list.selected == Some(id);
        let this = cx.entity();
        let row_el = h_flex()
            .id(("game", index))
            .relative()
            .w_full()
            .h(px(ROW_H))
            .px(px(12.))
            .cursor_pointer()
            .border_b_as(T.divider)
            .text_size(px(13.))
            .when(selected, |row| row.bg(rgb(T.selected)))
            .when(!selected, |row| row.hover(|style| style.bg(rgb(T.hover))))
            .on_click(
                this.listen_event(move |screen, event: &gpui::ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        screen.open_game_in_analyse(id, window, cx);
                    } else {
                        screen.select_game(Some(id), cx);
                    }
                }),
            )
            .when(self.list.sort.key == SortKey::FileOrder, |row| {
                let label: SharedString = self
                    .list
                    .rows
                    .get(&id)
                    .map(|game| format!("{} – {}", game.white, game.black))
                    .unwrap_or_default()
                    .into();
                row.on_drag(DraggedGame { id, label }, |drag, _, _, cx| {
                    cx.new(|_| drag.clone())
                })
                .drag_over::<DraggedGame>(|style, _, _, _| style.bg(rgb(T.hover_strong)))
                .on_drop(cx.listener(move |screen, drag: &DraggedGame, _, cx| {
                    screen.move_game(drag.id, index, cx);
                }))
            })
            .context_menu({
                move |menu, _, _| {
                    menu.item(
                        PopupMenuItem::new(ui::i18n::t("database.open_analyse")).on_click(
                            this.listen_event(move |screen, _, window, cx| {
                                screen.open_game_in_analyse(id, window, cx)
                            }),
                        ),
                    )
                    .item(
                        PopupMenuItem::new(ui::i18n::t("database.table.edit_game")).on_click(
                            this.listen_event(move |screen, _, window, cx| {
                                screen.open_editor(id, window, cx)
                            }),
                        ),
                    )
                    .item(
                        PopupMenuItem::new(ui::i18n::t("database.table.copy_game")).on_click(
                            this.listen_event(move |screen, _, window, cx| {
                                screen.open_copy_games(vec![id], window, cx)
                            }),
                        ),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(ui::i18n::t("database.table.delete_game")).on_click(
                            this.listen_event(move |screen, _, _, cx| {
                                screen.ask_delete(vec![id], cx)
                            }),
                        ),
                    )
                }
            })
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
            });
        let Some(game) = self.list.rows.get(&id) else {
            return row_el.child(div().text_color(rgb(T.faint)).child("…"));
        };
        let name = |name: &str, elo: Option<i64>, winner: bool, annotated: bool| {
            h_flex()
                .flex_1()
                .min_w_0()
                .pr(px(10.))
                .gap(px(5.))
                .overflow_hidden()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(T.fg))
                        .when(winner, |text| text.font_weight(FontWeight::BOLD))
                        .child(SharedString::from(name.to_owned())),
                )
                .children(elo.map(|elo| mono(elo.to_string()).flex_none().text_as(14., T.muted)))
                .when(annotated, |cell| {
                    cell.child(
                        div()
                            .id(("annotated", id as usize))
                            .flex_none()
                            .child(ui::widgets::icon(
                                "icons/message-square.svg",
                                px(12.),
                                T.muted,
                            ))
                            .tooltip(|window, cx| {
                                gpui_component::tooltip::Tooltip::new(ui::i18n::t(
                                    "database.table.has_comments_variations",
                                ))
                                .build(window, cx)
                            }),
                    )
                })
        };
        let white_won = game.result == "1-0";
        let black_won = game.result == "0-1";
        let mono_cell = |text: String, width: f32, color: u32| {
            mono(text)
                .col_w(width)
                .text_size(px(13.))
                .text_color(rgb(color))
        };
        row_el
            .child(
                mono(game.id.to_string())
                    .col_w(W_NUMBER)
                    .pr(px(14.))
                    .flex()
                    .justify_end()
                    .text_as(12., T.faint),
            )
            .child(name(&game.white, game.white_elo, white_won, game.annotated))
            .child(name(&game.black, game.black_elo, black_won, false))
            .child(mono_cell(result_text(&game.result), W_RESULT, T.fg))
            .child(match &game.left_rep {
                Some(left) => mono_cell(left.clone(), W_LEFT, T.warn),
                None => mono_cell("—".to_owned(), W_LEFT, T.muted),
            })
            .child(mono_cell(game.moves_count().to_string(), W_MOVES, T.fg_2))
            .child(mono_cell(game.date.clone(), W_DATE, T.muted))
            .child(
                div()
                    .col_w(W_SOURCE)
                    .text_color(rgb(T.fg_2))
                    .child(SharedString::from(game.source.clone())),
            )
            .child(
                mono(
                    game.accuracy
                        .map(|accuracy| format!("{accuracy:.1}"))
                        .unwrap_or_else(|| "—".to_owned()),
                )
                .col_w(W_ACC)
                .text_as(13., T.fg),
            )
    }
}
