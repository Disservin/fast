//! The Clean up dialog: merging two spellings of a player's name and removing
//! duplicate or empty games from the shown database.

use super::*;

/// The Clean up dialog's fields.
pub(super) struct CleanUp {
    path: PathBuf,
    /// The name to replace and the name to keep.
    from: Entity<InputState>,
    into: Entity<InputState>,
    /// A clean-up step is running.
    busy: bool,
    error: Option<String>,
}

/// Games that a clean-up step would delete.
#[derive(Clone, Copy)]
enum Removal {
    Duplicates,
    Empty,
}

impl DatabaseScreen {
    /// Opens Clean up for the shown database.
    pub(super) fn open_clean_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.selected_db.clone() else {
            return;
        };
        let from = new_input("", "database.management.player_replace", window, cx);
        let into = new_input("", "database.management.player_keep", window, cx);
        self.open_dialog(
            Dialog::CleanUp(CleanUp {
                path,
                from,
                into,
                busy: false,
                error: None,
            }),
            cx,
        );
    }

    /// The open Clean up dialog, to change it.
    fn clean_up_mut(&mut self) -> Option<&mut CleanUp> {
        match &mut self.dialog {
            Some(Dialog::CleanUp(clean)) => Some(clean),
            _ => None,
        }
    }

    /// Replaces one player name with another on both sides of every game.
    fn merge_players(&mut self, cx: &mut Context<Self>) {
        let Some(clean) = self.clean_up_mut() else {
            return;
        };
        let from = clean.from.read(cx).value().trim().to_owned();
        let into = clean.into.read(cx).value().trim().to_owned();
        if clean.busy || from.is_empty() || into.is_empty() || from == into {
            return;
        }
        clean.busy = true;
        clean.error = None;
        let path = clean.path.clone();
        self.change_database(
            path,
            cx,
            move |database| Ok(database.merge_player(&from, &into)?),
            |screen, result, cx| match result {
                Ok(count) => {
                    screen.close_dialog(cx);
                    screen.model.toast(
                        ui::i18n::tf("database.management.updated_games", &[&format_count(count)]),
                        cx,
                    );
                    screen.model.update(cx, |model, cx| model.refresh_leaks(cx));
                }
                Err(err) => screen.clean_up_failed(err, cx),
            },
        );
        cx.notify();
    }

    /// Finds the games a removal would delete and asks before deleting them, showing
    /// how many there are.
    fn find_removals(&mut self, removal: Removal, cx: &mut Context<Self>) {
        let Some(clean) = self.clean_up_mut() else {
            return;
        };
        if clean.busy {
            return;
        }
        clean.busy = true;
        clean.error = None;
        let path = clean.path.clone();
        self.change_database(
            path.clone(),
            cx,
            move |database| {
                Ok(match removal {
                    Removal::Duplicates => database.duplicate_game_ids()?,
                    Removal::Empty => database.empty_game_ids()?,
                })
            },
            move |screen, result, cx| match result {
                Ok(ids) if ids.is_empty() => {
                    if let Some(clean) = screen.clean_up_mut() {
                        clean.busy = false;
                    }
                    screen
                        .model
                        .toast("database.management.no_matching_games_remove", cx);
                }
                Ok(ids) => {
                    screen.select_database(path, cx);
                    screen.ask_delete(ids, cx);
                }
                Err(err) => screen.clean_up_failed(err, cx),
            },
        );
        cx.notify();
    }

    /// Shows why a clean-up step failed, in the dialog.
    fn clean_up_failed(&mut self, err: anyhow::Error, cx: &mut Context<Self>) {
        if let Some(clean) = self.clean_up_mut() {
            clean.busy = false;
            clean.error = Some(err.to_string());
        }
        cx.notify();
    }

    /// Merging players, then removing duplicates and empty games, each with a line
    /// saying what it does.
    pub(super) fn render_clean_up(&self, clean: &CleanUp, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let busy = clean.busy || self.jobs.blocks(&clean.path);
        let hint = |key: &str| {
            div()
                .text_as(13., T.muted)
                .child(ui::i18n::t(key).to_owned())
        };
        let removals = [
            (Removal::Duplicates, "database.management.remove_duplicates"),
            (Removal::Empty, "database.management.remove_empty_games"),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (removal, label))| {
            btn(("clean-collection", index), label)
                .compact()
                .disabled(busy)
                .on_click(this.listen(move |screen, _, cx| screen.find_removals(removal, cx)))
        });
        let body = dialogs::dialog_body()
            .child(section_label("database.management.merge_players"))
            .child(hint("database.management.replace_exact_player_name_both"))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(text_input(&clean.from)))
                    .child(div().flex_1().min_w_0().child(text_input(&clean.into)))
                    .child(
                        btn("merge-players", "database.management.merge_players")
                            .compact()
                            .disabled(busy)
                            .on_click(this.listen(|screen, _, cx| screen.merge_players(cx))),
                    ),
            )
            .child(div().h(px(1.)).bg(rgb(T.divider_soft)))
            .child(section_label("database.management.clean_up"))
            .child(hint(
                "database.management.review_number_games_before_confirming",
            ))
            .child(h_flex().gap(px(8.)).children(removals))
            .children(
                clean
                    .error
                    .clone()
                    .map(|error| div().text_as(13., T.warn).child(error)),
            );
        let close = h_flex()
            .justify_end()
            .px(px(16.))
            .py(px(12.))
            .border_t_as(T.border)
            .child(
                btn("clean-up-close", "common.close")
                    .on_click(this.listen(|screen, _, cx| screen.close_dialog(cx))),
            );
        dialogs::dialog(
            "clean-up-dialog",
            ui::i18n::tf(
                "database.maintenance.title",
                &[&self.database_name(&clean.path, cx)],
            ),
            600.,
            v_flex().child(body).child(close),
            this,
        )
    }
}
