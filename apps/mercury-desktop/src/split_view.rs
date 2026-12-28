// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Split view and Glance preview state in the desktop shell.
//!
//! Backed by `mercury-panes`'s [`PaneTree<TabId>`], [`Axis`], [`Ratio`], [`Size`]
//! and [`Glance<TabId>`]. All pane geometry is computed through `mercury-panes`
//! so divider clamping, hit testing, and visual ordering stay exact.

#![allow(dead_code)] // wired incrementally by the desktop shell and main window

use std::cell::RefCell;

use mercury_panes::{Axis, Glance, PaneId, PaneTree, Ratio, Size};
use talaria_core::TabId;

/// Manages the active window's split-view pane tree, split ratio, focus, and Glance preview.
#[derive(Clone, Debug)]
pub(crate) struct SplitViewState {
    tree: Option<PaneTree<TabId>>,
    axis: Axis,
    preferred_ratio: Ratio,
    glance: Glance<TabId>,
}

impl Default for SplitViewState {
    fn default() -> Self {
        Self {
            tree: None,
            axis: Axis::Horizontal,
            preferred_ratio: Ratio::HALF,
            glance: Glance::new(),
        }
    }
}

impl SplitViewState {
    /// Whether split view is currently active (at least two panes).
    pub(crate) fn is_split(&self) -> bool {
        self.tree.as_ref().is_some_and(|tree| tree.len() >= 2)
    }

    /// Toggles split view: closes it when already open (returning `false`), or opens a two-pane
    /// split showing `primary_tab` and `secondary_tab` (returning `true`). Refuses splitting a
    /// tab with itself (`primary_tab == secondary_tab`) and returns `false`.
    pub(crate) fn toggle_split(&mut self, primary_tab: TabId, secondary_tab: TabId) -> bool {
        if self.is_split() {
            self.close_split();
            return false;
        }
        if primary_tab == secondary_tab {
            return false;
        }
        let mut tree = PaneTree::new(primary_tab);
        let primary_pane = tree.focused();
        if tree.split(primary_pane, self.axis, secondary_tab).is_err() {
            return false;
        }
        let _ = tree.set_ratio(primary_pane, self.axis, self.preferred_ratio);
        self.tree = Some(tree);
        true
    }

    /// Closes split view (and any Glance attached to it).
    pub(crate) fn close_split(&mut self) {
        self.tree = None;
        let _ = self.glance.close();
    }

    /// Sets the split divider ratio (0.0..=1.0), clamped by [`Ratio::from_fraction`] into
    /// `[0.15, 0.85]` (`NaN` becomes `0.5`).
    pub(crate) fn set_ratio(&mut self, ratio: f32) {
        let clamped = Ratio::from_fraction(ratio);
        self.preferred_ratio = clamped;
        if let Some(tree) = &mut self.tree {
            let first = tree.panes().next();
            if let Some(first) = first {
                let _ = tree.set_ratio(first, self.axis, clamped);
            }
        }
    }

    /// Returns the active split ratio as a fraction in `[0.15, 0.85]`.
    pub(crate) fn ratio(&self) -> f32 {
        if let Some(tree) = &self.tree
            && let Some(first) = tree.panes().next()
            && let Some(ratio) = tree.ratio(first, self.axis)
        {
            return ratio.fraction();
        }
        self.preferred_ratio.fraction()
    }

    /// Returns the current split axis (`Axis::Horizontal` is side by side; `Axis::Vertical` is
    /// top and bottom).
    pub(crate) fn axis(&self) -> Axis {
        self.axis
    }

    /// Changes the split axis. If a two-pane split is currently open, rebuilds it along the new
    /// axis while preserving both tabs, the ratio, and the focused tab.
    pub(crate) fn set_axis(&mut self, axis: Axis) {
        if self.axis == axis {
            return;
        }
        self.axis = axis;
        let Some(old) = self.tree.as_ref() else {
            return;
        };
        let contents: Vec<TabId> = old.contents().collect();
        if contents.len() < 2 {
            return;
        }
        let focused = old.focused_content();
        let mut rebuilt = PaneTree::new(contents[0]);
        let first_pane = rebuilt.focused();
        if rebuilt.split(first_pane, axis, contents[1]).is_ok() {
            let _ = rebuilt.set_ratio(first_pane, axis, self.preferred_ratio);
            if let Some(focused_tab) = focused
                && let Some(pane) = rebuilt.pane_of(focused_tab)
            {
                rebuilt.focus(pane);
            }
            self.tree = Some(rebuilt);
        }
    }

