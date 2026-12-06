//! The batch review dialog: which engine, how long per position, which side and games,
//! and the engines' own threads and hash, kept apart from their analysis settings.

use super::*;
use review::ReviewLimit;

/// The most threads one review engine may get.
const MAX_THREADS: u32 = 1024;
/// The largest hash one review engine may get, in MB.
const MAX_HASH_MB: u32 = 1 << 20;

/// The choices in the review dialog, kept while the tab is open.
pub(super) struct ReviewOptions {
    pub(super) engine: Option<engine::EngineId>,
    /// Index into `ReviewLimit::ALL`.
    pub(super) limit: usize,
    /// The filtered player, White, Black or both.
    pub(super) side: usize,
    /// Only the selected game rather than all matching games.
    pub(super) selected_only: bool,
    /// What is typed for each engine's threads and hash.
    threads: Entity<InputState>,
    hash: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

/// One of the review's number settings.
#[derive(Clone, Copy)]
enum ReviewNumber {
    Threads,
    Hash,
}

impl ReviewNumber {
    /// The saved value.
    fn get(self, config: &crate::config::Config) -> u32 {
        match self {
            Self::Threads => config.review_threads,
            Self::Hash => config.review_hash_mb,
        }
        .clamp(1, self.max())
    }

    fn set(self, config: &mut crate::config::Config, value: u32) {
        let value = value.clamp(1, self.max());
        match self {
            Self::Threads => config.review_threads = value,
            Self::Hash => config.review_hash_mb = value,
        }
    }

    fn max(self) -> u32 {
        match self {
            Self::Threads => MAX_THREADS,
            Self::Hash => MAX_HASH_MB,
        }
    }

    /// The next value down or up: threads by one, hash by halving or doubling.
    fn step(self, value: u32, up: bool) -> u32 {
        let next = match (self, up) {
            (Self::Threads, false) => value.saturating_sub(1),
            (Self::Threads, true) => value.saturating_add(1),
            (Self::Hash, false) => value / 2,
            (Self::Hash, true) => value.saturating_mul(2),
        };
        next.clamp(1, self.max())
    }
}

/// The typed number, if it reads as a whole number above 0.
fn parse_number(text: &str) -> Option<u32> {
    text.trim()
        .replace(['_', ','], "")
        .parse()
        .ok()
        .filter(|value| *value > 0)
}

impl ReviewOptions {
    /// Starts on the first engine set up for review, with the saved threads and hash.
    pub(super) fn new(
        config: &crate::config::Config,
        window: &mut Window,
        cx: &mut Context<DatabaseScreen>,
    ) -> Self {
        let input =
            |number: ReviewNumber, window: &mut Window, cx: &mut Context<DatabaseScreen>| {
                let value = number.get(config).to_string();
                let input = cx.new(|cx| {
                    let mut state = InputState::new(window, cx);
                    state.set_value(value, window, cx);
                    state
                });
                let subscription =
                    cx.subscribe_in(&input, window, move |screen, _, event, window, cx| {
                        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            screen.save_review_number(number, window, cx);
                        }
                    });
                (input, subscription)
            };
        let (threads, threads_sub) = input(ReviewNumber::Threads, window, cx);
        let (hash, hash_sub) = input(ReviewNumber::Hash, window, cx);
        Self {
            engine: config
                .engines
                .iter()
                .find(|engine| engine.enabled && engine.use_review)
                .map(|engine| engine.id),
            limit: 0,
            side: 0,
            selected_only: false,
            threads,
            hash,
            _subscriptions: [threads_sub, hash_sub],
        }
    }

    fn input(&self, number: ReviewNumber) -> &Entity<InputState> {
        match number {
            ReviewNumber::Threads => &self.threads,
            ReviewNumber::Hash => &self.hash,
        }
    }
}

/// The most engines a batch review may run at once: one per logical CPU.
pub(super) fn max_review_engines() -> u32 {
    std::thread::available_parallelism().map_or(4, |n| n.get() as u32)
}

impl DatabaseScreen {
    /// Saves a typed thread count or hash when it reads as a number, and shows the saved
    /// value again in the field.
    fn save_review_number(
        &mut self,
        number: ReviewNumber,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.review.input(number).clone();
        if let Some(value) = parse_number(&input.read(cx).value()) {
            self.model
                .edit_config(cx, |config| number.set(config, value));
        }
        let saved = number.get(&self.model.read(cx).config).to_string();
        input.update(cx, |input, cx| input.set_value(saved, window, cx));
        cx.notify();
    }

    /// Steps a thread count or hash from what is typed, or the saved value if what is
    /// typed is not a number.
    fn step_review_number(
        &mut self,
        number: ReviewNumber,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.review.input(number).clone();
        let current = parse_number(&input.read(cx).value())
            .map(|value| value.clamp(1, number.max()))
            .unwrap_or_else(|| number.get(&self.model.read(cx).config));
        let next = number.step(current, up);
        self.model
            .edit_config(cx, |config| number.set(config, next));
        input.update(cx, |input, cx| {
            input.set_value(next.to_string(), window, cx)
        });
        cx.notify();
    }

