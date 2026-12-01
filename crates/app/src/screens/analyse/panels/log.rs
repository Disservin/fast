//! The Log panel: each engine's UCI traffic, with selection and copying by mouse and keyboard.

use super::*;

/// Text selected in the Log panel, as (line, byte) positions in `log_lines`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogSelection {
    pub anchor: (usize, usize),
    pub head: (usize, usize),
}

impl LogSelection {
    fn at(position: (usize, usize)) -> Self {
        Self {
            anchor: position,
            head: position,
        }
    }

    fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    fn ordered(&self) -> ((usize, usize), (usize, usize)) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    /// The selected bytes of one line, if any of it is selected.
    fn range_in(&self, line: usize, text: &str) -> Option<Range<usize>> {
        let (start, end) = self.ordered();
        if line < start.0 || line > end.0 {
            return None;
        }
        let from = if line == start.0 { start.1 } else { 0 };
        let to = if line == end.0 { end.1 } else { text.len() };
        let range = floor_char(text, from)..floor_char(text, to);
        (range.start < range.end).then_some(range)
    }

    /// The selected text, one log line per text line.
    pub fn text(&self, lines: &[LogLine]) -> String {
        let (start, end) = self.ordered();
        (start.0..=end.0.min(lines.len().saturating_sub(1)))
            .filter_map(|index| {
                let text = &lines.get(index)?.text;
                let range = self.range_in(index, text).unwrap_or(0..0);
                Some(&text[range])
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The nearest char boundary at or before `index`, clamped to the text.
pub(super) fn floor_char(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

impl AnalyseScreen {
    /// The engine the Log panel shows: the one chosen in its menu, else the panels' engine.
    pub(super) fn log_engine_config(&self, cx: &gpui::App) -> Option<EngineConfig> {
        self.log_engine
            .and_then(|id| {
                let engines = &self.model.read(cx).config.engines;
                engines.iter().find(|engine| engine.id == id).cloned()
            })
            .or_else(|| self.panel_engine_config(cx))
    }

    /// The log of the engine the Log panel shows, if it is in analysis.
    pub(super) fn panel_log(&self, cx: &gpui::App) -> Option<(EngineId, engine::EngineLog)> {
        let chosen = self.log_engine_config(cx)?.id;
        self.live
            .read(cx)
            .engines
            .iter()
            .find(|engine| engine.config.id == chosen)
            .map(|engine| (chosen, engine.log.clone()))
    }

    /// Takes a new snapshot only when the log or the filter changed. A selection holds
    /// the log still, so the text under it cannot move, until it is cleared.
    pub(super) fn refresh_log(&mut self, cx: &gpui::App) {
        let key = self.current_log_key(cx);
        let same_engine = key.map(|key| key.0) == self.log_key.map(|key| key.0);
        if self.log_selection.is_some() && same_engine {
            return;
        }
        self.log_selection = None;
        if key.is_some() && key == self.log_key {
            return;
        }
        let same_view = same_engine && key.map(|key| key.2) == self.log_key.map(|key| key.2);
        self.log_key = key;
        let lines = self
            .panel_log(cx)
            .map(|(_, log)| log.snapshot(self.log_show_info))
            .unwrap_or_default();
        // Reading back through the log: new output must not move the text in view.
        if !self.log_follow && same_view {
            crate::debug_window::keep_log_anchor(&self.log_scroll, &self.log_lines, &lines);
        }
        self.log_lines = lines;
    }

    /// The byte under the pointer in a visible log line.
    pub(super) fn log_index_at(&self, line: usize, position: Point<Pixels>) -> usize {
        self.log_layouts.borrow().get(&line).map_or(0, |layout| {
            match layout.index_for_position(position) {
                Ok(index) | Err(index) => index,
            }
        })
    }

    pub(super) fn render_log_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(line) = self.log_lines.get(index) else {
            return div().into_any_element();
        };
        let selected = self
            .log_selection
            .and_then(|selection| selection.range_in(index, &line.text));
        let text = StyledText::new(SharedString::from(line.text.clone())).with_highlights(
            selected.map(|range| {
                (
                    range,
                    HighlightStyle {
                        background_color: Some(rgb(T.selected).into()),
                        ..Default::default()
                    },
                )
            }),
        );
        self.log_layouts
            .borrow_mut()
            .insert(index, text.layout().clone());
        // Rows take their text's width; the list scrolls sideways to the longest.
        crate::debug_window::log_row(line.kind)
            .id(("log-line", index))
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    let at = (index, this.log_index_at(index, event.position));
                    this.log_selection = Some(LogSelection::at(at));
                    this.log_selecting = true;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if !this.log_selecting || !event.dragging() {
                    return;
                }
                let head = (index, this.log_index_at(index, event.position));
                if let Some(selection) = &mut this.log_selection
                    && selection.head != head
                {
                    selection.head = head;
                    cx.notify();
                }
            }))
            .child(text)
            .into_any_element()
    }

    /// Ends a drag. A click without a drag clears the selection and lets the log move.
    pub(super) fn end_log_selection(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.log_selecting) {
            return;
        }
        if self
            .log_selection
            .is_some_and(|selection| selection.is_empty())
        {
            self.log_selection = None;
        }
        cx.notify();
    }

