//! Settings › Board: the theme, board colours, pieces and sounds.

use ui::DisplayName;

use super::*;

pub(super) fn tile(id: impl Into<gpui::ElementId>, selected: bool) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .p(px(8.))
        // At least 84px, wider for a long name such as Electric violet.
        .min_w(px(84.))
        .rounded(px(6.))
        .cursor_pointer()
        .border_1()
        .border_color(rgb(if selected { T.fg } else { T.border_strong }))
        .hover(|style| style.bg(rgb(T.hover)))
}

pub(super) fn tile_label(text: &'static str) -> Div {
    div()
        .text_as(13., T.fg_2)
        .whitespace_nowrap()
        .child(ui::i18n::t(text))
}

pub(super) fn board_check(
    id: &'static str,
    value: bool,
    label: &'static str,
    this: Entity<SettingsScreen>,
    set: fn(&mut crate::config::BoardConfig, bool),
) -> impl IntoElement {
    div().child(
        check(id, value, label).on_change(this.listen_with(move |screen, value, _, cx| {
            screen.update_board(cx, |board| set(board, value));
        })),
    )
}

impl SettingsScreen {
    pub(super) fn update_board(
        &self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut crate::config::BoardConfig),
    ) {
        self.model.update(cx, |model, cx| {
            change(&mut model.config.board);
            model.save_config(cx);
            cx.emit(ModelEvent::BoardPrefs);
        });
    }

    pub(super) fn render_appearance(&mut self, cx: &mut Context<Self>) -> Div {
        let selected = self.model.read(cx).config.ui_theme;
        let mut choices = h_flex().flex_wrap().gap(px(8.));
        for (index, choice) in ui::UiTheme::ALL.into_iter().enumerate() {
            let palette = choice.palette();
            choices = choices.child(
                tile(("ui-theme", index), selected == choice)
                    .child(tile_label(choice.name()))
                    .child(
                        h_flex().gap(px(3.)).children(
                            [palette.bg, palette.surface, palette.accent, palette.fg]
                                .into_iter()
                                .map(|color| div().size(px(10.)).rounded(px(2.)).bg(rgb(color))),
                        ),
                    )
                    .on_click(cx.listener(move |screen, _, _, cx| {
                        ui::set_theme(choice, cx);
                        screen.model.update(cx, |model, cx| {
                            model.config.set_ui_theme(choice);
                            model.save_config(cx);
                            cx.emit(ModelEvent::BoardPrefs);
                        });
                        cx.notify();
                    })),
            );
        }
        section(ui::i18n::t("settings.board.appearance"))
            .child(option_row(
                ui::i18n::t("settings.board.theme"),
                Some(ui::i18n::t("settings.board.applies_entire_interface")),
                choices,
            ))
            .child(option_row(
                ui::i18n::t("settings.board.language"),
                None,
                div().w(px(190.)).child(select_el(&self.language)),
            ))
    }

    pub(super) fn render_board_section(&mut self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let config = self.model.read(cx).config.board.clone();
        let boards = self.render_board_tiles(&config, cx);
        let pieces = self.render_piece_tiles(&config, cx);
        let check_row = self.render_board_checks(&config, cx);
        let preview_this = this.clone();
        let sound_choices = segmented(
            "sound-profile",
            crate::sound::SoundProfile::ALL.map(|profile| (profile, profile.name())),
            config.sound_profile,
            this.listen_with(|screen, profile, _, cx| {
                screen.update_board(cx, |board| board.sound_profile = profile);
                screen.model.read(cx).config.board.play_sample();
            }),
        )
        .flex_wrap()
        .gap_y(px(6.));
        section(ui::i18n::t("settings.board_pieces"))
            .child(option_row(
                ui::i18n::t("settings.board.board"),
                None,
                boards,
            ))
            .child(option_row(
                ui::i18n::t("settings.board.pieces"),
                None,
                pieces,
            ))
            .child(option_row(
                ui::i18n::t("settings.board.coordinates"),
                None,
                segmented(
                    "coords",
                    [
                        (ui::CoordinateStyle::OnSquares, "settings.board.squares"),
                        (ui::CoordinateStyle::Outside, "settings.board.outside"),
                        (ui::CoordinateStyle::Off, "common.off"),
                    ],
                    config.coordinates,
                    this.listen_with(|screen, value, _, cx| {
                        screen.update_board(cx, |board| board.coordinates = value)
                    }),
                ),
            ))
            .child(option_row(
                ui::i18n::t("settings.board.move_sound"),
                Some(ui::i18n::t(
                    "settings.board.choose_sound_preview_current_volume",
                )),
                h_flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(sound_choices)
                    .child(
                        btn("preview-move-sound", ui::i18n::t("common.preview"))
                            .disabled(!config.move_sounds || config.sound_volume == 0)
                            .on_click(move |_, cx| {
                                preview_this
                                    .read(cx)
                                    .model
                                    .read(cx)
                                    .config
                                    .board
                                    .play_sample();
                            }),
                    ),
            ))
            .child(option_row(
                ui::i18n::t("settings.board.sound_volume"),
                Some(ui::i18n::t("settings.board.for_move_sounds")),
                h_flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(160.))
                            .child(Slider::new(&self.volume).bg(rgb(T.accent))),
                    )
                    .child(
                        mono(if config.move_sounds {
                            format!("{}%", config.sound_volume)
                        } else {
                            ui::i18n::t("common.off").to_owned()
                        })
                        .text_as(13., T.muted),
                    ),
            ))
            .child(option_row(
                ui::i18n::t("settings.board.move_animation"),
                None,
                h_flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(160.))
                            .child(Slider::new(&self.animation).bg(rgb(T.accent))),
                    )
                    .child(mono(format!("{} ms", config.animation_ms)).text_as(13., T.muted)),
            ))
            .child(option_row(ui::i18n::t("common.notation"), None, {
                let mut row = h_flex().gap(px(6.));
                for (index, (value, label)) in [
                    (Notation::San, "Nf3"),
                    (Notation::Figurine, "♘f3"),
                    (Notation::Long, "g1-f3"),
                ]
                .into_iter()
                .enumerate()
                {
                    row = row.child(
                        btn(("notation", index), label)
                            .mono()
                            .pad(10.)
                            .selected(config.notation == value)
                            .on_click(this.listen(move |screen, _, cx| {
                                screen.update_board(cx, |board| board.notation = value);
                            })),
                    );
                }
                row
            }))
            .child(option_row(
                ui::i18n::t("settings.board.board_behaviour"),
                None,
                check_row,
            ))
    }

    /// The board colour tiles.
    fn render_board_tiles(
        &self,
        config: &crate::config::BoardConfig,
        cx: &mut Context<Self>,
    ) -> Div {
        let this = cx.entity();
        let mut boards = h_flex().flex_wrap().gap(px(8.));
        for (index, theme) in ui::BoardTheme::ALL.into_iter().enumerate() {
            let selected = config.theme == theme;
            boards = boards.child(
                tile(("board-theme", index), selected)
                    .on_click(this.listen_event(move |screen, _, _, cx| {
                        screen.update_board(cx, |board| board.theme = theme);
                    }))
                    .child(theme_swatch(theme, px(56.), cx))
                    .child(tile_label(theme.name())),
            );
        }
        boards
    }

    /// The piece set tiles, each a black knight on the chosen board's light square.
    fn render_piece_tiles(
        &self,
        config: &crate::config::BoardConfig,
        cx: &mut Context<Self>,
    ) -> Div {
        let this = cx.entity();
        let mut pieces = h_flex().flex_wrap().gap(px(8.));
        let knight = |set: ui::PieceSet| {
            img(set.asset(chess_core::shakmaty::Piece {
                color: chess_core::Color::Black,
                role: chess_core::Role::Knight,
            }))
            .size(px(44.))
            .into_any_element()
        };
        let board_theme = config.prefs().theme;
        let mut sets: Vec<(ui::PieceSet, gpui::AnyElement)> =
            ui::PieceSet::IMAGES.map(|set| (set, knight(set))).into();
        sets.extend([
            (
                ui::PieceSet::Letters,
                div()
                    .text_size(px(32.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(ui::board::piece_colour(
                        board_theme,
                        chess_core::Color::Black,
                    )))
                    .child("N")
                    .into_any_element(),
            ),
            (
                ui::PieceSet::Flat,
                svg()
                    .path("pieces/merida/bN.svg")
                    .size(px(34.))
                    .text_color(rgb(ui::board::piece_colour(
                        board_theme,
                        chess_core::Color::Black,
                    )))
                    .into_any_element(),
            ),
        ]);
        for (index, (saved, preview)) in sets.into_iter().enumerate() {
            let selected = config.pieces == saved;
            pieces = pieces.child(
                tile(("piece-set", index), selected)
                    .on_click(this.listen_event(move |screen, _, _, cx| {
                        screen.update_board(cx, |board| board.pieces = saved);
                    }))
                    .child(
                        div()
                            .size(px(56.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(2.))
                            .bg(rgb(board_theme.colors().0))
                            .child(preview),
                    )
                    .child(tile_label(saved.name())),
            );
        }
        pieces
    }

    /// The board behaviour checks: legal moves, last move, badges, auto-queen, arrows, sounds.
    fn render_board_checks(
        &self,
        config: &crate::config::BoardConfig,
        cx: &mut Context<Self>,
    ) -> Div {
        let this = cx.entity();
        h_flex()
            .flex_wrap()
            .gap_x(px(24.))
            .gap_y(px(8.))
            .child(board_check(
                "legal",
                config.show_legal,
                ui::i18n::t("settings.board.show_legal_moves"),
                this.clone(),
                |b, v| b.show_legal = v,
            ))
            .child(board_check(
                "last",
                config.highlight_last,
                ui::i18n::t("settings.board.highlight_last_move"),
                this.clone(),
                |b, v| b.highlight_last = v,
            ))
            .child(board_check(
                "move-badges",
                config.show_move_badges,
                "Show move quality badges",
                this.clone(),
                |b, v| b.show_move_badges = v,
            ))
            .child(board_check(
                "live-move-badges",
                config.live_move_badges,
                "settings.board.badge_moves_live_analysis",
                this.clone(),
                |b, v| b.live_move_badges = v,
            ))
            .child(board_check(
                "queen",
                config.auto_queen,
                "Auto-promote to queen",
                this.clone(),
                |b, v| b.auto_queen = v,
            ))
            .child(board_check(
                "click-arrows",
                config.click_arrows,
                "Click an engine arrow to play it",
                this.clone(),
                |b, v| b.click_arrows = v,
            ))
            .child(board_check(
                "flip-to-my-side",
                config.flip_to_my_side,
                ui::i18n::t("settings.board.flip_to_my_side"),
                this.clone(),
                |b, v| b.flip_to_my_side = v,
            ))
            .child(board_check(
                "sounds",
                config.move_sounds,
                ui::i18n::t("settings.board.move_sounds"),
                this.clone(),
                |b, v| b.move_sounds = v,
            ))
    }

    pub(super) fn render_board_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        v_flex()
            .gap(px(16.))
            .child(page_title(ui::i18n::t("settings.board_pieces")))
            .child(self.render_board_section(cx))
    }
}
