//! The position note: free text kept with the position in every game, and quick tags.

use gpui::{AnyElement, DragMoveEvent, KeyDownEvent};

use super::*;

/// The note with `tag` added as `[tag]` on its own last line, or taken out when it is
/// already there.
pub(super) fn toggle_tag(note: &str, tag: &str) -> String {
    let token = format!("[{tag}]");
    if note.contains(&token) {
        let removed = note.replace(&token, "");
        // Tidy the spaces and blank lines the tag leaves behind.
        let lines: Vec<String> = removed
            .lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        return lines.join("\n").trim_end().to_owned();
    }
    let trimmed = note.trim_end();
    match trimmed.lines().last() {
        None => token,
        // Tags gather on one line after the text.
        Some(last) if last.trim_start().starts_with('[') => format!("{trimmed} {token}"),
        Some(_) => format!("{trimmed}\n{token}"),
    }
}

impl AnalyseScreen {
    /// Adds a quick tag to the note, or takes it out, and saves the note.
    fn toggle_note_tag(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = toggle_tag(&self.note.read(cx).value(), tag);
        self.note
            .update(cx, |note, cx| note.set_value(text.clone(), window, cx));
        self.model.read(cx).set_note(self.note_hash, &text);
        cx.notify();
    }

    /// The Position note panel: a header with where the note is kept, the note in a box
    /// whose height can be dragged or changed with the arrow keys, and the quick tags.
    pub(super) fn render_position_note(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let text = self.note.read(cx).value().to_string();
        let height = self.model.read(cx).config.panels.note_height as f32;
        let mut tags = h_flex().flex_wrap().gap(px(6.)).mt(px(10.));
        let names = self.model.read(cx).config.note_tags.clone();
        for (index, tag) in names.into_iter().enumerate() {
            let on = text.contains(&format!("[{tag}]"));
            let chip = btn(("note-tag", index), ui::i18n::t(&tag).to_owned())
                .medium()
                .pill()
                .pad(12.)
                .selected(on);
            // A tag not in the note yet is an unfilled dashed suggestion with an accent plus.
            let chip = if on {
                chip
            } else {
                chip.kind(ui::widgets::BtnKind::Ghost)
                    .dashed()
                    .icon("icons/plus.svg")
                    .icon_color(T.accent)
                    .color(T.fg_2)
            };
            tags = tags.child(
                chip.tooltip(if on {
                    "analyse.position_note.remove_tag_note"
                } else {
                    "analyse.position_note.add_tag_note"
                })
                .on_click(
                    this.listen(move |screen, window, cx| screen.toggle_note_tag(&tag, window, cx)),
                ),
            );
        }
        tags = tags.child(
            icon_btn("manage-note-tags", "icons/pencil.svg")
                .medium()
                .square()
                .kind(ui::widgets::BtnKind::Ghost)
                .tooltip("analyse.position_note.manage_tags")
                .on_click(this.listen(|screen, window, cx| screen.open_tags_dialog(window, cx))),
        );
        let header = h_flex()
            .h(px(44.))
            .px(px(16.))
            .gap(px(6.))
            .border_b_as(T.border)
            .child(self.pane_grip(crate::config::AnalysePane::Note, cx))
            .child(section_label("common.position_note"))
            .child(div().flex_1())
            .child(
                h_flex()
                    .min_w_0()
                    .gap(px(4.))
                    .child(ui::widgets::icon("icons/check.svg", px(14.), T.good))
                    .child(div().truncate().text_as(12., T.muted).child(ui::i18n::t(
                        "analyse.position_note.saved_position_all_games",
                    ))),
            );
        let note = div()
            .id("position-note-box")
            .relative()
            // The text box draws its own outline and focus ring over this fill.
            .bg(rgb(T.surface_raised))
            .rounded(px(4.))
            .on_drag_move(
                cx.listener(|screen, event: &DragMoveEvent<ResizeNote>, _, cx| {
                    let height = f32::from(event.event.position.y - event.bounds.origin.y);
                    screen.set_note_height(height, cx);
                }),
            )
            .child(
                gpui_component::input::Textarea::new(&self.note)
                    .h(px(height))
                    .text_size(px(14.)),
            )
            .child(self.render_note_resize_handle(cx));
        panel()
            .flex_none()
            .overflow_hidden()
            .child(header)
            .child(v_flex().p(px(16.)).child(note).child(tags))
    }

