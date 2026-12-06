//! The selected candidate’s interactive principal variation, inside the moves table.

use super::*;

impl AnalyseScreen {
    /// Shows the selected row's line without repeating its table figures, and with
    /// `with_actions` the buttons for it under it. Under an engine's row the buttons go
    /// along the bottom of its lines instead.
    pub(super) fn render_line_preview(
        &mut self,
        with_actions: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let selected = match self.pv_view.as_ref().filter(|_| self.pv_kibitz) {
            Some(view) => view.source_row(self.selected_row()),
            None => self.selected_row(),
        }
        .cloned();
        let pv = (selected.is_some() || self.pv_view.is_some())
            .then(|| self.render_pv(selected.as_ref(), cx));
        v_flex()
            .flex_none()
            .px(px(16.))
            .py(px(8.))
            .border_t_as(T.divider)
            .child(
                div()
                    .when(pv.is_none(), |line| {
                        line.child(
                            div()
                                .text_as(13., T.muted)
                                // As tall as one line of moves, so the panel keeps its
                                // height while a new position waits for lines.
                                .line_height(px(26.))
                                .child(ui::i18n::t(
                                    "analyse.line_preview.select_row_see_engine_line",
                                )),
                        )
                    })
                    .children(pv),
            )
            .children(self.render_kibitz_row(cx))
            .when(with_actions, |preview| {
                preview.child(div().mt(px(6.)).child(self.render_preview_actions(cx)))
            })
    }

    /// Play on board, the main action, then Add variation and To repertoire, and Copy line
    /// at the right end, for the previewed line.
    pub(super) fn render_preview_actions(&self, cx: &mut Context<Self>) -> gpui::Div {
        let this = cx.entity();
        let has_row = self.action_line().is_some();
        h_flex()
            .gap(px(6.))
            .flex_wrap()
            .child(
                btn("play-line", "analyse.line_preview.play_board")
                    .medium()
                    .primary()
                    .pad(9.)
                    .disabled(!has_row)
                    .tooltip(ui::i18n::t("analyse.line_preview.play_line_board"))
                    .on_click(this.listen(move |screen, window, cx| screen.play_line(window, cx))),
            )
            .child(
                btn("add-variation", "analyse.line_preview.add_variation")
                    .medium()
                    .pad(9.)
                    .disabled(!has_row)
                    .tooltip(ui::i18n::t("analyse.line_preview.add_as_variation"))
                    .on_click(this.listen(move |screen, _, cx| screen.add_variation(cx))),
            )
            .child(
                btn("add-rep", "analyse.line_preview.repertoire")
                    .medium()
                    .pad(9.)
                    .disabled(!has_row)
                    .tooltip(ui::i18n::t("analyse.add_repertoire"))
                    .on_click(this.listen(move |screen, _, cx| screen.add_to_repertoire(cx))),
            )
            .child(div().flex_1())
            .child(
                icon_btn("copy-line", "icons/copy.svg")
                    .square()
                    .disabled(!has_row)
                    .tooltip(ui::i18n::t("analyse.line_preview.copy_line"))
                    .on_click(this.listen(move |screen, _, cx| screen.copy_pv(cx))),
            )
    }
}
