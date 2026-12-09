//! What the board column says when there is no puzzle to show: the next step that would
//! give the user one, from what they already have.

use super::*;

/// Why there is no puzzle, which picks the heading and the advice under it.
enum Empty {
    /// No Lichess puzzles: download them, or use the puzzles from games.
    NoLichess,
    /// Lichess puzzles, but none match the filters.
    LichessFiltered,
    /// No puzzle sets yet.
    NoSets,
    /// Sets, but no puzzles in any of them.
    NoSetPuzzles,
    /// Every puzzle from games was tried (in the chosen database).
    AllTried,
    /// Nothing from games is due again yet.
    NothingDue,
}

impl PuzzlesScreen {
    /// Why there is no puzzle for the chosen source and filters.
    fn empty(&self) -> Empty {
        match self.source {
            Source::Lichess if self.counts.lichess == 0 => Empty::NoLichess,
            Source::Lichess => Empty::LichessFiltered,
            _ if self.sets.is_empty() => Empty::NoSets,
            _ if self.counts.games == 0 => Empty::NoSetPuzzles,
            Source::Games => Empty::AllTried,
            Source::MissedAgain => Empty::NothingDue,
        }
    }

    /// The heading over an empty board column.
    pub(super) fn empty_heading(&self) -> &'static str {
        match self.empty() {
            Empty::NoLichess => "puzzles.advice.no_lichess_title",
            Empty::LichessFiltered => "puzzles.no_puzzles_match",
            Empty::NoSets => "puzzles.advice.no_sets_title",
            Empty::NoSetPuzzles => "puzzles.advice.empty_sets_title",
            Empty::AllTried => "puzzles.advice.all_tried_title",
            Empty::NothingDue => "puzzles.advice.nothing_due_title",
        }
    }

    /// The next steps that would give the user a puzzle, one per line.
    pub(super) fn empty_advice(&self, cx: &Context<Self>) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let t = |key: &str| ui::i18n::t(key).to_owned();
        let downloading = self.job.is_some();
        let other_lichess = || {
            (self.counts.lichess > 0).then(|| {
                ui::i18n::tf(
                    "puzzles.advice.switch_to_lichess",
                    &[&self.counts.lichess.to_string()],
                )
            })
        };
        match self.empty() {
            Empty::NoLichess => {
                lines.push(t(if downloading {
                    "puzzles.advice.wait_for_download"
                } else {
                    "puzzles.advice.download"
                }));
                if self.counts.games > 0 {
                    lines.push(ui::i18n::tf(
                        "puzzles.advice.switch_to_games",
                        &[&self.counts.games.to_string()],
                    ));
                } else if self.sets.is_empty() {
                    lines.push(t("puzzles.advice.make_from_database"));
                }
            }
            Empty::LichessFiltered => {
                let opening = !self.opening.read(cx).value().trim().is_empty();
                lines.push(t(match (self.themes.is_empty(), opening) {
                    (false, true) => "puzzles.advice.clear_themes_and_opening",
                    (false, false) => "puzzles.advice.fewer_themes",
                    (true, true) => "puzzles.advice.clear_opening",
                    (true, false) => "puzzles.advice.widen_range",
                }));
            }
            Empty::NoSets => {
                lines.push(t("puzzles.advice.review_first"));
                lines.push(t("puzzles.advice.make_from_database"));
                lines.extend(other_lichess());
            }
            Empty::NoSetPuzzles => {
                lines.push(t("puzzles.advice.review_more"));
                lines.extend(other_lichess());
            }
            Empty::AllTried => {
                if self.games_database.is_some() {
                    lines.push(t("puzzles.advice.all_databases"));
                }
                if self.counts.due > 0 {
                    lines.push(ui::i18n::tf(
                        "puzzles.advice.switch_to_missed",
                        &[&self.counts.due.to_string()],
                    ));
                }
                lines.push(t("puzzles.advice.review_more"));
                lines.extend(other_lichess());
            }
            Empty::NothingDue => {
                if self.games_database.is_some() && self.counts.due > 0 {
                    lines.push(t("puzzles.advice.all_databases"));
                }
                lines.push(t("puzzles.advice.come_back"));
                lines.push(t("puzzles.advice.try_games"));
                lines.extend(other_lichess());
            }
        }
        lines
    }
}