    /// A stepper whose value can also be typed, with the total over all engines beside
    /// it when more than one runs.
    fn review_number(
        &self,
        number: ReviewNumber,
        engines: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let input = self.review.input(number);
        let typed = input.read(cx).value();
        let value = parse_number(&typed);
        let current = value
            .map(|value| value.clamp(1, number.max()))
            .unwrap_or_else(|| number.get(&self.model.read(cx).config));
        let (id, width, suffix) = match number {
            ReviewNumber::Threads => ("review-threads", 64., None),
            ReviewNumber::Hash => ("review-hash", 112., Some("MB")),
        };
        let step = |up: bool| {
            this.listen(move |screen, window, cx| screen.step_review_number(number, up, window, cx))
        };
        let stepper = ui::widgets::stepper(id, "")
            .value_width(width)
            .value_element(
                text_input(input)
                    .mono()
                    .height(28.)
                    .suffix(suffix)
                    .invalid(value.is_none()),
            )
            .on_down(current > 1, step(false))
            .on_up(current < number.max(), step(true));
        let total = u64::from(current) * u64::from(engines);
        let total = match number {
            ReviewNumber::Threads => format_count(total),
            ReviewNumber::Hash => engine::format_hash(total as i64),
        };
        h_flex()
            .gap(px(10.))
            .child(stepper)
            .when(engines > 1, |row| {
                row.child(
                    mono(ui::i18n::tf("database.review.in_all", &[&total]))
                        .text_as(12., T.muted)
                        .whitespace_nowrap(),
                )
            })
            .into_any_element()
    }

    /// The review dialog: engine, limit, side, which games, how many engines run at
    /// once, the threads and hash each one gets, and Start review.
    pub(super) fn render_review_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let available: Vec<(engine::EngineId, SharedString)> = self
            .model
            .read(cx)
            .config
            .engines
            .iter()
            .filter(|engine| engine.enabled && engine.use_review)
            .map(|engine| (engine.id, engine.name.clone().into()))
            .collect();
        let chosen_engine = available
            .iter()
            .find(|(id, _)| Some(*id) == self.review.engine)
            .or(available.first())
            .map(|(id, _)| *id);
        let engines = self.model.read(cx).config.review_engines.max(1);
        let max_engines = max_review_engines();
        let this = cx.entity();
        let set_engines = |next: u32| {
            this.listen(move |screen, _, cx| {
                screen
                    .model
                    .edit_config(cx, |config| config.review_engines = next);
                cx.notify();
            })
        };
        let (fewer, more) = (
            engines.saturating_sub(1).max(1),
            (engines + 1).min(max_engines),
        );
        let row = |label: &'static str, control: AnyElement| {
            h_flex()
                .gap(px(10.))
                .child(
                    div()
                        .col_w(130.)
                        .text_as(13., T.muted)
                        .child(ui::i18n::t(label)),
                )
                .child(div().flex_1().min_w_0().child(control))
        };
        let engine_control = match chosen_engine {
            Some(chosen) => choice("review-engine", available, chosen, cx, |screen, id| {
                screen.review.engine = Some(id)
            })
            .flex_wrap()
            .into_any_element(),
            None => div()
                .text_as(13., T.warn)
                .child(ui::i18n::t(
                    "database.review.choose_engine_batch_review_settings",
                ))
                .into_any_element(),
        };
        let limit_control = choice(
            "review-limit",
            ReviewLimit::ALL
                .iter()
                .enumerate()
                .map(|(index, limit)| (index, limit.display())),
            self.review.limit,
            cx,
            |screen, index| screen.review.limit = index,
        )
        .flex_wrap();
        let side_control = choice(
            "review-side",
            [
                "database.review.filtered_player",
                "common.white",
                "common.black",
                "database.review.both",
            ]
            .into_iter()
            .enumerate(),
            self.review.side,
            cx,
            |screen, index| screen.review.side = index,
        )
        .flex_wrap();
        let scope_control = choice(
            "review-scope",
            [
                (false, "database.review.filtered_games"),
                (true, "database.review.selected_game"),
            ],
            self.review.selected_only,
            cx,
            |screen, selected_only| screen.review.selected_only = selected_only,
        );
        let parallel = ui::widgets::stepper("review-engines", engines.to_string())
            .value_width(28.)
            .on_down(fewer != engines, set_engines(fewer))
            .on_up(more != engines, set_engines(more));
        let body = dialogs::dialog_body()
            .child(row("common.engine", engine_control))
            .child(row(
                "database.review.limit",
                limit_control.into_any_element(),
            ))
            .child(row("database.review.side", side_control.into_any_element()))
            .child(row("common.games", scope_control.into_any_element()))
            .child(row(
                "database.review.engines_once",
                parallel.into_any_element(),
            ))
            .child(row(
                "database.review.threads",
                self.review_number(ReviewNumber::Threads, engines, cx),
            ))
            .child(row(
                "database.review.hash",
                self.review_number(ReviewNumber::Hash, engines, cx),
            ));
        let start = btn("start-review", "database.review.start")
            .primary()
            .disabled(chosen_engine.is_none())
            .on_click(this.listen(|screen, window, cx| {
                // Keep what is typed even when Start is pressed without leaving the field.
                screen.save_review_number(ReviewNumber::Threads, window, cx);
                screen.save_review_number(ReviewNumber::Hash, window, cx);
                screen.close_dialog(cx);
                screen.start_review(cx);
            }))
            .into_any_element();
        dialogs::dialog(
            "review-dialog",
            "database.review.batch_review",
            560.,
            v_flex()
                .child(body)
                .child(dialogs::dialog_footer("review-cancel", cx, [start])),
            this,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_parse_and_step_within_bounds() {
        assert_eq!(parse_number(" 1,024 "), Some(1024));
        assert_eq!(parse_number("0"), None);
        assert_eq!(parse_number("abc"), None);
        assert_eq!(ReviewNumber::Hash.step(16, true), 32);
        assert_eq!(ReviewNumber::Hash.step(1, false), 1);
        assert_eq!(ReviewNumber::Hash.step(MAX_HASH_MB, true), MAX_HASH_MB);
        assert_eq!(ReviewNumber::Threads.step(1, false), 1);
        assert_eq!(ReviewNumber::Threads.step(3, true), 4);
    }
}
