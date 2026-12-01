//! The New tournament form: engines, time control, openings and the other settings.

use super::*;

impl TournamentScreen {
    pub(super) fn toggle_engine(&mut self, id: EngineId, on: bool, cx: &mut Context<Self>) {
        self.selected.retain(|selected| *selected != id);
        if on {
            self.selected.push(id);
        }
        cx.notify();
    }

    pub(super) fn add_executable(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        pick_path(
            self.model.clone(),
            "tournament.engine_executable",
            None,
            cx,
            move |path, cx| {
                let _ = this.update(cx, |screen, cx| {
                    let name = path
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "engine".into());
                    screen.extra_engines.push(Participant {
                        name,
                        cmd: path,
                        options: Default::default(),
                    });
                    cx.notify();
                });
            },
        );
    }

    pub(super) fn browse_openings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let window_handle = window.window_handle();
        pick_path(
            self.model.clone(),
            "Opening book (.epd or .pgn)",
            None,
            cx,
            move |path, cx| {
                let _ = window_handle.update(cx, |_, window, cx| {
                    let _ = this.update(cx, |screen, cx| {
                        screen.openings.update(cx, |input, cx| {
                            input.set_value(path.display().to_string(), window, cx)
                        });
                        screen.book.update(cx, |book, cx| {
                            book.set_selected_index(
                                Some(gpui_component::IndexPath::new(
                                    crate::opening_books::BOOKS.len() + 1,
                                )),
                                window,
                                cx,
                            );
                        });
                    });
                });
            },
        );
    }

    pub(super) fn load_config_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let window_handle = window.window_handle();
        pick_path(
            self.model.clone(),
            "fastchess config.json",
            None,
            cx,
            move |path, cx| {
                let read = cx.background_executor().spawn({
                    let path = path.clone();
                    async move { std::fs::read_to_string(path) }
                });
                cx.spawn(async move |cx| {
                    let text = read.await;
                    let _ = window_handle.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |screen, cx| match text {
                            Ok(text) => screen
                                .paste
                                .update(cx, |input, cx| input.set_value(text, window, cx)),
                            Err(err) => screen.fail(format!("{}: {err}", path.display()), cx),
                        });
                    });
                })
                .detach();
            },
        );
    }

    pub(super) fn render_engines(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let engines = self.model.read(cx).config.engines.clone();
        let mut list = v_flex().gap(px(6.));
        if engines.is_empty() && self.extra_engines.is_empty() {
            list = list.child(
                div()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("tournament.form.no_engines_yet_add_them")),
            );
        }
        for engine in engines {
            let id = engine.id;
            let order = self.selected.iter().position(|selected| *selected == id);
            let this = cx.entity();
            let seed = matches!(order, Some(0)) && self.gauntlet;
            let label = engine.name.clone();
            let selfplay = cx.entity();
            let copy = Participant {
                name: engine.name.clone(),
                cmd: engine.path.clone(),
                options: engine.options.clone(),
            };
            list = list.child(
                h_flex()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.))
                            .child(
                                check(("tournament-engine", id as usize), order.is_some(), label)
                                    .text(13.)
                                    .on_change(this.listen_with(move |screen, on, _, cx| {
                                        screen.toggle_engine(id, on, cx)
                                    })),
                            )
                            .when(seed, |row| {
                                row.child(badge(ui::i18n::t("tournament.form.seed")))
                            }),
                    )
                    .child(
                        btn(("selfplay-copy", id as usize), "Add selfplay copy")
                            .compact()
                            .tooltip(ui::i18n::t(
                                "tournament.form.run_another_process_engine_opponent",
                            ))
                            .on_click(selfplay.listen(move |screen, _, cx| {
                                if !screen.selected.contains(&id) {
                                    screen.selected.push(id);
                                }
                                screen.extra_engines.push(copy.clone());
                                cx.notify();
                            })),
                    ),
            );
        }
        for (index, engine) in self.extra_engines.iter().enumerate() {
            let this = cx.entity();
            list =
                list.child(
                    h_flex()
                        .gap(px(6.))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(10.))
                                .text_size(px(13.))
                                .child(
                                    div()
                                        .flex_none()
                                        .child(SharedString::from(engine.name.clone())),
                                )
                                .child(
                                    div().min_w_0().truncate().text_as(12., T.muted).child(
                                        SharedString::from(engine.cmd.display().to_string()),
                                    ),
                                ),
                        )
                        .child(
                            btn(("tournament-extra-remove", index), "×")
                                .h(24.)
                                .w(24.)
                                .pad(3.)
                                .tooltip(ui::i18n::t("common.remove"))
                                .on_click(this.listen(move |screen, _, cx| {
                                    screen.extra_engines.remove(index);
                                    cx.notify();
                                })),
                        ),
                );
        }
        let add = cx.entity();
        v_flex()
            .gap(px(8.))
            .child(section_label("common.engines"))
            .child(list)
            .child(
                h_flex().child(
                    btn("tournament-add-exe", "tournament.form.add_executable")
                        .on_click(add.listen(move |screen, _, cx| screen.add_executable(cx))),
                ),
            )
    }

    /// The New tournament form: the basic settings, then the advanced ones when open.
    pub(super) fn render_form(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let advanced = self.advanced_open.then(|| {
            v_flex()
                .gap(px(14.))
                .pl(px(12.))
                .border_l_2()
                .border_color(rgb(T.border))
                .child(self.render_pairing_settings(cx))
                .child(self.render_adjudication_settings(cx))
                .child(self.render_saved_game_settings(cx))
                .child(self.render_other_settings(cx))
        });
        v_flex()
            .gap(px(16.))
            .child(self.render_basic_settings(cx))
            .child(self.render_advanced_disclosure(cx))
            .children(advanced)
    }

    /// What most tournaments need: who plays, how fast, how many games, which book.
    fn render_basic_settings(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap(px(14.))
            .child(self.render_engines(cx))
            .child(section_label("common.time"))
            .child(choice(
                "tournament-limit",
                Limit::ALL.map(|limit| (limit, limit.label())),
                self.limit,
                cx,
                |screen, limit| screen.limit = limit,
            ))
            .child(match self.limit {
                Limit::TimeControl => self.clock_input.render(),
                Limit::MoveTime => self.move_time.render("common.time_per_move"),
                _ => field(self.limit.hint(), text_input(&self.limit_value).mono()),
            })
            .child(section_label("common.games"))
            .child(pair(
                field("common.rounds", text_input(&self.rounds)),
                field("common.concurrency", text_input(&self.concurrency)),
            ))
            .child(field(
                "tournament.form.variant",
                choice(
                    "tournament-variant",
                    [(false, "Standard"), (true, "common.chess960")],
                    self.chess960,
                    cx,
                    |screen, on| screen.chess960 = on,
                ),
            ))
            .when(self.chess960, |column| {
                column.child(div().text_as(12., T.muted).child(ui::i18n::t(
                    "tournament.form.chess960_needs_book_chess960_start",
                )))
            })
            .child(field("tournament.form.opening_book", select_el(&self.book)))
            .child(div().text_as(12., T.muted).child(ui::i18n::t(
                "tournament.form.recommended_uho_lichess_4852_v1",
            )))
            .child(field(
                "tournament.form.custom_book_epd_pgn",
                h_flex()
                    .gap(px(6.))
                    .child(div().flex_1().child(text_input(&self.openings)))
                    .child(
                        btn("tournament-book", ui::i18n::t("common.browse")).on_click(
                            cx.entity().listen(move |screen, window, cx| {
                                screen.browse_openings(window, cx)
                            }),
                        ),
                    ),
            ))
            .child(toggle(
                "tournament-sprt",
                self.sprt,
                "Stop by SPRT",
                cx,
                |screen, on| screen.sprt = on,
            ))
            .when(self.sprt, |column| {
                column
                    .child(pair(
                        field("elo0", text_input(&self.elo0)),
                        field("elo1", text_input(&self.elo1)),
                    ))
                    .child(pair(
                        field("alpha", text_input(&self.alpha)),
                        field("beta", text_input(&self.beta)),
                    ))
                    .child(field(
                        "tournament.form.elo_model",
                        choice(
                            "tournament-sprt-model",
                            [
                                ("normalized", "Normalized"),
                                ("logistic", "Logistic"),
                                ("bayesian", "BayesElo"),
                            ],
                            self.sprt_model,
                            cx,
                            |screen, model| screen.sprt_model = model,
                        ),
                    ))
            })
    }

    /// The row that opens and closes the advanced settings, listing what they hold.
    fn render_advanced_disclosure(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let open = self.advanced_open;
        h_flex()
            .id("tournament-advanced")
            .gap(px(8.))
            .items_center()
            .py(px(10.))
            .px(px(12.))
            .rounded(px(8.))
            .border_as(T.border)
            .cursor_pointer()
            .hover(|row| row.bg(rgb(T.hover)))
            .child(div().w(px(12.)).text_color(rgb(T.muted)).child(if open {
                "▾"
            } else {
                "▸"
            }))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ui::i18n::t("tournament.form.advanced_settings")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_as(12., T.muted)
                    .child(ui::i18n::t(
                        "Hash and threads, pairing, adjudication, tablebases, saved games, extra options",
                    )),
            )
            .on_click(cx.entity().listen_event(move |screen, _, _, cx| {
                    screen.advanced_open = !screen.advanced_open;
                    cx.notify();
                }))
    }

    /// Engine hash, threads and arguments, and how the engines are paired.
    fn render_pairing_settings(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap(px(14.))
            .child(section_label("common.engines"))
            .child(pair(
                field("common.hash_mb", text_input(&self.hash)),
                field("common.threads", text_input(&self.threads)),
            ))
            .child(field(
                "tournament.form.engine_arguments",
                text_input(&self.engine_args),
            ))
            .child(section_label("tournament.form.pairing"))
            .child(choice(
                "tournament-type",
                [(false, "Round robin"), (true, "Gauntlet")],
                self.gauntlet,
                cx,
                |screen, gauntlet| screen.gauntlet = gauntlet,
            ))
            .child(field(
                "tournament.form.games_per_round",
                choice(
                    "tournament-games",
                    [(1, "1"), (2, "2, colours swapped")],
                    self.games_per_round,
                    cx,
                    |screen, games| screen.games_per_round = games,
                ),
            ))
            .child(
                h_flex()
                    .gap(px(16.))
                    .child(toggle(
                        "tournament-noswap",
                        self.noswap,
                        "tournament.form.never_swap_colours",
                        cx,
                        |screen, on| screen.noswap = on,
                    ))
                    .child(toggle(
                        "tournament-reverse",
                        self.reverse,
                        "tournament.form.reverse_colours",
                        cx,
                        |screen, on| screen.reverse = on,
                    )),
            )
            .child(pair(
                field(
                    "tournament.form.book_order",
                    choice(
                        "tournament-order",
                        [(true, "common.random"), (false, "Sequential")],
                        self.random_order,
                        cx,
                        |screen, random| screen.random_order = random,
                    ),
                ),
                field("tournament.form.plies_book", text_input(&self.plies)),
            ))
    }

    /// When games end early: draw, resign, maximum length and tablebase adjudication.
    fn render_adjudication_settings(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap(px(14.))
            .child(section_label("tournament.form.adjudication"))
            .child(toggle(
                "tournament-draw",
                self.draw_adjudication,
                "Draw adjudication",
                cx,
                |screen, on| screen.draw_adjudication = on,
            ))
            .when(self.draw_adjudication, |column| {
                column.child(triple(
                    field("tournament.form.move", text_input(&self.draw_movenumber)),
                    field(
                        "tournament.form.moves_row",
                        text_input(&self.draw_movecount),
                    ),
                    field("tournament.form.within_cp", text_input(&self.draw_score)),
                ))
            })
            .child(toggle(
                "tournament-resign",
                self.resign_adjudication,
                "Resign adjudication",
                cx,
                |screen, on| screen.resign_adjudication = on,
            ))
            .when(self.resign_adjudication, |column| {
                column
                    .child(pair(
                        field(
                            "tournament.form.moves_row",
                            text_input(&self.resign_movecount),
                        ),
                        field("tournament.form.beyond_cp", text_input(&self.resign_score)),
                    ))
                    .child(toggle(
                        "tournament-resign-twosided",
                        self.resign_twosided,
                        "Both engines must agree on the score",
                        cx,
                        |screen, on| screen.resign_twosided = on,
                    ))
            })
            .child(field("common.maximum_moves", text_input(&self.maxmoves)))
            .child(toggle(
                "tournament-tb",
                self.tb_adjudication,
                "tournament.form.tablebase_adjudication",
                cx,
                |screen, on| screen.tb_adjudication = on,
            ))
            .when(self.tb_adjudication, |column| {
                column
                    .child(pair(
                        field(
                            "tournament.form.syzygy_folders",
                            h_flex()
                                .gap(px(6.))
                                .child(div().flex_1().min_w_0().child(text_input(&self.tb_paths)))
                                .child(crate::controls::browse_path(
                                    "tournament-syzygy-browse",
                                    &self.model,
                                    &self.tb_paths,
                                    "tournament.form.syzygy_folders",
                                    true,
                                )),
                        ),
                        field("tournament.form.up_pieces", text_input(&self.tb_pieces)),
                    ))
                    .child(choice(
                        "tournament-tb-adjudicate",
                        [
                            ("BOTH", "tournament.form.wins_draws"),
                            ("WIN_LOSS", "tournament.form.wins_only"),
                            ("DRAW", "tournament.form.draws_only"),
                        ],
                        self.tb_adjudicate,
                        cx,
                        |screen, mode| screen.tb_adjudicate = mode,
                    ))
                    .child(toggle(
                        "tournament-tb-ignore50",
                        self.tb_ignore50,
                        "tournament.form.ignore_50_move_rule",
                        cx,
                        |screen, on| screen.tb_ignore50 = on,
                    ))
            })
    }

    /// What the saved PGN records with each move.
    fn render_saved_game_settings(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap(px(14.))
            .child(section_label("tournament.form.saved_games"))
            .child(field(
                "common.notation",
                choice(
                    "tournament-pgn-notation",
                    [("san", "SAN"), ("lan", "LAN"), ("uci", "UCI")],
                    self.pgn.notation,
                    cx,
                    |screen, notation| screen.pgn.notation = notation,
                ),
            ))
            .when(self.pgn.notation != "san", |column| {
                column.child(
                    div()
                        .text_as(12., T.warn)
                        .child(ui::i18n::t("tournament.form.games_lan_uci_may_not")),
                )
            })
            .child(field("tournament.form.record_each_move", {
                let mut grid = div().grid().grid_cols(3).gap(px(8.));
                let flags: [PgnFlag; 8] = [
                    (
                        "tournament-pgn-nodes",
                        "common.nodes",
                        self.pgn.nodes,
                        |pgn, on| pgn.nodes = on,
                    ),
                    (
                        "tournament-pgn-seldepth",
                        "tournament.form.selective_depth",
                        self.pgn.seldepth,
                        |pgn, on| pgn.seldepth = on,
                    ),
                    (
                        "tournament-pgn-nps",
                        "tournament.form.speed",
                        self.pgn.nps,
                        |pgn, on| pgn.nps = on,
                    ),
                    (
                        "tournament-pgn-hashfull",
                        "tournament.form.hash_usage",
                        self.pgn.hashfull,
                        |pgn, on| pgn.hashfull = on,
                    ),
                    (
                        "tournament-pgn-tbhits",
                        "common.tablebase_hits",
                        self.pgn.tbhits,
                        |pgn, on| pgn.tbhits = on,
                    ),
                    (
                        "tournament-pgn-pv",
                        "tournament.form.full_line",
                        self.pgn.pv,
                        |pgn, on| pgn.pv = on,
                    ),
                    (
                        "tournament-pgn-timeleft",
                        "tournament.form.time_left",
                        self.pgn.timeleft,
                        |pgn, on| pgn.timeleft = on,
                    ),
                    (
                        "tournament-pgn-latency",
                        "tournament.form.latency",
                        self.pgn.latency,
                        |pgn, on| pgn.latency = on,
                    ),
                ];
                for (id, label, on, set) in flags {
                    grid = grid.child(toggle(id, on, label, cx, move |screen, on| {
                        set(&mut screen.pgn, on)
                    }));
                }
                grid
            }))
            .child(toggle(
                "tournament-pgn-min",
                self.pgn.min,
                "tournament.form.minimal_pgn",
                cx,
                |screen, on| screen.pgn.min = on,
            ))
            .child(field(
                "tournament.form.copy_engine_output_matching",
                text_input(&self.pgn_match_line),
            ))
    }

    /// Crash recovery, seeds, delays, margins and other fastchess options.
    fn render_other_settings(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap(px(14.))
            .child(section_label("common.other"))
            .child(toggle(
                "tournament-recover",
                self.recover,
                "Recover crashed engines",
                cx,
                |screen, on| screen.recover = on,
            ))
            .child(pair(
                field("common.random_seed", text_input(&self.seed)),
                field(
                    "tournament.form.delay_between_games_ms",
                    text_input(&self.wait),
                ),
            ))
            .child(field(
                "tournament.form.time_margin_ms",
                text_input(&self.time_margin),
            ))
            .child(toggle(
                "tournament-restart",
                self.restart,
                "Restart engines between games",
                cx,
                |screen, on| screen.restart = on,
            ))
            .child(toggle(
                "tournament-affinity",
                self.affinity,
                "Bind engines to CPU cores",
                cx,
                |screen, on| screen.affinity = on,
            ))
            .child(field(
                "tournament.form.extra_fastchess_options",
                text_input(&self.extra),
            ))
    }
}

/// Two form fields side by side, sharing the width.
fn pair(a: Div, b: Div) -> Div {
    h_flex()
        .gap(px(8.))
        .items_start()
        .child(a.flex_1())
        .child(b.flex_1())
}

/// Three form fields side by side, sharing the width.
fn triple(a: Div, b: Div, c: Div) -> Div {
    pair(a, b).child(c.flex_1())
}
