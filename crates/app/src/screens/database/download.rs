//! Downloading a player's games from an online account.

use super::*;
use add_games::Since;

/// What the job strip says about a running download: the site's wait, or its phase.
fn download_status(site: Site, phase: &DownloadPhase, waiting: Option<u64>) -> String {
    match waiting {
        Some(seconds) => ui::i18n::tf(
            "database.asks_us_wait_retrying_s",
            &[site.name(), &seconds.to_string()],
        ),
        None => phase.label(site),
    }
}

impl DatabaseScreen {
    /// The saved account matching the site and the typed username, if any.
    pub(super) fn typed_account(
        &self,
        site: Site,
        cx: &gpui::App,
    ) -> Option<crate::config::Account> {
        let Some(Dialog::AddGames(add)) = &self.dialog else {
            return None;
        };
        let user = add.user.read(cx).value().trim().to_owned();
        self.model
            .read(cx)
            .config
            .accounts
            .iter()
            .find(|account| account.site == site && account.name.eq_ignore_ascii_case(&user))
            .cloned()
    }

    /// The database the dialog's download goes into: the shown one when chosen,
    /// otherwise My games.
    pub(super) fn download_target(&self, add: &add_games::AddGames, cx: &gpui::App) -> PathBuf {
        match &self.selected_db {
            Some(shown) if add.into_shown && !self.is_my_games(shown, cx) => shown.clone(),
            _ => self.model.read(cx).my_games_path(),
        }
    }

