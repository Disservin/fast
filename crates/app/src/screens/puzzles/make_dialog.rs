//! The Make puzzles dialog: which database, and whose mistakes in its reviewed games
//! become puzzles.

use db::Whose;
use gpui::AnyElement;
use ui::widgets::{Listen, dialog, segmented};

use super::*;
use crate::{controls::text_input, model::SetRequest};

/// The choices in the Make puzzles dialog.
pub(super) struct MakeDialog {
    /// File name of the chosen database.
    database: Option<String>,
    whose: Whose,
    player: Entity<InputState>,
    /// Redraws the dialog as the player's name is typed, for the Make button.
    _typing: Subscription,
}

impl PuzzlesScreen {
    /// Opens the Make puzzles dialog on My games, or on the first database.
    pub(super) fn open_make_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let my_games = model.my_games_path();
        let database = model
            .databases
            .iter()
            .find(|entry| entry.path == my_games)
            .or(model.databases.first())
            .and_then(|entry| entry.path.file_name())
            .map(|name| name.to_string_lossy().into_owned());
        let player = new_input("", "puzzles.make.player_placeholder", window, cx);
        let typing = cx.observe(&player, |_, _, cx| cx.notify());
        self.make = Some(MakeDialog {
            database: None,
            whose: Whose::Mine,
            player,
            _typing: typing,
        });
        self.choose_make_database(database, window, cx);
    }

    /// Chooses the database, taking whose moves from its set when it has one.
    fn choose_make_database(
        &mut self,
        database: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = database
            .as_ref()
            .and_then(|database| self.sets.iter().find(|set| &set.database == database))
            .cloned();
        let has_names = !self.model.read(cx).config.my_names().is_empty();
        let Some(make) = self.make.as_mut() else {
            return;
        };
        make.database = database;
        match saved {
            Some(saved) => {
                make.whose = saved.whose;
                make.player
                    .update(cx, |input, cx| input.set_value(saved.player, window, cx));
            }
            None => {
                make.whose = if has_names {
                    Whose::Mine
                } else {
                    Whose::Everyone
                }
            }
        }
        cx.notify();
    }

    fn close_make_dialog(&mut self, cx: &mut Context<Self>) {
        self.make = None;
        cx.notify();
    }

    /// Starts making the chosen set and closes the dialog.
    fn make_puzzles(&mut self, cx: &mut Context<Self>) {
        let Some(make) = self.make.take() else {
            return;
        };
        let Some(database) = make.database else {
            return;
        };
        let player = make.player.read(cx).value().trim().to_owned();
        let request = SetRequest {
            database,
            whose: Some((make.whose, player)),
            quiet: false,
        };
        self.model
            .update(cx, |model, cx| model.make_puzzle_set(request, cx));
        cx.notify();
    }

    /// The dialog, while it is open.
    pub(super) fn render_make_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let make = self.make.as_ref()?;
        let this = cx.entity();
        let model = self.model.read(cx);
        let databases: Vec<(usize, String, String)> = model
            .databases
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let file = entry.path.file_name()?.to_string_lossy().into_owned();
                Some((index, file, entry.name.to_string()))
            })
            .collect();
        let chosen = databases
            .iter()
            .find(|(_, file, _)| Some(file) == make.database.as_ref())
            .map(|(index, ..)| *index);
        let has_names = !model.config.my_names().is_empty();
        let busy = make
            .database
            .as_ref()
            .is_some_and(|database| model.making_puzzle_set(database));
        let exists = make
            .database
            .as_ref()
            .is_some_and(|database| self.sets.iter().any(|set| &set.database == database));
        let player = make.player.read(cx).value().trim().to_owned();
        let ready = chosen.is_some()
            && !busy
            && match make.whose {
                Whose::Mine => has_names,
                Whose::Player => !player.is_empty(),
                Whose::Everyone => true,
            };
        let row = |label: &'static str, control: AnyElement| {
            h_flex()
                .gap(px(10.))
                .child(
                    div()
                        .col_w(110.)
                        .flex_none()
                        .text_as(13., T.muted)
                        .child(ui::i18n::t(label)),
                )
                .child(div().flex_1().min_w_0().child(control))
        };
        let database_control = if databases.is_empty() {
            div()
                .text_as(13., T.warn)
                .child(ui::i18n::t("puzzles.make.no_databases"))
                .into_any_element()
        } else {
            let files: Vec<(usize, String)> = databases
                .iter()
                .map(|(index, file, _)| (*index, file.clone()))
                .collect();
            segmented(
                "puzzle-make-database",
                databases
                    .iter()
                    .map(|(index, _, name)| (Some(*index), name.clone())),
                chosen,
                this.listen_with(move |screen, index: Option<usize>, window, cx| {
                    let file = files
                        .iter()
                        .find(|(candidate, _)| Some(*candidate) == index)
                        .map(|(_, file)| file.clone());
                    screen.choose_make_database(file, window, cx);
                }),
            )
            .flex_wrap()
            .into_any_element()
        };
        let whose_control = segmented(
            "puzzle-make-whose",
            [
                (Whose::Mine, "puzzles.make.mine"),
                (Whose::Everyone, "puzzles.make.everyone"),
                (Whose::Player, "puzzles.make.one_player"),
            ],
            make.whose,
            this.listen_with(|screen, whose, _, cx| {
                if let Some(make) = screen.make.as_mut() {
                    make.whose = whose;
                }
                cx.notify();
            }),
        )
        .flex_wrap()
        .into_any_element();
        let note = if make.whose == Whose::Mine && !has_names {
            div()
                .text_as(13., T.warn)
                .child(ui::i18n::t("puzzles.library.set_player_name"))
        } else {
            div()
                .text_as(13., T.muted)
                .child(ui::i18n::t("puzzles.make.explanation"))
        };
        let body = v_flex()
            .px(px(16.))
            .py(px(14.))
            .gap(px(12.))
            .child(row("puzzles.make.database", database_control))
            .child(row("puzzles.make.whose", whose_control))
            .when(make.whose == Whose::Player, |body| {
                body.child(row(
                    "puzzles.make.player",
                    text_input(&make.player).into_any_element(),
                ))
            })
            .child(note);
        let footer = h_flex()
            .justify_end()
            .gap(px(6.))
            .px(px(16.))
            .py(px(12.))
            .border_t_as(T.border)
            .child(
                btn("puzzle-make-cancel", "common.cancel")
                    .on_click(this.listen(|screen, _, cx| screen.close_make_dialog(cx))),
            )
            .child(
                btn(
                    "puzzle-make-start",
                    if exists {
                        "puzzles.make.update"
                    } else {
                        "puzzles.make.make"
                    },
                )
                .primary()
                .disabled(!ready)
                .on_click(this.listen(|screen, _, cx| screen.make_puzzles(cx))),
            );
        let close = this.clone();
        Some(
            dialog(
                "puzzle-make-dialog",
                "puzzles.make.title",
                560.,
                v_flex().child(body).child(footer),
                move |cx| close.update(cx, |screen, cx| screen.close_make_dialog(cx)),
            )
            .into_any_element(),
        )
    }
}
