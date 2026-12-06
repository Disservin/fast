//! The Properties dialog: the shown database's description, whether it is the
//! reference database, its figures and its indexes.

use super::*;

/// The Properties dialog's fields and the figures loaded for it.
pub(super) struct Properties {
    path: PathBuf,
    description: Entity<InputState>,
    /// Use this database in the explorer when nothing else is chosen.
    reference: bool,
    stats: Option<db::DatabaseStats>,
    bytes: u64,
    error: Option<String>,
}

impl DatabaseScreen {
    /// Opens Properties for the shown database and loads its figures off the UI thread.
    pub(super) fn open_properties(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.selected_db.clone() else {
            return;
        };
        self.open_dialog(
            Dialog::Properties(Properties {
                reference: self.model.read(cx).config.explorer_default.as_ref() == Some(&path),
                path: path.clone(),
                description: new_input("", "database.management.description", window, cx),
                stats: None,
                bytes: 0,
                error: None,
            }),
            cx,
        );
        let task = cx.background_spawn(async move {
            let database = Database::open(&path)?;
            let description = database.description()?;
            let stats = database.database_stats()?;
            let bytes = std::fs::metadata(&path)?.len();
            anyhow::Ok((path, description, stats, bytes))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |screen, window, cx| {
                let Some(Dialog::Properties(properties)) = &mut screen.dialog else {
                    return;
                };
                match result {
                    Ok((path, description, stats, bytes)) if properties.path == path => {
                        properties
                            .description
                            .update(cx, |input, cx| input.set_value(description, window, cx));
                        properties.stats = Some(stats);
                        properties.bytes = bytes;
                    }
                    Err(err) => properties.error = Some(err.to_string()),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Stores the description and the reference choice, and closes the dialog.
    fn save_properties(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::Properties(properties)) = self.dialog.take() else {
            return;
        };
        cx.notify();
        let path = properties.path;
        let description = properties.description.read(cx).value().trim().to_owned();
        let name = if self.is_my_games(&path, cx) {
            "My games".to_owned()
        } else {
            self.database_name(&path, cx)
        };
        let reference = properties.reference;
        self.model.update(cx, |model, cx| {
            if reference {
                model.config.explorer_default = Some(path.clone());
            } else if model.config.explorer_default.as_ref() == Some(&path) {
                model.config.explorer_default = None;
            }
            model.save_config(cx);
        });
        self.change_database(
            path,
            cx,
            move |database| Ok(database.set_details(&name, &description)?),
            |screen, result, cx| {
                if let Err(err) = result {
                    screen.model.toast(err.to_string(), cx);
                }
            },
        );
    }

    /// The description, the reference choice, games, players, events and size, and the
    /// state of both indexes with a button to build the structure index.
    pub(super) fn render_properties(
        &self,
        properties: &Properties,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let path = properties.path.clone();
        let positions_ready = self
            .model
            .read(cx)
            .databases
            .iter()
            .find(|entry| entry.path == path)
            .is_none_or(|entry| entry.positions_ready);
        let mut body = dialogs::dialog_body()
            .child(field(
                "database.management.description",
                text_input(&properties.description),
            ))
            .child(
                check(
                    "reference-database",
                    properties.reference,
                    "database.management.use_reference_database",
                )
                .on_change(this.listen_with(|screen, value, _, cx| {
                    if let Some(Dialog::Properties(properties)) = &mut screen.dialog {
                        properties.reference = value;
                    }
                    cx.notify();
                })),
            );
        body = match &properties.stats {
            Some(stats) => body
                .child(
                    h_flex()
                        .gap(px(24.))
                        .child(stat("common.games", format_count(stats.games)))
                        .child(stat(
                            "database.management.players",
                            format_count(stats.players),
                        ))
                        .child(stat(
                            "database.management.events",
                            format_count(stats.events),
                        ))
                        .child(stat(
                            "common.size",
                            crate::format::format_bytes(properties.bytes),
                        )),
                )
                .child(section_label("database.properties.indexes"))
                .child(index_row(
                    "database.properties.position_index",
                    if positions_ready {
                        "database.properties.ready"
                    } else {
                        "database.properties.updating"
                    },
                    None,
                ))
                .child(index_row(
                    "database.properties.structure_index",
                    if self.jobs.has_on(JobKind::StructureIndex, &path) {
                        "database.properties.building"
                    } else if stats.structure_indexed {
                        "database.properties.ready"
                    } else {
                        "database.properties.not_built"
                    },
                    Some(
                        btn(
                            "properties-structure-index",
                            if stats.structure_indexed {
                                "database.management.rebuild_structure_index"
                            } else {
                                "database.build_structure_index"
                            },
                        )
                        .compact()
                        .disabled(self.jobs.blocks(&path))
                        .on_click(this.listen(move |screen, _, cx| {
                            screen.build_structure_index(path.clone(), cx)
                        }))
                        .into_any_element(),
                    ),
                )),
            None => body.child(mono(ui::i18n::t("common.loading")).text_as(13., T.muted)),
        };
        if let Some(error) = &properties.error {
            body = body.child(div().text_as(13., T.warn).child(error.clone()));
        }
        let save = btn("save-properties", "common.save")
            .primary()
            .on_click(this.listen(|screen, _, cx| screen.save_properties(cx)))
            .into_any_element();
        dialogs::dialog(
            "properties-dialog",
            ui::i18n::tf(
                "database.properties.title",
                &[&self.database_name(&properties.path, cx)],
            ),
            560.,
            v_flex()
                .child(body)
                .child(dialogs::dialog_footer("properties-cancel", cx, [save])),
            this,
        )
    }
}

/// An index's name, its state, and an optional button, on one line.
fn index_row(name: &str, state: &str, action: Option<AnyElement>) -> gpui::Div {
    h_flex()
        .min_h(px(28.))
        .gap(px(12.))
        .child(
            div()
                .col_w(130.)
                .text_as(13., T.muted)
                .child(ui::i18n::t(name).to_owned()),
        )
        .child(
            div()
                .flex_1()
                .text_size(px(13.))
                .child(ui::i18n::t(state).to_owned()),
        )
        .children(action)
}
