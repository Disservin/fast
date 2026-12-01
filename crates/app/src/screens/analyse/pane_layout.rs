//! Moving the Analyse panels: a grip in each panel's header drags it left of the board,
//! under it or beside it, above another panel or to the end of a place.

use gpui::{AnyElement, App, KeyDownEvent};

use super::*;
use crate::config::{AnalyseLayout, AnalysePane, PaneZone};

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
    /// Above this panel, wherever it is.
    Before(AnalysePane),
    /// Below this panel.
    After(AnalysePane),
    /// At the end of a place.
    End(PaneZone),
}

/// The saved layout with every panel exactly once: repeats are dropped, and a panel
/// missing from it goes back to where it starts out.
pub(super) fn normalized(layout: &AnalyseLayout) -> AnalyseLayout {
    let mut out = AnalyseLayout {
        left: Vec::new(),
        below: Vec::new(),
        right: Vec::new(),
    };
    let mut seen: Vec<AnalysePane> = Vec::new();
    for zone in PaneZone::ALL {
        for pane in layout.zone(zone) {
            if !seen.contains(pane) {
                seen.push(*pane);
                out.zone_mut(zone).push(*pane);
            }
        }
    }
    for pane in AnalysePane::ALL {
        if !seen.contains(&pane) {
            out.zone_mut(pane.home()).push(pane);
        }
    }
    out
}

/// The place a panel is in and its position there.
fn find(layout: &AnalyseLayout, pane: AnalysePane) -> Option<(PaneZone, usize)> {
    PaneZone::ALL.into_iter().find_map(|zone| {
        let index = layout.zone(zone).iter().position(|known| *known == pane)?;
        Some((zone, index))
    })
}

/// The layout after dropping `pane` on `target`.
pub(super) fn moved(
    layout: &AnalyseLayout,
    pane: AnalysePane,
    target: PaneTarget,
) -> AnalyseLayout {
    let mut layout = normalized(layout);
    if target == PaneTarget::Before(pane) || target == PaneTarget::After(pane) {
        return layout;
    }
    if let Some((zone, index)) = find(&layout, pane) {
        layout.zone_mut(zone).remove(index);
    }
    match target {
        PaneTarget::Before(other) => {
            if let Some((zone, index)) = find(&layout, other) {
                layout.zone_mut(zone).insert(index, pane);
            }
        }
        PaneTarget::After(other) => {
            if let Some((zone, index)) = find(&layout, other) {
                layout.zone_mut(zone).insert(index + 1, pane);
            }
        }
        PaneTarget::End(zone) => layout.zone_mut(zone).push(pane),
    }
    layout
}

/// The layout after moving `pane` one place up or down with the keyboard. Past the
/// top or bottom of a place it goes to the end of the place before (left, under the
/// board, beside it) or the start of the one after.
pub(super) fn stepped(layout: &AnalyseLayout, pane: AnalysePane, up: bool) -> AnalyseLayout {
    let mut layout = normalized(layout);
    let Some((zone, index)) = find(&layout, pane) else {
        return layout;
    };
    let order = PaneZone::ALL
        .iter()
        .position(|known| *known == zone)
        .unwrap_or(0);
    let len = layout.zone(zone).len();
    if up && index > 0 {
        layout.zone_mut(zone).swap(index, index - 1);
    } else if up && order > 0 {
        layout.zone_mut(zone).remove(index);
        layout.zone_mut(PaneZone::ALL[order - 1]).push(pane);
    } else if !up && index + 1 < len {
        layout.zone_mut(zone).swap(index, index + 1);
    } else if !up && order + 1 < PaneZone::ALL.len() {
        layout.zone_mut(zone).remove(index);
        layout.zone_mut(PaneZone::ALL[order + 1]).insert(0, pane);
    }
    layout
}