    /// Esc clears the log selection and Ctrl+C copies it. Returns whether the key was used.
    pub(super) fn handle_log_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(selection) = self.log_selection.filter(|_| self.log_panel_open) else {
            return false;
        };
        let keystroke = &event.keystroke;
        if keystroke.key == "escape" {
            self.log_selection = None;
            cx.notify();
            true
        } else if keystroke.key == "c" && keystroke.modifiers.secondary(cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(selection.text(&self.log_lines)));
            self.model.toast("analyse.panels.selection_copied", cx);
            true
        } else {
            false
        }
    }
}

impl AnalyseScreen {
    pub(crate) fn render_log_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.refresh_log(cx);
        let this = cx.entity();
        let count = self.log_lines.len();
        let holding = self.log_selection.is_some();
        if self.log_follow && count > 0 && !holding {
            self.log_scroll
                .scroll_to_item(count - 1, ScrollStrategy::Bottom);
        }
        let tools = h_flex()
            .h(px(44.))
            .px(px(16.))
            .gap(px(10.))
            .border_b_as(T.border)
            .child(self.pane_grip(crate::config::AnalysePane::Log, cx))
            .child(section_label("common.log"))
            .child(self.render_log_engine_picker(cx))
            .when(holding, |row| {
                row.child(
                    div()
                        .text_as(12., T.warn)
                        .child(ui::i18n::t("analyse.panels.held_while_selected_ctrl_c")),
                )
            })
            .child(div().flex_1())
            .child(
                div().col_w(64.).child(
                    check("log-info", self.log_show_info, "analyse.panels.info")
                        .text(13.)
                        .on_change(this.listen_with(move |screen, value, _, cx| {
                            screen.log_selection = None;
                            screen.log_show_info = value;
                            cx.notify();
                        })),
                ),
            )
            .child(
                div().col_w(80.).child(
                    check("log-follow", self.log_follow, "common.follow")
                        .text(13.)
                        .on_change(this.listen_with(move |screen, value, _, cx| {
                            screen.log_follow = value;
                            cx.notify();
                        })),
                ),
            )
            .child(
                btn("log-copy", ui::i18n::t("common.copy"))
                    .compact()
                    .on_click(this.listen(move |screen, _, cx| {
                        // The selection if there is one, else the whole log.
                        let (text, message) = match screen.log_selection {
                            Some(selection) => (
                                selection.text(&screen.log_lines),
                                "analyse.panels.selection_copied",
                            ),
                            None => (
                                screen
                                    .log_lines
                                    .iter()
                                    .map(|line| line.text.as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                                "analyse.panels.log_copied",
                            ),
                        };
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        screen.model.toast(message, cx);
                    })),
            )
            .child(
                btn("log-window", ui::i18n::t("common.window"))
                    .compact()
                    .tooltip(ui::i18n::t("common.follow_engines_raw_output_own"))
                    .on_click({
                        let this = cx.entity();
                        this.listen(move |screen, _, cx| match screen.log_engine_config(cx) {
                            Some(config) => {
                                crate::model::open_debug_window(&screen.model, config.id, cx)
                            }
                            None => screen.open_engine_output(cx),
                        })
                    }),
            )
            .child(
                btn("log-clear", ui::i18n::t("common.clear"))
                    .compact()
                    .on_click(this.listen(move |screen, _, cx| {
                        screen.log_selection = None;
                        let chosen = screen.log_engine_config(cx).map(|config| config.id);
                        if let Some(engine) = screen
                            .live
                            .read(cx)
                            .engines
                            .iter()
                            .find(|engine| Some(engine.config.id) == chosen)
                        {
                            engine.log.clear();
                        }
                        cx.notify();
                    })),
            );
        let longest = self
            .log_lines
            .iter()
            .enumerate()
            .max_by_key(|(_, line)| line.text.len())
            .map(|(index, _)| index);
        let body: AnyElement = if count == 0 {
            ui::widgets::note("analyse.panels.nothing_logged_yet_start_engine").into_any_element()
        } else {
            uniform_list(
                "engine-log",
                count,
                cx.processor(|this, range: Range<usize>, _, cx| {
                    // Only the rows just built can be hit-tested.
                    this.log_layouts.borrow_mut().clear();
                    range
                        .map(|index| this.render_log_row(index, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.log_scroll)
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .with_width_from_item(longest)
            .h(px(LOG_ROW_H * 12.))
            .on_scroll(cx.listener(|this, _, _, cx| {
                this.log_follow = false;
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_log_selection(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_log_selection(cx)),
            )
            .into_any_element()
        };
        panel()
            .rounded_none()
            .flex_none()
            .overflow_hidden()
            .child(tools)
            .child(
                div()
                    .relative()
                    .py(px(6.))
                    .bg(rgb(T.surface_2))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.log_follow = false;
                            cx.notify();
                        }),
                    )
                    .child(body)
                    .vertical_scrollbar(&self.log_scroll)
                    .horizontal_scrollbar(&self.log_scroll),
            )
            .into_any_element()
    }
}

impl AnalyseScreen {
    /// The Log panel's engine chip and, when open, a menu of every engine to read the log of.
    fn render_log_engine_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let engines = self.model.read(cx).config.engines.clone();
        let chosen = self.log_engine_config(cx);
        let Some(current) = chosen else {
            return div()
                .text_as(12., T.muted)
                .child(ui::i18n::t("common.no_engine"))
                .into_any_element();
        };
        let running: Vec<EngineId> = self
            .live
            .read(cx)
            .engines
            .iter()
            .map(|engine| engine.config.id)
            .collect();
        let chip = btn("log-engine", current.name.clone())
            .mini()
            .text(12.)
            .trailing_icon("icons/chevron-down.svg")
            .selected(self.log_engine_menu)
            .tooltip(ui::i18n::t("analyse.panels.choose_whose_log_show"))
            .on_click(this.listen(move |screen, _, cx| {
                screen.log_engine_menu = !screen.log_engine_menu;
                cx.notify();
            }));
        let menu = self.log_engine_menu.then(|| {
            let mut list = v_flex()
                .id("log-engine-menu")
                .min_w(px(200.))
                .py(px(4.))
                .rounded(px(6.))
                .bg(rgb(T.surface))
                .border_as(T.border_strong)
                .text_as(13., T.fg)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|screen, _, _, cx| {
                    screen.log_engine_menu = false;
                    cx.notify();
                }));
            for engine in &engines {
                let id = engine.id;
                let picked = id == current.id;
                let idle = !running.contains(&id);
                list = list.child(
                    h_flex()
                        .id(("log-engine-item", id as usize))
                        .h(px(28.))
                        .px(px(10.))
                        .gap(px(8.))
                        .cursor_pointer()
                        .when(picked, |row| row.bg(rgb(T.selected)))
                        .when(!picked, |row| row.hover(|style| style.bg(rgb(T.hover))))
                        .on_click(this.listen_event(move |screen, _, _, cx| {
                            screen.log_engine = Some(id);
                            screen.log_engine_menu = false;
                            screen.log_selection = None;
                            screen.log_follow = true;
                            cx.notify();
                        }))
                        .child(crate::controls::engine_icon(engine, 16.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(engine.name.clone()),
                        )
                        .when(idle, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_as(12., T.faint)
                                    .child(ui::i18n::t("analyse.panels.not_running")),
                            )
                        }),
                );
            }
            deferred(anchored().child(div().mt(px(2.)).occlude().child(list))).with_priority(1)
        });
        v_flex()
            .flex_none()
            .child(chip)
            .children(menu)
            .into_any_element()
    }

    pub(crate) fn current_log_key(&self, cx: &gpui::App) -> Option<(EngineId, u64, bool)> {
        self.panel_log(cx)
            .map(|(id, log)| (id, log.revision(), self.log_show_info))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::LogKind;

    fn line(text: &str) -> LogLine {
        LogLine {
            kind: LogKind::Received,
            text: text.to_owned(),
            seq: 0,
        }
    }

    #[test]
    fn log_selection_spans_lines_in_either_direction() {
        let lines = [line("uciok"), line("readyok"), line("bestmove e2e4")];
        let forward = LogSelection {
            anchor: (0, 3),
            head: (2, 8),
        };
        assert_eq!(forward.text(&lines), "ok\nreadyok\nbestmove");
        let backward = LogSelection {
            anchor: forward.head,
            head: forward.anchor,
        };
        assert_eq!(backward.text(&lines), forward.text(&lines));
        let within = LogSelection {
            anchor: (2, 9),
            head: (2, 40),
        };
        assert_eq!(within.text(&lines), "e2e4");
        assert!(LogSelection::at((1, 2)).is_empty());
    }
}