    /// Opens the Manage tags dialog, where tags can be added, renamed and deleted
    /// without leaving Analyse.
    fn open_tags_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.clone();
        self.tags_dialog =
            Some(cx.new(|cx| crate::note_tags::NoteTagsEditor::new(model, window, cx)));
        cx.notify();
    }

    /// Closes the Manage tags dialog.
    fn close_tags_dialog(&mut self, cx: &mut Context<Self>) {
        self.tags_dialog = None;
        cx.notify();
    }

    /// The Manage tags dialog: the tag list, and a way on to Settings › Analysis.
    pub(super) fn render_tags_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.tags_dialog.clone()?;
        let this = cx.entity();
        let workspace = self.workspace.clone();
        let screen = this.clone();
        let footer = h_flex()
            .justify_between()
            .gap(px(6.))
            .px(px(16.))
            .py(px(12.))
            .border_t_as(T.border)
            .child(
                btn("note-tags-settings", "analyse.position_note.open_settings")
                    .icon("icons/settings.svg")
                    .tooltip("analyse.position_note.settings_analysis")
                    // Not run inside an update of this screen: leaving the tab touches
                    // the screen again, which would panic while it is being updated.
                    .on_click(move |window, cx| {
                        screen.update(cx, |screen, cx| screen.close_tags_dialog(cx));
                        if let Some(workspace) = workspace.upgrade() {
                            workspace.update(cx, |workspace, cx| {
                                workspace.open_settings(
                                    crate::screens::settings::SettingsPage::Analysis,
                                    window,
                                    cx,
                                );
                            });
                        }
                    }),
            )
            .child(
                btn("note-tags-close", "common.close")
                    .on_click(this.listen(|screen, _, cx| screen.close_tags_dialog(cx))),
            );
        let body = v_flex()
            .px(px(16.))
            .py(px(14.))
            .gap(px(6.))
            .child(div().text_as(13., T.muted).child(ui::i18n::t(
                "app.note_tags.tags_under_position_note_analyse",
            )))
            .child(editor);
        let close = this.clone();
        Some(
            ui::widgets::dialog(
                "note-tags-dialog",
                "analyse.position_note.manage_tags",
                480.,
                v_flex().child(body).child(footer),
                move |cx| close.update(cx, |screen, cx| screen.close_tags_dialog(cx)),
            )
            .into_any_element(),
        )
    }

    /// The strip along the bottom of the note: drag it, or focus it and press the up and
    /// down arrows, to make the note shorter or taller.
    fn render_note_resize_handle(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let keys = cx.entity();
        div()
            .id("position-note-resize")
            .track_focus(&self.note_resize_focus)
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(-5.))
            .h(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .cursor(gpui::CursorStyle::ResizeUpDown)
            .role(gpui::Role::Slider)
            .aria_label(ui::i18n::t("analyse.position_note.resize_note"))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(ui::i18n::t(
                    "analyse.position_note.resize_note",
                ))
                .build(window, cx)
            })
            .on_drag(ResizeNote, |drag, _, _, cx| cx.new(|_| drag.clone()))
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                let step = match event.keystroke.key.as_str() {
                    "up" => -16.,
                    "down" => 16.,
                    _ => return,
                };
                cx.stop_propagation();
                keys.update(cx, |screen, cx| {
                    let height = screen.model.read(cx).config.panels.note_height as f32;
                    screen.set_note_height(height + step, cx);
                });
            })
            .child(
                div()
                    .w(px(28.))
                    .h(px(4.))
                    .rounded_full()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .bg(rgb(T.border_strong)),
            )
            .hover(|style| style.bg(rgb(T.hover)))
            .focus_visible(|style| style.border_2().border_color(rgb(T.accent)))
    }

    /// Saves a new height for the note's text box, kept between 64 and 400 pixels.
    fn set_note_height(&mut self, height: f32, cx: &mut Context<Self>) {
        let height = height.clamp(64., 400.).round() as u32;
        if self.model.read(cx).config.panels.note_height == height {
            return;
        }
        self.model.update(cx, |model, cx| {
            model.config.panels.note_height = height;
            model.schedule_config_save(cx);
        });
        cx.notify();
    }
}

/// The position note's resize strip being dragged.
#[derive(Clone)]
struct ResizeNote;

impl Render for ResizeNote {
    /// Nothing follows the pointer: the note itself changes height.
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(1.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_go_on_their_own_line_and_come_off_again() {
        let note = toggle_tag("Push h-pawn", "Critical");
        assert_eq!(note, "Push h-pawn\n[Critical]");
        let note = toggle_tag(&note, "IQP");
        assert_eq!(note, "Push h-pawn\n[Critical] [IQP]");
        let note = toggle_tag(&note, "Critical");
        assert_eq!(note, "Push h-pawn\n[IQP]");
        assert_eq!(toggle_tag("", "IQP"), "[IQP]");
        assert_eq!(toggle_tag("[IQP]", "IQP"), "");
    }
}