    /// Swaps the contents of the primary and secondary panes, keeping focus on the focused tab.
    pub(crate) fn swap_panes(&mut self) {
        let Some(tree) = &mut self.tree else {
            return;
        };
        let panes: Vec<PaneId> = tree.panes().collect();
        if panes.len() >= 2 {
            let _ = tree.swap(panes[0], panes[1]);
        }
    }

    /// Moves keyboard focus to the secondary pane (`secondary == true`) or the primary pane
    /// (`secondary == false`).
    pub(crate) fn focus_pane(&mut self, secondary: bool) {
        let Some(tree) = &mut self.tree else {
            return;
        };
        let panes: Vec<PaneId> = tree.panes().collect();
        let target = if secondary {
            panes.get(1)
        } else {
            panes.first()
        };
        if let Some(&pane) = target {
            tree.focus(pane);
        }
    }

    /// Returns the currently focused tab in split view, or `None` when not split.
    pub(crate) fn focused_tab(&self) -> Option<TabId> {
        self.tree.as_ref().and_then(PaneTree::focused_content)
    }

    /// Returns the primary (first) pane's tab in visual order, or `None` when not split.
    pub(crate) fn primary_tab(&self) -> Option<TabId> {
        self.tree.as_ref().and_then(|tree| tree.contents().next())
    }

    /// Returns the secondary (second) pane's tab in visual order, or `None` when not split.
    pub(crate) fn secondary_tab(&self) -> Option<TabId> {
        self.tree.as_ref().and_then(|tree| tree.contents().nth(1))
    }

