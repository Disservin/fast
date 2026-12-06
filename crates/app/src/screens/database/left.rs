//! The left column: databases, the position pattern filter and the filters.

use super::*;
use gpui::Div;

impl DatabaseScreen {
    /// Keeps game-search controls together beside the results table.
    pub(super) fn render_left(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let reached = self.reached;
        let hidden = self.hidden_filters_set(cx);
        let saved_list = self.render_saved_searches(cx);
        v_flex()
            .id("database-left")
            .w(px(281.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .px(px(16.))
            .pt(px(16.))
            .pb(px(16.))
            .bg(rgb(T.surface))
            .border_r_as(T.border)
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
            .when_some(self.saving_search.clone(), |column, input| {
                column.child(div().mb(px(6.)).child(text_input(&input).height(28.)))
            })
            .children(saved_list)
            .child({
                let (keys_this, suggestions) = (this.clone(), self.render_player_suggestions(cx));
                let open = suggestions.is_some();
                div()
                    .mb(px(7.))
                    // Arrow keys move through the suggestions instead of the text cursor.
                    .capture_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
                        let key = event.keystroke.key.as_str();
                        if open && (key == "down" || key == "up") {
                            cx.stop_propagation();
                            keys_this
                                .update(cx, |screen, cx| screen.step_suggestion(key == "down", cx));
                        }
                    })
                    .child(field("Player", text_input(&self.player)))
                    .children(suggestions)
            })
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap_x(px(10.))
                    .mb(px(7.))
                    .child(field("common.colour", select_el(&self.colour)))
                    .child(field("common.result", select_el(&self.result))),
            )
            .child(
                div()
                    .mb(px(10.))
                    .child(field("common.date", self.render_dates(cx))),
            )
            .child(
                div().mb(px(8.)).child(
                    check("reached", reached, "Reached the Analyse board position")
                        .text(13.)
                        .on_change(this.listen_with(move |screen, value, _, cx| {
                            screen.toggle_reached(value, cx)
                        })),
                ),
            )
            .child(
                h_flex()
                    .gap(px(6.))
                    .mb(px(6.))
                    .ml(px(-10.))
                    .child(
                        btn("more-filters", "database.left.more_filters")
                            .kind(ui::widgets::BtnKind::Ghost)
                            .compact()
                            .icon(if self.more_filters {
                                "icons/chevron-down.svg"
                            } else {
                                "icons/chevron-right.svg"
                            })
                            .on_click(this.listen(move |screen, _, cx| {
                                screen.more_filters = !screen.more_filters;
                                cx.notify();
                            })),
                    )
                    .when(hidden > 0, |row| row.child(badge(hidden.to_string()))),
            )
            .when(self.more_filters, |column| {
                column
                    .child(self.render_more_filters(cx))
                    .child(self.render_pattern_filter(cx))
            })
    }

    /// The date range, with a hint when either end is not a date.
    fn render_dates(&self, cx: &mut Context<Self>) -> Div {
        let date_text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let (from_text, to_text) = (date_text(&self.date_from), date_text(&self.date_to));
        let from_bad = !from_text.is_empty() && date_bound(&from_text, false).is_none();
        let to_bad = !to_text.is_empty() && date_bound(&to_text, true).is_none();
        v_flex()
            .gap(px(4.))
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text_input(&self.date_from).invalid(from_bad)),
                    )
                    .child(div().text_color(rgb(T.muted)).child("–"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text_input(&self.date_to).invalid(to_bad)),
                    ),
            )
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
        let mut saved_list = v_flex().mb(px(6.));
        for (index, name) in saved.iter().enumerate() {
            let (apply, delete) = (this.clone(), self.model.clone());
            saved_list = saved_list.child(
                div()
                    .id(("saved-search-row", index))
                    .child(
                        btn(("saved-search", index), name.clone())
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
        (!saved.is_empty()).then_some(saved_list)
    }

    /// The filters under More filters: ECO, time control, ratings, moves, event and the
    /// annotated and repertoire checks.
    fn render_more_filters(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let (only_annotated, only_left) = (self.only_annotated, self.only_left_rep);
        // Number pairs as one line: min – max.
        let pair = |low: &Entity<InputState>, high: &Entity<InputState>| {
            h_flex()
                .gap(px(6.))
                .child(div().flex_1().min_w_0().child(text_input(low)))
                .child(div().text_color(rgb(T.muted)).child("–"))
                .child(div().flex_1().min_w_0().child(text_input(high)))
        };
        v_flex()
            .gap(px(7.))
            .mb(px(10.))
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap_x(px(10.))
                    .gap_y(px(7.))
                    .child(field("database.eco", text_input(&self.eco)))
                    .child(field("common.time_control", select_el(&self.time_control)))
                    .child(field(
                        "database.left.opp_rating",
                        text_input(&self.opp_rating),
                    ))
                    .child(field(
                        "database.left.rating",
                        pair(&self.min_rating, &self.max_rating),
                    )),
            )
            .child(field(
                "common.moves",
                pair(&self.min_moves, &self.max_moves),
            ))
            .child(field("database.event_site", text_input(&self.event)))
            .child(
                check(
                    "only-annotated",
                    only_annotated,
                    "database.left.only_annotated_games",
                )
                .on_change(this.listen_with(move |screen, value, _, cx| {
                    screen.only_annotated = value;
                    screen.schedule_filter(cx);
                })),
            )
            .child(
                check(
                    "left-rep",
                    only_left,
                    "Only games where I left my repertoire",
                )
                .on_change(this.listen_with(move |screen, value, _, cx| {
                    screen.only_left_rep = value;
                    screen.schedule_filter(cx);
                })),
            )
    }

    /// Runs a cancellable index build of `path` on a worker, leaving queries on the complete
    /// old index. Only one build runs at a time; it keeps going when its dialog closes or
    /// another database is chosen, with its progress in a bar above the table.
    pub(super) fn build_pattern_index(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.pattern_control.is_some() || self.importing.is_some() || self.downloading.is_some()
        {
            return;
        }
        let control = ImportControl::default();
        self.pattern_control = Some(control.clone());
        self.pattern_db = Some(path.clone());
        self.pattern_progress = (0, 0);
        let (send, receive) = smol::channel::unbounded();
        let worker = cx.background_spawn(async move {
            Database::open(&path)?.build_structure_index(&control, |done, total| {
                let _ = send.try_send((done, total));
            })
        });
        self.pattern_task = Some(cx.spawn(async move |this, cx| {
            while let Ok(progress) = receive.recv().await {
                let _ = this.update(cx, |screen, cx| {
                    screen.pattern_progress = progress;
                    cx.notify();
                });
            }
            let result = worker.await;
            let _ = this.update(cx, |screen, cx| {
                screen.pattern_control = None;
                let built = screen.pattern_db.take();
                match result {
                    Ok(true) => screen
                        .model
                        .toast("database.left.structure_index_ready", cx),
                    Ok(false) => screen
                        .model
                        .toast("database.left.structure_indexing_cancelled", cx),
                    Err(err) => screen
                        .model
                        .toast(format!("Could not build structure index: {err}"), cx),
                }
                if built.is_some() && built == screen.selected_db {
                    screen.apply_filter(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Whether a structure index build for `path` is running.
    pub(super) fn indexing_structure_of(&self, path: &std::path::Path) -> bool {
        self.pattern_control.is_some() && self.pattern_db.as_deref() == Some(path)
    }

    /// The running structure index build's progress and Cancel, kept above the table so the
    /// build stays visible after the Manage dialog closes or another database is chosen.
    pub(super) fn render_structure_index_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.pattern_control.as_ref()?;
        let path = self.pattern_db.as_ref()?;
        if self
            .manager
            .as_ref()
            .is_some_and(|manager| &manager.path == path)
        {
            return None;
        }
        let name = self
            .model
            .read(cx)
            .databases
            .iter()
            .find(|entry| &entry.path == path)
            .map(|entry| entry.name.to_string())
            .unwrap_or_default();
        let title = ui::i18n::tf("database.left.building_structure_index_of", &[&name]);
        let this = cx.entity();
        Some(
            panel()
                .flex_none()
                .overflow_hidden()
                .child(
                    h_flex()
                        .gap(px(12.))
                        .justify_between()
                        .px(px(16.))
                        .py(px(8.))
                        .child(
                            v_flex()
                                .gap(px(4.))
                                .min_w_0()
                                .child(div().text_size(px(14.)).child(title))
                                .child(mono(self.structure_index_counts()).text_as(12., T.fg_2)),
                        )
                        .child(
                            btn("cancel-structure-index", "common.cancel")
                                .compact()
                                .on_click(this.listen(move |screen, _, cx| {
                                    screen.cancel_structure_index(cx)
                                })),
                        ),
                )
                .child(self.structure_index_progress_bar("structure-index-bar"))
                .into_any_element(),
        )
    }

    /// "1,200 of 5,000 games" for the running structure index build.
    pub(super) fn structure_index_counts(&self) -> String {
        let (done, total) = self.pattern_progress;
        ui::i18n::tf(
            "database.import.games_of",
            &[&format_count(done), &format_count(total)],
        )
    }

    /// The running structure index build's 2px bar, without a fill level until the total is known.
    pub(super) fn structure_index_progress_bar(&self, id: &'static str) -> AnyElement {
        let (done, total) = self.pattern_progress;
        if total == 0 {
            ui::widgets::busy_bar(id).into_any_element()
        } else {
            ui::widgets::progress_bar(done as f32 / total as f32).into_any_element()
        }
    }

    /// Asks the running structure index build to stop; the old index stays in use.
    pub(super) fn cancel_structure_index(&mut self, cx: &mut Context<Self>) {
        if let Some(control) = &self.pattern_control {
            control.cancel();
        }
        cx.notify();
    }

    /// Exact pattern controls use a reference FEN and the optional database index.
    pub(super) fn render_pattern_filter(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let build = this.clone();
        let valid = GameTree::from_fen(self.pattern_fen.read(cx).value().trim()).is_ok();
        let mut body = v_flex()
            .gap(px(8.))
            .mt(px(12.))
            .child(section_label("database.left.position_patterns"))
            .child(text_input(&self.pattern_fen).mono())
            .when(
                !valid && !self.pattern_fen.read(cx).value().is_empty(),
                |body| {
                    body.child(
                        div()
                            .text_as(13., T.warn)
                            .child(ui::i18n::t("database.left.enter_valid_reference_fen")),
                    )
                },
            )
            .child({
                let this = this.clone();
                check(
                    "pattern-pawns",
                    self.pattern_pawns,
                    "database.same_pawn_structure",
                )
                .on_change(this.listen_with(move |screen, value, _, cx| {
                    screen.pattern_pawns = value;
                    screen.schedule_filter(cx);
                }))
            })
            .child({
                let this = this.clone();
                check(
                    "pattern-material",
                    self.pattern_material,
                    "database.same_material",
                )
                .on_change(this.listen_with(move |screen, value, _, cx| {
                    screen.pattern_material = value;
                    screen.schedule_filter(cx);
                }))
            })
            .child(
                div()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("database.left.exact_matches_either_side_move")),
            );
        let indexing_here = self
            .selected_db
            .as_deref()
            .is_some_and(|path| self.indexing_structure_of(path));
        if !indexing_here && !self.pattern_indexed {
            body = body
                .child(
                    div()
                        .text_as(13., T.warn)
                        .child(ui::i18n::t("database.left.build_structure_index_search")),
                )
                .child(
                    btn("build-structure-index", "database.build_structure_index")
                        .compact()
                        .disabled(self.pattern_control.is_some())
                        .on_click(build.listen(move |screen, _, cx| {
                            if let Some(path) = screen.selected_db.clone() {
                                screen.build_pattern_index(path, cx);
                            }
                        })),
                );
        }
        body.into_any_element()
    }

    pub(super) fn toggle_reached(&mut self, value: bool, cx: &mut Context<Self>) {
        self.reached = value;
        if value && let Some(workspace) = self.workspace.upgrade() {
            // Capture whatever is on the Analyse board right now.
            let analyse = workspace.read(cx).analyse.read(cx);
            let node = analyse.tree.node(analyse.current);
            let path = analyse.tree.path_to(analyse.current);
            let label = classify(path.iter().map(|&id| analyse.tree.node(id).san.as_str()))
                .map(|opening| opening.name.to_owned())
                .unwrap_or_else(|| "Analyse board position".to_owned());
            self.reached_position = Some((position_hash(&node.pos), label));
        }
        self.schedule_filter(cx);
    }
}
