//! The filter column's state: the fields as typed, the `Filter` they make, saved
//! searches, the reference position and player name suggestions.

use super::*;

/// Colour choices, in the order of `SIDES`.
const COLOURS: [&str; 3] = ["database.any", "common.white", "common.black"];
const SIDES: [SideFilter; 3] = [SideFilter::Any, SideFilter::White, SideFilter::Black];
/// Result choices with a player set, and without one, in the order of `RESULTS`.
const PLAYER_RESULTS: [&str; 4] = [
    "database.any",
    "database.win",
    "common.draw",
    "database.loss",
];
const BOARD_RESULTS: [&str; 4] = ["database.any", "1–0", "½–½", "0–1"];
const RESULTS: [Option<ResultFilter>; 4] = [
    None,
    Some(ResultFilter::Win),
    Some(ResultFilter::Draw),
    Some(ResultFilter::Loss),
];
/// Time control choices, in the order of `TIME_CLASSES`.
const TIME_CONTROLS: [&str; 5] = [
    "database.any",
    "database.filters.rapid_classical",
    "database.filters.classical",
    "database.filters.rapid",
    "database.filters.blitz",
];
const TIME_CLASSES: [&[TimeClass]; 5] = [
    &[],
    &[TimeClass::Rapid, TimeClass::Classical],
    &[TimeClass::Classical],
    &[TimeClass::Rapid],
    &[TimeClass::Blitz],
];
/// How long typing must pause before the filter runs.
const FILTER_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

/// Splits "B90–B99" into its bounds.
pub(super) fn parse_eco(text: &str) -> (String, String) {
    let text = text.trim().to_uppercase();
    match text.split_once(['–', '-']) {
        Some((low, high)) => (low.trim().to_owned(), high.trim().to_owned()),
        None => (text.clone(), text),
    }
}

/// A whole number typed in a field, or `None` when it is empty or unreadable.
pub(super) fn number(input: &Entity<InputState>, cx: &gpui::App) -> Option<i64> {
    input.read(cx).value().trim().parse().ok()
}

/// A dropdown of `items`, translated, with `selected` chosen.
fn translated_select(
    items: &[&str],
    selected: usize,
    window: &mut Window,
    cx: &mut gpui::App,
) -> TextSelect {
    new_select(
        items
            .iter()
            .map(|text| SharedString::from(ui::i18n::t(text)))
            .collect(),
        selected,
        window,
        cx,
    )
}

/// Player names from the shown database that match what is typed in Player.
#[derive(Default)]
pub(super) struct Suggestions {
    /// Each name with its game count.
    pub names: Vec<(String, u64)>,
    /// The one chosen with the arrow keys.
    pub highlight: Option<usize>,
    /// The name just picked, so filling it in does not suggest it again.
    picked: Option<String>,
    task: Option<Task<()>>,
}

/// Every field of the filter column.
pub(super) struct FilterForm {
    pub player: Entity<InputState>,
    pub colour: TextSelect,
    pub result: TextSelect,
    /// Whether the result choices are worded for a player.
    result_for_player: bool,
    pub date_from: Entity<InputState>,
    pub date_to: Entity<InputState>,
    pub event: Entity<InputState>,
    pub min_rating: Entity<InputState>,
    pub max_rating: Entity<InputState>,
    pub min_moves: Entity<InputState>,
    pub max_moves: Entity<InputState>,
    pub eco: Entity<InputState>,
    pub opp_rating: Entity<InputState>,
    pub time_control: TextSelect,
    pub only_annotated: bool,
    pub only_left_rep: bool,
    /// The FEN of the position the Position filters compare games with.
    pub position: Entity<InputState>,
    /// The position's name, such as an opening, while the FEN is the one it was given
    /// with: `(fen, name)`.
    pub position_name: Option<(String, String)>,
    /// Games that reach the position.
    pub reach: bool,
    pub same_pawns: bool,
    pub same_material: bool,
    /// Whether "More filters" is unfolded.
    pub more_open: bool,
    /// The name field shown while saving the current search.
    pub saving: Option<(Entity<InputState>, Subscription)>,
    pub suggestions: Suggestions,
    schedule: Option<Task<()>>,
}

