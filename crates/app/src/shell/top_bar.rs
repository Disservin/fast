//! The top bar: the logo, mode switch, breadcrumb or path, search, engine button and toasts.

use super::*;
use std::path::Path;

/// Displays a saved file path on its own line, wrapping between path components.
fn toast_path(path: &str) -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .flex_wrap()
        .font_family(ui::MONO)
        .text_as(13., T.fg_2)
        .px(px(8.))
        .py(px(6.))
        .rounded(px(4.))
        .bg(rgb(T.surface_2))
        .border_as(T.border)
        .children(path.split_inclusive(std::path::is_separator).map(|part| {
            div()
                .flex_none()
                .min_w_0()
                .max_w_full()
                .child(part.to_owned())
        }))
}

impl Workspace {
    /// Runs an Analyse-only shortcut, ignored on other screens where its effect
    /// would be invisible.
    pub(super) fn in_analyse(
        &mut self,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut AnalyseScreen, &mut Context<AnalyseScreen>),
    ) {
        if self.mode == Mode::Analyse {
            self.analyse.update(cx, action);
        }
    }

    /// Refreshes local game suggestions without blocking typing or the board.
    pub(super) fn update_search(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_owned();
        self.search_task = None;
        self.search_results.clear();
        self.search_selected = None;
        self.search_open = !query.is_empty();
        self.search_pending = self.search_open;
        self.search_failed = false;
        if query.is_empty() {
            cx.notify();
            return;
        }
        let entries = self.model.read(cx).databases.clone();
        self.search_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(200))
                .await;
            let result = cx
                .background_spawn(async move {
                    let mut found = Vec::new();
                    let mut failed = false;
                    for entry in entries {
                        match db::Database::open(&entry.path)
                            .and_then(|db| db.search_games(&query, 8 - found.len()))
                        {
                            Ok(rows) => {
                                found.extend(rows.into_iter().map(|row| (entry.path.clone(), row)))
                            }
                            Err(_) => failed = true,
                        }
                        if found.len() == 8 {
                            break;
                        }
                    }
                    (found, failed)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.search_results = result.0;
                this.search_failed = result.1;
                this.search_pending = false;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Opens a suggested game after reading its moves in the background.
    pub(super) fn open_search_result(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some((path, row)) = self.search_results.get(index) else {
            return;
        };
        let (path, id) = (path.clone(), row.id);
        self.search_open = false;
        let task =
            cx.background_spawn(async move { db::Database::open(path).and_then(|db| db.game(id)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Some(game)) => this.open_pgn(&game.to_pgn(), 0, window, cx),
                _ => this.model.toast("shell.top_bar.could_not_open_game", cx),
            });
        })
        .detach();
        cx.notify();
    }

    /// Runs the typed position or player search when Enter is pressed.
    pub(super) fn run_search(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        if query.is_empty() {
            return;
        }
        self.search_open = false;
        // A FEN opens in Analyse; anything else searches players in the database.
        if chess_core::GameTree::from_fen(query).is_ok() {
            let fen = query.to_owned();
            self.new_tab(Mode::Analyse, window, cx);
            self.analyse
                .update(cx, |analyse, cx| analyse.load_fen(&fen, window, cx));
        } else {
            let text = query.to_owned();
            self.database
                .update(cx, |database, cx| database.search_player(&text, window, cx));
            self.set_mode(Mode::Database, cx);
        }
        self.focus.focus(window, cx);
    }

    pub(super) fn submit_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let multiple = self
            .model
            .read(cx)
            .pending_path
            .as_ref()
            .is_some_and(|pending| pending.multiple);
        let text = if multiple {
            self.paths_input.read(cx).value().to_string()
        } else {
            self.path_input.read(cx).value().to_string()
        };
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let pending = self.model.update(cx, |model, cx| {
            cx.notify();
            model.pending_path.take()
        });
        self.path_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.paths_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        if let Some(pending) = pending {
            let paths = if multiple {
                text.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(std::path::PathBuf::from)
                    .collect()
            } else {
                vec![std::path::PathBuf::from(text)]
            };
            // File callbacks may update this workspace/window; run after its
            // current event handler has released both update guards.
            cx.defer(move |cx| (pending.on_paths)(paths, cx));
        }
    }

    /// Typed-path fallback, for desktops with no file dialog service (such as WSL).
    pub(super) fn path_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let title = self.model.read(cx).pending_path.as_ref()?.title.clone();
        let multiple = self.model.read(cx).pending_path.as_ref()?.multiple;
        let this = cx.entity();
        let cancel = self.model.clone();
        Some(
            h_flex()
                .flex_none()
                .w_full()
                .gap(px(10.))
                .px(px(21.))
                .py(px(8.))
                .bg(rgb(T.surface_2))
                .border_b_as(T.border)
                .child(div().flex_none().text_color(rgb(T.fg_2)).child(format!(
                    "{title}: {}",
                    if multiple {
                        "enter one file path per line"
                    } else {
                        "enter a path"
                    }
                )))
                .child(div().flex_1().child(if multiple {
                    gpui_component::input::Textarea::new(&self.paths_input)
                        .h(px(88.))
                        .into_any_element()
                } else {
                    crate::controls::text_input(&self.path_input).into_any_element()
                }))
                .child(
                    btn("path-ok", ui::i18n::t("shell.top_bar.open"))
                        .primary()
                        .on_click(
                            this.listen(move |this, window, cx| this.submit_path(window, cx)),
                        ),
                )
                .child(
                    btn("path-cancel", ui::i18n::t("common.cancel")).on_click(cancel.listen(
                        move |model, _, cx| {
                            model.pending_path = None;
                            cx.notify();
                        },
                    )),
                ),
        )
    }

    pub(super) fn breadcrumb(&self, cx: &App) -> SharedString {
        match self.mode {
            Mode::Analyse => self.analyse.read(cx).breadcrumb(),
            Mode::Database => self.database.read(cx).breadcrumb(),
            Mode::Train => self.model.read(cx).repertoire.name.clone().into(),
            Mode::Play => self.play.read(cx).breadcrumb(),
            Mode::Settings => {
                format!("Settings › {}", self.settings.read(cx).page().title()).into()
            }
            Mode::Tournament => self.tournament.as_ref().map_or_else(
                || ui::i18n::t("common.tournament").into(),
                |screen| screen.read(cx).breadcrumb(),
            ),
            Mode::TestPositions => self.test_positions.as_ref().map_or_else(
                || ui::i18n::t("Test positions").into(),
                |screen| screen.read(cx).breadcrumb(),
            ),
        }
    }

    pub(super) fn mode_button(
        &self,
        mode: Mode,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Btn {
        let active = self.mode == mode;
        btn(("mode", mode as u32), label)
            .h(31.)
            .pad(14.)
            .text(14.)
            .kind(if active {
                BtnKind::Active
            } else {
                BtnKind::Ghost
            })
            .on_click({
                let this = cx.entity();
                this.listen(move |this, _, cx| this.set_mode(mode, cx))
            })
    }

    /// The + at the end of the mode switch: opens the new tab picker, which also offers
    /// the kinds of tab the switch has no button for.
    fn new_tab_mode_button(&self, cx: &mut Context<Self>) -> Btn {
        let open = self.new_tab_menu_open;
        icon_btn("mode-new-tab", "icons/plus.svg")
            .h(31.)
            .w(31.)
            .pad(0.)
            .kind(if open {
                BtnKind::Active
            } else {
                BtnKind::Ghost
            })
            .tooltip(ui::i18n::t("shell.open_new_tab"))
            .on_click(cx.entity().listen(move |this, _, cx| {
                this.new_tab_menu_open = !this.new_tab_menu_open;
                cx.notify();
            }))
    }

    pub(super) fn logo() -> impl IntoElement {
        let square = |filled: bool| {
            div()
                .size(px(9.5))
                .when(filled, |sq| sq.bg(rgb(T.fg)))
                .when(!filled, |sq| sq.border_as(T.fg))
        };
        v_flex()
            .gap(px(1.))
            .child(
                h_flex()
                    .gap(px(1.))
                    .child(square(true))
                    .child(square(false)),
            )
            .child(
                h_flex()
                    .gap(px(1.))
                    .child(square(false))
                    .child(square(true)),
            )
    }

    /// The engine button's text, when the current mode shows one: how many engines
    /// are analysing, or that they are paused or stopped.
    pub(super) fn engine_button_label(&self, cx: &App) -> Option<String> {
        (self.mode == Mode::Analyse).then(|| {
            let count = self.model.read(cx).analysis_engines().len();
            let analyse = self.analyse.read(cx);
            let template = if count == 0 {
                "common.no_engine"
            } else if let Some(side) = analyse.engine_side() {
                if side.is_white() {
                    "shell.top_bar.engine_plays_white"
                } else {
                    "shell.top_bar.engine_plays_black"
                }
            } else if analyse.live_paused(cx) {
                "shell.top_bar.engines_paused"
            } else if !analyse.live_on(cx) {
                "shell.top_bar.engines_stopped"
            } else if count == 1 {
                "shell.top_bar.1_engine_running"
            } else {
                "shell.top_bar.engines_running"
            };
            ui::i18n::t(template).replace("{}", &count.to_string())
        })
    }

    /// The engine chip: a status dot, how many engines run, and a chevron for the
    /// engine menu.
    pub(super) fn engine_button(&self, cx: &mut Context<Self>) -> Option<Btn> {
        let label = self.engine_button_label(cx)?;
        let model = self.model.read(cx);
        let engines = model.analysis_engines();
        let analyse = self.analyse.read(cx);
        let running = analyse.live_on(cx) && !analyse.live_paused(cx);
        let ok = !engines.is_empty()
            && engines
                .iter()
                .all(|engine| model.engine_status.get(&engine.id) != Some(&EngineStatus::Error));
        let this = cx.entity();
        Some(
            btn("engines-status", label)
                .pad(14.)
                .text(13.)
                .dot(if ok && running { T.good } else { T.faint })
                .trailing_icon("icons/chevron-down.svg")
                .selected(self.engine_menu_open)
                .tooltip("shell.top_bar.choose_engines_pause_them_open")
                .on_click(this.listen(move |this, _, cx| {
                    this.engine_menu_open = !this.engine_menu_open;
                    cx.notify();
                })),
        )
    }

    /// The menu under the engine chip: a check per engine to use it in Analyse, then
    /// pause or start, and the engine settings.
    fn engine_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let engines = self.model.read(cx).config.engines.clone();
        let analyse = self.analyse.read(cx);
        let (on, paused) = (analyse.live_on(cx), analyse.live_paused(cx));
        let mut menu = v_flex()
            .absolute()
            .top(px(42.))
            .right_0()
            .w(px(260.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(rgb(T.surface))
            .border_as(T.border)
            .text_as(13., T.fg)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.engine_menu_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .px(px(14.))
                    .py(px(6.))
                    .child(ui::widgets::section_label("shell.top_bar.analysis_engines")),
            );
        if engines.is_empty() {
            menu = menu.child(
                div()
                    .px(px(14.))
                    .py(px(6.))
                    .text_color(rgb(T.muted))
                    .child(ui::i18n::t("shell.top_bar.no_engines_yet_add_one")),
            );
        }
        for engine in &engines {
            let id = engine.id;
            let model = self.model.clone();
            menu = menu.child(
                h_flex()
                    .h(px(32.))
                    .px(px(14.))
                    .gap(px(8.))
                    .child(
                        div().col_w(20.).child(
                            ui::widgets::check(
                                SharedString::from(format!("menu-engine-{id}")),
                                engine.use_analysis,
                                "",
                            )
                            .on_change(move |on, _, cx| {
                                model.update(cx, |model, cx| {
                                    model.set_engine_use(id, |config| config.use_analysis = on, cx);
                                });
                            }),
                        ),
                    )
                    .child(crate::controls::engine_icon(engine, 16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(engine.name.clone()),
                    ),
            );
        }
        let toggle = this.clone();
        let play = this.clone();
        let settings = this.clone();
        menu.child(div().my(px(4.)).h(px(1.)).bg(rgb(T.divider)))
            .when(!engines.is_empty(), |menu| {
                menu.child(
                    btn(
                        "engine-menu-run",
                        if !on {
                            "shell.top_bar.start_analysis"
                        } else if paused {
                            "shell.top_bar.resume_analysis"
                        } else {
                            "shell.top_bar.pause_analysis"
                        },
                    )
                    .compact()
                    .kind(BtnKind::Ghost)
                    .left()
                    .pad(14.)
                    .full()
                    .icon(if on && !paused {
                        "icons/pause.svg"
                    } else {
                        "icons/play.svg"
                    })
                    .on_click(toggle.listen(move |this, _, cx| {
                        this.engine_menu_open = false;
                        this.analyse.update(cx, |analyse, cx| {
                            if analyse.live_on(cx) {
                                analyse.toggle_pause(cx);
                            } else {
                                analyse.toggle_engine(cx);
                            }
                        });
                    })),
                )
            })
            .when(!engines.is_empty(), |menu| {
                let playing = self.analyse.read(cx).engine_side();
                [
                    (chess_core::Color::White, "shell.top_bar.engine_plays_white"),
                    (chess_core::Color::Black, "shell.top_bar.engine_plays_black"),
                ]
                .into_iter()
                .fold(menu, |menu, (side, label)| {
                    let on = playing == Some(side);
                    menu.child(
                        btn(
                            SharedString::from(format!("engine-menu-play-{side:?}")),
                            label,
                        )
                        .compact()
                        .kind(BtnKind::Ghost)
                        .left()
                        .pad(14.)
                        .full()
                        .icon(if on {
                            "icons/check.svg"
                        } else {
                            "icons/swords.svg"
                        })
                        .tooltip("shell.top_bar.engine_answers_on_board")
                        .on_click(play.listen(move |this, window, cx| {
                            this.engine_menu_open = false;
                            this.analyse.update(cx, |analyse, cx| {
                                analyse.toggle_engine_side(side, window, cx);
                            });
                        })),
                    )
                })
            })
            .child(
                btn("engine-menu-settings", "shell.top_bar.engine_settings")
                    .compact()
                    .kind(BtnKind::Ghost)
                    .left()
                    .pad(14.)
                    .full()
                    .icon("icons/settings.svg")
                    .on_click(settings.listen(move |this, window, cx| {
                        this.engine_menu_open = false;
                        this.settings.update(cx, |settings, cx| {
                            settings.set_page(SettingsPage::Engines, window, cx);
                        });
                        this.set_mode(Mode::Settings, cx);
                    })),
            )
    }

    pub(super) fn right_controls(
        &self,
        viewport_w: f32,
        controls: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity();
        let mut row = h_flex().gap(px(10.));
        // The search box takes what is left beside the centered mode switch.
        let engine_w = self
            .engine_button_label(cx)
            .map_or(0., |label| 80. + label.len() as f32 * 7.);
        let others = match self.mode {
            Mode::Analyse => engine_w + 10.,
            _ => 0.,
        } + 48.
            + 10.
            + if controls {
                WINDOW_CONTROLS_W + 10.
            } else {
                0.
            };
        let free = viewport_w / 2. - MODE_SWITCH_HALF_W - 21. - others;
        let search_w = match self.mode {
            Mode::Analyse | Mode::Database if free >= 120. => Some(free.min(260.)),
            _ => None,
        };
        if let Some(width) = search_w {
            let shortcut = self.model.read(cx).config.shortcuts.get("search").cloned();
            let mut field = crate::controls::text_input(&self.search)
                .height(34.)
                .icon("icons/search.svg");
            // The shortcut only shows when the box has room for it beside the placeholder.
            if let Some(key) = shortcut.filter(|key| !key.is_empty() && width >= 220.) {
                field = field.hint(crate::screens::settings::shortcut_hint(&key));
            }
            let mut search_box =
                div()
                    .relative()
                    .w(px(width))
                    .child(field)
                    .capture_key_down(cx.listener(
                        |this, event: &gpui::KeyDownEvent, window, cx| {
                            if !this.search_open {
                                return;
                            }
                            match event.keystroke.key.as_str() {
                                "escape" => {
                                    this.search_open = false;
                                    this.focus.focus(window, cx);
                                }
                                "enter" if this.search_selected.is_some() => {
                                    this.open_search_result(this.search_selected.unwrap(), cx);
                                }
                                "down" if !this.search_results.is_empty() => {
                                    this.search_selected =
                                        Some(this.search_selected.map_or(0, |index| {
                                            (index + 1) % this.search_results.len()
                                        }));
                                }
                                "up" if !this.search_results.is_empty() => {
                                    this.search_selected = Some(
                                        this.search_selected
                                            .unwrap_or(0)
                                            .checked_sub(1)
                                            .unwrap_or(this.search_results.len() - 1),
                                    );
                                }
                                _ => return,
                            }
                            cx.stop_propagation();
                            cx.notify();
                        },
                    ));
            if self.search_open {
                let mut results = v_flex()
                    .absolute()
                    .top(px(38.))
                    .right_0()
                    .w(px(440.))
                    .rounded(px(6.))
                    .bg(rgb(T.surface))
                    .border_as(T.border)
                    .text_as(13., T.fg)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.search_open = false;
                        cx.notify();
                    }));
                let status = if self.search_pending {
                    "common.searching"
                } else if self.search_failed {
                    "shell.top_bar.some_databases_could_not_searched"
                } else if self.search_results.is_empty() {
                    "shell.top_bar.no_matching_games"
                } else {
                    "shell.top_bar.matching_games"
                };
                results = results.child(
                    div()
                        .px(px(16.))
                        .py(px(8.))
                        .text_color(rgb(T.muted))
                        .child(ui::i18n::t(status)),
                );
                for (index, (_, game)) in self.search_results.iter().enumerate() {
                    let target = this.clone();
                    results = results.child(
                        div().border_t_as(T.divider).child(
                            btn(
                                ("search-result", index),
                                format!(
                                    "{} — {}  {}  {}",
                                    game.white, game.black, game.result, game.date
                                ),
                            )
                            .compact()
                            .kind(BtnKind::Ghost)
                            .mono()
                            .full()
                            .selected(self.search_selected == Some(index))
                            .on_click(
                                target
                                    .listen(move |this, _, cx| this.open_search_result(index, cx)),
                            ),
                        ),
                    );
                }
                search_box = search_box.child(deferred(results));
            }
            row = row.child(search_box);
        }
        if let Some(button) = self.engine_button(cx) {
            let menu = self
                .engine_menu_open
                .then(|| deferred(self.engine_menu(cx)));
            row = row.child(div().relative().child(button).children(menu));
        }
        let settings_active = self.mode == Mode::Settings;
        row.child(
            icon_btn("settings", "icons/settings.svg")
                .w(48.)
                .selected(settings_active)
                .tooltip(ui::i18n::t("common.settings"))
                .on_click(this.listen(move |this, _, cx| {
                    let next = if this.mode == Mode::Settings {
                        Mode::Analyse
                    } else {
                        Mode::Settings
                    };
                    this.set_mode(next, cx);
                })),
        )
        .when(controls, |row| row.child(window_controls(window)))
        // Clicks here must not start a window drag.
        .id("top-bar-controls")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    pub(super) fn top_bar(
        &self,
        viewport_w: f32,
        controls: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let crumb = self.breadcrumb(cx);
        // The drawn menu bar takes the breadcrumb's room on narrow windows.
        let show_crumb = self.menu_bar.is_none() || viewport_w >= 1360.;
        // Interactive parts block the drag strip below them; on Windows that strip is
        // the system caption, which would otherwise swallow their clicks.
        let menu_bar = self.menu_bar.clone().map(|bar| {
            div()
                .id("menu-bar")
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(bar)
        });
        div()
            .relative()
            .h(px(58.))
            .flex_none()
            .w_full()
            .bg(rgb(T.surface))
            .border_b_as(T.border)
            .when(controls || MAC_TITLE_BAR, |bar| bar.child(drag_region()))
            .child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .px(px(21.))
                    // The traffic lights are hidden in full screen.
                    .when(MAC_TITLE_BAR && !window.is_fullscreen(), |row| {
                        row.pl(px(TRAFFIC_LIGHTS_AT.0 + TRAFFIC_LIGHTS_W))
                    })
                    .justify_between()
                    .child(
                        h_flex()
                            .gap(px(10.))
                            .child(Self::logo())
                            .child(
                                div()
                                    .font_family(SANS)
                                    .font_weight(FontWeight::BOLD)
                                    .text_as(15., T.fg)
                                    .child(ui::i18n::t("Fast")),
                            )
                            .children(menu_bar)
                            .when(show_crumb, |row| {
                                row.child(
                                    div()
                                        .text_as(13., T.muted)
                                        .child(SharedString::from(format!("/ {crumb}"))),
                                )
                            }),
                    )
                    .child(self.right_controls(viewport_w, controls, window, cx)),
            )
            .child(
                h_flex()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .justify_center()
                    .child(
                        h_flex()
                            .id("mode-switch")
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .h(px(36.))
                            .px(px(2.))
                            .gap(px(2.))
                            .rounded(px(6.))
                            .bg(rgb(T.bg))
                            .child(self.mode_button(
                                Mode::Analyse,
                                ui::i18n::t("common.analyse"),
                                cx,
                            ))
                            .child(self.mode_button(
                                Mode::Database,
                                ui::i18n::t("common.database"),
                                cx,
                            ))
                            .child(self.mode_button(Mode::Train, ui::i18n::t("common.train"), cx))
                            .child(self.mode_button(Mode::Play, ui::i18n::t("common.play"), cx))
                            .child(self.new_tab_mode_button(cx)),
                    ),
            )
    }

    /// Shows notifications with keyboard and mouse access to their actions.
    pub(super) fn toasts(&self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let mut column = v_flex()
            .absolute()
            .bottom(px(20.))
            .right(px(24.))
            .gap(px(8.));

        for toast in self.model.read(cx).toasts.clone() {
            let toast_id = toast.id;

            // Keep paths with invalid UTF-8 visible by replacing invalid sequences with U+FFFD.
            // Path::to_str returns None for these paths.
            // https://doc.rust-lang.org/std/path/struct.Path.html#method.to_string_lossy
            let display_path = toast.path.as_deref().map(Path::to_string_lossy);
            let message = v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(toast.text.clone())
                .children(display_path.as_deref().map(toast_path));

            let mut row = h_flex()
                .id(("toast", toast_id as usize))
                .max_w(px(420.))
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(6.))
                .bg(rgb(T.selected))
                .border_as(T.border_strong)
                .text_as(14., T.fg)
                .child(message);

            if let Some(action) = toast.action {
                let model = self.model.clone();
                let run = action.run;

                let activate = move |window: &mut Window, cx: &mut App| {
                    run(window, cx);
                    model.update(cx, |model, cx| model.dismiss_toast(toast_id, cx));
                };

                if action.activate_on_toast_body {
                    let focus = window
                        .use_keyed_state(("toast-focus", toast_id as usize), cx, |_, cx| {
                            cx.focus_handle().tab_stop(true)
                        })
                        .read(cx)
                        .clone();

                    let activate_by_key = activate.clone();
                    let accessible_label = if let Some(path) = display_path {
                        format!("{}. {path}. {}", toast.text, action.label)
                    } else {
                        format!("{}. {}", toast.text, action.label)
                    };

                    row = row
                        .key_context("FastButton")
                        .track_focus(&focus)
                        .role(gpui::Role::Button)
                        .aria_label(accessible_label)
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(T.hover)))
                        .focus_visible(|style| style.border_2().border_color(rgb(T.accent)))
                        .on_click(move |_click_event, window, cx| activate(window, cx))
                        .on_key_down(move |event, window, cx| {
                            let is_activation_key =
                                matches!(event.keystroke.key.as_str(), "enter" | "space")
                                    && !event.keystroke.modifiers.modified();

                            if is_activation_key {
                                activate_by_key(window, cx);
                                cx.stop_propagation();
                            }
                        });
                } else {
                    row = row.child(
                        btn(("toast-action", toast_id as usize), action.label.clone())
                            .compact()
                            .on_click(activate),
                    );
                }
            }

            column = column.child(row);
        }
        deferred(column)
    }
}
