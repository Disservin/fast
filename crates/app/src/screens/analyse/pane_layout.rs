//! Moving the Analyse panels: a grip in each panel's header drags it to another place
//! beside the board. The game review and the moves can also go back where they started:
//! under the board and left of it.

use gpui::{AnyElement, App, KeyDownEvent};

use super::*;
use crate::config::AnalysePane;

/// A panel being dragged by its grip.
#[derive(Clone)]
pub(super) struct DragPane(pub AnalysePane);

impl Render for DragPane {
    /// A small label with the panel's name that follows the pointer.
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(rgb(T.surface))
            .border_as(T.accent)
            .text_as(13., T.fg)
            .font_weight(FontWeight::MEDIUM)
            .child(ui::i18n::t(self.0.name()))
    }
}

/// Where a dragged panel lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaneTarget {
    /// Above this panel beside the board.
    Before(AnalysePane),
    /// At the bottom of the column beside the board.
    End,
    /// Back where the panel started: under the board for the game review, left of the
    /// board for the moves.
    Home,
}

/// The panels beside the board in order: the saved order without repeats, with any
/// panel missing from it added at the end. The game review is only there if saved.
pub(super) fn side_panes(saved: &[AnalysePane]) -> Vec<AnalysePane> {
    let mut panes: Vec<AnalysePane> = Vec::new();
    for pane in saved.iter().chain(&AnalysePane::SIDE) {
        if !panes.contains(pane) {
            panes.push(*pane);
        }
    }
    panes
}

/// Whether a panel starts somewhere other than beside the board, and can go back there.
pub(super) fn has_home(pane: AnalysePane) -> bool {
    matches!(pane, AnalysePane::Review | AnalysePane::Moves)
}

/// The order after dropping `pane` on `target`.
pub(super) fn moved(
    saved: &[AnalysePane],
    pane: AnalysePane,
    target: PaneTarget,
) -> Vec<AnalysePane> {
    let mut panes = side_panes(saved);
    if target == PaneTarget::Before(pane) {
        return panes;
    }
    if target == PaneTarget::Home && !has_home(pane) {
        return panes;
    }
    panes.retain(|known| *known != pane);
    match target {
        PaneTarget::Before(other) => {
            let index = panes
                .iter()
                .position(|known| *known == other)
                .unwrap_or(panes.len());
            panes.insert(index, pane);
        }
        PaneTarget::End => panes.push(pane),
        PaneTarget::Home => {}
    }
    panes
}

/// The order after moving `pane` one place up or down with the keyboard. The game
/// review and the moves go from their first place to the top of the column, and back.
pub(super) fn stepped(saved: &[AnalysePane], pane: AnalysePane, up: bool) -> Vec<AnalysePane> {
    let mut panes = side_panes(saved);
    let Some(index) = panes.iter().position(|known| *known == pane) else {
        panes.insert(0, pane);
        return panes;
    };
    if up && index == 0 {
        if has_home(pane) {
            panes.remove(0);
        }
    } else if up {
        panes.swap(index, index - 1);
    } else if index + 1 < panes.len() {
        panes.swap(index, index + 1);
    }
    panes
}