impl FilterForm {
    /// Empty fields, or in demo mode a search for the user's Najdorf games.
    pub(super) fn new(
        model: &Entity<AppModel>,
        window: &mut Window,
        cx: &mut Context<DatabaseScreen>,
    ) -> Self {
        let demo = model.read(cx).demo;
        let me = model.read(cx).config.player_name.clone();
        let when_demo = |text: &'static str| if demo { text } else { "" };
        let (position_fen, position_name) = if demo {
            let tree = chess_core::sample::najdorf();
            let fen = GameTree::fen_of(&tree.node(tree.mainline()[10]).pos);
            (
                fen.clone(),
                Some((fen, "Najdorf, English Attack".to_owned())),
            )
        } else {
            (String::new(), None)
        };
        Self {
            player: new_input(
                if demo { me.as_str() } else { "" },
                "database.filters.any_player",
                window,
                cx,
            ),
            colour: translated_select(&COLOURS, usize::from(demo), window, cx),
            result: translated_select(&BOARD_RESULTS, 0, window, cx),
            result_for_player: false,
            date_from: new_input("", "database.from", window, cx),
            date_to: new_input("", "database.to", window, cx),
            event: new_input("", "database.event_site", window, cx),
            min_rating: new_input("", "database.min", window, cx),
            max_rating: new_input("", "common.max", window, cx),
            min_moves: new_input("", "database.min", window, cx),
            max_moves: new_input("", "common.max", window, cx),
            eco: new_input(when_demo("B90–B99"), "A00–E99", window, cx),
            opp_rating: new_input(when_demo("1900"), "database.any", window, cx),
            time_control: translated_select(&TIME_CONTROLS, usize::from(demo), window, cx),
            only_annotated: false,
            only_left_rep: false,
            position: new_input(position_fen, "database.reference_fen", window, cx),
            position_name,
            reach: demo,
            same_pawns: false,
            same_material: false,
            more_open: false,
            saving: None,
            suggestions: Suggestions::default(),
            schedule: None,
        }
    }

    /// The text fields, in order, for clearing and for following changes.
    fn text_fields(&self) -> [&Entity<InputState>; 10] {
        [
            &self.player,
            &self.eco,
            &self.opp_rating,
            &self.date_from,
            &self.date_to,
            &self.event,
            &self.min_rating,
            &self.max_rating,
            &self.min_moves,
            &self.max_moves,
        ]
    }

    fn text(input: &Entity<InputState>, cx: &gpui::App) -> String {
        input.read(cx).value().trim().to_owned()
    }

    fn row(select: &TextSelect, cx: &gpui::App) -> usize {
        select
            .read(cx)
            .selected_index(cx)
            .map_or(0, |index| index.row)
    }

    /// The position the Position filters compare with, when the FEN is valid.
    pub(super) fn reference(&self, cx: &gpui::App) -> Option<Chess> {
        let fen = Self::text(&self.position, cx);
        let tree = GameTree::from_fen(&fen).ok()?;
        Some(tree.node(GameTree::ROOT).pos.clone())
    }

    /// The position's name for the summary: its opening when it came with one,
    /// otherwise "position".
    pub(super) fn position_label(&self, cx: &gpui::App) -> String {
        let fen = Self::text(&self.position, cx);
        match &self.position_name {
            Some((named, name)) if *named == fen => name.clone(),
            _ => ui::i18n::t("database.filters.the_position").to_owned(),
        }
    }

    /// Whether any Position filter is ticked with a valid position.
    pub(super) fn position_set(&self, cx: &gpui::App) -> bool {
        (self.reach || self.same_pawns || self.same_material) && self.reference(cx).is_some()
    }

