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

/// The Merge section of the Manage dialog: another database whose games join this one.
pub(super) struct Merge {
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
        if ids.is_empty() || self.collection_busy() {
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
        self.copy_games = Some(CopyGames {
            source,
            ids,
            targets,
            target,
            name: new_input("", "database.collections.new_database", window, cx),
            remove: false,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// The Merge section's state for the database at `path`, offering every other one.
    pub(super) fn new_merge(
        &self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Merge {
        let (sources, names) = self.other_databases(path, cx);
        Merge {
            sources,
            source: new_select(names, 0, window, cx),
            remove: false,
        }
    }

    /// Starts copying the games chosen in the Copy games dialog.
    fn copy_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(copy) = self.copy_games.take() else {
            return;
        };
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

    /// Starts copying every game of the database chosen in the Merge section into the
    /// one being managed, and closes the Manage dialog.
    pub(super) fn merge_confirmed(
        &mut self,
        target: PathBuf,
        merge: &Merge,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = merge
            .source
            .read(cx)
            .selected_index(cx)
            .and_then(|index| merge.sources.get(index.row))
            .cloned()
        else {
            return;
        };
        self.manager = None;
        self.run_copy(
            CopyJob {
                source,
                ids: None,
                destination: Destination::Existing(target),
                originals: if merge.remove {
                    Originals::RemoveDatabase
                } else {
                    Originals::Keep
                },
            },
            cx,
        );
    }

    /// Copies the games on a background thread with progress and Cancel in the collection
    /// bar, then lists the changed databases so their position indexes catch up.
    fn run_copy(&mut self, job: CopyJob, cx: &mut Context<Self>) {
        if self.collection_busy() {
            return;
        }
        let CopyJob {
            source,
            ids,
            destination,
            originals,
        } = job;
        let dir = self.model.read(cx).paths.databases_dir();
        let control = ImportControl::default();
        self.collection_control = Some(control.clone());
        self.collection_progress = ui::i18n::t("database.transfer.copying").to_owned();
        self.collection_fraction = Some(0.);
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
                        super::collections::new_database_file(&dir, &name, "")?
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
                    screen.collection_progress = ui::i18n::tf(
                        "database.transfer.copying_games",
                        &[&format_count(done), &format_count(total)],
                    );
                    screen.collection_fraction = Some(done as f32 / total.max(1) as f32);
                    cx.notify();
                });
            }
            let result = worker.await;
            let _ = this.update(cx, |screen, cx| {
                screen.collection_control = None;
                screen.collection_fraction = None;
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
                            screen.selected_db = Some(target);
                            screen.selected = None;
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

    /// A database's display name, or "New database" while the list has not caught up.
    fn database_name(&self, path: &std::path::Path, cx: &gpui::App) -> String {
        self.model
            .read(cx)
            .databases
            .iter()
            .find(|entry| entry.path == path)
            .map_or_else(
                || ui::i18n::t("database.collections.new_database").to_owned(),
                |entry| entry.name.to_string(),
            )
    }

    /// The Copy games dialog: how many games and from where, the database they go to,
    /// a name when it is new, and whether they leave this one.
    pub(super) fn render_copy_games(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let copy = self.copy_games.as_ref()?;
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
        let form = v_flex()
            .px(px(16.))
            .py(px(14.))
            .gap(px(12.))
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
                    if let Some(copy) = &mut screen.copy_games {
                        copy.remove = value;
                    }
                    cx.notify();
                })),
            );
        let (cancel, confirm) = (this.clone(), this.clone());
        let footer = h_flex()
            .justify_end()
            .gap(px(6.))
            .px(px(16.))
            .py(px(12.))
            .border_t_as(T.border)
            .child(
                btn("copy-games-cancel", "common.cancel").on_click(cancel.listen(
                    |screen, _, cx| {
                        screen.copy_games = None;
                        cx.notify();
                    },
                )),
            )
            .child(
                btn(
                    "copy-games-confirm",
                    if copy.remove {
                        "database.transfer.move_games"
                    } else {
                        "database.transfer.copy_games"
                    },
                )
                .primary()
                .on_click(confirm.listen(|screen, _, cx| screen.copy_confirmed(cx))),
            );
        Some(dialog(
            "copy-games-dialog",
            "database.transfer.copy_games",
            460.,
            v_flex().child(form).child(footer).into_any_element(),
            this,
        ))
    }

    /// The Manage dialog's Merge section: pick another database and add all its games.
    pub(super) fn render_merge(
        &self,
        target: &std::path::Path,
        merge: &Merge,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let this = cx.entity();
        let target = target.to_path_buf();
        let empty = merge.sources.is_empty();
        v_flex()
            .gap(px(12.))
            .child(section_label("database.transfer.merge_databases"))
            .child(
                div()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("database.transfer.merge_hint")),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(select_el(&merge.source)))
                    .child(
                        btn("merge-database", "database.transfer.merge")
                            .compact()
                            .disabled(busy || empty)
                            .on_click(this.listen(move |screen, _, cx| {
                                let Some(manager) = screen.manager.take() else {
                                    return;
                                };
                                screen.merge_confirmed(target.clone(), &manager.merge, cx);
                            })),
                    ),
            )
            .child(
                check(
                    "merge-remove-source",
                    merge.remove,
                    "database.transfer.remove_merged",
                )
                .on_change(this.listen_with(|screen, value, _, cx| {
                    if let Some(manager) = &mut screen.manager {
                        manager.merge.remove = value;
                    }
                    cx.notify();
                })),
            )
    }
}
