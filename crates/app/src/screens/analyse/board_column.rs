//! The board column: the board with its arrows, the eval bar and the evaluation graph.

use super::*;

/// Touchpad travel, in pixels, that steps one move.
const WHEEL_STEP: f32 = 48.;

impl AnalyseScreen {
    /// Steps through the game with the scroll wheel over the board: down goes forward,
    /// up goes back. A mouse wheel steps one move per notch; a touchpad steps once per
    /// `WHEEL_STEP` pixels of travel.
    fn wheel_step(
        &mut self,
        event: &gpui::ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if self.editor.is_some() {
            return;
        }
        let steps = match event.delta {
            gpui::ScrollDelta::Lines(delta) => {
                self.wheel_travel = 0.;
                if delta.y < 0. {
                    1
                } else if delta.y > 0. {
                    -1
                } else {
                    0
                }
            }
            gpui::ScrollDelta::Pixels(delta) => {
                let y = f32::from(delta.y);
                // Turning back starts counting afresh.
                if y * self.wheel_travel < 0. {
                    self.wheel_travel = 0.;
                }
                self.wheel_travel += y;
                let steps = (self.wheel_travel / WHEEL_STEP).trunc();
                self.wheel_travel -= steps * WHEEL_STEP;
                -steps as i32
            }
        };
        for _ in 0..steps.unsigned_abs() {
            self.step(steps.signum(), window, cx);
        }
    }

    pub(super) fn update_arrows(&mut self, cx: &mut Context<Self>) {
        // A hovered move in Line preview that can be played on the board shows just that
        // move. Later moves are only on the peek board: their arrows would make no sense
        // here. The line can change under a still mouse, so it is read again from the
        // line shown now; a move that is no longer there ends the hover.
        if let Some(index) = self.pv_hover {
            match self.hovered_move(index) {
                Some(mv) if index == self.shown_moves() => {
                    let arrows: Vec<Arrow> = mv
                        .from()
                        .map(|from| Arrow::new(from, mv.to()))
                        .into_iter()
                        .collect();
                    self.board
                        .update(cx, |board, cx| board.set_arrows(arrows, cx));
                    return;
                }
                Some(_) => {}
                None => self.pv_hover = None,
            }
        }
        // A highlighted range is already drawn on the board.
        if self.pv_view.as_ref().is_some_and(PvView::is_range) {
            return;
        }
        // The board shows the previewed position, which only the kibitz analyses.
        if self.pv_kibitz {
            let arrows: Vec<Arrow> = self
                .kibitz
                .read(cx)
                .line
                .as_ref()
                .and_then(|line| {
                    let (_, moves) =
                        panels::replay(&self.shown_pos(), &line.sans[..line.sans.len().min(1)]);
                    let mv = moves.first()?;
                    Some(Arrow::new(mv.from()?, mv.to()))
                })
                .into_iter()
                .collect();
            self.board
                .update(cx, |board, cx| board.set_arrows(arrows, cx));
            return;
        }
        let pos = self.analysed_pos();
        let arrow_for = |san: &str| -> Option<Arrow> {
            let parsed: chess_core::shakmaty::san::San = san.parse().ok()?;
            let mv = parsed.to_move(&pos).ok()?;
            Some(Arrow::new(mv.from()?, mv.to()))
        };
        let quality_arrows = self.model.read(cx).config.view.quality_arrows;
        let relative = |score: Score| {
            if pos.turn().is_white() {
                score
            } else {
                score.negate()
            }
        };
        let best = self
            .rows
            .iter()
            .filter_map(|row| row.score.map(relative))
            .max_by_key(|score| score.sort_key());
        let engine_color = |row: &MoveRow| {
            row.engine_id
                .and_then(|id| self.model.read(cx).engine(id)?.arrow_color)
        };
        let mut arrows: Vec<Arrow> = Vec::new();
        if !quality_arrows {
            // Each engine's best move, in that engine's colour; engines that agree
            // share the first one's arrow.
            let mut seen: Vec<String> = Vec::new();
            for (_, san, colour) in self.engine_best_moves(cx) {
                if seen.contains(&san) {
                    continue;
                }
                if let Some(arrow) = arrow_for(&san) {
                    arrows.push(arrow.with_color(colour));
                }
                seen.push(san);
            }
        }
        if quality_arrows {
            // Every engine line gets an arrow coloured by quality, worst drawn first
            // so the best end up on top; the selected one is drawn last of all.
            let mut graded: Vec<(&MoveRow, Quality)> = self
                .rows
                .iter()
                .filter(|row| !row.pv.is_empty())
                .filter_map(|row| Some((row, row.quality?)))
                .collect();
            // Several engines on one move share its arrow: the best-ranked row's.
            let mut seen: Vec<&str> = Vec::new();
            graded.retain(|(row, _)| {
                let first = !seen.contains(&row.san.as_str());
                seen.push(&row.san);
                first
            });
            graded.sort_by_key(|(_, quality)| std::cmp::Reverse(*quality));
            let selected_san = self.selected.as_ref().map(|key| key.san.as_str());
            for (row, quality) in graded {
                if selected_san == Some(row.san.as_str()) {
                    continue;
                }
                if let Some(arrow) = arrow_for(&row.san) {
                    let scale = best
                        .zip(row.score.map(relative))
                        .map_or(1.0, |(best, score)| {
                            engine::quality::secondary_arrow_scale(best, score)
                        });
                    let arrow = arrow.with_scale(scale);
                    arrows.push(
                        arrow.with_color(
                            engine_color(row).unwrap_or_else(|| quality_color(quality)),
                        ),
                    );
                }
            }
        }
        if let Some(key) = &self.selected
            && let Some(arrow) = arrow_for(&key.san)
        {
            let quality = self
                .selected_row()
                .and_then(|row| row.quality)
                .filter(|_| quality_arrows);
            let arrow = match quality {
                Some(quality) => arrow.with_color(quality_color(quality)),
                None => arrow,
            };
            arrows.push(match self.selected_row().and_then(engine_color) {
                Some(color) => arrow.with_color(color),
                None => arrow,
            });
        }
        self.board
            .update(cx, |board, cx| board.set_arrows(arrows, cx));
    }

