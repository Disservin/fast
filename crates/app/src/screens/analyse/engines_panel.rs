//! The Engines panel: one compact row per engine with its search figures, its lines
//! under it, and the online lookups along the bottom.

use gpui::AnyElement;
use ui::widgets::check;

use super::*;
use crate::config::AnalysisLimit;
use engine::EngineConfig;

/// Widths of the line columns: evaluation, WDL, cloud score and the add button.
const COL_EVAL: f32 = 48.;
const COL_WDL: f32 = 36.;
const COL_CLOUD: f32 = 44.;
const COL_ADD: f32 = 28.;
/// Height of one engine line.
const LINE_H: f32 = 32.;

impl AnalyseScreen {
    /// Shows the engine controls, search settings, engine lines and online results.
    pub(super) fn render_engines(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let engines = self.model.read(cx).config.engines.clone();
        let mut body = panel()
            .flex_none()
            .overflow_hidden()
            .child(self.render_engines_header(cx));
        if engines.is_empty() {
            return body
                .child(ui::widgets::note(
                    "analyse.engines_panel.no_engines_yet_use_add",
                ))
                .into_any_element();
        }
        if self.engine_settings_open {
            body = body.child(self.render_engine_settings(cx));
        }
        let limit = self.model.read(cx).config.analysis_limit;
        let running: Vec<EngineId> = self.live.read(cx).engine_ids();
        // A previewed line whose engine shows no lines here stays on screen at the top.
        let source_listed = self.frozen_source().is_some_and(|row| {
            engines.iter().any(|config| {
                Some(config.id) == row.engine_id
                    && config.use_analysis
                    && running.contains(&config.id)
            })
        });
        if self.pv_view.is_some() && !self.pv_kibitz && !self.expanded_row_shown() && !source_listed
        {
            body = body.child(self.render_line_preview(true, cx));
        }
        for (index, config) in engines.iter().enumerate() {
            let heading = self.render_engine_heading(config, index, limit, cx);
            // A running engine's lines follow its row, with the column captions on top.
            let lines = (config.use_analysis && running.contains(&config.id)).then(|| {
                v_flex()
                    .child(self.render_line_captions())
                    .child(self.render_engine_lines(config.id, cx))
            });
            // Each engine starts after a gap with a full rule and a tinted row with its
            // name and figures.
            body = body.child(
                v_flex()
                    .when(index > 0, |section| {
                        section.mt(px(8.)).border_t_as(T.border)
                    })
                    .child(heading)
                    .children(lines),
            );
        }
        body.children(self.render_online_footer(cx))
            .into_any_element()
    }

    /// Whether an engine row is expanded and so already shows Line preview under it.
    fn expanded_row_shown(&self) -> bool {
        self.expanded_pv.as_ref().is_some_and(|key| {
            self.rows
                .iter()
                .any(|row| row.engine_id.is_some() && !row.pv.is_empty() && key.matches(row))
        })
    }

    /// The row a preview was started from, once the engines have moved on to the previewed
    /// position and dropped it. It stays in its engine's list, expanded, so the line being
    /// read does not move.
    fn frozen_source(&self) -> Option<&MoveRow> {
        if self.pv_kibitz || self.expanded_row_shown() {
            return None;
        }
        self.pv_view
            .as_ref()?
            .source
            .as_ref()
            .filter(|row| row.engine_id.is_some() && !row.pv.is_empty())
    }

