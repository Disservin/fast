//! Copying or moving games into another database, and merging a whole database into the
//! selected one.

use super::*;

/// The Copy games dialog: the games chosen, where they go and whether they leave this
/// database.
pub(super) struct CopyGames {
    source: PathBuf,
    ids: Vec<i64>,
    /// The databases offered after "New database", in the order of `target`'s items.
    targets: Vec<PathBuf>,
    target: TextSelect,
    name: Entity<InputState>,
    remove: bool,
    _subscription: Subscription,
}

/// The Merge dialog: another database whose games join the shown one.
pub(super) struct Merge {
    target: PathBuf,
    sources: Vec<PathBuf>,
    source: TextSelect,
    /// Remove the other database once all its games are copied.
    remove: bool,
}

/// Where copied games go.
enum Destination {
    Existing(PathBuf),
    New(String),
}

/// What happens to the originals once they are copied.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Originals {
    Keep,
    /// Delete the copied games from their database.
    Delete,
    /// Remove their whole database, after a complete merge.
    RemoveDatabase,
}

/// One copy for the background: from where, which games (all when `None`), to where.
struct CopyJob {
    source: PathBuf,
    ids: Option<Vec<i64>>,
    destination: Destination,
    originals: Originals,
}

impl DatabaseScreen {
    /// The databases other than `path`, with their names, in the list's order.
    fn other_databases(
        &self,
        path: &std::path::Path,
        cx: &gpui::App,
    ) -> (Vec<PathBuf>, Vec<SharedString>) {
        self.model
            .read(cx)
            .databases
            .iter()
            .filter(|entry| entry.path != path)
            .map(|entry| (entry.path.clone(), entry.name.clone()))
            .unzip()
    }

    /// Opens the Copy games dialog for `ids` from the selected database, offering a new
    /// database first.
    pub(super) fn open_copy_games(
        &mut self,
        ids: Vec<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.selected_db.clone() else {
            return;
        };
        if ids.is_empty() {
            return;
        }
        let (targets, names) = self.other_databases(&source, cx);
        let items = std::iter::once(SharedString::from(ui::i18n::t(
            "database.collections.new_database",
        )))
        .chain(names)
        .collect();
        let target = new_select(items, 0, window, cx);
        // The name field shows only for a new database.
        let subscription = cx.subscribe(&target, |_, _, _: &SelectEvent<_>, cx| cx.notify());
        let name = new_input("", "database.collections.new_database", window, cx);
        self.open_dialog(
            Dialog::CopyGames(CopyGames {
                source,
                ids,
                targets,
                target,
                name,
                remove: false,
                _subscription: subscription,
            }),
            cx,
        );
    }

