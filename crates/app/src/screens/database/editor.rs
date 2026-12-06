//! Editing a stored game's players, ratings, result and other headers.

use super::*;

/// The results a game can be given in the game editor, as stored.
const RESULTS: [&str; 4] = ["1-0", "1/2-1/2", "0-1", "*"];

/// The open game editor: a field for each header and the chosen result.
pub(super) struct GameEditor {
    id: i64,
    white: Entity<InputState>,
    black: Entity<InputState>,
    white_elo: Entity<InputState>,
    black_elo: Entity<InputState>,
    event: Entity<InputState>,
    round: Entity<InputState>,
    date: Entity<InputState>,
    eco: Entity<InputState>,
    result: usize,
    _subscriptions: Vec<Subscription>,
}

impl GameEditor {
    /// The fields in the order they appear, for focus and Enter handling.
    fn inputs(&self) -> [&Entity<InputState>; 8] {
        [
            &self.white,
            &self.black,
            &self.white_elo,
            &self.black_elo,
            &self.event,
            &self.round,
            &self.date,
            &self.eco,
        ]
    }
}

impl DatabaseScreen {
    /// Opens the editor for a game's players, ratings, result and other headers.
    pub(super) fn open_editor(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let row = match self.list.rows.get(&id) {
            Some(row) => row.clone(),
            None => match &self.preview.details {
                Some(preview) if preview.row.id == id => preview.row.clone(),
                _ => return,
            },
        };
        let info = GameInfo::from_row(&row);
        let elo = |elo: Option<i64>| elo.map(|elo| elo.to_string()).unwrap_or_default();
        let mut input =
            |value: String, placeholder: &'static str| new_input(value, placeholder, window, cx);
        let white = input(info.white, "");
        let black = input(info.black, "");
        let white_elo = input(elo(info.white_elo), "—");
        let black_elo = input(elo(info.black_elo), "—");
        let event = input(info.event, "");
        let round = input(info.round, "");
        let date = input(info.date, "YYYY-MM-DD");
        let eco = input(info.eco, "B90");
        let result = RESULTS
            .iter()
            .position(|result| *result == info.result)
            .unwrap_or(3);
        let mut editor = GameEditor {
            id,
            white,
            black,
            white_elo,
            black_elo,
            event,
            round,
            date,
            eco,
            result,
            _subscriptions: Vec::new(),
        };
        let inputs: Vec<_> = editor.inputs().into_iter().cloned().collect();
        for input in &inputs {
            editor
                ._subscriptions
                .push(cx.subscribe_in(input, window, |this, _, event, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.save_editor(cx);
                    }
                }));
        }
        editor.white.update(cx, |input, cx| input.focus(window, cx));
        self.open_dialog(Dialog::EditGame(editor), cx);
    }

    /// Stores the edited headers and closes the editor.
    pub(super) fn save_editor(&mut self, cx: &mut Context<Self>) {
        let (Some(Dialog::EditGame(editor)), Some(path)) = (&self.dialog, self.selected_db.clone())
        else {
            return;
        };
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let elo = |input: &Entity<InputState>| {
            let value = text(input);
            if value.is_empty() || value == "—" {
                Ok(None)
            } else {
                value.parse::<i64>().map(Some)
            }
        };
        let (Ok(white_elo), Ok(black_elo)) = (elo(&editor.white_elo), elo(&editor.black_elo))
        else {
            self.model
                .toast("database.editor.ratings_whole_numbers", cx);
            return;
        };
        let info = GameInfo {
            white: text(&editor.white),
            black: text(&editor.black),
            white_elo,
            black_elo,
            result: RESULTS[editor.result].to_owned(),
            date: text(&editor.date).replace('.', "-"),
            event: text(&editor.event),
            round: text(&editor.round),
            eco: text(&editor.eco).to_uppercase(),
        };
        let id = editor.id;
        self.close_dialog(cx);
        self.change_database(
            path,
            cx,
            move |database| Ok(database.update_game_info(id, &info)?),
            |screen, result, cx| {
                screen.model.update(cx, |model, cx| {
                    match result {
                        Ok(()) => model.toast("database.editor.saved", cx),
                        Err(err) => model.toast(
                            ui::i18n::tf("database.editor.could_not_save", &[&err.to_string()]),
                            cx,
                        ),
                    }
                    model.refresh_leaks(cx);
                });
            },
        );
    }

    /// The game editor over the tab: players, ratings, result, event, round, date and ECO.
    pub(super) fn render_editor(&self, editor: &GameEditor, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let result = choice(
            "edit-result",
            RESULTS
                .iter()
                .enumerate()
                .map(|(index, result)| (index, result_text(result))),
            editor.result,
            cx,
            |screen, index| {
                if let Some(Dialog::EditGame(editor)) = &mut screen.dialog {
                    editor.result = index;
                }
            },
        );
        let pair = |left: AnyElement, right: AnyElement| {
            div()
                .grid()
                .grid_cols(2)
                .gap_x(px(10.))
                .child(left)
                .child(right)
        };
        let input = |label: &'static str, state: &Entity<InputState>| {
            field(label, text_input(state).height(32.)).into_any_element()
        };
        let body = dialogs::dialog_body()
            .gap(px(10.))
            .child(pair(
                input("common.white", &editor.white),
                input("common.black", &editor.black),
            ))
            .child(pair(
                input("database.editor.white_rating", &editor.white_elo),
                input("database.editor.black_rating", &editor.black_elo),
            ))
            .child(field("common.result", result))
            .child(pair(
                input("common.event", &editor.event),
                input("common.round", &editor.round),
            ))
            .child(pair(
                input("common.date", &editor.date),
                input("database.eco", &editor.eco),
            ));
        let save = btn("edit-save", "common.save")
            .primary()
            .on_click(this.listen(move |screen, _, cx| screen.save_editor(cx)))
            .into_any_element();
        dialogs::dialog(
            "game-editor",
            "database.editor.edit_game",
            480.,
            v_flex()
                .child(body)
                .child(dialogs::dialog_footer("edit-cancel", cx, [save])),
            this,
        )
    }
}
