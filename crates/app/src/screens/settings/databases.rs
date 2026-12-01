//! Settings › Databases: the opening explorer's databases.

use super::*;

impl SettingsScreen {
    /// Removes a reference database from the list while keeping its file recoverable.
    pub(super) fn remove_database(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.model
            .update(cx, |model, cx| model.remove_database(path, cx));
    }

    /// Shows player names, accounts and the locally stored databases.
    pub(super) fn render_databases(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let model = self.model.read(cx);
        let mut rows = v_flex();
        for (index, entry) in model.databases.iter().enumerate() {
            let this = cx.entity();
            let path = entry.path.clone();
            let removable = path != model.my_games_path();
            rows = rows.child(
                h_flex()
                    .h(px(43.))
                    .justify_between()
                    .border_b_as(T.divider)
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(entry.name.clone()),
                    )
                    .child(
                        h_flex()
                            .gap(px(16.))
                            .child(mono(format_count(entry.games)).text_as(14., T.muted))
                            .child(
                                btn(("remove-database", index), "common.remove")
                                    .compact()
                                    .disabled(!removable)
                                    .tooltip(ui::i18n::t("common.move_removed_folder"))
                                    .on_click(this.listen(move |screen, _, cx| {
                                        screen.remove_database(path.clone(), cx)
                                    })),
                            ),
                    ),
            );
        }
        if model.databases.is_empty() {
            rows = rows.child(
                div()
                    .py(px(10.))
                    .text_color(rgb(T.muted))
                    .child(ui::i18n::t(
                        "settings.databases.no_databases_yet_import_pgn",
                    )),
            );
        }
        let location = model.paths.databases_dir().display().to_string();
        let mut accounts = v_flex();
        for (index, account) in model.config.accounts.iter().enumerate() {
            let database = model
                .databases
                .iter()
                .find(|entry| entry.path == account.database)
                .map_or_else(|| SharedString::from("—"), |entry| entry.name.clone());
            let updated = account
                .updated_at
                .map_or_else(|| "—".to_owned(), crate::screens::settings::date_of);
            let (update, forget) = (self.workspace.clone(), self.model.clone());
            accounts = accounts.child(
                h_flex()
                    .h(px(43.))
                    .gap(px(10.))
                    .border_b_as(T.divider)
                    .child(
                        div()
                            .col_w(84.)
                            .text_as(13., T.muted)
                            .child(account.site.name()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(account.name.clone()),
                    )
                    .child(
                        div()
                            .col_w(140.)
                            .truncate()
                            .text_as(13., T.fg_2)
                            .child(database),
                    )
                    .child(
                        mono(updated)
                            .col_w(96.)
                            .whitespace_nowrap()
                            .text_as(13., T.fg_2),
                    )
                    .child(
                        btn(("account-update", index), "settings.databases.update")
                            .compact()
                            .on_click(move |_, cx| {
                                if let Some(workspace) = update.upgrade() {
                                    workspace.update(cx, |workspace, cx| {
                                        workspace.update_account(index, cx)
                                    });
                                }
                            }),
                    )
                    .child(
                        btn(("account-forget", index), "settings.databases.forget")
                            .compact()
                            .on_click(forget.listen(move |model, _, cx| {
                                if index < model.config.accounts.len() {
                                    model.config.accounts.remove(index);
                                    model.save_config(cx);
                                }
                            })),
                    ),
            );
        }
        if model.config.accounts.is_empty() {
            accounts = accounts.child(
                div()
                    .py(px(10.))
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("settings.databases.no_accounts_yet_use_import")),
            );
        }
        v_flex()
            .gap(px(16.))
            .child(page_title(ui::i18n::t("common.databases")))
            .child(
                section(ui::i18n::t("common.you"))
                    .child(option_row(
                        "settings.databases.player_name",
                        Some(ui::i18n::t(
                            "settings.databases.how_appear_pgn_headers_used",
                        )),
                        div().w(px(320.)).child(text_input(&self.player_name)),
                    ))
                    .child(option_row(
                        "settings.databases.player_aliases",
                        Some(ui::i18n::t("settings.databases.other_names_my_games_leak")),
                        div().w(px(320.)).child(text_input(&self.player_aliases)),
                    )),
            )
            .child(
                section(ui::i18n::t("settings.accounts"))
                    .child(accounts)
                    .child(
                        div()
                            .mt(px(10.))
                            .text_as(13., T.muted)
                            .child(ui::i18n::t("settings.databases.updates_only_run_when_ask")),
                    ),
            )
            .child(
                section(ui::i18n::t("settings.databases.files"))
                    .child(rows)
                    .child(div().mt(px(10.)).text_as(13., T.muted).child(ui::i18n::t(
                        "settings.databases.removed_databases_kept_removed_folder",
                    )))
                    .child(
                        div()
                            .mt(px(10.))
                            .text_as(13., T.muted)
                            .child(format!("Stored in {location}")),
                    ),
            )
    }
}
