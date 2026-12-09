//! The filters column: which puzzles to deal, their rating range, themes and opening.

use ui::widgets::{Listen, check, section_label, segmented, stepper};

use super::*;
use crate::controls::text_input;

/// How far one press of a rating stepper moves the bound.
const RATING_STEP: u32 = 50;
const LOWEST: u32 = 400;
const HIGHEST: u32 = 3300;

/// A Lichess theme as players read it, such as "Mate in 2" for `mateIn2`.
pub(super) fn theme_label(theme: &str) -> String {
    let key = format!("puzzles.themes.{}", theme_key(theme));
    let text = ui::i18n::t(&key);
    if text == key {
        theme.to_owned()
    } else {
        text.to_owned()
    }
}

/// `mateIn2` → `mate_in_2`, for the locale key.
fn theme_key(theme: &str) -> String {
    let mut key = String::new();
    let mut previous_digit = false;
    for ch in theme.chars() {
        let digit = ch.is_ascii_digit();
        if ch.is_ascii_uppercase() || (digit && !previous_digit) {
            key.push('_');
        }
        key.push(ch.to_ascii_lowercase());
        previous_digit = digit;
    }
    key
}

impl PuzzlesScreen {
    pub(super) fn set_source(&mut self, source: Source, cx: &mut Context<Self>) {
        if self.source != source {
            self.source = source;
            self.filters_changed(cx);
        }
    }

    /// Deals Games and Missed puzzles from one database's set, or from all with `None`.
    fn set_games_database(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let database = index
            .and_then(|index| self.sets.get(index))
            .map(|set| set.database.clone());
        if self.games_database != database {
            self.games_database = database;
            self.filters_changed(cx);
        }
    }

    /// The choice of database for puzzles from games, when there is more than one set.
    fn render_games_database(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if self.source == Source::Lichess || self.sets.len() < 2 {
            return None;
        }
        let model = self.model.read(cx);
        let chosen = self
            .games_database
            .as_ref()
            .and_then(|chosen| self.sets.iter().position(|set| &set.database == chosen));
        let options: Vec<(Option<usize>, String)> = std::iter::once((
            None,
            ui::i18n::t("puzzles.filters.all_databases").to_owned(),
        ))
        .chain(
            self.sets
                .iter()
                .enumerate()
                .map(|(index, set)| (Some(index), model.database_name(&set.database))),
        )
        .collect();
        let this = cx.entity();
        Some(
            v_flex()
                .gap(px(8.))
                .child(section_label("puzzles.filters.database"))
                .child(
                    segmented(
                        "puzzle-games-database",
                        options,
                        chosen,
                        move |index, _, cx| {
                            this.update(cx, |screen, cx| screen.set_games_database(index, cx))
                        },
                    )
                    .flex_wrap(),
                ),
        )
    }

    fn toggle_theme(&mut self, theme: &'static str, cx: &mut Context<Self>) {
        if let Some(index) = self.themes.iter().position(|chosen| *chosen == theme) {
            self.themes.remove(index);
        } else {
            self.themes.push(theme);
        }
        self.filters_changed(cx);
    }

    fn set_range(&mut self, min: u32, max: u32, cx: &mut Context<Self>) {
        self.min_rating = min.clamp(LOWEST, HIGHEST);
        self.max_rating = max.clamp(self.min_rating, HIGHEST);
        self.range_set = true;
        self.filters_changed(cx);
    }