    /// Starts the download set up in the Add games dialog and closes it.
    pub(super) fn download_from_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(Dialog::AddGames(add)) = &self.dialog else {
            return;
        };
        let add_games::ImportSource::Site(site) = add.source else {
            return;
        };
        let user = add.user.read(cx).value().trim().to_owned();
        if user.is_empty() {
            if let Some(Dialog::AddGames(add)) = &mut self.dialog {
                add.error = Some(ui::i18n::t("database.download.type_username_first").to_owned());
            }
            cx.notify();
            return;
        }
        let now_ms = now_seconds() * 1000;
        const DAY_MS: i64 = 86_400_000;
        let since_ms = match add.since {
            Since::All => None,
            Since::LastYear => Some(now_ms - 365 * DAY_MS),
            Since::LastMonth => Some(now_ms - 30 * DAY_MS),
            Since::LastUpdate => self
                .typed_account(site, cx)
                .and_then(|account| account.last_game_ms),
        };
        let database = self.download_target(add, cx);
        if self.jobs.blocks(&database) {
            return;
        }
        if add.is_me {
            self.model
                .edit_config(cx, |config| config.add_player_alias(&user));
        }
        let clocks = add.clocks;
        self.close_dialog(cx);
        self.start_download(site, user, since_ms, database, clocks, cx);
    }

    /// Updates a saved account with the games played since its last download.
    pub fn update_account(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(account) = self.model.read(cx).config.accounts.get(index).cloned() else {
            return;
        };
        self.start_download(
            account.site,
            account.name,
            account.last_game_ms,
            account.database,
            true,
            cx,
        );
    }

    /// Downloads a player's games in the background, saving the account's newest game
    /// after every committed batch so a cancelled download keeps its place.
    pub(super) fn start_download(
        &mut self,
        site: Site,
        user: String,
        since_ms: Option<i64>,
        database: PathBuf,
        clocks_and_evals: bool,
        cx: &mut Context<Self>,
    ) {
        if self.jobs.blocks(&database) {
            return;
        }
        let model = self.model.read(cx);
        let database_name = model
            .databases
            .iter()
            .find(|entry| entry.path == database)
            .map_or_else(
                || SharedString::from(ui::i18n::t("common.my_games")),
                |entry| entry.name.clone(),
            );
        let request = DownloadRequest {
            site,
            user: user.clone(),
            since_ms,
            clocks_and_evals,
            database: database.clone(),
            keep_annotations: model.config.import_keep_annotations,
        };
        let control = ImportControl::default();
        let job = self.jobs.start(
            JobKind::Download,
            vec![database.clone()],
            ui::i18n::tf("database.download.downloading", &[&user, site.name()]),
            jobs::Stop::Import(control.clone()),
        );
        self.jobs
            .report(job, DownloadPhase::Connecting.label(site), None);
        self.model.update(cx, |model, cx| {
            if model.config.account_mut(site, &user).is_none() {
                model.config.accounts.push(crate::config::Account {
                    site,
                    name: user.clone(),
                    database: database.clone(),
                    last_game_ms: None,
                    updated_at: None,
                });
                model.save_config(cx);
            }
        });
        let (events_tx, events_rx) = smol::channel::unbounded();
        let worker = cx.background_spawn(async move {
            let result = crate::game_download::download(
                &request,
                &Endpoints::default(),
                &control,
                |event| {
                    let _ = events_tx.try_send(event);
                },
            );
            if let Ok(db) = Database::open(&request.database)
                && request
                    .database
                    .file_stem()
                    .is_some_and(|stem| stem == "my_games")
            {
                let _ = db.set_name("My games");
            }
            result
        });
        cx.spawn(async move |this, cx| {
            let (mut phase, mut waiting, mut counts, mut months) =
                (DownloadPhase::Connecting, None, (0, 0), None);
            while let Ok(event) = events_rx.recv().await {
                let alive = this.update(cx, |this, cx| {
                    match event {
                        DownloadEvent::Phase(next) => {
                            phase = next;
                            waiting = None;
                        }
                        DownloadEvent::Progress {
                            games,
                            duplicates,
                            months: fetched,
                            latest_game_ms,
                        } => {
                            counts = (games, duplicates);
                            months = fetched.or(months);
                            waiting = None;
                            if let Some(latest) = latest_game_ms {
                                let user = user.clone();
                                this.model.update(cx, |model, cx| {
                                    if let Some(account) = model.config.account_mut(site, &user)
                                        && account.last_game_ms.is_none_or(|known| known < latest)
                                    {
                                        account.last_game_ms = Some(latest);
                                        model.schedule_config_save(cx);
                                    }
                                });
                            }
                        }
                        DownloadEvent::Waiting(seconds) => waiting = Some(seconds),
                    }
                    let mut detail = download_status(site, &phase, waiting);
                    if counts != (0, 0) {
                        detail = format!(
                            "{detail} {}",
                            ui::i18n::tf(
                                "database.download.new_games_already_stored",
                                &[&format_count(counts.0), &format_count(counts.1)],
                            )
                        );
                    }
                    let fraction = months
                        .filter(|&(_, total)| total > 0)
                        .map(|(done, total)| done as f32 / total as f32);
                    this.jobs.report(job, detail, fraction);
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
            let outcome = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.jobs.finish(job);
                let message = match &outcome {
                    Ok(summary) => {
                        let latest = summary.latest_game_ms;
                        this.model.update(cx, |model, cx| {
                            if let Some(account) = model.config.account_mut(site, &user) {
                                account.updated_at = Some(now_seconds());
                                if let Some(latest) = latest
                                    && account.last_game_ms.is_none_or(|known| known < latest)
                                {
                                    account.last_game_ms = Some(latest);
                                }
                            }
                            model.save_config(cx);
                        });
                        let mut text = ui::i18n::tf(
                            "database.download.downloaded_new_games_already",
                            &[
                                &format_count(summary.games),
                                &format_count(summary.duplicates),
                                &database_name,
                            ],
                        );
                        if summary.cancelled {
                            text = format!("{} {text}", ui::i18n::t("common.download_cancelled"));
                        }
                        text
                    }
                    Err(err) => err.to_string(),
                };
                let screen = cx.entity().downgrade();
                let database = database.clone();
                this.model.update(cx, |model, cx| {
                    model.refresh_databases(cx);
                    model.refresh_leaks(cx);
                    if outcome.is_ok() {
                        model.toast_with_action(
                            message,
                            "database.download.show_games",
                            move |window, cx| {
                                let database = database.clone();
                                let _ = screen.update(cx, |screen, cx| {
                                    screen.show_newest(database, window, cx)
                                });
                            },
                            cx,
                        );
                    } else {
                        model.toast(message, cx);
                    }
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