    /// The board with its strips, legend and move buttons, and the panels placed under
    /// it (the game review at first).
    pub(super) fn render_board_column(
        &mut self,
        board_size: Pixels,
        below: gpui::AnyElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let end = self.live.read(cx).end;
        let header = self.render_board_header(end, cx);
        let legend = self.render_arrow_legend(cx);
        let flipped = self.board.read(cx).is_flipped();
        let (top_side, bottom_side) = if flipped {
            (chess_core::Color::White, chess_core::Color::Black)
        } else {
            (chess_core::Color::Black, chess_core::Color::White)
        };
        let top_strip = self.render_player_strip(top_side, end, cx);
        let bottom_strip = self.render_player_strip(bottom_side, end, cx);
        let nav_bar = self.render_nav_bar(board_size, cx);
        v_flex()
            .flex_none()
            .w(board_size)
            .min_h_full()
            .pb(px(16.))
            .child(header)
            .child(top_strip)
            .child({
                let (evals, _) = self.line_evals(&[self.current], cx);
                let share = evals[0].map_or(0.5, |cp| {
                    ((engine::quality::winning_chances(Score::Cp(cp)) + 1.) / 2.) as f32
                });
                let bar_label = match evals[0] {
                    Some(cp) => format!(
                        "{} {}",
                        ui::i18n::t("analyse.board_column.evaluation_bar"),
                        Score::Cp(cp).display()
                    ),
                    None => ui::i18n::t("analyse.board_column.evaluation_bar_no_evaluation_yet")
                        .to_owned(),
                };
                div()
                    .relative()
                    .size(board_size)
                    .flex_none()
                    .when(!self.engine_hidden(), |board| {
                        board.child(
                            div().absolute().left(px(-14.)).top(px(0.)).child(
                                ui::eval_bar::EvalBar::new("analysis-eval", share, board_size)
                                    .flipped(self.board.read(cx).is_flipped())
                                    .mid_line()
                                    .label(bar_label),
                            ),
                        )
                    })
                    .on_scroll(cx.listener(Self::wheel_step))
                    .child(self.board.clone())
            })
            .child(bottom_strip)
            .child(legend)
            .child(nav_bar)
            .child(below)
    }