impl AnalyseScreen {
    /// Saves a new panel layout and redraws.
    fn set_layout(&mut self, layout: AnalyseLayout, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| {
            model.config.analyse_layout = layout;
            model.schedule_config_save(cx);
        });
        cx.notify();
    }

    /// Puts a dropped panel in its new place.
    fn drop_pane(&mut self, pane: AnalysePane, target: PaneTarget, cx: &mut Context<Self>) {
        self.dragging_pane = None;
        let layout = moved(&self.model.read(cx).config.analyse_layout, pane, target);
        self.set_layout(layout, cx);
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
                "analyse.pane_layout.move_panel",
                &[ui::i18n::t(pane.name())],
            ))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(ui::i18n::t(
                    "analyse.pane_layout.drag_move_panel_press_up",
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
                    let layout = stepped(&screen.model.read(cx).config.analyse_layout, pane, up);
                    screen.set_layout(layout, cx);
                });
            })
            .child(ui::widgets::icon(
                "icons/grip-vertical.svg",
                px(14.),
                T.faint,
            ))
            .into_any_element()
    }

    /// A panel in its place. While another panel is dragged, a cover over it takes the
    /// drop: its top half puts the dragged panel above this one, its bottom half below.
    /// With `fill` it takes the height left in its column, as the moves do left of the
    /// board.
    pub(super) fn pane_slot(
        &self,
        pane: AnalysePane,
        child: AnyElement,
        fill: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dragging = self.pane_drag(cx);
        let cover = dragging.filter(|dragged| *dragged != pane).map(|_| {
            let half = |target: PaneTarget, top: bool| {
                div()
                    .id(if top {
                        ("pane-drop-above", pane as usize)
                    } else {
                        ("pane-drop-below", pane as usize)
                    })
                    .flex_1()
                    .drag_over::<DragPane>(move |style, _, _, _| {
                        let style = style.bg(gpui::rgba((T.accent << 8) | 0x2e));
                        if top {
                            style.border_t_4().border_color(rgb(T.accent))
                        } else {
                            style.border_b_4().border_color(rgb(T.accent))
                        }
                    })
                    .on_drop(cx.listener(move |screen, drag: &DragPane, _, cx| {
                        screen.drop_pane(drag.0, target, cx)
                    }))
            };
            v_flex()
                .absolute()
                .inset_0()
                .child(half(PaneTarget::Before(pane), true))
                .child(half(PaneTarget::After(pane), false))
        });
        div()
            .id(("pane-slot", pane as usize))
            .relative()
            .when(fill, |slot| slot.flex_1().min_h_0().flex().flex_col())
            .when(!fill, |slot| slot.flex_none())
            // The panel being moved fades, so it is clear which one it is.
            .when(dragging == Some(pane), |slot| slot.opacity(0.4))
            .child(child)
            .children(cover)
            .into_any_element()
    }

    /// While a panel is dragged: a place at the end of `zone` to drop it in. With
    /// `fill` it takes all the height its column has.
    pub(super) fn pane_drop_area(
        &self,
        zone: PaneZone,
        fill: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.pane_drag(cx)?;
        let label = match zone {
            PaneZone::Left => "analyse.pane_layout.drop_here_move_panel_left",
            PaneZone::Below => "analyse.pane_layout.drop_here_move_panel_under",
            PaneZone::Right => "analyse.pane_layout.drop_here_move_panel_beside",
        };
        Some(
            div()
                .id(("pane-drop", zone as usize))
                .flex_none()
                .min_h(px(96.))
                .when(fill, |area| area.flex_1())
                .p(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .text_center()
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(T.border_strong))
                .text_as(13., T.muted)
                .drag_over::<DragPane>(|style, _, _, _| {
                    style
                        .border_2()
                        .border_color(rgb(T.accent))
                        .bg(gpui::rgba((T.accent << 8) | 0x2e))
                        .text_color(rgb(T.fg))
                })
                .on_drop(cx.listener(move |screen, drag: &DragPane, _, cx| {
                    screen.drop_pane(drag.0, PaneTarget::End(zone), cx)
                }))
                .child(ui::i18n::t(label))
                .into_any_element(),
        )
    }
}

impl AnalyseScreen {
    /// One panel as it looks in `zone`. The game review is bare under the board and a
    /// panel elsewhere; the moves fill the column left of the board and have a fixed
    /// height elsewhere. A closed Log has nothing to show.
    fn render_pane(
        &mut self,
        pane: AnalysePane,
        zone: PaneZone,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        Some(match (pane, zone) {
            (AnalysePane::Engines, _) => self.render_engines(cx),
            (AnalysePane::Explorer, _) => self.render_explorer(cx),
            (AnalysePane::Log, _) => {
                if !self.log_panel_open {
                    return None;
                }
                self.render_log_panel(cx).into_any_element()
            }
            (AnalysePane::Note, _) => self.render_position_note(cx).into_any_element(),
            (AnalysePane::Review, PaneZone::Below) => self.render_review(cx),
            (AnalysePane::Review, _) => panel()
                .rounded_none()
                .flex_none()
                .px(px(16.))
                .pb(px(12.))
                .child(self.render_review(cx))
                .into_any_element(),
            (AnalysePane::Moves, PaneZone::Left) => v_flex()
                .size_full()
                .child(self.render_scoresheet(cx))
                .into_any_element(),
            (AnalysePane::Moves, _) => div()
                .flex_none()
                .h(px(MOVES_BESIDE_H))
                .flex()
                .flex_col()
                .border_1()
                .border_color(rgb(T.border))
                .overflow_hidden()
                .child(self.render_scoresheet(cx))
                .into_any_element(),
        })
    }