    /// Opens the Merge dialog for the shown database, offering every other one.
    pub(super) fn open_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.selected_db.clone() else {
            return;
        };
        let (sources, names) = self.other_databases(&target, cx);
        let source = new_select(names, 0, window, cx);
        self.open_dialog(
            Dialog::Merge(Merge {
                target,
                sources,
                source,
                remove: false,
            }),
            cx,
        );
    }

    /// Starts copying the games chosen in the Copy games dialog.
    fn copy_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::CopyGames(copy)) = self.dialog.take() else {
            return;
        };
        cx.notify();
        let row = copy
            .target
            .read(cx)
            .selected_index(cx)
            .map_or(0, |index| index.row);
        let destination = match row.checked_sub(1).and_then(|row| copy.targets.get(row)) {
            Some(path) => Destination::Existing(path.clone()),
            None => Destination::New(copy.name.read(cx).value().trim().to_owned()),
        };
        self.run_copy(
            CopyJob {
                source: copy.source,
                ids: Some(copy.ids),
                destination,
                originals: if copy.remove {
                    Originals::Delete
                } else {
                    Originals::Keep
                },
            },
            cx,
        );
    }

    /// Starts copying every game of the database chosen in the Merge dialog into the
    /// shown one, and closes the dialog.
    fn merge_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::Merge(merge)) = self.dialog.take() else {
            return;
        };
        cx.notify();
        let Some(source) = merge
            .source
            .read(cx)
            .selected_index(cx)
            .and_then(|index| merge.sources.get(index.row))
            .cloned()
        else {
            return;
        };
        self.run_copy(
            CopyJob {
                source,
                ids: None,
                destination: Destination::Existing(merge.target),
                originals: if merge.remove {
                    Originals::RemoveDatabase
                } else {
                    Originals::Keep
                },
            },
            cx,
        );
    }

    /// Copies the games on a background thread with progress and Cancel in the job
    /// strip, then lists the changed databases so their position indexes catch up.
    fn run_copy(&mut self, job: CopyJob, cx: &mut Context<Self>) {
        let CopyJob {
            source,
            ids,
            destination,
            originals,
        } = job;
        let mut touched = vec![source.clone()];
        if let Destination::Existing(target) = &destination {
            touched.push(target.clone());
        }
        if touched.iter().any(|path| self.jobs.blocks(path)) {
            return;
        }
        let dir = self.model.read(cx).paths.databases_dir();
        let control = ImportControl::default();
        let job = self.jobs.start(
            JobKind::Copy,
            touched,
            ui::i18n::t("database.transfer.copying").to_owned(),
            jobs::Stop::Import(control.clone()),
        );
        self.jobs.report(job, String::new(), Some(0.));
        let new_database = matches!(destination, Destination::New(_));
        let (send, receive) = smol::channel::bounded::<(u64, u64)>(1);
        let worker = cx.background_spawn({
            let source = source.clone();
            async move {
                let target = match destination {
                    Destination::Existing(path) => path,
                    Destination::New(name) => {
                        let name = if name.is_empty() {
                            ui::i18n::t("database.collections.new_database").to_owned()
                        } else {
                            name
                        };
                        super::picker::new_database_file(&dir, &name, "")?
                    }
                };
                let copied = Database::open(&target)?.copy_games_from(
                    &source,
                    ids.as_deref(),
                    &control,
                    |done, total| {
                        let _ = send.try_send((done, total));
                    },
                )?;
                if originals == Originals::Delete && !copied.is_empty() {
                    Database::open(&source)?.delete_games(&copied)?;
                }
                anyhow::Ok((target, copied.len() as u64, control.is_cancelled()))
            }
        });
        cx.spawn(async move |this, cx| {
            while let Ok((done, total)) = receive.recv().await {
                let _ = this.update(cx, |screen, cx| {
                    screen.jobs.report(
                        job,
                        ui::i18n::tf(
                            "database.transfer.copying_games",
                            &[&format_count(done), &format_count(total)],
                        ),
                        Some(done as f32 / total.max(1) as f32),
                    );
                    cx.notify();
                });
            }
            let result = worker.await;
            let _ = this.update(cx, |screen, cx| {
                screen.jobs.finish(job);
                match result {
                    Ok((target, count, cancelled)) => {
                        let name = screen.database_name(&target, cx);
                        let key = match (cancelled, originals) {
                            (true, _) => "database.transfer.stopped",
                            (false, Originals::Delete) => "database.transfer.moved",
                            (false, _) => "database.transfer.copied",
                        };
                        screen
                            .model
                            .toast(ui::i18n::tf(key, &[&format_count(count), &name]), cx);
                        if originals == Originals::RemoveDatabase && !cancelled {
                            screen
                                .model
                                .update(cx, |model, cx| model.remove_database(source, cx));
                        }
                        if new_database || originals == Originals::RemoveDatabase {
                            screen.select_database(target, cx);
                        }
                    }
                    Err(err) => screen.model.toast(
                        format!("{}: {err}", ui::i18n::t("database.transfer.could_not_copy")),
                        cx,
                    ),
                }
                screen.model.update(cx, |model, cx| {
                    model.refresh_databases(cx);
                    model.refresh_leaks(cx);
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The Copy games dialog: how many games and from where, the database they go to,
    /// a name when it is new, and whether they leave this one.
    pub(super) fn render_copy_games(&self, copy: &CopyGames, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let count = format_count(copy.ids.len() as u64);
        let source = self.database_name(&copy.source, cx);
        let summary = if copy.ids.len() == 1 {
            ui::i18n::tf("database.transfer.one_game_from", &[&source])
        } else {
            ui::i18n::tf("database.transfer.games_from", &[&count, &source])
        };
        let new_database = copy
            .target
            .read(cx)
            .selected_index(cx)
            .is_none_or(|index| index.row == 0);
        let form = dialogs::dialog_body()
            .child(div().text_size(px(14.)).child(summary))
            .child(field("database.transfer.copy_to", select_el(&copy.target)))
            .when(new_database, |form| {
                form.child(field("common.name", text_input(&copy.name)))
            })
            .child(
                check(
                    "copy-remove-originals",
                    copy.remove,
                    "database.transfer.remove_from_source",
                )
                .on_change(this.listen_with(|screen, value, _, cx| {
                    if let Some(Dialog::CopyGames(copy)) = &mut screen.dialog {
                        copy.remove = value;
                    }
                    cx.notify();
                })),
            );
        let confirm = btn(
            "copy-games-confirm",
            if copy.remove {
                "database.transfer.move_games"
            } else {
                "database.transfer.copy_games"
            },
        )
        .primary()
        .disabled(self.jobs.blocks(&copy.source))
        .on_click(this.listen(|screen, _, cx| screen.copy_confirmed(cx)))
        .into_any_element();
        dialogs::dialog(
            "copy-games-dialog",
            "database.transfer.copy_games",
            460.,
            v_flex()
                .child(form)
                .child(dialogs::dialog_footer("copy-games-cancel", cx, [confirm])),
            this,
        )
    }

    /// The Merge dialog: another database whose games all join the shown one, and
    /// whether it is removed afterwards.
    pub(super) fn render_merge(&self, merge: &Merge, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let empty = merge.sources.is_empty();
        let blocked = self.jobs.blocks(&merge.target);
        let body = dialogs::dialog_body()
            .child(div().text_size(px(14.)).child(ui::i18n::tf(
                "database.transfer.merge_into",
                &[&self.database_name(&merge.target, cx)],
            )))
            .child(
                div()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("database.transfer.merge_hint")),
            )
            .child(field(
                "database.transfer.merge_from",
                select_el(&merge.source),
            ))
            .child(
                check(
                    "merge-remove-source",
                    merge.remove,
                    "database.transfer.remove_merged",
                )
                .on_change(this.listen_with(|screen, value, _, cx| {
                    if let Some(Dialog::Merge(merge)) = &mut screen.dialog {
                        merge.remove = value;
                    }
                    cx.notify();
                })),
            );
        let confirm = btn("merge-database", "database.transfer.merge")
            .primary()
            .disabled(blocked || empty)
            .on_click(this.listen(|screen, _, cx| screen.merge_confirmed(cx)))
            .into_any_element();
        dialogs::dialog(
            "merge-dialog",
            "database.transfer.merge_databases",
            460.,
            v_flex()
                .child(body)
                .child(dialogs::dialog_footer("merge-cancel", cx, [confirm])),
            this,
        )
    }
}
