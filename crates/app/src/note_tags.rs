//! The list of quick tags shown under the Analyse position note, with Rename, Delete and
//! a field to add one. Settings › Analysis and the Manage tags dialog in Analyse both
//! show it.

use gpui::{
    Context, Entity, FontWeight, IntoElement, KeyDownEvent, Render, SharedString, Subscription,
    Window, div, prelude::*, px,
};
use gpui_component::input::{InputEvent, InputState};
use ui::{
    T,
    widgets::{Listen, StyleExt, btn, h_flex, v_flex},
};

use crate::{
    controls::{Rename, new_input, text_input},
    model::{AppModel, ConfigExt as _},
};

/// Why a typed tag name cannot be used, if it cannot.
fn tag_problem(name: &str, tags: &[String], except: Option<usize>) -> Option<&'static str> {
    if name.is_empty() {
        return Some("app.note_tags.enter_tag_name");
    }
    // Tags are written into notes as `[name]`.
    if name.contains(['[', ']']) {
        return Some("app.note_tags.tag_names_cannot_contain_square");
    }
    let taken = tags
        .iter()
        .enumerate()
        .any(|(index, tag)| Some(index) != except && tag.eq_ignore_ascii_case(name));
    taken.then_some("app.note_tags.there_already_tag_name")
}

/// Lets the user add, rename and delete the note tags.
pub struct NoteTagsEditor {
    model: Entity<AppModel>,
    /// The name of a tag being added.
    new_tag: Entity<InputState>,
    /// The tag whose name is being edited in place.
    renaming: Option<Rename<usize>>,
    /// Why the last tag name typed could not be used.
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl NoteTagsEditor {
    /// An editor for the tags in `model`'s settings, with an empty new-tag field.
    pub fn new(model: Entity<AppModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let new_tag = new_input("", "app.note_tags.new_tag", window, cx);
        let _subscriptions = vec![
            cx.subscribe_in(&new_tag, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add(window, cx);
                }
            }),
            // Tags renamed or added elsewhere show here at once.
            cx.observe(&model, |_, _, cx| cx.notify()),
        ];
        Self {
            model,
            new_tag,
            renaming: None,
            error: None,
            _subscriptions,
        }
    }

    /// Adds the tag typed in the new-tag field to the end of the list.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_tag.read(cx).value().trim().to_owned();
        if let Some(problem) = tag_problem(&name, &self.model.read(cx).config.note_tags, None) {
            self.error = Some(ui::i18n::t(problem).into());
            cx.notify();
            return;
        }
        self.error = None;
        self.model
            .edit_config(cx, |config| config.note_tags.push(name));
        self.new_tag
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// Opens the rename field on a tag.
    fn start_rename(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.model.read(cx).config.note_tags.get(index).cloned() else {
            return;
        };
        self.error = None;
        self.renaming = Some(Rename::start(
            index,
            current,
            window,
            cx,
            |this, window, cx| this.finish_rename(true, window, cx),
        ));
        cx.notify();
    }

    /// Closes the rename field, renaming the tag in the list and in saved notes when
    /// `keep` is set and the name can be used.
    fn finish_rename(&mut self, keep: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.renaming.take() else {
            return;
        };
        cx.notify();
        if !keep {
            return;
        }
        let name = rename.text(cx);
        let tags = &self.model.read(cx).config.note_tags;
        if tags.get(rename.key) == Some(&name) {
            return;
        }
        if let Some(problem) = tag_problem(&name, tags, Some(rename.key)) {
            self.error = Some(ui::i18n::t(problem).into());
            return;
        }
        self.model
            .update(cx, |model, cx| model.rename_note_tag(rename.key, &name, cx));
    }

    /// Takes a tag off the list. Notes that carry it keep the text.
    fn delete(&mut self, index: usize, cx: &mut Context<Self>) {
        self.renaming = None;
        self.error = None;
        self.model.edit_config(cx, |config| {
            if index < config.note_tags.len() {
                config.note_tags.remove(index);
            }
        });
        cx.notify();
    }

    /// One tag's row: its name, or the rename field, then Rename and Delete.
    fn render_row(&self, index: usize, tag: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let renaming = self.renaming.as_ref().filter(|rename| rename.key == index);
        let name = if let Some(rename) = renaming {
            let cancel = this.clone();
            div()
                .w(px(280.))
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        cancel.update(cx, |editor, cx| editor.finish_rename(false, window, cx));
                    }
                })
                .child(text_input(&rename.input))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(ui::i18n::t(tag).to_owned())
                .into_any_element()
        };
        h_flex()
            .h(px(43.))
            .gap(px(10.))
            .justify_between()
            .border_b_as(T.divider)
            .child(name)
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(
                        btn(("rename-note-tag", index), "app.note_tags.rename")
                            .compact()
                            .tooltip(ui::i18n::t("app.note_tags.rename_tag_here_notes_have"))
                            .on_click(this.listen(move |editor, window, cx| {
                                editor.start_rename(index, window, cx)
                            })),
                    )
                    .child(
                        btn(("delete-note-tag", index), "common.delete")
                            .compact()
                            .tooltip(ui::i18n::t("app.note_tags.remove_tag_list_notes_keep"))
                            .on_click(this.listen(move |editor, _, cx| editor.delete(index, cx))),
                    ),
            )
    }
}

impl Render for NoteTagsEditor {
    /// The tags, one per row, then the field and button that add one, and any error.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let tags = self.model.read(cx).config.note_tags.clone();
        let mut rows = v_flex();
        for (index, tag) in tags.iter().enumerate() {
            rows = rows.child(self.render_row(index, tag, cx));
        }
        if tags.is_empty() {
            rows = rows.child(
                div()
                    .py(px(10.))
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("app.note_tags.no_tags_yet")),
            );
        }
        v_flex()
            .child(rows)
            .child(
                h_flex()
                    .mt(px(10.))
                    .gap(px(6.))
                    .child(div().w(px(280.)).child(text_input(&self.new_tag)))
                    .child(
                        btn("add-note-tag", "app.note_tags.add_tag")
                            .compact()
                            .on_click(this.listen(|editor, window, cx| editor.add(window, cx))),
                    ),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| div().mt(px(6.)).text_as(12., T.warn).child(error)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_names_must_be_new_and_free_of_brackets() {
        let tags = vec!["IQP".to_owned(), "Critical".to_owned()];
        assert!(tag_problem("", &tags, None).is_some());
        assert!(tag_problem("a[b]", &tags, None).is_some());
        assert!(tag_problem("iqp", &tags, None).is_some());
        assert!(tag_problem("IQP", &tags, Some(0)).is_none());
        assert!(tag_problem("Endgame", &tags, None).is_none());
    }
}