    /// One player above or below the board: a swatch in their piece colour, the name
    /// (or a link to add it) and rating, a dot when they are to move, the pieces they
    /// are up on and a badge with the material balance.
    fn render_player_strip(
        &self,
        side: chess_core::Color,
        end: Option<chess_core::GameEnd>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let this = cx.entity();
        let shown = self.shown_pos();
        let to_move = shown.turn();
        let balance = chess_core::material_balance(shown.board());
        let prefs = self.model.read(cx).config.board.prefs();
        let editing = self.editor.is_some();
        let material = (!balance.up(side).is_empty() && !editing).then(|| {
            ui::board::material_strip(balance.up(side), side.other(), None, prefs.pieces, 17.)
        });
        // The badge shows the lead on the side that has it, and "=" on both when level.
        let level = balance.lead(side).is_none() && balance.lead(side.other()).is_none();
        let badge = balance
            .lead(side)
            .map(|lead| format!("+{lead}"))
            .or_else(|| level.then(|| "=".to_owned()))
            .filter(|_| !editing);
        let tag = if side.is_white() { "White" } else { "Black" };
        let named = game_card::known_header(&self.tree, tag).is_some();
        let (name, rating) = self.player(side);
        h_flex()
            .h(px(26.))
            .gap(px(8.))
            .child(
                // The side to move is marked beside its name.
                div()
                    .flex_none()
                    .size(px(6.))
                    .rounded_full()
                    .when(to_move == side && end.is_none(), |dot| {
                        dot.bg(rgb(T.accent))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .size(px(10.))
                    .rounded(px(2.))
                    .bg(rgb(ui::board::piece_colour(prefs.theme, side)))
                    .border_as(T.border_strong),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .when(!named, |el| el.text_color(rgb(T.muted)))
                    .child(name),
            )
            .child(mono(rating).flex_none().text_as(12., T.muted))
            .when(!named, |row| {
                row.child(
                    btn(("add-name", side as usize), "analyse.board_column.add_name")
                        .mini()
                        .pad(4.)
                        .kind(ui::widgets::BtnKind::Ghost)
                        .color(T.accent)
                        .tooltip("analyse.board_column.name_players_games_headers")
                        .on_click(this.listen(move |screen, window, cx| {
                            screen.set_sheet_tab(SheetTab::Headers, window, cx)
                        })),
                )
            })
            .child(div().flex_1())
            .children(material)
            .children(badge.map(|text| ui::widgets::badge(text).font_family(MONO)))
    }

    /// Evals along the shown line: the game's own, else what any engine found for that
    /// position, including by another move order.
    pub(super) fn line_evals(
        &self,
        ids: &[NodeId],
        cx: &gpui::App,
    ) -> (Vec<Option<i32>>, Vec<Option<u32>>) {
        // While the engine plays, no evaluation shows: not in the bar, the review or the
        // move judgements.
        if self.engine_hidden() {
            return (vec![None; ids.len()], vec![None; ids.len()]);
        }
        let live = self.live.read(cx);
        let engines = live.engine_ids();
        ids.iter()
            .map(|id| {
                let cached = || {
                    live.cache.eval(
                        &engines,
                        position_hash(&self.tree.node(*id).pos),
                        &crate::analysis_store::tree_position_key(&self.tree, *id),
                    )
                };
                match self.evals.get(id) {
                    Some(cp) => (Some(*cp), self.depths.get(id).copied().filter(|d| *d > 0)),
                    None => match cached() {
                        Some((cp, depth)) => (Some(cp), Some(depth)),
                        None => (None, None),
                    },
                }
            })
            .unzip()
    }
}
