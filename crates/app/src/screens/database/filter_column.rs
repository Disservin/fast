//! The filter column beside the table: saved searches, the main filters, the
//! reference position and the folded "More filters".

use gpui::Div;

use super::*;

impl DatabaseScreen {
    /// The filter column, scrolling on its own when it is taller than the window.
    pub(super) fn render_filter_column(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        v_flex()
            .id("database-filters")
            .w(px(281.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .p(px(16.))
            .gap(px(14.))
            .bg(rgb(T.surface))
            .border_r_as(T.border)
            .child(
                v_flex()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .mb(px(6.))
                            .child(section_label("database.left.filter"))
                            .child(
                                btn("save-search", "database.left.save_search")
                                    .mini()
                                    .tooltip("database.left.save_filters_under_name")
                                    .on_click(this.listen(move |screen, window, cx| {
                                        screen.start_saving_search(window, cx)
                                    })),
                            ),
                    )
                    .when_some(
                        self.filters.saving.as_ref().map(|(input, _)| input.clone()),
                        |column, input| {
                            column.child(div().mb(px(6.)).child(text_input(&input).height(28.)))
                        },
                    )
                    .children(self.render_saved_searches(cx))
                    .child(self.render_main_filters(cx)),
            )
            .child(self.render_position_filter(cx))
            .child(self.render_more_filters(cx))
            .into_any_element()
    }

    /// Player with its suggestions, colour, result and the date range.
    fn render_main_filters(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let suggestions = self.render_player_suggestions(cx);
        let open = suggestions.is_some();
        v_flex()
            .gap(px(7.))
            .child(
                div()
                    // Arrow keys move through the suggestions instead of the text cursor.
                    .capture_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
                        let key = event.keystroke.key.as_str();
                        if open && (key == "down" || key == "up") {
                            cx.stop_propagation();
                            this.update(cx, |screen, cx| screen.step_suggestion(key == "down", cx));
                        }
                    })
                    .child(field("common.player", text_input(&self.filters.player)))
                    .children(suggestions),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap_x(px(10.))
                    .child(field("common.colour", select_el(&self.filters.colour)))
                    .child(field("common.result", select_el(&self.filters.result))),
            )
            .child(field("common.date", self.render_dates(cx)))
    }

    /// The date range, with a hint when either end is not a date.
    fn render_dates(&self, cx: &mut Context<Self>) -> Div {
        let date_text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let (from_text, to_text) = (
            date_text(&self.filters.date_from),
            date_text(&self.filters.date_to),
        );
        let from_bad = !from_text.is_empty() && date_bound(&from_text, false).is_none();
        let to_bad = !to_text.is_empty() && date_bound(&to_text, true).is_none();
        v_flex()
            .gap(px(4.))
            .child(range(
                text_input(&self.filters.date_from).invalid(from_bad),
                text_input(&self.filters.date_to).invalid(to_bad),
            ))
            .when(from_bad || to_bad, |dates| {
                dates.child(
                    div()
                        .text_as(12., T.warn)
                        .child(ui::i18n::t("database.left.use_2020_2020_05_2020")),
                )
            })
    }

    /// The saved searches, one button each; right-click deletes one.
    fn render_saved_searches(&self, cx: &mut Context<Self>) -> Option<Div> {
        let this = cx.entity();
        let saved: Vec<String> = self
            .model
            .read(cx)
            .config
            .saved_filters
            .iter()
            .map(|saved| saved.name.clone())
            .collect();
        if saved.is_empty() {
            return None;
        }
        let mut list = v_flex().mb(px(6.));
        for (index, name) in saved.into_iter().enumerate() {
            let (apply, delete) = (this.clone(), self.model.clone());
            list = list.child(
                div()
                    .id(("saved-search-row", index))
                    .child(
                        btn(("saved-search", index), name)
                            .kind(ui::widgets::BtnKind::Ghost)
                            .compact()
                            .full()
                            .left()
                            .icon("icons/search.svg")
                            .tooltip("database.left.right_click_delete")
                            .on_click(apply.listen(move |screen, window, cx| {
                                screen.apply_saved_search(index, window, cx)
                            })),
                    )
                    .context_menu(move |menu, _, _| {
                        let delete = delete.clone();
                        menu.item(
                            PopupMenuItem::new(ui::i18n::t("database.left.delete_saved_search"))
                                .on_click(delete.listen_event(move |model, _, _, cx| {
                                    if index < model.config.saved_filters.len() {
                                        model.config.saved_filters.remove(index);
                                        model.save_config(cx);
                                    }
                                })),
                        )
                    }),
            );
        }
        Some(list)
    }

    /// The reference position as a FEN, filled from the Analyse board or the explorer,
    /// and how games must match it: reaching it, or sharing its pawns or material.
    fn render_position_filter(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let fen = self.filters.position.read(cx).value().trim().to_owned();
        let valid = self.filters.reference(cx).is_some();
        let name = self
            .filters
            .position_name
            .as_ref()
            .filter(|(named, _)| *named == fen)
            .map(|(_, name)| name.clone());
        let pattern = self.filters.same_pawns || self.filters.same_material;
        let indexing_here = self
            .selected_db
            .as_deref()
            .is_some_and(|path| self.jobs.has_on(JobKind::StructureIndex, path));
        let tick =
            |id: &'static str, on: bool, label: &'static str, set: fn(&mut FilterForm, bool)| {
                check(id, on, label).text(13.).on_change(this.listen_with(
                    move |screen, value, _, cx| {
                        set(&mut screen.filters, value);
                        screen.schedule_filter(cx);
                    },
                ))
            };
        v_flex()
            .gap(px(7.))
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(section_label("database.filters.position"))
                    .child(
                        btn("use-board-position", "database.filters.use_board")
                            .mini()
                            .tooltip("database.filters.use_board_tooltip")
                            .on_click(this.listen(|screen, window, cx| {
                                screen.use_board_position(window, cx)
                            })),
                    ),
            )
            .child(
                text_input(&self.filters.position)
                    .mono()
                    .invalid(!valid && !fen.is_empty()),
            )
            .children(name.map(|name| div().text_as(12., T.muted).truncate().child(name)))
            .child(tick(
                "position-reach",
                self.filters.reach,
                "database.filters.reaches_it",
                |form, on| form.reach = on,
            ))
            .child(tick(
                "position-pawns",
                self.filters.same_pawns,
                "database.same_pawn_structure",
                |form, on| form.same_pawns = on,
            ))
            .child(tick(
                "position-material",
                self.filters.same_material,
                "database.same_material",
                |form, on| form.same_material = on,
            ))
            .when(
                pattern && !self.list.structure_indexed && !indexing_here,
                |column| {
                    column
                        .child(
                            div()
                                .text_as(13., T.warn)
                                .child(ui::i18n::t("database.left.build_structure_index_search")),
                        )
                        .child(
                            h_flex().child(
                                btn("build-structure-index", "database.build_structure_index")
                                    .compact()
                                    .disabled(
                                        self.selected_db
                                            .as_deref()
                                            .is_none_or(|path| self.jobs.blocks(path)),
                                    )
                                    .on_click(this.listen(move |screen, _, cx| {
                                        if let Some(path) = screen.selected_db.clone() {
                                            screen.build_structure_index(path, cx);
                                        }
                                    })),
                            ),
                        )
                },
            )
    }

    /// "More filters", folded, with a badge counting the ones set: ECO, time control,
    /// ratings, moves, event and the annotated and repertoire checks.
    fn render_more_filters(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let hidden = self.filters.hidden_set(cx);
        let open = self.filters.more_open;
        let toggle = h_flex()
            .gap(px(6.))
            .ml(px(-10.))
            .child(
                btn("more-filters", "database.left.more_filters")
                    .kind(ui::widgets::BtnKind::Ghost)
                    .compact()
                    .icon(if open {
                        "icons/chevron-down.svg"
                    } else {
                        "icons/chevron-right.svg"
                    })
                    .on_click(this.listen(move |screen, _, cx| {
                        screen.filters.more_open = !screen.filters.more_open;
                        cx.notify();
                    })),
            )
            .when(hidden > 0, |row| row.child(badge(hidden.to_string())));
        let tick =
            |id: &'static str, on: bool, label: &'static str, set: fn(&mut FilterForm, bool)| {
                check(id, on, label).on_change(this.listen_with(move |screen, value, _, cx| {
                    set(&mut screen.filters, value);
                    screen.schedule_filter(cx);
                }))
            };
        let form = &self.filters;
        v_flex().gap(px(7.)).child(toggle).when(open, |column| {
            column
                .child(
                    div()
                        .grid()
                        .grid_cols(2)
                        .gap_x(px(10.))
                        .gap_y(px(7.))
                        .child(field("database.eco", text_input(&form.eco)))
                        .child(field("common.time_control", select_el(&form.time_control)))
                        .child(field(
                            "database.left.opp_rating",
                            text_input(&form.opp_rating),
                        ))
                        .child(field(
                            "database.left.rating",
                            range(text_input(&form.min_rating), text_input(&form.max_rating)),
                        )),
                )
                .child(field(
                    "common.moves",
                    range(text_input(&form.min_moves), text_input(&form.max_moves)),
                ))
                .child(field("database.event_site", text_input(&form.event)))
                .child(tick(
                    "only-annotated",
                    form.only_annotated,
                    "database.left.only_annotated_games",
                    |form, on| form.only_annotated = on,
                ))
                .child(tick(
                    "left-rep",
                    form.only_left_rep,
                    "database.filters.only_left_repertoire",
                    |form, on| form.only_left_rep = on,
                ))
        })
    }

    /// The suggestions under the Player field, the highlighted one in `selected`.
    fn render_player_suggestions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let suggestions = &self.filters.suggestions;
        if suggestions.names.is_empty() {
            return None;
        }
        let mut list = v_flex()
            .id("player-suggestions")
            .w(px(245.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(rgb(T.surface))
            .border_as(T.border_strong);
        for (index, (name, games)) in suggestions.names.iter().enumerate() {
            let this = cx.entity();
            let highlighted = suggestions.highlight == Some(index);
            list = list.child(
                h_flex()
                    .id(("player-suggestion", index))
                    .h(px(28.))
                    .px(px(10.))
                    .gap(px(8.))
                    .justify_between()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .when(highlighted, |row| row.bg(rgb(T.selected)))
                    .when(!highlighted, |row| {
                        row.hover(|style| style.bg(rgb(T.hover)))
                    })
                    // Mouse down, so the name is taken before the field can lose focus.
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        this.update(cx, |screen, cx| screen.pick_player(index, window, cx));
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(name.clone())),
                    )
                    .child(mono(format_count(*games)).flex_none().text_as(12., T.muted)),
            );
        }
        Some(
            gpui::deferred(gpui::anchored().child(div().mt(px(2.)).occlude().child(list)))
                .with_priority(1)
                .into_any_element(),
        )
    }
}

/// Two fields on one line as a range: low – high.
fn range(low: impl IntoElement, high: impl IntoElement) -> Div {
    h_flex()
        .gap(px(6.))
        .child(div().flex_1().min_w_0().child(low))
        .child(div().text_color(rgb(T.muted)).child("–"))
        .child(div().flex_1().min_w_0().child(high))
}
