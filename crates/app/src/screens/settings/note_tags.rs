//! Settings › Analysis › Note tags: the quick tags under the Analyse position note.

use super::*;

/// Why a typed tag name cannot be used, if it cannot.
fn tag_problem(name: &str, tags: &[String], except: Option<usize>) -> Option<&'static str> {
    if name.is_empty() {
        return Some("settings.note_tags.enter_tag_name");
    }
    // Tags are written into notes as `[name]`.
    if name.contains(['[', ']']) {
        return Some("settings.note_tags.tag_names_cannot_contain_square");
    }
    let taken = tags
        .iter()
        .enumerate()
        .any(|(index, tag)| Some(index) != except && tag.eq_ignore_ascii_case(name));
    taken.then_some("settings.note_tags.there_already_tag_name")
}

impl SettingsScreen {
    /// Adds the tag typed in the new-tag field to the end of the list.
    pub(super) fn add_note_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_tag.read(cx).value().trim().to_owned();
        if let Some(problem) = tag_problem(&name, &self.model.read(cx).config.note_tags, None) {
            self.tag_error = Some(ui::i18n::t(problem).into());
            cx.notify();
            return;
        }
        self.tag_error = None;
        self.model
            .edit_config(cx, |config| config.note_tags.push(name));
        self.new_tag
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// Opens the rename field on a tag.
    fn start_tag_rename(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.model.read(cx).config.note_tags.get(index).cloned() else {
            return;
        };
        self.tag_error = None;
        self.renaming_tag = Some(crate::controls::Rename::start(
            index,
            current,
            window,
            cx,
            |this, window, cx| this.finish_tag_rename(true, window, cx),
        ));
        cx.notify();
    }

    /// Closes the rename field, renaming the tag in the list and in saved notes when
    /// `keep` is set and the name can be used.
    fn finish_tag_rename(&mut self, keep: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.renaming_tag.take() else {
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
            self.tag_error = Some(ui::i18n::t(problem).into());
            return;
        }
        self.model
            .update(cx, |model, cx| model.rename_note_tag(rename.key, &name, cx));
    }

    /// Takes a tag off the list. Notes that carry it keep the text.
    fn delete_note_tag(&mut self, index: usize, cx: &mut Context<Self>) {
        self.renaming_tag = None;
        self.tag_error = None;
        self.model.edit_config(cx, |config| {
            if index < config.note_tags.len() {
                config.note_tags.remove(index);
            }
        });
        cx.notify();
    }

    /// The list of note tags with Rename and Delete on each, and a field to add one.
    pub(super) fn render_note_tags(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let mut rows = v_flex();
        for (index, tag) in self.model.read(cx).config.note_tags.iter().enumerate() {
            let renaming = self
                .renaming_tag
                .as_ref()
                .filter(|rename| rename.key == index);
            let cancel = this.clone();
            let name = if let Some(rename) = renaming {
                div()
                    .w(px(280.))
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            cancel.update(cx, |screen, cx| {
                                screen.finish_tag_rename(false, window, cx)
                            });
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
            rows = rows.child(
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
                                btn(("rename-note-tag", index), "settings.note_tags.rename")
                                    .compact()
                                    .tooltip(ui::i18n::t(
                                        "settings.note_tags.rename_tag_here_notes_have",
                                    ))
                                    .on_click(this.listen(move |screen, window, cx| {
                                        screen.start_tag_rename(index, window, cx)
                                    })),
                            )
                            .child(
                                btn(("delete-note-tag", index), "common.delete")
                                    .compact()
                                    .tooltip(ui::i18n::t(
                                        "settings.note_tags.remove_tag_list_notes_keep",
                                    ))
                                    .on_click(this.listen(move |screen, _, cx| {
                                        screen.delete_note_tag(index, cx)
                                    })),
                            ),
                    ),
            );
        }
        if self.model.read(cx).config.note_tags.is_empty() {
            rows = rows.child(
                div()
                    .py(px(10.))
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("settings.note_tags.no_tags_yet")),
            );
        }
        let add = this.clone();
        section(ui::i18n::t("settings.note_tags.note_tags"))
            .child(div().mb(px(6.)).text_as(13., T.muted).child(ui::i18n::t(
                "settings.note_tags.tags_under_position_note_analyse",
            )))
            .child(rows)
            .child(
                h_flex()
                    .mt(px(10.))
                    .gap(px(6.))
                    .child(div().w(px(280.)).child(text_input(&self.new_tag)))
                    .child(
                        btn("add-note-tag", "settings.note_tags.add_tag")
                            .compact()
                            .on_click(
                                add.listen(move |screen, window, cx| {
                                    screen.add_note_tag(window, cx)
                                }),
                            ),
                    ),
            )
            .children(
                self.tag_error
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