    /// The panels in one place, top to bottom, and while a panel is dragged a place to
    /// drop it at the end.
    pub(super) fn render_zone(
        &mut self,
        zone: PaneZone,
        panes: &[AnalysePane],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut column = v_flex().w_full().gap(px(8.));
        for &pane in panes {
            if let Some(element) = self.render_pane(pane, zone, cx) {
                column = column.child(self.pane_slot(pane, element, false, cx));
            }
        }
        column.children(self.pane_drop_area(zone, false, cx))
    }

    /// What goes in the column left of the board: the moves fill its height, other
    /// panels stack above and below them, and without the moves the column scrolls.
    /// Empty, it only appears while a panel is dragged, to take it.
    pub(super) fn render_left_column(
        &mut self,
        panes: &[AnalysePane],
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if panes.is_empty() {
            // An empty column is all drop area.
            let area = self.pane_drop_area(PaneZone::Left, true, cx)?;
            return Some(
                v_flex()
                    .size_full()
                    .p(px(8.))
                    .child(area)
                    .into_any_element(),
            );
        }
        if collapsed {
            return Some(self.render_scoresheet_rail(cx).into_any_element());
        }
        if !panes.contains(&AnalysePane::Moves) {
            return Some(
                div()
                    .id("left-column")
                    .size_full()
                    .overflow_y_scroll()
                    .p(px(8.))
                    .child(self.render_zone(PaneZone::Left, panes, cx))
                    .into_any_element(),
            );
        }
        let mut column = v_flex()
            .size_full()
            .when(panes.len() > 1, |column| column.gap(px(8.)));
        for &pane in panes {
            if let Some(element) = self.render_pane(pane, PaneZone::Left, cx) {
                let fill = pane == AnalysePane::Moves;
                column = column.child(self.pane_slot(pane, element, fill, cx));
            }
        }
        Some(
            column
                .children(self.pane_drop_area(PaneZone::Left, false, cx))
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

    fn layout(left: &[AnalysePane], below: &[AnalysePane], right: &[AnalysePane]) -> AnalyseLayout {
        AnalyseLayout {
            left: left.to_vec(),
            below: below.to_vec(),
            right: right.to_vec(),
        }
    }

    #[test]
    fn missing_or_repeated_panels_go_back_home() {
        let fixed = normalized(&layout(&[Note, Note], &[], &[Engines]));
        assert_eq!(
            fixed,
            layout(&[Note, Moves], &[Review], &[Engines, Explorer, Log])
        );
    }

    #[test]
    fn dropping_moves_a_panel_above_another_or_to_the_end_of_a_place() {
        let start = AnalyseLayout::default();
        assert_eq!(
            moved(&start, Note, PaneTarget::Before(Moves)),
            layout(&[Note, Moves], &[Review], &[Engines, Explorer, Log])
        );
        assert_eq!(
            moved(&start, Engines, PaneTarget::End(PaneZone::Below)),
            layout(&[Moves], &[Review, Engines], &[Explorer, Log, Note])
        );
        assert_eq!(
            moved(&start, Moves, PaneTarget::Before(Explorer)),
            layout(&[], &[Review], &[Engines, Moves, Explorer, Log, Note])
        );
        assert_eq!(moved(&start, Note, PaneTarget::Before(Note)), start);
        assert_eq!(
            moved(&start, Engines, PaneTarget::After(Explorer)),
            layout(&[Moves], &[Review], &[Explorer, Engines, Log, Note])
        );
        assert_eq!(
            moved(&start, Review, PaneTarget::After(Moves)),
            layout(&[Moves, Review], &[], &[Engines, Explorer, Log, Note])
        );
    }

    #[test]
    fn arrows_move_within_a_place_and_on_to_the_next() {
        let start = AnalyseLayout::default();
        assert_eq!(
            stepped(&start, Explorer, true),
            layout(&[Moves], &[Review], &[Explorer, Engines, Log, Note])
        );
        assert_eq!(
            stepped(&start, Engines, true),
            layout(&[Moves], &[Review, Engines], &[Explorer, Log, Note])
        );
        assert_eq!(
            stepped(&start, Moves, false),
            layout(&[], &[Moves, Review], &[Engines, Explorer, Log, Note])
        );
        assert_eq!(stepped(&start, Moves, true), start);
        assert_eq!(stepped(&start, Note, false), start);
    }
}