    /// The source switch, then for Lichess puzzles the rating range, opening and themes.
    pub(super) fn render_filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let due = self.counts.due;
        let source = segmented(
            "puzzle-source",
            [
                (
                    Source::Lichess,
                    ui::i18n::t("puzzles.filters.lichess").to_owned(),
                ),
                (
                    Source::Games,
                    ui::i18n::t("puzzles.filters.games").to_owned(),
                ),
                (
                    Source::MissedAgain,
                    if due > 0 {
                        ui::i18n::tf("puzzles.filters.missed_count", &[&due.to_string()])
                    } else {
                        ui::i18n::t("puzzles.filters.missed").to_owned()
                    },
                ),
            ],
            self.source,
            {
                let this = this.clone();
                move |source, _, cx| this.update(cx, |screen, cx| screen.set_source(source, cx))
            },
        );
        let (min, max) = (self.min_rating, self.max_rating);
        let bound =
            |id: &'static str, value: u32, down: Option<(u32, u32)>, up: Option<(u32, u32)>| {
                let mut stepper = stepper(id, value.to_string()).value_width(48.);
                let (down_ok, up_ok) = (down.is_some(), up.is_some());
                let (down, up) = (down.unwrap_or((min, max)), up.unwrap_or((min, max)));
                stepper = stepper
                    .on_down(
                        down_ok,
                        this.listen(move |screen, _, cx| screen.set_range(down.0, down.1, cx)),
                    )
                    .on_up(
                        up_ok,
                        this.listen(move |screen, _, cx| screen.set_range(up.0, up.1, cx)),
                    );
                stepper
            };
        let min_stepper = bound(
            "puzzle-min-rating",
            min,
            (min > LOWEST).then(|| (min - RATING_STEP, max)),
            (min + RATING_STEP <= max).then(|| (min + RATING_STEP, max)),
        );
        let max_stepper = bound(
            "puzzle-max-rating",
            max,
            (max >= min + RATING_STEP).then(|| (min, max - RATING_STEP)),
            (max < HIGHEST).then(|| (min, max + RATING_STEP)),
        );
        let lichess = self.source == Source::Lichess;
        let games_database = self.render_games_database(cx);
        let chosen = self.themes.len();
        let mut theme_list = v_flex().gap(px(6.)).pt(px(4.));
        if self.themes_open {
            for &theme in trainer::THEMES {
                let checked = self.themes.contains(&theme);
                theme_list =
                    theme_list.child(
                        check(
                            ("puzzle-theme", theme_index(theme)),
                            checked,
                            theme_label(theme),
                        )
                        .text(13.)
                        .on_change(this.listen_with(
                            move |screen, _: bool, _, cx| screen.toggle_theme(theme, cx),
                        )),
                    );
            }
        }
        v_flex()
            .px(px(18.))
            .pt(px(16.))
            .pb(px(14.))
            .gap(px(14.))
            .child(
                v_flex()
                    .gap(px(8.))
                    .child(section_label("puzzles.filters.puzzles"))
                    .child(source),
            )
            .children(games_database)
            .when(lichess, |column| {
                column
                    .child(
                        v_flex()
                            .gap(px(8.))
                            .child(section_label("puzzles.filters.rating_range"))
                            .child(
                                h_flex()
                                    .gap(px(8.))
                                    .child(min_stepper)
                                    .child(div().text_as(13., T.muted).child("–"))
                                    .child(max_stepper),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap(px(8.))
                            .child(section_label("puzzles.filters.opening"))
                            .child(text_input(&self.opening)),
                    )
                    .child(
                        v_flex()
                            .gap(px(6.))
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(section_label("puzzles.filters.themes"))
                                    .child(
                                        btn(
                                            "puzzle-themes-toggle",
                                            if self.themes_open {
                                                "puzzles.filters.hide"
                                            } else {
                                                "puzzles.filters.show"
                                            },
                                        )
                                        .mini()
                                        .on_click(
                                            this.listen(|screen, _, cx| {
                                                screen.themes_open = !screen.themes_open;
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            .child(div().text_as(13., T.fg_2).child(if chosen == 0 {
                                ui::i18n::t("puzzles.filters.any_theme").to_owned()
                            } else {
                                self.themes
                                    .iter()
                                    .map(|theme| theme_label(theme))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            }))
                            .child(theme_list),
                    )
            })
    }
}

fn theme_index(theme: &str) -> usize {
    trainer::THEMES
        .iter()
        .position(|known| *known == theme)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_keys_are_snake_case() {
        assert_eq!(theme_key("mateIn2"), "mate_in_2");
        assert_eq!(theme_key("xRayAttack"), "x_ray_attack");
        assert_eq!(theme_key("fork"), "fork");
    }
}
