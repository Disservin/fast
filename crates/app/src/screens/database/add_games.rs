//! The Add games dialog: games for a database from a PGN file, or a player's games
//! from Lichess or Chess.com.

use super::*;

/// Where the Add games dialog takes games from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ImportSource {
    File,
    Site(Site),
}

/// How far back a download goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Since {
    All,
    LastYear,
    LastMonth,
    LastUpdate,
}

/// The Add games dialog's fields.
pub(super) struct AddGames {
    pub source: ImportSource,
    pub user: Entity<InputState>,
    pub since: Since,
    /// Download into the shown database rather than My games.
    pub into_shown: bool,
    pub clocks: bool,
    /// The account is the user's, so its name counts as theirs.
    pub is_me: bool,
    pub error: Option<String>,
    _subscription: Subscription,
}

/// A label in the Add games dialog's left column.
fn form_label(text: &str) -> gpui::Div {
    div()
        .col_w(72.)
        .text_as(13., T.muted)
        .child(ui::i18n::t(text).to_owned())
}

impl DatabaseScreen {
    /// Opens Add games on `source`.
    pub(super) fn open_add_games(
        &mut self,
        source: ImportSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let user = new_input("", "database.username", window, cx);
        let subscription = cx.subscribe_in(&user, window, |this, _, event, _, cx| match event {
            InputEvent::Change => {
                if let Some(Dialog::AddGames(add)) = &mut this.dialog {
                    add.error = None;
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.download_from_dialog(cx),
            _ => {}
        });
        if source != ImportSource::File {
            user.update(cx, |input, cx| input.focus(window, cx));
        }
        self.open_dialog(
            Dialog::AddGames(AddGames {
                source,
                user,
                since: Since::All,
                into_shown: true,
                clocks: true,
                is_me: true,
                error: None,
                _subscription: subscription,
            }),
            cx,
        );
    }

    /// The database a PGN file goes into: the shown one, or My games.
    fn import_target(&self, cx: &gpui::App) -> PathBuf {
        self.selected_db
            .clone()
            .unwrap_or_else(|| self.model.read(cx).my_games_path())
    }

    /// The Add games dialog: the source, then a PGN file's import options or the
    /// account to download.
    pub(super) fn render_add_games(&self, add: &AddGames, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let source = choice(
            "import-source",
            [
                (ImportSource::File, "database.import.pgn_file"),
                (ImportSource::Site(Site::Lichess), Site::Lichess.name()),
                (ImportSource::Site(Site::ChessCom), Site::ChessCom.name()),
            ],
            add.source,
            cx,
            |screen, value| {
                if let Some(Dialog::AddGames(add)) = &mut screen.dialog {
                    add.source = value;
                    add.error = None;
                }
            },
        );
        let mut body = dialogs::dialog_body().gap(px(10.)).child(
            h_flex()
                .gap(px(8.))
                .child(form_label("common.source"))
                .child(source),
        );
        let primary = match add.source {
            ImportSource::File => {
                let target = self.import_target(cx);
                body = body.child(self.render_file_options(&target, cx));
                btn("import-choose", "database.import.choose_pgn_file")
                    .primary()
                    .disabled(self.jobs.blocks(&target))
                    .on_click(this.listen(move |screen, _, cx| {
                        screen.close_dialog(cx);
                        screen.choose_import_file(target.clone(), cx);
                    }))
            }
            ImportSource::Site(site) => {
                body = body.child(self.render_download_form(site, add, cx));
                if let Some(error) = &add.error {
                    body = body.child(div().text_as(13., T.warn).child(error.clone()));
                }
                btn("download-start", "database.import.download_games")
                    .primary()
                    .disabled(self.jobs.blocks(&self.download_target(add, cx)))
                    .on_click(this.listen(|screen, _, cx| screen.download_from_dialog(cx)))
            }
        };
        dialogs::dialog(
            "add-games-dialog",
            "database.picker.add_games",
            480.,
            v_flex().child(body).child(dialogs::dialog_footer(
                "add-games-cancel",
                cx,
                [primary.into_any_element()],
            )),
            this,
        )
    }

    /// Where a PGN file goes and whether comments, variations and the structure index
    /// come with it.
    fn render_file_options(&self, target: &std::path::Path, cx: &mut Context<Self>) -> gpui::Div {
        let model = self.model.clone();
        let config = &model.read(cx).config;
        let (keep, structure) = (
            config.import_keep_annotations,
            config.import_structure_index,
        );
        v_flex()
            .gap(px(10.))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(form_label("database.import.into"))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.database_name(target, cx)),
                    ),
            )
            .child({
                let model = model.clone();
                check(
                    "import-keep-annotations",
                    keep,
                    "database.import.keep_comments_variations",
                )
                .on_change(move |value, _, cx| {
                    model.edit_config(cx, |config| config.import_keep_annotations = value)
                })
            })
            .child(
                check(
                    "import-structure-index",
                    structure,
                    "database.build_structure_index",
                )
                .on_change(move |value, _, cx| {
                    model.edit_config(cx, |config| config.import_structure_index = value)
                }),
            )
            .child(
                div()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("database.import.turn_off_very_large_reference")),
            )
    }

    /// The fields for downloading an account's games: username, since when, into which
    /// database, and whether to keep clocks.
    fn render_download_form(
        &self,
        site: Site,
        add: &AddGames,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let has_account = self
            .typed_account(site, cx)
            .is_some_and(|account| account.last_game_ms.is_some());
        let this = cx.entity();
        let set = |change: fn(&mut AddGames, bool)| {
            this.listen_with(move |screen, value: bool, _, cx| {
                if let Some(Dialog::AddGames(add)) = &mut screen.dialog {
                    change(add, value);
                }
                cx.notify();
            })
        };
        let since = choice(
            "download-since",
            [
                (Since::All, "common.all", false),
                (Since::LastYear, "database.import.last_year", false),
                (Since::LastMonth, "database.import.last_month", false),
                (
                    Since::LastUpdate,
                    "database.import.since_last_update",
                    !has_account,
                ),
            ],
            if add.since == Since::LastUpdate && !has_account {
                Since::All
            } else {
                add.since
            },
            cx,
            |screen, value| {
                if let Some(Dialog::AddGames(add)) = &mut screen.dialog {
                    add.since = value;
                }
            },
        );
        let my_games = SharedString::from(ui::i18n::t("common.my_games"));
        let shown = self
            .selected_db
            .as_ref()
            .filter(|path| !self.is_my_games(path, cx))
            .map(|path| SharedString::from(self.database_name(path, cx)));
        let into = match shown {
            Some(name) => choice(
                "download-into",
                [(false, my_games), (true, name)],
                add.into_shown,
                cx,
                |screen, value| {
                    if let Some(Dialog::AddGames(add)) = &mut screen.dialog {
                        add.into_shown = value;
                    }
                },
            ),
            None => h_flex().child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(my_games),
            ),
        };
        v_flex()
            .gap(px(10.))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(form_label("database.username"))
                    .child(div().w(px(220.)).child(text_input(&add.user).height(32.))),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(form_label("database.import.since"))
                    .child(since),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(form_label("database.import.into"))
                    .child(into),
            )
            .when(site == Site::Lichess, |body| {
                body.child(
                    check(
                        "download-clocks",
                        add.clocks,
                        "database.import.include_clocks_evaluations",
                    )
                    .on_change(set(|add, value| add.clocks = value)),
                )
            })
            .child(
                check("download-is-me", add.is_me, "database.import.my_account")
                    .on_change(set(|add, value| add.is_me = value)),
            )
            .child(div().text_as(13., T.muted).child(ui::i18n::tf(
                "database.import.fast_connects_fetch_games_nothing",
                &[site.host()],
            )))
    }
}