    /// The fields as a `Filter`. Typing any of the user's names finds the games under
    /// all of them.
    pub(super) fn build(&self, my_names: Vec<String>, sort: Sort, cx: &gpui::App) -> Filter {
        let (eco_min, eco_max) = parse_eco(&Self::text(&self.eco, cx));
        let player = self.player.read(cx).value().to_string();
        let player_aliases = if my_names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(player.trim()))
        {
            my_names
        } else {
            Vec::new()
        };
        let reference = self.reference(cx);
        let pattern = reference.as_ref().map(chess_core::PositionPattern::of);
        Filter {
            pawn_structure: pattern
                .filter(|_| self.same_pawns)
                .map(|pattern| pattern.pawn_hash),
            material: pattern
                .filter(|_| self.same_material)
                .map(|pattern| pattern.material),
            position: reference.as_ref().filter(|_| self.reach).map(position_hash),
            player,
            player_aliases,
            side: SIDES[Self::row(&self.colour, cx).min(SIDES.len() - 1)],
            eco_min,
            eco_max,
            min_opponent_rating: Self::text(&self.opp_rating, cx).parse().ok(),
            time_classes: TIME_CLASSES
                [Self::row(&self.time_control, cx).min(TIME_CLASSES.len() - 1)]
            .to_vec(),
            only_left_repertoire: self.only_left_rep,
            only_annotated: self.only_annotated,
            date_from: date_bound(&Self::text(&self.date_from, cx), false),
            date_to: date_bound(&Self::text(&self.date_to, cx), true),
            event: Self::text(&self.event, cx),
            result: RESULTS[Self::row(&self.result, cx).min(RESULTS.len() - 1)],
            min_rating: number(&self.min_rating, cx),
            max_rating: number(&self.max_rating, cx),
            min_moves: number(&self.min_moves, cx),
            max_moves: number(&self.max_moves, cx),
            sort,
        }
    }

    /// The fields under "More filters" that are set, for its badge.
    pub(super) fn hidden_set(&self, cx: &gpui::App) -> usize {
        let typed = |input: &Entity<InputState>| !Self::text(input, cx).is_empty();
        [
            typed(&self.eco),
            Self::row(&self.time_control, cx) != 0,
            typed(&self.opp_rating),
            typed(&self.min_rating) || typed(&self.max_rating),
            typed(&self.min_moves) || typed(&self.max_moves),
            typed(&self.event),
            self.only_annotated,
            self.only_left_rep,
        ]
        .into_iter()
        .filter(|set| *set)
        .count()
    }

    /// How many filter groups are set, including folded ones.
    pub(super) fn set_count(&self, cx: &gpui::App) -> usize {
        let typed = |input: &Entity<InputState>| !Self::text(input, cx).is_empty();
        self.hidden_set(cx)
            + [
                typed(&self.player),
                typed(&self.date_from) || typed(&self.date_to),
                Self::row(&self.colour, cx) != 0,
                Self::row(&self.result, cx) != 0,
                self.position_set(cx),
            ]
            .into_iter()
            .filter(|set| *set)
            .count()
    }

    /// The fields under a name, for the saved searches list.
    pub(super) fn saved(&self, name: String, cx: &gpui::App) -> crate::config::SavedFilter {
        let text = |input: &Entity<InputState>| Self::text(input, cx);
        crate::config::SavedFilter {
            name,
            player: text(&self.player),
            colour: Self::row(&self.colour, cx),
            result: Self::row(&self.result, cx),
            date_from: text(&self.date_from),
            date_to: text(&self.date_to),
            eco: text(&self.eco),
            time_control: Self::row(&self.time_control, cx),
            opponent_rating: text(&self.opp_rating),
            min_rating: text(&self.min_rating),
            max_rating: text(&self.max_rating),
            min_moves: text(&self.min_moves),
            max_moves: text(&self.max_moves),
            event: text(&self.event),
            only_annotated: self.only_annotated,
            pattern_fen: text(&self.position),
            reach_position: self.reach,
            pattern_pawns: self.same_pawns,
            pattern_material: self.same_material,
            only_left_repertoire: self.only_left_rep,
        }
    }

    /// Empties every field and option.
    pub(super) fn clear(&mut self, window: &mut Window, cx: &mut gpui::App) {
        for input in self.text_fields() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.position
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.position_name = None;
        for select in [&self.colour, &self.time_control, &self.result] {
            select.update(cx, |select, cx| {
                select.set_selected_index(Some(gpui_component::IndexPath::new(0)), window, cx)
            });
        }
        self.only_annotated = false;
        self.only_left_rep = false;
        self.reach = false;
        self.same_pawns = false;
        self.same_material = false;
        self.suggestions.picked = Some(String::new());
    }

    /// Fills the fields from a saved search, after emptying them.
    fn load(
        &mut self,
        saved: &crate::config::SavedFilter,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.clear(window, cx);
        for (input, value) in [
            (&self.player, &saved.player),
            (&self.date_from, &saved.date_from),
            (&self.date_to, &saved.date_to),
            (&self.eco, &saved.eco),
            (&self.opp_rating, &saved.opponent_rating),
            (&self.min_rating, &saved.min_rating),
            (&self.max_rating, &saved.max_rating),
            (&self.min_moves, &saved.min_moves),
            (&self.max_moves, &saved.max_moves),
            (&self.event, &saved.event),
            (&self.position, &saved.pattern_fen),
        ] {
            let value = value.clone();
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.suggestions.picked = Some(saved.player.clone());
        for (select, row) in [
            (&self.colour, saved.colour),
            (&self.time_control, saved.time_control),
        ] {
            select.update(cx, |select, cx| {
                select.set_selected_index(Some(gpui_component::IndexPath::new(row)), window, cx)
            });
        }
        self.only_annotated = saved.only_annotated;
        self.reach = saved.reach_position;
        self.same_pawns = saved.pattern_pawns;
        self.same_material = saved.pattern_material;
        self.only_left_rep = saved.only_left_repertoire;
        self.more_open |= self.hidden_set(cx) > 0;
    }

    /// Whether player suggestions are showing.
    pub(super) fn suggestions_open(&self) -> bool {
        !self.suggestions.names.is_empty()
    }
}

