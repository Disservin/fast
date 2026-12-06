//! The Rating panel: the user's puzzle rating and the latest attempts.

use ui::widgets::{col_heading, panel, panel_header, table_header};

use super::*;

/// How many attempts the panel lists.
pub(super) const HISTORY: usize = 12;

impl PuzzlesScreen {
    /// The rating, its deviation and last change, then a table of recent attempts.
    pub(super) fn render_rating(&self, _cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rating = self.rating;
        // Lichess shows a rating as provisional while its deviation is high.
        let provisional = rating.deviation > 110.;
        let change = self.last_change.map(|change| {
            let rounded = change.round() as i64;
            let (text, color) = if rounded > 0 {
                (format!("+{rounded}"), T.good)
            } else if rounded < 0 {
                (format!("−{}", -rounded), T.warn)
            } else {
                ("±0".to_owned(), T.muted)
            };
            mono(text)
                .text_as(14., color)
                .font_weight(FontWeight::SEMIBOLD)
        });
        let mut rows = v_flex();
        for attempt in &self.history {
            let (result, color) = if attempt.solved {
                ("puzzles.rating.solved", T.good)
            } else {
                ("puzzles.rating.missed", T.warn)
            };
            let cell = |width: f32, text: String| {
                mono(text)
                    .w(px(width))
                    .flex_none()
                    .whitespace_nowrap()
                    .text_as(13., T.fg_2)
            };
            rows = rows.child(
                h_flex()
                    .h(px(30.))
                    .px(px(16.))
                    .border_b_as(T.divider)
                    .child(cell(
                        64.,
                        attempt
                            .puzzle_rating
                            .map_or_else(|| "—".to_owned(), |rating| rating.to_string()),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_as(13., color)
                            .whitespace_nowrap()
                            .child(ui::i18n::t(result)),
                    )
                    .child(cell(56., format!("{}s", attempt.seconds)).text_right())
                    .child(
                        cell(
                            64.,
                            attempt
                                .rating_after
                                .map_or_else(|| "—".to_owned(), |rating| format!("{rating:.0}")),
                        )
                        .text_right(),
                    ),
            );
        }
        panel()
            .flex_none()
            .overflow_hidden()
            .child(panel_header("puzzles.rating.title"))
            .child(
                h_flex()
                    .px(px(16.))
                    .py(px(14.))
                    .gap(px(12.))
                    .items_baseline()
                    .child(
                        mono(format!(
                            "{:.0}{}",
                            rating.rating,
                            if provisional { "?" } else { "" }
                        ))
                        .text_as(28., T.fg)
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(mono(format!("±{:.0}", rating.deviation)).text_as(13., T.muted))
                    .children(change),
            )
            .when(!self.history.is_empty(), |panel| {
                panel
                    .child(
                        table_header()
                            .h(px(30.))
                            .px(px(16.))
                            .border_t_as(T.border)
                            .child(col_heading(px(64.), "puzzles.rating.puzzle"))
                            .child(
                                div()
                                    .flex_1()
                                    .child(ui::widgets::section_label("puzzles.rating.result")),
                            )
                            .child(
                                col_heading(px(56.), "puzzles.rating.time")
                                    .flex()
                                    .justify_end(),
                            )
                            .child(
                                col_heading(px(64.), "puzzles.rating.after")
                                    .flex()
                                    .justify_end(),
                            ),
                    )
                    .child(rows)
            })
            .when(self.history.is_empty(), |panel| {
                panel.child(ui::widgets::note("puzzles.rating.no_attempts"))
            })
    }
}
