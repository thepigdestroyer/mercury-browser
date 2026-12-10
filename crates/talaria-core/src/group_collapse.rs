// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The collapse state of a window's tab groups (W3-3): one set shared by the tab strip, the hub
//! ring, the group dock and Orbit, and the rules for what a collapsed group shows.
//!
//! Two kinds of "collapse" exist in the interface and only one is kept here:
//!
//! - **Persistent collapse** is the user's choice: a group header is collapsed and its tabs stop
//!   being listed one by one. [`GroupCollapse`] holds it, keyed by [`GroupId`], so every surface
//!   reads the same answer and a group that is closed, moved or restored keeps or loses it with
//!   its id.
//! - **Automatic folding** is a surface running out of room: the dock's fit tiers fold pills into
//!   slivers, the hub ring merges beads and Orbit shrinks its planets. Each surface computes that
//!   from its own width and never writes it here, so widening a window restores the user's choice
//!   exactly.
//!
//! A collapsed group shows a preview instead of its tabs: up to [`PEEK_TABS`] tab marks and a count
//! of the rest ([`peek_tabs`]). The active tab is always among the marks, so a collapsed group is
//! never a blind spot. Selection entering a collapsed group expands it ([`reveal_on_select`]);
//! collapsing the group whose tab is active does not, or the toggle would undo itself.
//!
//! The model is pure: ids, booleans and vectors. It reads no clock, names no tab type beyond
//! [`TabId`] and leaves drawing to the interface.

use crate::groups::MAX_GROUPS;
use crate::{GroupId, TabId};

/// How many tab marks a collapsed group's header shows before the count of the rest.
pub const PEEK_TABS: usize = 3;

/// Which groups of a window are collapsed.
///
/// The ids are unique and at most [`MAX_GROUPS`] of them are kept. Before
/// [`retain_in`](Self::retain_in) they are in the order they were collapsed; `retain_in` puts them
/// in strip order and drops the groups that are gone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupCollapse {
    collapsed: Vec<GroupId>,
}

impl GroupCollapse {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the group is collapsed. An unknown group is expanded.
    pub fn is_collapsed(&self, group: GroupId) -> bool {
        self.collapsed.contains(&group)
    }

    pub fn len(&self) -> usize {
        self.collapsed.len()
    }

    pub fn is_empty(&self) -> bool {
        self.collapsed.is_empty()
    }

    /// The collapsed groups, in the order described on the type.
    pub fn collapsed(&self) -> &[GroupId] {
        &self.collapsed
    }

    /// Collapses or expands `group`; returns whether the state changed.
    pub fn set(&mut self, group: GroupId, collapsed: bool) -> bool {
        let at = self.collapsed.iter().position(|id| *id == group);
        match (collapsed, at) {
            (true, None) => {
                if self.collapsed.len() >= MAX_GROUPS {
                    return false;
                }
                self.collapsed.push(group);
                true
            }
            (false, Some(at)) => {
                self.collapsed.remove(at);
                true
            }
            _ => false,
        }
    }

    /// Flips the group; returns the new state (true is collapsed).
    pub fn toggle(&mut self, group: GroupId) -> bool {
        let collapsed = !self.is_collapsed(group);
        self.set(group, collapsed);
        collapsed
    }

    /// Collapses the group; returns whether the state changed.
    pub fn collapse(&mut self, group: GroupId) -> bool {
        self.set(group, true)
    }

    /// Expands the group; returns whether the state changed.
    pub fn expand(&mut self, group: GroupId) -> bool {
        self.set(group, false)
    }

    /// Expands every group; returns how many were collapsed.
    pub fn expand_all(&mut self) -> usize {
        let expanded = self.collapsed.len();
        self.collapsed.clear();
        expanded
    }

    /// Collapses every group of `groups`; returns how many were expanded before.
    pub fn collapse_all(&mut self, groups: &[GroupId]) -> usize {
        groups.iter().filter(|group| self.collapse(**group)).count()
    }

    /// Drops the groups that are not in `groups` and puts the rest in its order (strip order).
    /// Returns how many entries were dropped.
    pub fn retain_in(&mut self, groups: &[GroupId]) -> usize {
        let mut kept = Vec::with_capacity(self.collapsed.len());
        for group in groups {
            if self.collapsed.contains(group) && !kept.contains(group) {
                kept.push(*group);
            }
        }
        let dropped = self.collapsed.len() - kept.len();
        self.collapsed = kept;
        dropped
    }