    /// Shows the controls for adding engines and managing analysis.
    fn render_engines_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let workspace = self.workspace.clone();
        let live = self.live.read(cx);
        let (on, paused) = (live.on, live.paused);
        let running = on && !paused;
        let running_count = if running {
            live.engines
                .iter()
                .filter(|engine| engine.config.use_analysis)
                .count()
        } else {
            0
        };
        h_flex()
            .h(px(44.))
            .px(px(16.))
            .gap(px(6.))
            .border_b_as(T.border)
            .child(self.pane_grip(crate::config::AnalysePane::Engines, cx))
            .child(section_label("common.engines"))
            .when(running_count > 0, |row| {
                row.child(ui::widgets::status_badge(
                    ui::i18n::tf(
                        "analyse.engines_panel.running_count",
                        &[&running_count.to_string()],
                    ),
                    T.good,
                ))
            })
            .child(div().flex_1())
            .child(self.render_online_log_group(cx))
            // Sets the joined toggles apart from the icon buttons.
            .child(
                div()
                    .flex_none()
                    .w(px(1.))
                    .h(px(18.))
                    .mx(px(2.))
                    .bg(rgb(T.divider)),
            )
            .child(
                icon_btn("analyse-add-engine", "icons/plus.svg")
                    .square()
                    .kind(ui::widgets::BtnKind::Ghost)
                    .tooltip("common.add_engine")
                    .on_click(move |_, cx| {
                        if let Some(workspace) = workspace.upgrade() {
                            let settings = workspace.read(cx).settings.clone();
                            settings.update(cx, |settings, cx| settings.add_from_file(cx));
                        }
                    }),
            )
            .child(
                icon_btn("engine-settings", "icons/settings-2.svg")
                    .square()
                    .kind(if self.engine_settings_open {
                        ui::widgets::BtnKind::Pressed
                    } else {
                        ui::widgets::BtnKind::Ghost
                    })
                    .tooltip("analyse.engines_panel.lines_search_limit_threads_hash")
                    .on_click(this.listen(move |screen, _, cx| {
                        screen.engine_settings_open = !screen.engine_settings_open;
                        cx.notify();
                    })),
            )
            .child(
                // Outlined and filled, unlike the plain buttons beside it, as it starts
                // and stops every engine.
                icon_btn(
                    "pause-engines",
                    if running {
                        "icons/pause.svg"
                    } else {
                        "icons/play.svg"
                    },
                )
                .square()
                .tooltip(if running {
                    "analyse.engines_panel.pause_all_engines"
                } else {
                    "analyse.engines_panel.start_all_engines"
                })
                .on_click(this.listen(move |screen, _, cx| {
                    if screen.live_on(cx) {
                        screen.toggle_pause(cx);
                    } else {
                        screen.toggle_engine(cx);
                    }
                })),
            )
    }

    /// Online and Log as one control: two toggles in a shared outline with a thin line
    /// between them.
    fn render_online_log_group(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let toggle = |id: &'static str, label: &'static str, icon: &'static str, open: bool| {
            btn(id, label)
                .h(30.)
                .pad(10.)
                .radius(0.)
                .icon(icon)
                .kind(if open {
                    ui::widgets::BtnKind::Pressed
                } else {
                    ui::widgets::BtnKind::Ghost
                })
        };
        h_flex()
            .flex_none()
            .h(px(32.))
            .rounded(px(6.))
            .overflow_hidden()
            .border_as(T.border_strong)
            .child(
                toggle(
                    "online-toggle",
                    "analyse.engines_panel.online",
                    "icons/cloud.svg",
                    self.online.open,
                )
                .tooltip(
                    "Cloud evaluations from chessdb.cn and the ChessTB tablebase. \
                     Sends each position you visit while on.",
                )
                .on_click(this.listen(move |screen, _, cx| screen.toggle_online(cx))),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(1.))
                    .h_full()
                    .bg(rgb(T.border_strong)),
            )
            .child(
                toggle(
                    "log-toggle",
                    "common.log",
                    "icons/terminal.svg",
                    self.log_panel_open,
                )
                .tooltip("analyse.engines_panel.what_engines_send_receive")
                .on_click(this.listen(move |screen, _, cx| {
                    screen.log_panel_open = !screen.log_panel_open;
                    cx.notify();
                })),
            )
    }

    /// The search settings of the chosen engine: lines, threads and hash, the search
    /// limit and the moves searched.
    fn render_engine_settings(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let mut settings = v_flex().bg(rgb(T.surface_2)).border_b_as(T.divider_soft);
        let chosen = self.panel_engine_config(cx);
        if let Some(config) = &chosen {
            settings = settings.child(self.render_engine_options_row(config, cx));
        }
        let quality_arrows = self.model.read(cx).config.view.quality_arrows;
        let infinite = self.model.read(cx).config.analysis_limit == AnalysisLimit::Infinite;
        let cached = chosen.as_ref().is_some_and(|config| {
            self.live
                .read(cx)
                .engines
                .iter()
                .find(|engine| engine.config.id == config.id)
                .is_some_and(|engine| engine.lines.values().any(|line| line.cached))
        });
        let chosen_id = chosen.map(|config| config.id);
        settings
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .px(px(16.))
                    .py(px(8.))
                    .border_t_as(T.divider_soft)
                    .child(
                        btn("quality-arrows", "common.quality_arrows")
                            .medium()
                            .selected(quality_arrows)
                            .tooltip(
                                "An arrow per engine line, coloured from best to blunder, \
                                 instead of one per engine in its own colour",
                            )
                            .on_click(this.listen(move |screen, _, cx| {
                                screen.set_view(cx, |view| {
                                    view.quality_arrows = !view.quality_arrows
                                });
                            })),
                    )
                    .child(div().flex_1())
                    .when_some(chosen_id.filter(|_| cached), |row, id| {
                        row.child(
                            btn(
                                "replace-cached-analysis",
                                "analyse.engines_panel.replace_cached_analysis",
                            )
                            .medium()
                            .tooltip("analyse.engines_panel.drop_saved_result_show_running")
                            .on_click(this.listen(
                                move |screen, _, cx| {
                                    screen
                                        .live
                                        .update(cx, |live, cx| live.replace_cached(id, cx));
                                },
                            )),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .px(px(16.))
                    .py(px(10.))
                    .border_t_as(T.divider_soft)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(90.))
                            .text_as(13., T.fg_2)
                            .child(ui::i18n::t("common.search_limit")),
                    )
                    .child(self.limit_controls.clone())
                    .child(
                        btn("infinite-search", "analyse.infinite")
                            .medium()
                            .selected(infinite)
                            .tooltip("analyse.engines_panel.search_until_stopped_instead_up")
                            .on_click(this.listen(move |screen, _, cx| {
                                screen.live.update(cx, |live, cx| live.toggle_infinite(cx));
                            })),
                    ),
            )
            .child(self.render_search_moves(cx))
    }

    /// Tiny captions over the line columns.
    fn render_line_captions(&self) -> impl IntoElement + use<> {
        let caption = |width: Option<f32>, text: &'static str| {
            div()
                .when_some(width, |el, width| el.col_w(width))
                .when(width.is_none(), |el| el.flex_1())
                .text_as(10., T.faint)
                .child(ui::i18n::t(text).to_uppercase())
        };
        h_flex()
            .h(px(24.))
            .px(px(16.))
            .gap(px(8.))
            .border_b_as(T.divider)
            .child(caption(Some(COL_EVAL), "common.eval"))
            .when(self.show_wdl, |row| {
                row.child(caption(Some(COL_WDL), "analyse.engines_panel.wdl"))
            })
            .child(caption(None, "common.line"))
            .when(self.online.open, |row| {
                row.child(caption(Some(COL_CLOUD), "analyse.engines_panel.cloud"))
            })
            .child(div().col_w(COL_ADD))
    }

    /// One engine's row: on/off, its colour and name, what its search is doing, and its
    /// settings; a thin bar along the bottom shows how far it is toward the limit.
    fn render_engine_heading(
        &self,
        config: &EngineConfig,
        index: usize,
        limit: AnalysisLimit,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity();
        let id = config.id;
        let live = self.live.read(cx);
        let running = live.engines.iter().find(|engine| engine.config.id == id);
        let stats = running.and_then(|engine| engine.stats()).cloned();
        // The running search's own numbers, while remembered lines are shown instead.
        let search = running
            .filter(|engine| engine.running)
            .map(|engine| engine.search_stats().cloned());
        let best = running.and_then(|engine| engine.lines.get(&1));
        let (cached, stale) = (
            best.is_some_and(|line| line.cached),
            best.is_some_and(|line| line.stale),
        );
        let unsupported = self.tree.variant == chess_core::Variant::Chess960
            && !config
                .info
                .options
                .iter()
                .any(|option| option.name == "UCI_Chess960");
        // Each figure is a muted label with its value in mono, as in "Depth 63"; a
        // status word stands alone.
        let summary: Vec<(Option<&str>, String)> = if !config.use_analysis {
            Vec::new()
        } else if unsupported {
            vec![(None, ui::i18n::t("common.no_chess960_support").to_owned())]
        } else if cached || stale {
            // A remembered result keeps all its figures, followed by how deep the new
            // search has come so far.
            let word = if stale {
                "analyse.engines_panel.stale"
            } else {
                "analyse.engines_panel.cached"
            };
            let mut parts = vec![(None, ui::i18n::t(word).to_owned())];
            parts.extend(stats.as_ref().map(search_figures).unwrap_or_default());
            if let Some(search) = &search {
                let depth = search
                    .as_ref()
                    .map_or_else(|| "—".to_owned(), |stats| stats.depth.to_string());
                parts.push((Some("analyse.engines_panel.new_depth"), depth));
            }
            parts
        } else {
            stats
                .as_ref()
                .map_or_else(|| vec![(None, "—".to_owned())], search_figures)
        };
        let value_colour = if unsupported { T.warn } else { T.fg_2 };
        let figures = summary.into_iter().map(move |(label, value)| {
            h_flex()
                .flex_none()
                .gap(px(4.))
                .whitespace_nowrap()
                .children(label.map(|label| div().text_as(12., T.muted).child(ui::i18n::t(label))))
                .child(mono(value).text_as(12., value_colour))
        });
        let tip = {
            let mut lines = vec![
                format!("{} {}", config.name, config.version)
                    .trim()
                    .to_owned(),
            ];
            if let Some((depth, sel)) = stats
                .as_ref()
                .and_then(|stats| Some((stats.depth, stats.seldepth?)))
            {
                lines.push(format!("{} {depth}/{sel}", ui::i18n::t("common.depth")));
            }
            SharedString::from(lines.join("\n"))
        };
        let progress = search
            .clone()
            .flatten()
            .or_else(|| stats.clone())
            .as_ref()
            .and_then(|stats| panels::limit_progress(stats, limit))
            .filter(|_| config.use_analysis);
        let colour = board_header::engine_colour(config, index);
        let searching = config.use_analysis && running.is_some();
        let chosen = self.engine_settings_open && self.panel_engine_id(cx) == Some(id);
        v_flex()
            .bg(rgb(T.surface_2))
            .border_b_as(T.divider)
            .child(
                h_flex()
                    .min_h(px(44.))
                    .py(px(6.))
                    .px(px(16.))
                    .gap(px(8.))
                    .child(
                        div().col_w(18.).child(
                            check(
                                SharedString::from(format!("engine-on-{id}")),
                                config.use_analysis,
                                "",
                            )
                            .on_change(this.listen_with(
                                move |screen, on, _, cx| screen.set_engine_analysis(id, on, cx),
                            )),
                        ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .size(px(10.))
                            .rounded(px(2.))
                            .bg(rgb(colour)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(60.))
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(if searching {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(rgb(if config.use_analysis { T.fg } else { T.muted }))
                            .child(config.name.clone()),
                    )
                    .when(!config.use_analysis, |row| {
                        row.child(
                            ui::widgets::badge(ui::i18n::t("common.off"))
                                .rounded_full()
                                .text_color(rgb(T.muted)),
                        )
                    })
                    .child(
                        // In a narrow panel the figures wrap onto a second line instead of
                        // running past the edge, each one kept whole.
                        h_flex()
                            .id(SharedString::from(format!("engine-stats-{id}")))
                            .flex_shrink(1.)
                            .min_w_0()
                            .flex_wrap()
                            .justify_end()
                            .gap_x(px(12.))
                            .children(figures)
                            .tooltip(move |window, cx| {
                                gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                            }),
                    )
                    .child(
                        icon_btn(("engine-options", id as usize), "icons/settings-2.svg")
                            .square()
                            .w(28.)
                            .h(28.)
                            .color(T.muted)
                            .kind(if chosen {
                                ui::widgets::BtnKind::Pressed
                            } else {
                                ui::widgets::BtnKind::Ghost
                            })
                            .tooltip("analyse.engines_panel.lines_threads_hash_engine")
                            .on_click(this.listen(move |screen, _, cx| {
                                let open = !(screen.engine_settings_open
                                    && screen.panel_engine == Some(id));
                                screen.panel_engine = Some(id);
                                screen.engine_settings_open = open;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div().h(px(2.)).w_full().children(
                    progress.map(|fraction| {
                        div().h_full().w(gpui::relative(fraction)).bg(rgb(T.accent))
                    }),
                ),
            )
    }

    /// An engine's lines, best first, or a note while there are none yet.
    fn render_engine_lines(
        &mut self,
        id: EngineId,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity();
        if self.engine_hidden() {
            return v_flex().child(
                div()
                    .h(px(LINE_H))
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .border_b_as(T.divider)
                    .text_as(12., T.muted)
                    .child(ui::i18n::t("analyse.engine_play.lines_hidden")),
            );
        }
        let rows: Vec<(usize, MoveRow)> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.engine_id == Some(id) && !row.pv.is_empty())
            .map(|(index, row)| (index, row.clone()))
            .collect();
        let mut lines = v_flex();
        let frozen = self
            .frozen_source()
            .filter(|row| row.engine_id == Some(id))
            .cloned();
        if rows.is_empty() && frozen.is_none() {
            let searching = self.live.read(cx).on && self.live.read(cx).end.is_none();
            // While searching, blank rows hold the height of the lines shown last, so the
            // panels below stay put when the position changes.
            let reserved = if searching {
                self.engine_line_counts.get(&id).copied().unwrap_or(1)
            } else {
                1
            };
            let row = || {
                div()
                    .h(px(LINE_H))
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .border_b_as(T.divider)
            };
            return lines
                .child(row().text_as(12., T.muted).child(ui::i18n::t(if searching {
                    "Waiting for engine lines…"
                } else {
                    "common.stopped"
                })))
                .children((1..reserved).map(|_| row()));
        }
        let waiting = rows.is_empty();
        if !waiting {
            self.engine_line_counts.insert(id, rows.len());
        }
        let quality_arrows = self.model.read(cx).config.view.quality_arrows;
        let notation = self.model.read(cx).config.board.notation;
        let game = self.tree.node(self.current);
        let (game_pos, game_ply) = (game.pos.clone(), game.ply);
        let (live_pos, live_ply) = (self.analysed_pos(), self.analysed_ply());
        // The frozen row comes first and takes an index past the live rows.
        let entries: Vec<(usize, MoveRow, bool)> = frozen
            .map(|row| (self.rows.len(), row, true))
            .into_iter()
            .chain(rows.into_iter().map(|(index, row)| (index, row, false)))
            .collect();
        // The engine's best line is marked with an accent bar along its left edge.
        let best_index = entries
            .iter()
            .find(|(_, _, frozen)| !frozen)
            .map(|(index, ..)| *index);
        let mut previewed = false;
        for (index, row, frozen) in entries {
            let (pos, ply) = if frozen {
                (&game_pos, game_ply)
            } else {
                (&live_pos, live_ply)
            };
            let white_to_move = pos.turn().is_white();
            let selected = frozen || self.selected.as_ref().is_some_and(|key| key.matches(&row));
            let expanded = frozen
                || self
                    .expanded_pv
                    .as_ref()
                    .is_some_and(|key| key.matches(&row));
            let key = RowKey::of(&row);
            let mv = row
                .san
                .parse::<chess_core::shakmaty::san::San>()
                .ok()
                .and_then(|parsed| parsed.to_move(pos).ok());
            let shown = display_san(&row.san, mv.as_ref(), notation);
            let label = chess_core::notation::numbered(ply + 1, &shown);
            let label_colour = row
                .quality
                .filter(|_| quality_arrows)
                .map_or(T.fg, quality_color);
            let (cloud_text, cloud_colour) = row.cloud.as_ref().map_or_else(
                || ("—".to_owned(), T.faint),
                |cloud| online::cloud_cell(cloud, white_to_move),
            );
            let (select, expand, add) = (this.clone(), key.clone(), row.pv.clone());
            let group = SharedString::from(format!("engine-line-{index}"));
            let wdl = moves_table::wdl_percentages(row.wdl);
            lines = lines.child(
                h_flex()
                    .id(("engine-line", index))
                    .group(group.clone())
                    .relative()
                    .h(px(LINE_H))
                    .px(px(16.))
                    .gap(px(8.))
                    .border_b_as(T.divider)
                    .cursor_pointer()
                    .when(selected, |el| el.bg(rgb(T.selected)))
                    .when(!selected, |el| el.hover(|style| style.bg(rgb(T.hover))))
                    .when(!frozen, |el| {
                        el.on_click(move |_, _, cx| {
                            let key = key.clone();
                            select.update(cx, |screen, cx| screen.select_row(key, cx));
                        })
                    })
                    .when(selected || best_index == Some(index), |el| {
                        el.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(px(2.))
                                .bg(rgb(T.accent)),
                        )
                    })
                    .child(
                        // Plain text under its caption, like the other figures in the row.
                        mono(row.score.map_or_else(|| "—".to_owned(), Score::display))
                            .col_w(COL_EVAL)
                            .whitespace_nowrap()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_as(12., T.fg),
                    )
                    .when(self.show_wdl, |el| {
                        el.child(
                            div()
                                .id(("engine-line-wdl", index))
                                .col_w(COL_WDL)
                                .child(moves_table::wdl_bar(row.wdl).into_any_element())
                                .when_some(wdl, |cell, [w, d, l]| {
                                    let text = SharedString::from(format!(
                                        "{} {w:.0}%, {} {d:.0}%, {} {l:.0}%",
                                        ui::i18n::t("analyse.engines_panel.white_wins"),
                                        ui::i18n::t("draw"),
                                        ui::i18n::t("analyse.engines_panel.black_wins"),
                                    ));
                                    cell.tooltip(move |window, cx| {
                                        gpui_component::tooltip::Tooltip::new(text.clone())
                                            .build(window, cx)
                                    })
                                }),
                        )
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .gap(px(4.))
                            .child(self.render_compact_pv(
                                &row,
                                index,
                                (&label, label_colour),
                                expanded,
                                frozen,
                                cx,
                            ))
                            .child(
                                icon_btn(
                                    ("expand-pv", index),
                                    if expanded {
                                        "icons/chevron-down.svg"
                                    } else {
                                        "icons/chevron-right.svg"
                                    },
                                )
                                .square()
                                .w(28.)
                                .h(28.)
                                .color(T.muted)
                                .kind(ui::widgets::BtnKind::Ghost)
                                .tooltip(ui::i18n::t(if expanded {
                                    "analyse.engines_panel.collapse"
                                } else {
                                    "analyse.engines_panel.expand"
                                }))
                                .on_click(this.listen(
                                    move |screen, _, cx| {
                                        cx.stop_propagation();
                                        if frozen {
                                            // Folding the previewed line goes back to the game.
                                            screen.exit_pv_preview(cx);
                                        } else if expanded {
                                            screen.expanded_pv = None;
                                        } else {
                                            screen.select_row(expand.clone(), cx);
                                            screen.expanded_pv = Some(expand.clone());
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .when(self.online.open, |el| {
                        el.child(
                            mono(cloud_text)
                                .col_w(COL_CLOUD)
                                .whitespace_nowrap()
                                .text_as(12., cloud_colour),
                        )
                    })
                    .child(
                        div()
                            .col_w(COL_ADD)
                            .opacity(if selected { 1. } else { 0. })
                            .group_hover(group, |style| style.opacity(1.))
                            .child(
                                icon_btn(("add-line", index), "icons/plus.svg")
                                    .square()
                                    .w(28.)
                                    .h(28.)
                                    .color(T.muted)
                                    .kind(ui::widgets::BtnKind::Ghost)
                                    .tooltip("analyse.engines_panel.add_line_game")
                                    .on_click(this.listen(move |screen, _, cx| {
                                        screen.add_line(&add);
                                        screen
                                            .model
                                            .toast("analyse.engines_panel.line_added_game", cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
            if expanded {
                previewed = true;
                lines = lines.child(self.render_line_preview(false, cx));
            }
        }
        if waiting {
            let searching = self.live.read(cx).on && self.live.read(cx).end.is_none();
            lines = lines.child(
                div()
                    .h(px(LINE_H))
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .border_b_as(T.divider)
                    .text_as(12., T.muted)
                    .child(ui::i18n::t(if searching {
                        "Waiting for engine lines…"
                    } else {
                        "common.stopped"
                    })),
            );
        }
        // The previewed line's actions run along the bottom of the engine's lines.
        if previewed {
            lines = lines.child(
                div()
                    .px(px(16.))
                    .py(px(8.))
                    .border_t_as(T.divider_soft)
                    .child(self.render_preview_actions(cx)),
            );
        }
        lines
    }
}

/// A search's figures for an engine row, each a label and its value: depth, nodes,
/// tablebase hits, speed, time and hash use.
fn search_figures(stats: &engine::AnalysisUpdate) -> Vec<(Option<&'static str>, String)> {
    let mut parts = vec![(Some("common.depth"), stats.depth.to_string())];
    parts.extend(
        stats
            .nodes
            .map(|nodes| (Some("common.nodes"), engine::format_nodes(nodes))),
    );
    parts.extend(
        stats
            .tbhits
            .filter(|hits| *hits > 0)
            .map(|hits| (Some("analyse.engines_panel.tb"), engine::format_nodes(hits))),
    );
    parts.extend(stats.nps.map(|nps| {
        (
            Some("analyse.engines_panel.speed"),
            engine::format_speed(nps),
        )
    }));
    parts.extend(
        stats
            .time_ms
            .map(|ms| (Some("common.time"), super::search_time(ms))),
    );
    parts.extend(
        stats
            .hashfull
            .map(|full| (Some("Hash"), format!("{:.0}%", f64::from(full) / 10.))),
    );
    parts
}
