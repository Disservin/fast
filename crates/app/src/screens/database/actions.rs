//! Changes to stored games: deleting them and moving them in file order, and the
//! helper every quick database change runs through.

use super::*;

impl DatabaseScreen {
    /// Runs `change` on the database at `path` off the UI thread, then hands its result
    /// to `done` here and lists the databases again so counts and names catch up.
    pub(super) fn change_database<R: Send + 'static>(
        &mut self,
        path: PathBuf,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Database) -> anyhow::Result<R> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<R>, &mut Context<Self>) + 'static,
    ) {
        crate::event_reader::spawn_job(
            cx,
            move || {
                let mut database = Database::open(&path)?;
                change(&mut database)
            },
            move |screen, result, cx| {
                done(screen, result, cx);
                screen
                    .model
                    .update(cx, |model, cx| model.refresh_databases(cx));
            },
        )
        .detach();
    }

    /// Asks before deleting games from the shown database.
    pub(super) fn ask_delete(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        if !ids.is_empty() {
            self.open_dialog(Dialog::ConfirmDelete(ids), cx);
        }
    }

    /// Deletes the games the user confirmed, then shows the next game.
    fn delete_games(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        let Some(path) = self.selected_db.clone() else {
            return;
        };
        // Move the selection to the game after the deleted ones, so the table stays put.
        if let Some(selected) = self.list.selected
            && ids.contains(&selected)
        {
            let ids_shown = &self.list.ids;
            let index = ids_shown.iter().position(|&id| id == selected).unwrap_or(0);
            self.list.selected = ids_shown[index..]
                .iter()
                .chain(ids_shown[..index].iter().rev())
                .find(|id| !ids.contains(id))
                .copied();
        }
        self.change_database(
            path,
            cx,
            move |database| Ok(database.delete_games(&ids)?),
            |screen, result, cx| {
                screen.model.update(cx, |model, cx| {
                    match result {
                        Ok(1) => model.toast("database.actions.deleted_one_game", cx),
                        Ok(count) => model.toast(
                            ui::i18n::tf("database.actions.deleted_games", &[&format_count(count)]),
                            cx,
                        ),
                        Err(err) => model.toast(
                            ui::i18n::tf("database.actions.could_not_delete", &[&err.to_string()]),
                            cx,
                        ),
                    }
                    model.refresh_leaks(cx);
                });
            },
        );
    }

    /// Moves a game dragged in file order to the row it was dropped on, and saves the
    /// new order in the database.
    pub(super) fn move_game(&mut self, id: i64, target_index: usize, cx: &mut Context<Self>) {
        let (Some(source), Some(&target), Some(path)) = (
            self.list.ids.iter().position(|&game| game == id),
            self.list.ids.get(target_index),
            self.selected_db.clone(),
        ) else {
            return;
        };
        if target == id {
            return;
        }
        // Dropping below its place puts the game after the target, as the list shows it.
        let after = (source < target_index) != self.list.sort.descending;
        let game = self.list.ids.remove(source);
        self.list.ids.insert(target_index, game);
        cx.notify();
        self.change_database(
            path,
            cx,
            move |database| Ok(database.move_game(id, target, after)?),
            |screen, result, cx| {
                if let Err(err) = result {
                    screen.model.toast(
                        ui::i18n::tf("database.actions.could_not_move", &[&err.to_string()]),
                        cx,
                    );
                }
            },
        );
    }

    /// Asks whether to delete the chosen games, saying how many and from where.
    pub(super) fn render_confirm_delete(&self, ids: &[i64], cx: &mut Context<Self>) -> AnyElement {
        let database = self.db_snapshot.as_ref().map_or_else(
            || ui::i18n::t("database.actions.this_database").to_owned(),
            |entry| entry.name.to_string(),
        );
        let (title, question) = if ids.len() == 1 {
            (
                "database.collections.delete_game",
                ui::i18n::tf("database.actions.delete_one_from", &[&database]),
            )
        } else {
            (
                "database.collections.delete_games",
                ui::i18n::tf(
                    "database.actions.delete_many_from",
                    &[&format_count(ids.len() as u64), &database],
                ),
            )
        };
        let ids = ids.to_vec();
        dialogs::confirm_dialog(
            "confirm-delete",
            title,
            question,
            "database.collections.their_reviews_go_too_cannot",
            "common.delete",
            cx,
            move |screen, cx| screen.delete_games(ids.clone(), cx),
        )
    }
}