    /// Reads saved flags (a session's groups, in strip order): the first flag of each id wins and
    /// at most [`MAX_GROUPS`] collapsed groups are kept.
    pub fn from_flags(groups: &[(GroupId, bool)]) -> Self {
        let mut collapse = Self::new();
        for (group, collapsed) in groups {
            if *collapsed {
                collapse.collapse(*group);
            }
        }
        collapse
    }

    /// The saved flag of one group.
    pub fn flag(&self, group: GroupId) -> bool {
        self.is_collapsed(group)
    }

    /// Applies [`reveal_on_select`]: expands the group the selection has just entered and returns
    /// it, or returns `None`.
    pub fn reveal(
        &mut self,
        previous: Option<GroupId>,
        active: Option<GroupId>,
    ) -> Option<GroupId> {
        let group = reveal_on_select(self, previous, active)?;
        self.expand(group);
        Some(group)
    }
}

/// What a collapsed group's header shows: the tab marks, then how many tabs are not shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupPeek {
    pub shown: Vec<TabId>,
    pub hidden: usize,
}

impl GroupPeek {
    /// Every tab of the group, shown or hidden.
    pub fn total(&self) -> usize {
        self.shown.len() + self.hidden
    }

    /// Whether the group has no tabs at all.
    pub fn is_empty(&self) -> bool {
        self.total() == 0
    }
}

/// The peek of `tabs`: the first `limit` of them, except that `active` takes the last shown place
/// when it would otherwise be hidden (it must be one of `tabs`).
pub fn peek_tabs(tabs: &[TabId], active: Option<TabId>, limit: usize) -> GroupPeek {
    let shown_count = tabs.len().min(limit);
    let mut shown = tabs[..shown_count].to_vec();
    if let Some(active) = active
        && !shown.contains(&active)
        && tabs.contains(&active)
        && let Some(last) = shown.last_mut()
    {
        *last = active;
    }
    GroupPeek {
        shown,
        hidden: tabs.len() - shown_count,
    }
}

/// [`peek_tabs`] with the interface's [`PEEK_TABS`].
pub fn peek_group(tabs: &[TabId], active: Option<TabId>) -> GroupPeek {
    peek_tabs(tabs, active, PEEK_TABS)
}

