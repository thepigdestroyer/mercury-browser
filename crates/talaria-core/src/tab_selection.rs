// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Multi-select in the tab strip (R13 MA31): an ordered set of tab ids, kept in strip order.
//!
//! The rules are pure and live here; the strip only mirrors them. A ⌘-click toggles one tab, a
//! ⇧-click selects the range from the anchor in strip order (either direction, ⌘⇧ adds it), and
//! a plain click starts over. Ids that are no longer in the strip are dropped by
//! [`TabSelection::retain_in`], which the controller runs whenever a tab leaves.

use crate::TabId;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TabSelection {
    /// The selected ids, unique, in strip order.
    ids: Vec<TabId>,
    /// Where a ⇧-click range starts: the last tab clicked with a plain or ⌘ click.
    anchor: Option<TabId>,
}

impl TabSelection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn contains(&self, id: TabId) -> bool {
        self.ids.contains(&id)
    }

    /// The selected ids, in strip order.
    pub fn ids(&self) -> &[TabId] {
        &self.ids
    }

    /// One click on `id`, with the modifier keys, against the current `strip` order.
    ///
    /// - a plain click selects only that tab;
    /// - ⌘ toggles it;
    /// - ⇧ selects the range from the anchor to it (or only it when there is no anchor), and
    ///   ⌘⇧ adds that range to the selection.
    ///
    /// A click on an id that is not in the strip changes nothing.
    pub fn click(&mut self, id: TabId, cmd: bool, shift: bool, strip: &[TabId]) {
        let Some(index) = strip.iter().position(|&tab| tab == id) else {
            return;
        };
        if shift && !cmd {
            let range = self.range_to(index, strip);
            self.ids = range;
        } else if shift {
            let range = self.range_to(index, strip);
            for tab in range {
                if !self.ids.contains(&tab) {
                    self.ids.push(tab);
                }
            }
            self.sort_by_strip(strip);
        } else if cmd {
            if let Some(position) = self.ids.iter().position(|&tab| tab == id) {
                self.ids.remove(position);
            } else {
                self.ids.push(id);
                self.sort_by_strip(strip);
            }
            self.anchor = Some(id);
        } else {
            self.ids.clear();
            self.ids.push(id);
            self.anchor = Some(id);
        }
        if shift && self.anchor.is_none() {
            self.anchor = Some(id);
        }
    }

    /// The anchor-to-`index` range, in strip order; only `index` itself without an anchor.
    fn range_to(&self, index: usize, strip: &[TabId]) -> Vec<TabId> {
        let Some(anchor) = self
            .anchor
            .and_then(|anchor| strip.iter().position(|&tab| tab == anchor))
        else {
            return vec![strip[index]];
        };
        let (start, end) = if anchor <= index {
            (anchor, index)
        } else {
            (index, anchor)
        };
        strip[start..=end].to_vec()
    }

    /// Selects every tab.
    pub fn select_all(&mut self, strip: &[TabId]) {
        self.ids = strip.to_vec();
        self.anchor = strip.first().copied();
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    /// Drops ids that are no longer in the strip and keeps strip order (a tab may have moved
    /// since the selection was made).
    pub fn retain_in(&mut self, strip: &[TabId]) {
        self.ids.retain(|id| strip.contains(id));
        self.sort_by_strip(strip);
        if self.anchor.is_some_and(|anchor| !strip.contains(&anchor)) {
            self.anchor = None;
        }
    }

    fn sort_by_strip(&mut self, strip: &[TabId]) {
        self.ids
            .sort_by_key(|id| strip.iter().position(|tab| tab == id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(n: u64) -> Vec<TabId> {
        (1..=n).map(TabId::new).collect()
    }

    #[test]
    fn a_plain_click_selects_one() {
        let strip = strip(4);
        let mut selection = TabSelection::new();
        selection.click(TabId::new(2), false, false, &strip);
        selection.click(TabId::new(3), false, false, &strip);
        assert_eq!(selection.ids(), [TabId::new(3)]);
    }

    #[test]
    fn cmd_click_toggles_and_keeps_strip_order() {
        let strip = strip(4);
        let mut selection = TabSelection::new();
        selection.click(TabId::new(3), true, false, &strip);
        selection.click(TabId::new(1), true, false, &strip);
        assert_eq!(selection.ids(), [TabId::new(1), TabId::new(3)]);
        selection.click(TabId::new(3), true, false, &strip);
        assert_eq!(selection.ids(), [TabId::new(1)]);
    }

    #[test]
    fn shift_click_selects_the_range_in_both_directions() {
        let strip = strip(5);
        let mut selection = TabSelection::new();
        selection.click(TabId::new(2), false, false, &strip);
        selection.click(TabId::new(4), false, true, &strip);
        assert_eq!(
            selection.ids(),
            [TabId::new(2), TabId::new(3), TabId::new(4)]
        );
        selection.click(TabId::new(1), false, true, &strip);
        assert_eq!(selection.ids(), [TabId::new(1), TabId::new(2)]);
    }

    #[test]
    fn cmd_shift_click_adds_the_range() {
        let strip = strip(5);
        let mut selection = TabSelection::new();
        selection.click(TabId::new(1), false, false, &strip);
        selection.click(TabId::new(4), true, true, &strip);
        assert_eq!(
            selection.ids(),
            [TabId::new(1), TabId::new(2), TabId::new(3), TabId::new(4)]
        );
    }

    #[test]
    fn shift_click_without_an_anchor_selects_only_that_tab() {
        let strip = strip(3);
        let mut selection = TabSelection::new();
        selection.click(TabId::new(2), false, true, &strip);
        assert_eq!(selection.ids(), [TabId::new(2)]);
    }

    #[test]
    fn a_stale_click_does_nothing() {
        let strip = strip(2);
        let mut selection = TabSelection::new();
        selection.click(TabId::new(1), false, false, &strip);
        selection.click(TabId::new(9), false, false, &strip);
        assert_eq!(selection.ids(), [TabId::new(1)]);
    }

    #[test]
    fn select_all_takes_the_whole_strip_and_clear_empties_it() {
        let strip = strip(3);
        let mut selection = TabSelection::new();
        selection.select_all(&strip);
        assert_eq!(selection.ids(), strip);
        selection.clear();
        assert!(selection.is_empty());
    }

    #[test]
    fn retain_in_drops_gone_ids_and_keeps_order() {
        let strip = strip(4);
        let mut selection = TabSelection::new();
        for id in [TabId::new(4), TabId::new(2)] {
            selection.click(id, true, false, &strip);
        }
        selection.retain_in(&[TabId::new(2), TabId::new(3)]);
        assert_eq!(selection.ids(), [TabId::new(2)]);
        selection.retain_in(&[TabId::new(3)]);
        assert!(selection.is_empty());
    }

    #[test]
    fn retain_in_reorders_a_selection_whose_tabs_moved() {
        let strip = strip(4);
        let mut selection = TabSelection::new();
        for id in [TabId::new(2), TabId::new(4)] {
            selection.click(id, true, false, &strip);
        }
        assert_eq!(selection.ids(), [TabId::new(2), TabId::new(4)]);
        // Tab 2 moved to the end of the strip: the selection follows the new order.
        selection.retain_in(&[TabId::new(4), TabId::new(1), TabId::new(3), TabId::new(2)]);
        assert_eq!(selection.ids(), [TabId::new(4), TabId::new(2)]);
    }
}