impl AnalyseScreen {
    /// Saves a new panel order and redraws.
    fn set_panes(&mut self, panes: Vec<AnalysePane>, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| {
            model.config.analyse_panes = panes;
            model.schedule_config_save(cx);
        });
        cx.notify();
    }

    /// Puts a dropped panel in its new place.
    fn drop_pane(&mut self, pane: AnalysePane, target: PaneTarget, cx: &mut Context<Self>) {
        self.dragging_pane = None;
        let panes = moved(&self.model.read(cx).config.analyse_panes, pane, target);
        self.set_panes(panes, cx);
    }

    /// Whether a panel is being dragged right now.
    pub(super) fn pane_drag(&self, cx: &App) -> Option<AnalysePane> {
        self.dragging_pane.filter(|_| cx.has_active_drag())
    }

    /// The handle at the left of a panel header: drag it to move the panel, or focus it
    /// and press the up and down arrows.
    pub(super) fn pane_grip(&self, pane: AnalysePane, cx: &mut Context<Self>) -> AnyElement {
        let screen = cx.entity().downgrade();
        let keys = cx.entity();
        div()
            .id(("pane-grip", pane as usize))
            .track_focus(&self.pane_focus[pane as usize])
            .flex_none()
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor(gpui::CursorStyle::OpenHand)
            .hover(|style| style.bg(rgb(T.hover)))
            .focus_visible(|style| style.border_2().border_color(rgb(T.accent)))
            .role(gpui::Role::Button)
            .aria_label(ui::i18n::tf(
                "Move the {} panel",
                &[ui::i18n::t(pane.name())],
            ))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(ui::i18n::t(
                    "Drag to move this panel, or press the up and down arrows",
                ))
                .build(window, cx)
            })
            .on_drag(DragPane(pane), move |drag, _, _, cx| {
                // Remembered so only a panel drag opens the drop areas.
                screen
                    .update(cx, |screen, cx| {
                        screen.dragging_pane = Some(drag.0);
                        cx.notify();
                    })
                    .ok();
                cx.new(|_| drag.clone())
            })
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                let up = match event.keystroke.key.as_str() {
                    "up" => true,
                    "down" => false,
                    _ => return,
                };
                cx.stop_propagation();
                keys.update(cx, |screen, cx| {
                    let panes = stepped(&screen.model.read(cx).config.analyse_panes, pane, up);
                    screen.set_panes(panes, cx);
                });
            })
            .child(ui::widgets::icon(
                "icons/grip-vertical.svg",
                px(14.),
                T.faint,
            ))
            .into_any_element()
    }

    /// A panel in the column beside the board that takes dropped panels above it.
    pub(super) fn pane_slot(
        &self,
        pane: AnalysePane,
        child: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(("pane-slot", pane as usize))
            .flex_none()
            .drag_over::<DragPane>(|style, _, _, _| style.border_t_2().border_color(rgb(T.accent)))
            .on_drop(cx.listener(move |screen, drag: &DragPane, _, cx| {
                screen.drop_pane(drag.0, PaneTarget::Before(pane), cx)
            }))
            .child(child)
            .into_any_element()
    }

    /// While a panel is dragged: a place at the bottom of the column beside the board,
    /// or the place the dragged panel started in.
    pub(super) fn pane_drop_area(
        &self,
        target: PaneTarget,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dragging = self.pane_drag(cx)?;
        let label = match (target, dragging) {
            (PaneTarget::Home, AnalysePane::Review) => {
                "Drop here to put the game review under the board"
            }
            (PaneTarget::Home, AnalysePane::Moves) => "Drop here to put the moves back",
            (PaneTarget::Home, _) => return None,
            _ => "Drop here to move the panel to the bottom",
        };
        Some(
            div()
                .id(match target {
                    PaneTarget::Home => "pane-drop-home",
                    _ => "pane-drop-end",
                })
                .flex_none()
                .h(px(56.))
                .mt(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(T.border_strong))
                .text_as(13., T.muted)
                .drag_over::<DragPane>(|style, _, _, _| {
                    style
                        .border_2()
                        .border_color(rgb(T.accent))
                        .bg(rgb(T.hover))
                })
                .on_drop(cx.listener(move |screen, drag: &DragPane, _, cx| {
                    screen.drop_pane(drag.0, target, cx)
                }))
                .child(ui::i18n::t(label))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AnalysePane::*;

    #[test]
    fn every_panel_has_a_grip_focus_slot() {
        for pane in [Engines, Explorer, Log, Note, Review, Moves] {
            assert!((pane as usize) < AnalysePane::COUNT);
        }
    }

    #[test]
    fn missing_panels_come_back_at_the_end() {
        assert_eq!(side_panes(&[Note, Engines]), [Note, Engines, Explorer, Log]);
        assert_eq!(
            side_panes(&[Review, Review]),
            [Review, Engines, Explorer, Log, Note]
        );
    }

    #[test]
    fn dropping_moves_a_panel_above_another_or_to_the_end() {
        let start = AnalysePane::SIDE;
        assert_eq!(
            moved(&start, Note, PaneTarget::Before(Engines)),
            [Note, Engines, Explorer, Log]
        );
        assert_eq!(
            moved(&start, Engines, PaneTarget::End),
            [Explorer, Log, Note, Engines]
        );
        assert_eq!(
            moved(&start, Review, PaneTarget::Before(Explorer)),
            [Engines, Review, Explorer, Log, Note]
        );
        // Only the game review can go under the board.
        assert_eq!(moved(&start, Note, PaneTarget::Home), start);
        assert_eq!(
            moved(&[Review, Engines], Review, PaneTarget::Home),
            [Engines, Explorer, Log, Note]
        );
        assert_eq!(
            moved(&start, Moves, PaneTarget::Before(Engines)),
            [Moves, Engines, Explorer, Log, Note]
        );
        assert_eq!(moved(&[Moves], Moves, PaneTarget::Home), start);
    }

    #[test]
    fn arrows_move_one_place_and_the_review_leaves_the_column_at_the_top() {
        let start = AnalysePane::SIDE;
        assert_eq!(
            stepped(&start, Explorer, true),
            [Explorer, Engines, Log, Note]
        );
        assert_eq!(stepped(&start, Note, false), start);
        assert_eq!(stepped(&start, Engines, true), start);
        assert_eq!(
            stepped(&start, Review, false),
            [Review, Engines, Explorer, Log, Note]
        );
        assert_eq!(stepped(&[Review], Review, true), start);
    }
}