/// The group to expand when the active tab moves from `previous` to `active`: a collapsed group
/// the selection has just entered from another group (or from nothing, at start-up).
///
/// `None` when the group is already expanded, when the selection stays in the same group (so
/// collapsing the active group keeps it collapsed) and when nothing is active.
pub fn reveal_on_select(
    collapse: &GroupCollapse,
    previous: Option<GroupId>,
    active: Option<GroupId>,
) -> Option<GroupId> {
    let active = active?;
    (Some(active) != previous && collapse.is_collapsed(active)).then_some(active)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GroupId, TabId};

    fn group(value: u64) -> GroupId {
        GroupId::new(value)
    }

    fn tab(value: u64) -> TabId {
        TabId::new(value)
    }

    #[test]
    fn a_group_is_expanded_until_it_is_collapsed() {
        let mut collapse = GroupCollapse::new();
        assert!(collapse.is_empty());
        assert!(!collapse.is_collapsed(group(1)));
        assert!(collapse.collapse(group(1)));
        assert!(collapse.is_collapsed(group(1)));
        assert_eq!(collapse.len(), 1);
        assert_eq!(collapse.collapsed(), [group(1)]);
    }

    #[test]
    fn collapsing_and_expanding_report_whether_they_changed() {
        let mut collapse = GroupCollapse::new();
        assert!(collapse.collapse(group(1)));
        assert!(!collapse.collapse(group(1)));
        assert!(collapse.expand(group(1)));
        assert!(!collapse.expand(group(1)));
    }

    #[test]
    fn toggling_returns_the_new_state() {
        let mut collapse = GroupCollapse::new();
        assert!(collapse.toggle(group(7)));
        assert!(!collapse.toggle(group(7)));
        assert!(!collapse.is_collapsed(group(7)));
    }

    #[test]
    fn the_set_never_holds_one_group_twice() {
        let mut collapse = GroupCollapse::new();
        collapse.set(group(3), true);
        collapse.set(group(3), true);
        collapse.set(group(1), true);
        assert_eq!(collapse.collapsed(), [group(3), group(1)]);
    }

    #[test]
    fn expand_all_and_collapse_all() {
        let mut collapse = GroupCollapse::new();
        assert_eq!(collapse.collapse_all(&[group(2), group(1), group(2)]), 2);
        assert_eq!(collapse.len(), 2);
        assert_eq!(collapse.collapse_all(&[group(1), group(2)]), 0);
        assert_eq!(collapse.expand_all(), 2);
        assert!(collapse.is_empty());
    }

    #[test]
    fn retain_drops_gone_groups_and_follows_strip_order() {
        let mut collapse = GroupCollapse::new();
        for id in [4, 2, 9] {
            collapse.collapse(group(id));
        }
        assert_eq!(
            collapse.retain_in(&[group(9), group(2), group(4), group(7)]),
            0
        );
        assert_eq!(collapse.collapsed(), [group(9), group(2), group(4)]);
        assert_eq!(collapse.retain_in(&[group(4)]), 2);
        assert_eq!(collapse.collapsed(), [group(4)]);
    }

    #[test]
    fn from_flags_keeps_the_first_of_a_duplicate_and_caps() {
        let flags = [
            (group(5), true),
            (group(5), false),
            (group(2), true),
            (group(3), false),
        ];
        assert_eq!(
            GroupCollapse::from_flags(&flags).collapsed(),
            [group(5), group(2)]
        );
        let many: Vec<_> = (0..(MAX_GROUPS as u64 + 10))
            .map(|id| (group(id), true))
            .collect();
        assert_eq!(GroupCollapse::from_flags(&many).len(), MAX_GROUPS);
    }

    #[test]
    fn a_saved_flag_reads_back() {
        let mut collapse = GroupCollapse::new();
        collapse.collapse(group(8));
        assert!(collapse.flag(group(8)));
        assert!(!collapse.flag(group(9)));
    }

    #[test]
    fn the_peek_shows_the_first_tabs() {
        let tabs = [tab(1), tab(2)];
        assert_eq!(
            peek_tabs(&tabs, None, 3),
            GroupPeek {
                shown: tabs.to_vec(),
                hidden: 0
            }
        );
        let tabs = [tab(1), tab(2), tab(3), tab(4), tab(5)];
        assert_eq!(
            peek_tabs(&tabs, None, 3),
            GroupPeek {
                shown: vec![tab(1), tab(2), tab(3)],
                hidden: 2
            }
        );
    }

    #[test]
    fn the_active_tab_is_always_in_the_peek() {
        let tabs = [tab(1), tab(2), tab(3), tab(4)];
        assert_eq!(
            peek_group(&tabs, Some(tab(4))),
            GroupPeek {
                shown: vec![tab(1), tab(2), tab(4)],
                hidden: 1
            }
        );
        assert_eq!(
            peek_group(&tabs, Some(tab(2))),
            GroupPeek {
                shown: vec![tab(1), tab(2), tab(3)],
                hidden: 1
            }
        );
        // An active tab that is not in the group changes nothing.
        assert_eq!(
            peek_group(&tabs, Some(tab(99))).shown,
            vec![tab(1), tab(2), tab(3)]
        );
    }

    #[test]
    fn a_zero_limit_shows_nothing() {
        let tabs = [tab(1), tab(2)];
        assert_eq!(
            peek_tabs(&tabs, Some(tab(2)), 0),
            GroupPeek {
                shown: Vec::new(),
                hidden: 2
            }
        );
    }

    #[test]
    fn an_empty_group_has_an_empty_peek() {
        let peek = peek_group(&[], None);
        assert!(peek.is_empty());
        assert_eq!(peek.total(), 0);
    }

    #[test]
    fn selecting_into_a_collapsed_group_reveals_it() {
        let mut collapse = GroupCollapse::new();
        collapse.collapse(group(1));
        assert_eq!(
            reveal_on_select(&collapse, Some(group(2)), Some(group(1))),
            Some(group(1))
        );
        assert_eq!(
            reveal_on_select(&collapse, None, Some(group(1))),
            Some(group(1))
        );
        assert_eq!(
            collapse.reveal(Some(group(2)), Some(group(1))),
            Some(group(1))
        );
        assert!(!collapse.is_collapsed(group(1)));
    }

    #[test]
    fn moving_within_or_out_of_a_group_reveals_nothing() {
        let mut collapse = GroupCollapse::new();
        collapse.collapse(group(1));
        assert_eq!(
            reveal_on_select(&collapse, Some(group(1)), Some(group(1))),
            None
        );
        assert_eq!(
            reveal_on_select(&collapse, Some(group(1)), Some(group(2))),
            None
        );
        assert_eq!(reveal_on_select(&collapse, Some(group(1)), None), None);
    }

    #[test]
    fn collapsing_the_active_group_does_not_reveal_it() {
        let mut collapse = GroupCollapse::new();
        collapse.collapse(group(1));
        assert_eq!(collapse.reveal(Some(group(1)), Some(group(1))), None);
        assert!(collapse.is_collapsed(group(1)));
    }
}
