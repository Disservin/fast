//! The dialogs over the Database tab. At most one is open at a time.

use super::*;

/// The open dialog and what it holds.
pub(super) enum Dialog {
    /// A new database from a file, the web, or empty.
    AddDatabase(add_database::AddDatabase),
    /// Games for the shown database from a PGN file or an online account.
    AddGames(add_games::AddGames),
    /// The shown database's description, reference setting, figures and indexes.
    Properties(properties::Properties),
    /// Merging player names and removing duplicate or empty games.
    CleanUp(maintenance::CleanUp),
    /// Adding every game of another database to the shown one.
    Merge(transfer::Merge),
    CopyGames(transfer::CopyGames),
    /// Engine review of the matching games.
    Review,
    EditGame(editor::GameEditor),
    ConfirmDelete(Vec<i64>),
    /// Emptying a database and importing its source file again.
    ConfirmReimport {
        database: PathBuf,
        file: PathBuf,
    },
    ConfirmRemove(PathBuf),
    /// The games of the last import whose variations had illegal moves.
    DroppedVariations(Vec<u64>),
}

impl DatabaseScreen {
    /// Opens `dialog` in place of any other.
    pub(super) fn open_dialog(&mut self, dialog: Dialog, cx: &mut Context<Self>) {
        self.dialog = Some(dialog);
        cx.notify();
    }

    /// Closes the open dialog.
    pub(super) fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        cx.notify();
    }

    /// The open dialog over the tab.
    pub(super) fn render_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(match self.dialog.as_ref()? {
            Dialog::AddDatabase(add) => self.render_add_database(add, cx),
            Dialog::AddGames(add) => self.render_add_games(add, cx),
            Dialog::Properties(properties) => self.render_properties(properties, cx),
            Dialog::CleanUp(clean) => self.render_clean_up(clean, cx),
            Dialog::Merge(merge) => self.render_merge(merge, cx),
            Dialog::CopyGames(copy) => self.render_copy_games(copy, cx),
            Dialog::Review => self.render_review_dialog(cx),
            Dialog::EditGame(editor) => self.render_editor(editor, cx),
            Dialog::ConfirmDelete(ids) => self.render_confirm_delete(ids, cx),
            Dialog::ConfirmReimport { database, file } => {
                self.render_confirm_reimport(database, file, cx)
            }
            Dialog::ConfirmRemove(path) => self.render_confirm_remove(path, cx),
            Dialog::DroppedVariations(games) => self.render_dropped_details(games, cx),
        })
    }
}

/// A Database dialog: a titled header over `body`. The ×, Escape and a click on the
/// dimmed backdrop close it.
pub(super) fn dialog(
    id: &'static str,
    title: impl AsRef<str>,
    width: f32,
    body: impl IntoElement,
    screen: Entity<DatabaseScreen>,
) -> AnyElement {
    ui::widgets::dialog(id, title, width, body, move |cx| {
        screen.update(cx, |screen, cx| screen.close_dialog(cx))
    })
    .into_any_element()
}

/// The padded area holding a dialog's fields.
pub(super) fn dialog_body() -> gpui::Div {
    v_flex().px(px(16.)).py(px(14.)).gap(px(12.))
}

/// A dialog's bottom row: Cancel, then the dialog's own buttons, on the right above a
/// 1px rule.
pub(super) fn dialog_footer(
    id: &'static str,
    cx: &mut Context<DatabaseScreen>,
    buttons: impl IntoIterator<Item = AnyElement>,
) -> gpui::Div {
    h_flex()
        .justify_end()
        .gap(px(6.))
        .px(px(16.))
        .py(px(12.))
        .border_t_as(T.border)
        .child(
            btn(id, "common.cancel")
                .on_click(cx.entity().listen(|screen, _, cx| screen.close_dialog(cx))),
        )
        .children(buttons)
}

/// A question with a short warning under it, Cancel, and a primary button that runs
/// `confirm`.
pub(super) fn confirm_dialog(
    id: &'static str,
    title: &str,
    question: String,
    note: &str,
    confirm_label: &str,
    cx: &mut Context<DatabaseScreen>,
    confirm: impl Fn(&mut DatabaseScreen, &mut Context<DatabaseScreen>) + 'static,
) -> AnyElement {
    let this = cx.entity();
    let body = v_flex()
        .child(
            v_flex()
                .px(px(16.))
                .py(px(14.))
                .gap(px(4.))
                .child(div().text_size(px(14.)).child(question))
                .child(
                    div()
                        .text_as(13., T.muted)
                        .child(ui::i18n::t(note).to_owned()),
                ),
        )
        .child(dialog_footer(
            "confirm-cancel",
            cx,
            [btn("confirm-ok", confirm_label.to_owned())
                .primary()
                .on_click(this.listen(move |screen, _, cx| {
                    screen.dialog = None;
                    confirm(screen, cx);
                    cx.notify();
                }))
                .into_any_element()],
        ));
    dialog(id, title, 440., body, this)
}