    /// Cleans up split view and Glance state when `tab_id` closes. Closing either pane of a
    /// two-pane split exits split view cleanly.
    pub(crate) fn forget_tab(&mut self, tab_id: TabId) {
        if self
            .glance
            .opened()
            .is_some_and(|opened| opened.content() == tab_id)
        {
            let _ = self.glance.close();
        }
        let collapse = if let Some(tree) = &mut self.tree {
            if let Some(pane) = tree.pane_of(tab_id) {
                self.glance.pane_closed(pane);
                if tree.len() <= 2 {
                    true
                } else {
                    let _ = tree.close(pane);
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        if collapse {
            self.tree = None;
        }
    }

    /// Computes `(tab_id, (x, y, width, height))` for every pane inside a viewport of
    /// `(width, height)` logical pixels using `mercury-panes` geometry. Returns an empty list
    /// when split view is inactive or the viewport is empty.
    pub(crate) fn layout_rects(
        &self,
        width: f32,
        height: f32,
    ) -> Vec<(TabId, (f32, f32, f32, f32))> {
        let size = Size::new(width, height);
        if size.is_empty() {
            return Vec::new();
        }
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        if tree.len() < 2 {
            return Vec::new();
        }
        tree.layout(size)
            .into_iter()
            .map(|placement| {
                let rect = placement.rect;
                (placement.content, (rect.x, rect.y, rect.width, rect.height))
            })
            .collect()
    }

    /// Hit-tests a logical point `(x, y)` inside `(width, height)` and returns the tab shown in
    /// the pane under that point, if split view is active.
    pub(crate) fn pane_at(&self, x: f32, y: f32, width: f32, height: f32) -> Option<TabId> {
        let size = Size::new(width, height);
        if size.is_empty() {
            return None;
        }
        let tree = self.tree.as_ref()?;
        let pane = tree.pane_at(x, y, size)?;
        tree.content(pane)
    }

    /// Opens a Glance preview over the focused pane (or pane 1 when not split), returning any
    /// previously open Glance tab it replaced.
    pub(crate) fn open_glance(&mut self, tab_id: TabId) -> Option<TabId> {
        let origin = self.tree.as_ref().map_or(PaneId::new(1), PaneTree::focused);
        self.glance.open(origin, tab_id)
    }

    /// Closes the open Glance preview, returning its tab if one was open.
    pub(crate) fn close_glance(&mut self) -> Option<TabId> {
        self.glance.close()
    }

    /// Returns the tab currently shown in Glance, if any.
    pub(crate) fn glance_tab(&self) -> Option<TabId> {
        self.glance.opened().map(|opened| opened.content())
    }
}

thread_local! {
    static STATE: RefCell<SplitViewState> = RefCell::new(SplitViewState::default());
}

/// Whether split view is currently active.
pub(crate) fn is_split() -> bool {
    STATE.with(|state| state.borrow().is_split())
}

/// Toggles split view on (returning `true`) or off (returning `false`).
pub(crate) fn toggle_split(primary_tab: TabId, secondary_tab: TabId) -> bool {
    STATE.with(|state| state.borrow_mut().toggle_split(primary_tab, secondary_tab))
}

/// Closes split view.
pub(crate) fn close_split() {
    STATE.with(|state| state.borrow_mut().close_split());
}

/// Sets the split divider ratio (clamped to `[0.15, 0.85]`).
pub(crate) fn set_ratio(ratio: f32) {
    STATE.with(|state| state.borrow_mut().set_ratio(ratio));
}

/// Returns the current split divider ratio.
pub(crate) fn ratio() -> f32 {
    STATE.with(|state| state.borrow().ratio())
}

/// Returns the current split axis.
pub(crate) fn axis() -> Axis {
    STATE.with(|state| state.borrow().axis())
}

/// Sets the split axis (`Axis::Horizontal` or `Axis::Vertical`).
pub(crate) fn set_axis(axis: Axis) {
    STATE.with(|state| state.borrow_mut().set_axis(axis));
}

/// Swaps the primary and secondary panes.
pub(crate) fn swap_panes() {
    STATE.with(|state| state.borrow_mut().swap_panes());
}

/// Focuses the secondary pane (`true`) or the primary pane (`false`).
pub(crate) fn focus_pane(secondary: bool) {
    STATE.with(|state| state.borrow_mut().focus_pane(secondary));
}

/// Returns the focused tab in split view, if split.
pub(crate) fn focused_tab() -> Option<TabId> {
    STATE.with(|state| state.borrow().focused_tab())
}

/// Returns the primary pane's tab in visual order, if split.
pub(crate) fn primary_tab() -> Option<TabId> {
    STATE.with(|state| state.borrow().primary_tab())
}

/// Returns the secondary pane's tab in visual order, if split.
pub(crate) fn secondary_tab() -> Option<TabId> {
    STATE.with(|state| state.borrow().secondary_tab())
}

/// Removes a closed tab from split view / Glance, closing split view if fewer than two panes
/// remain.
pub(crate) fn forget_tab(tab_id: TabId) {
    STATE.with(|state| state.borrow_mut().forget_tab(tab_id));
}

/// Computes pane rectangles `(tab_id, (x, y, width, height))` for a viewport of `(width, height)`.
pub(crate) fn layout_rects(width: f32, height: f32) -> Vec<(TabId, (f32, f32, f32, f32))> {
    STATE.with(|state| state.borrow().layout_rects(width, height))
}

/// Hit-tests `(x, y)` inside a `(width, height)` viewport to find the pane's tab.
pub(crate) fn pane_at(x: f32, y: f32, width: f32, height: f32) -> Option<TabId> {
    STATE.with(|state| state.borrow().pane_at(x, y, width, height))
}

/// Opens a Glance preview showing `tab_id`, returning any replaced Glance tab.
pub(crate) fn open_glance(tab_id: TabId) -> Option<TabId> {
    STATE.with(|state| state.borrow_mut().open_glance(tab_id))
}

/// Closes any open Glance preview and returns its tab.
pub(crate) fn close_glance() -> Option<TabId> {
    STATE.with(|state| state.borrow_mut().close_glance())
}

/// Returns the tab currently shown in Glance, if any.
pub(crate) fn glance_tab() -> Option<TabId> {
    STATE.with(|state| state.borrow().glance_tab())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reset_state() {
        STATE.with(|state| *state.borrow_mut() = SplitViewState::default());
    }

    fn tab(n: u64) -> TabId {
        TabId::new(n)
    }

    fn assert_rect_close(actual: (f32, f32, f32, f32), expected: (f32, f32, f32, f32)) {
        assert!(
            (actual.0 - expected.0).abs() < 0.01
                && (actual.1 - expected.1).abs() < 0.01
                && (actual.2 - expected.2).abs() < 0.01
                && (actual.3 - expected.3).abs() < 0.01,
            "actual {actual:?} != expected {expected:?}"
        );
    }

    #[test]
    fn toggle_opens_and_closes_split_and_refuses_duplicate_tab() {
        reset_state();
        assert!(!is_split());
        assert_eq!(focused_tab(), None);
        assert_eq!(secondary_tab(), None);

        // A tab cannot be split against itself.
        assert!(!toggle_split(tab(1), tab(1)));
        assert!(!is_split());

        // Opening split view places primary and secondary tabs side by side.
        assert!(toggle_split(tab(1), tab(2)));
        assert!(is_split());
        assert_eq!(primary_tab(), Some(tab(1)));
        assert_eq!(secondary_tab(), Some(tab(2)));
        assert_eq!(focused_tab(), Some(tab(2)));

        // Toggling again closes split view.
        assert!(!toggle_split(tab(1), tab(2)));
        assert!(!is_split());
        assert_eq!(primary_tab(), None);
        assert_eq!(secondary_tab(), None);
        assert_eq!(focused_tab(), None);
    }

    #[test]
    fn ratio_clamps_to_mercury_panes_bounds_and_drives_layout() {
        reset_state();
        assert!((ratio() - 0.5).abs() < 0.001);

        assert!(toggle_split(tab(10), tab(20)));
        set_ratio(0.01);
        assert!((ratio() - Ratio::MIN.fraction()).abs() < 0.001);

        set_ratio(0.99);
        assert!((ratio() - Ratio::MAX.fraction()).abs() < 0.001);

        set_ratio(f32::NAN);
        assert!((ratio() - 0.5).abs() < 0.001);

        set_ratio(0.35);
        assert!((ratio() - 0.35).abs() < 0.001);

        let rects = layout_rects(1000.0, 600.0);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].0, tab(10));
        assert_rect_close(rects[0].1, (0.0, 0.0, 350.0, 600.0));
        assert_eq!(rects[1].0, tab(20));
        assert_rect_close(rects[1].1, (350.0, 0.0, 650.0, 600.0));

        // Hit testing agrees with the divider boundary.
        assert_eq!(pane_at(349.0, 100.0, 1000.0, 600.0), Some(tab(10)));
        assert_eq!(pane_at(350.0, 100.0, 1000.0, 600.0), Some(tab(20)));

        // Empty viewport returns no rectangles.
        assert!(layout_rects(0.0, 600.0).is_empty());
        assert!(layout_rects(1000.0, -5.0).is_empty());
    }

    #[test]
    fn focus_and_swap_panes_preserve_focused_tab() {
        reset_state();
        assert!(toggle_split(tab(1), tab(2)));

        focus_pane(false);
        assert_eq!(focused_tab(), Some(tab(1)));
        focus_pane(true);
        assert_eq!(focused_tab(), Some(tab(2)));

        // Swapping moves tab 2 to the left pane and keeps focus on tab 2.
        swap_panes();
        assert_eq!(primary_tab(), Some(tab(2)));
        assert_eq!(secondary_tab(), Some(tab(1)));
        assert_eq!(focused_tab(), Some(tab(2)));

        let rects = layout_rects(800.0, 400.0);
        assert_eq!(rects[0].0, tab(2));
        assert_rect_close(rects[0].1, (0.0, 0.0, 400.0, 400.0));
        assert_eq!(rects[1].0, tab(1));
        assert_rect_close(rects[1].1, (400.0, 0.0, 400.0, 400.0));
    }

    #[test]
    fn vertical_axis_stacks_panes_top_to_bottom() {
        reset_state();
        assert!(toggle_split(tab(3), tab(4)));
        set_ratio(0.25);
        set_axis(Axis::Vertical);
        assert_eq!(axis(), Axis::Vertical);

        let rects = layout_rects(800.0, 400.0);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].0, tab(3));
        assert_rect_close(rects[0].1, (0.0, 0.0, 800.0, 100.0));
        assert_eq!(rects[1].0, tab(4));
        assert_rect_close(rects[1].1, (0.0, 100.0, 800.0, 300.0));
    }

    #[test]
    fn forget_tab_cleans_up_split_and_glance() {
        reset_state();
        assert!(toggle_split(tab(1), tab(2)));

        // Closing an unrelated tab leaves split view intact.
        forget_tab(tab(99));
        assert!(is_split());
        assert_eq!(secondary_tab(), Some(tab(2)));

        // Closing the secondary tab exits split view.
        forget_tab(tab(2));
        assert!(!is_split());
        assert_eq!(secondary_tab(), None);
        assert_eq!(focused_tab(), None);
        assert!(layout_rects(800.0, 600.0).is_empty());

        // Closing the primary tab also exits split view and closes an attached Glance.
        assert!(toggle_split(tab(5), tab(6)));
        focus_pane(false);
        assert_eq!(open_glance(tab(7)), None);
        assert_eq!(glance_tab(), Some(tab(7)));
        forget_tab(tab(5));
        assert!(!is_split());
        assert_eq!(glance_tab(), None);

        // Glance replacement and explicit close.
        assert_eq!(open_glance(tab(8)), None);
        assert_eq!(open_glance(tab(9)), Some(tab(8)));
        assert_eq!(close_glance(), Some(tab(9)));
        assert_eq!(glance_tab(), None);

        // Closing split view explicitly.
        assert!(toggle_split(tab(11), tab(12)));
        close_split();
        assert!(!is_split());
    }
}