impl DatabaseScreen {
    /// Re-runs the query as the filter fields change, and handles Enter and the player
    /// suggestions.
    pub(super) fn subscribe_filters(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        let mut subscriptions = vec![cx.subscribe_in(
            &self.filters.player,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.sync_result_labels(window, cx);
                    this.schedule_filter(cx);
                    this.suggest_players(cx);
                }
                InputEvent::PressEnter { .. } => match this.filters.suggestions.highlight {
                    Some(index) => this.pick_player(index, window, cx),
                    None => this.apply_filter(cx),
                },
                InputEvent::Blur => this.close_suggestions(cx),
                _ => {}
            },
        )];
        for input in self.filters.text_fields().into_iter().skip(1) {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this, _, event, _, cx| match event {
                    InputEvent::Change => this.schedule_filter(cx),
                    InputEvent::PressEnter { .. } => this.apply_filter(cx),
                    _ => {}
                },
            ));
        }
        subscriptions.push(cx.subscribe(
            &self.filters.position,
            |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule_filter(cx)
                }
            },
        ));
        for select in [
            &self.filters.colour,
            &self.filters.time_control,
            &self.filters.result,
        ] {
            subscriptions.push(cx.subscribe(select, |this, _, _: &SelectEvent<_>, cx| {
                this.schedule_filter(cx);
            }));
        }
        subscriptions
    }

    /// The filter as the fields say, in the table's current order.
    pub(super) fn build_filter(&self, cx: &gpui::App) -> Filter {
        let my_names = self.model.read(cx).config.my_names();
        self.filters.build(my_names, self.list.sort, cx)
    }

    /// A short description of `filter` for naming a saved search.
    pub(super) fn summary_for(&self, filter: &Filter, cx: &gpui::App) -> String {
        let t = |key: &str| ui::i18n::t(key).to_owned();
        let mut parts = Vec::new();
        if self.filters.position_set(cx) {
            parts.push(self.filters.position_label(cx));
        }
        if filter.pawn_structure.is_some() {
            parts.push(t("database.same_pawn_structure"));
        }
        if filter.material.is_some() {
            parts.push(t("database.same_material"));
        }
        if filter.position.is_none() && !filter.eco_min.is_empty() {
            parts.push(format!("ECO {}–{}", filter.eco_min, filter.eco_max));
        }
        let player = filter.player.trim();
        if !player.is_empty() {
            parts.push(player.to_owned());
        }
        match filter.side {
            SideFilter::White => parts.push(t("database.filters.as_white")),
            SideFilter::Black => parts.push(t("database.filters.as_black")),
            SideFilter::Any => {}
        }
        if let Some(result) = filter.result {
            parts.push(match (result, !player.is_empty()) {
                (ResultFilter::Win, true) => t("database.filters.won"),
                (ResultFilter::Loss, true) => t("database.filters.lost"),
                (ResultFilter::Draw, _) => t("database.filters.drawn"),
                (ResultFilter::Win, false) => "1–0".to_owned(),
                (ResultFilter::Loss, false) => "0–1".to_owned(),
            });
        }
        let typed = |input: &Entity<InputState>| FilterForm::text(input, cx);
        match (typed(&self.filters.date_from), typed(&self.filters.date_to)) {
            (from, to) if from.is_empty() && to.is_empty() => {}
            (from, to) if to.is_empty() => {
                parts.push(ui::i18n::tf("database.filters.from_date", &[&from]))
            }
            (from, to) if from.is_empty() => {
                parts.push(ui::i18n::tf("database.filters.until_date", &[&to]))
            }
            (from, to) => parts.push(format!("{from}–{to}")),
        }
        if !filter.event.is_empty() {
            parts.push(format!("“{}”", filter.event));
        }
        if filter.only_left_repertoire {
            parts.push(t("database.filters.left_repertoire"));
        }
        if filter.only_annotated {
            parts.push(t("database.filters.annotated"));
        }
        parts.join(", ")
    }

    /// Runs the filter once typing has paused for a moment. Each change restarts
    /// the wait, and the rows on screen stay until the new ones arrive.
    pub(super) fn schedule_filter(&mut self, cx: &mut Context<Self>) {
        self.filters.schedule = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FILTER_DELAY).await;
            let _ = this.update(cx, |this, cx| this.run_query(cx));
        }));
        cx.notify();
    }

    /// Runs the filter now.
    pub fn apply_filter(&mut self, cx: &mut Context<Self>) {
        self.filters.schedule = None;
        self.close_suggestions(cx);
        self.run_query(cx);
    }

    /// Words the Result choices for a player (Win, Draw, Loss) when one is typed, and
    /// as board results (1–0, ½–½, 0–1) otherwise, keeping the choice.
    pub(super) fn sync_result_labels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let for_player = !FilterForm::text(&self.filters.player, cx).is_empty();
        if for_player == self.filters.result_for_player {
            return;
        }
        self.filters.result_for_player = for_player;
        let labels = if for_player {
            PLAYER_RESULTS
        } else {
            BOARD_RESULTS
        };
        let items: Vec<SharedString> = labels
            .iter()
            .map(|text| SharedString::from(ui::i18n::t(text)))
            .collect();
        self.filters.result.update(cx, |select, cx| {
            let chosen = select.selected_index(cx);
            select.set_items(
                gpui_component::select::SearchableVec::new(items),
                window,
                cx,
            );
            select.set_selected_index(chosen, window, cx);
        });
    }

    /// Empties every filter field and shows all games.
    pub(super) fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filters.clear(window, cx);
        self.sync_result_labels(window, cx);
        self.apply_filter(cx);
    }

    /// Fills the filter fields from a saved search and shows its games.
    pub(super) fn apply_saved_search(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(saved) = self.model.read(cx).config.saved_filters.get(index).cloned() else {
            return;
        };
        self.filters.load(&saved, window, cx);
        // The result choices are worded for the player before the saved one is chosen.
        self.sync_result_labels(window, cx);
        self.filters.result.update(cx, |select, cx| {
            select.set_selected_index(
                Some(gpui_component::IndexPath::new(saved.result)),
                window,
                cx,
            )
        });
        self.apply_filter(cx);
    }

    /// Opens a field under the Filter heading to name the current search.
    pub(super) fn start_saving_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let summary = self.summary_for(&self.list.applied, cx);
        let input = new_input(summary, "database.filter.name_search", window, cx);
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscription =
            cx.subscribe_in(&input, window, |this, input, event, _, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let name = input.read(cx).value().trim().to_owned();
                    if !name.is_empty() {
                        let search = this.filters.saved(name, cx);
                        this.model.update(cx, |model, cx| {
                            model
                                .config
                                .saved_filters
                                .retain(|saved| saved.name != search.name);
                            model.config.saved_filters.push(search);
                            model.save_config(cx);
                        });
                    }
                    this.filters.saving = None;
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.filters.saving = None;
                    cx.notify();
                }
                _ => {}
            });
        self.filters.saving = Some((input, subscription));
        cx.notify();
    }

    /// Shows the games of a player, as when a name is chosen in the global search.
    pub fn search_player(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = query.to_owned();
        self.filters.suggestions.picked = Some(text.trim().to_owned());
        self.filters
            .player
            .update(cx, |player, cx| player.set_value(text, window, cx));
        self.apply_filter(cx);
    }

    /// Shows only the games in `path` that reach the position `fen`, named `name`.
    pub fn show_position(
        &mut self,
        path: PathBuf,
        fen: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.filters.clear(window, cx);
        self.set_position(fen, name, window, cx);
        self.filters.reach = true;
        self.sync_result_labels(window, cx);
        self.select_database(path, cx);
    }

    /// Takes the position on the Analyse board as the reference position, named after
    /// its opening, and looks for games reaching it unless a Position filter is ticked.
    pub(super) fn use_board_position(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let analyse = workspace.read(cx).analyse.read(cx);
        let node = analyse.tree.node(analyse.current);
        let path = analyse.tree.path_to(analyse.current);
        let name = classify(path.iter().map(|&id| analyse.tree.node(id).san.as_str()))
            .map(|opening| opening.name.to_owned())
            .unwrap_or_else(|| ui::i18n::t("database.filters.board_position").to_owned());
        let fen = GameTree::fen_of(&node.pos);
        self.set_position(fen, name, window, cx);
        if !(self.filters.reach || self.filters.same_pawns || self.filters.same_material) {
            self.filters.reach = true;
        }
        self.schedule_filter(cx);
    }

    /// Puts `fen` in the Position field under `name`.
    fn set_position(
        &mut self,
        fen: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.filters.position_name = Some((fen.clone(), name));
        self.filters
            .position
            .update(cx, |input, cx| input.set_value(fen, window, cx));
    }

    /// Looks up player names in the shown database that match what is typed in
    /// Player, replacing any lookup still running.
    pub(super) fn suggest_players(&mut self, cx: &mut Context<Self>) {
        let text = FilterForm::text(&self.filters.player, cx);
        let picked = self.filters.suggestions.picked.take();
        if text.is_empty() || picked.as_deref() == Some(text.as_str()) {
            return self.close_suggestions(cx);
        }
        let Some(path) = self.selected_db.clone() else {
            return;
        };
        self.filters.suggestions.task = Some(crate::event_reader::spawn_job(
            cx,
            move || Database::open(path).and_then(|db| db.player_names(&text, 8)),
            |this, names, cx| {
                this.filters.suggestions.names = names.unwrap_or_default();
                this.filters.suggestions.highlight = None;
                cx.notify();
            },
        ));
    }

    pub(super) fn close_suggestions(&mut self, cx: &mut Context<Self>) {
        let suggestions = &mut self.filters.suggestions;
        suggestions.task = None;
        if !suggestions.names.is_empty() {
            suggestions.names.clear();
            suggestions.highlight = None;
            cx.notify();
        }
    }

    /// Moves the highlighted suggestion up or down, wrapping at the ends.
    pub(super) fn step_suggestion(&mut self, down: bool, cx: &mut Context<Self>) {
        let suggestions = &mut self.filters.suggestions;
        let count = suggestions.names.len();
        if count == 0 {
            return;
        }
        suggestions.highlight = Some(match (suggestions.highlight, down) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(index), true) => (index + 1) % count,
            (Some(index), false) => (index + count - 1) % count,
        });
        cx.notify();
    }

    /// Fills Player with a suggested name and shows that player's games.
    pub(super) fn pick_player(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((name, _)) = self.filters.suggestions.names.get(index).cloned() else {
            return;
        };
        self.filters.suggestions.picked = Some(name.clone());
        self.filters
            .player
            .update(cx, |input, cx| input.set_value(name, window, cx));
        self.close_suggestions(cx);
        self.apply_filter(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eco_ranges() {
        assert_eq!(parse_eco("b90–b99"), ("B90".to_owned(), "B99".to_owned()));
        assert_eq!(parse_eco("C50"), ("C50".to_owned(), "C50".to_owned()));
        assert_eq!(parse_eco("  "), (String::new(), String::new()));
    }

    #[test]
    fn choice_lists_match_their_values() {
        assert_eq!(COLOURS.len(), SIDES.len());
        assert_eq!(PLAYER_RESULTS.len(), RESULTS.len());
        assert_eq!(BOARD_RESULTS.len(), RESULTS.len());
        assert_eq!(TIME_CONTROLS.len(), TIME_CLASSES.len());
    }
}
