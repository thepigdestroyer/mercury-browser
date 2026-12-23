// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The tab strip's organising rules (R13 W2-4): what "close tabs to the left/right" closes,
//! which tabs are duplicates, when an idle tab closes, and where a new tab lands.
//!
//! Everything here is pure: the controller builds the inputs from its tabs and runs the
//! resulting ids through the one close path, so groups, visits and the selection settle as for
//! any other close.

use std::time::{Duration, SystemTime};

use crate::{GroupId, TabId};

/// Which side of a tab a close acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseSide {
    Left,
    Right,
}

/// Where a new tab goes, from the "Open new tabs" setting (R13 MA44).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NewTabPosition {
    /// Right after the pinned tabs.
    Start,
    /// Right after the tab that opened it (a pinned opener: after the pinned region).
    AfterOpener,
    /// At the end of the strip.
    #[default]
    End,
}

/// One tab as the close-side rule sees it: its id, whether it is pinned, and its group.
pub type StripTab = (TabId, bool, Option<GroupId>);

/// The tabs a "close tabs to the left/right" of `target` closes: the target's own run (the
/// tabs of its group, or the ungrouped ones) on that side, never a pinned tab. The target
/// itself stays. Empty when `target` is not in `tabs`.
///
/// A pinned target's run is the pinned region, and pinned tabs never close: a side close on
/// one closes nothing (the spec's "never close pinned tabs", "act on the tab's own run").
pub fn close_side_targets(tabs: &[StripTab], target: TabId, side: CloseSide) -> Vec<TabId> {
    let Some(index) = tabs.iter().position(|(id, _, _)| *id == target) else {
        return Vec::new();
    };
    let pinned = tabs[index].1;
    if pinned {
        return Vec::new();
    }
    let group = tabs[index].2;
    let range = match side {
        CloseSide::Left => 0..index,
        CloseSide::Right => index + 1..tabs.len(),
    };
    tabs[range]
        .iter()
        .filter(|(_, pinned, tab_group)| !pinned && *tab_group == group)
        .map(|(id, _, _)| *id)
        .collect()
}

/// What the tab menu's position rows can do for one tab: close the tabs of its run on one
/// side, and move it one place within its region.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TabMenuActions {
    pub close_left: bool,
    pub close_right: bool,
    pub move_left: bool,
    pub move_right: bool,
}

/// The actions of the tab menu for `target`, from the strip as [`close_side_targets`] sees it.
/// The move flags are false exactly where `move_tab` would clamp the tab back into its region
/// (the pinned region, its group's run, or the unpinned strip); the close flags are false
/// exactly where the side close would close nothing.
///
/// One tab at a time: a caller that wants every tab's actions calls [`menu_actions_all`], which
/// is one pass over the strip.
pub fn menu_actions(tabs: &[StripTab], target: TabId) -> TabMenuActions {
    let Some(index) = tabs.iter().position(|(id, _, _)| *id == target) else {
        return TabMenuActions::default();
    };
    menu_actions_all(tabs)[index]
}

/// Every tab's menu actions, in strip order, from one pass over the strip: the side flags
/// count each run's unpinned tabs seen so far instead of scanning the side per tab, so a strip
/// sync is O(n) rather than O(n^2) in the number of tabs.
pub fn menu_actions_all(tabs: &[StripTab]) -> Vec<TabMenuActions> {
    use std::collections::HashMap;
    // The unpinned tabs of each run (a group, or the loose tabs) on the whole strip, then how
    // many of them are left of the tab being read.
    let mut totals: HashMap<Option<GroupId>, usize> = HashMap::new();
    for (_, pinned, group) in tabs {
        if !pinned {
            *totals.entry(*group).or_default() += 1;
        }
    }
    let mut seen: HashMap<Option<GroupId>, usize> = HashMap::new();
    let mut actions = Vec::with_capacity(tabs.len());
    for (index, (_, pinned, group)) in tabs.iter().enumerate() {
        let mut action = TabMenuActions::default();
        if !pinned {
            let before = seen.get(group).copied().unwrap_or(0);
            let total = totals.get(group).copied().unwrap_or(0);
            action.close_left = before > 0;
            // One of the run's tabs is this one.
            action.close_right = total > before + 1;
            *seen.entry(*group).or_default() += 1;
        }
        let neighbour = |other: usize| {
            let (_, other_pinned, other_group) = tabs[other];
            if *pinned {
                other_pinned
            } else if group.is_some() {
                !other_pinned && other_group == *group
            } else {
                // A loose tab steps over runs; only the pinned region blocks it.
                !other_pinned
            }
        };
        action.move_left = index > 0 && neighbour(index - 1);
        action.move_right = index + 1 < tabs.len() && neighbour(index + 1);
        actions.push(action);
    }
    actions
}

/// The address a duplicate check compares: the URL without its fragment. A new-tab page or an
/// empty address has none (every new tab is not a duplicate of every other).
fn duplicate_key(url: &str) -> Option<&str> {
    let url = url.split('#').next().unwrap_or_default();
    if url.is_empty() || matches!(url, "about:blank" | "about:newtab" | "about:home") {
        return None;
    }
    Some(url)
}

/// Whether two addresses are the same page for duplicate purposes: equal without the fragment,
/// and neither a new-tab page nor empty.
pub fn same_page(a: &str, b: &str) -> bool {
    match (duplicate_key(a), duplicate_key(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The tabs to close as duplicates: for each address, every tab after the first one. The first
/// is the earliest in strip order (so a pinned tab, always first, wins). Returned in strip order.
pub fn duplicate_targets(tabs: &[(TabId, &str)]) -> Vec<TabId> {
    let mut seen: Vec<&str> = Vec::new();
    let mut duplicates = Vec::new();
    for (id, url) in tabs {
        let Some(key) = duplicate_key(url) else {
            continue;
        };
        if seen.contains(&key) {
            duplicates.push(*id);
        } else {
            seen.push(key);
        }
    }
    duplicates
}

/// One tab as the auto-close rule sees it.
#[derive(Debug, Clone, Copy)]
pub struct AutoCloseTab {
    pub id: TabId,
    /// When the tab last became active (or when the session it was restored from was saved);
    /// `None` when it never was: an unknown age is kept, never read as "just now".
    pub last_active: Option<SystemTime>,
    pub pinned: bool,
    pub active: bool,
    /// Its page is still loading: the user may be waiting for it.
    pub loading: bool,
    /// Playing sound, or muted: the user may still want it.
    pub audible: bool,
    pub grouped: bool,
    /// A form, dialog or permission prompt waits on the tab.
    pub has_pending_request: bool,
}

/// The tabs to close for age: older than `after`, except the ones the user would miss (pinned,
/// active, loading, audible, grouped) or that are busy (a pending request). Exactly at `after`
/// a tab is kept; it closes only once strictly older. A tab with no known age is kept.
pub fn auto_close_targets(tabs: &[AutoCloseTab], after: Duration, now: SystemTime) -> Vec<TabId> {
    tabs.iter()
        .filter(|tab| {
            !tab.pinned
                && !tab.active
                && !tab.loading
                && !tab.audible
                && !tab.grouped
                && !tab.has_pending_request
                && tab
                    .last_active
                    .is_some_and(|last| now.duration_since(last).is_ok_and(|age| age > after))
        })
        .map(|tab| tab.id)
        .collect()
}

/// Where a new unpinned tab goes: `opener` is the opener's strip index, `pinned_count` how many
/// pinned tabs start the strip. The result is in `pinned_count..=strip_len`.
pub fn insertion_index(
    position: NewTabPosition,
    strip_len: usize,
    opener: Option<usize>,
    pinned_count: usize,
) -> usize {
    let pinned_count = pinned_count.min(strip_len);
    match position {
        NewTabPosition::Start => pinned_count,
        NewTabPosition::End => strip_len,
        NewTabPosition::AfterOpener => opener
            .map(|index| index + 1)
            .unwrap_or(strip_len)
            .clamp(pinned_count, strip_len),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn id(n: u64) -> TabId {
        TabId::new(n)
    }

    fn group(n: u64) -> Option<GroupId> {
        Some(GroupId::new(n))
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn close_side_skips_pinned_tabs_and_other_runs() {
        // 1 pinned, 2-3-4 in group 7, 5 ungrouped, 6 in group 8.
        let tabs = [
            (id(1), true, None),
            (id(2), false, group(7)),
            (id(3), false, group(7)),
            (id(4), false, group(7)),
            (id(5), false, None),
            (id(6), false, group(8)),
        ];
        assert_eq!(close_side_targets(&tabs, id(3), CloseSide::Left), [id(2)]);
        assert_eq!(close_side_targets(&tabs, id(3), CloseSide::Right), [id(4)]);
        // Ungrouped target: only the ungrouped tabs on that side.
        assert_eq!(close_side_targets(&tabs, id(5), CloseSide::Left), []);
        assert_eq!(close_side_targets(&tabs, id(5), CloseSide::Right), []);
        // A pinned target is its own run, and the pinned run never closes: nothing on either
        // side, even with loose tabs right next to it.
        assert_eq!(close_side_targets(&tabs, id(1), CloseSide::Right), []);
        let around_pinned = [
            (id(1), false, None),
            (id(2), true, None),
            (id(3), false, None),
            (id(4), true, None),
        ];
        assert_eq!(
            close_side_targets(&around_pinned, id(2), CloseSide::Left),
            []
        );
        assert_eq!(
            close_side_targets(&around_pinned, id(2), CloseSide::Right),
            []
        );
        assert!(close_side_targets(&tabs, id(99), CloseSide::Left).is_empty());
    }

    #[test]
    fn menu_actions_follow_the_run_and_the_region() {
        // 1 pinned, 2-3-4 in group 7, 5 loose, 6 loose.
        let tabs = [
            (id(1), true, None),
            (id(2), false, group(7)),
            (id(3), false, group(7)),
            (id(4), false, group(7)),
            (id(5), false, None),
            (id(6), false, None),
        ];
        // The pinned tab moves among pinned tabs only, and closes nothing.
        assert_eq!(
            menu_actions(&tabs, id(1)),
            TabMenuActions {
                close_left: false,
                close_right: false,
                move_left: false,
                move_right: false,
            }
        );
        // The first tab of a group: no close-left (its run is right of it), move-left is the
        // pinned tab before the run, which is refused.
        assert_eq!(
            menu_actions(&tabs, id(2)),
            TabMenuActions {
                close_left: false,
                close_right: true,
                move_left: false,
                move_right: true,
            }
        );
        // A middle tab of the run: both closes and both moves.
        assert_eq!(
            menu_actions(&tabs, id(3)),
            TabMenuActions {
                close_left: true,
                close_right: true,
                move_left: true,
                move_right: true,
            }
        );
        // A loose tab: its run is every loose tab, so it closes loose tabs across the group
        // run on the left, and moves over the run on the right.
        assert_eq!(
            menu_actions(&tabs, id(5)),
            TabMenuActions {
                close_left: false,
                close_right: true,
                move_left: true,
                move_right: true,
            }
        );
        assert_eq!(
            menu_actions(&tabs, id(6)),
            TabMenuActions {
                close_left: true,
                close_right: false,
                move_left: true,
                move_right: false,
            }
        );
        assert_eq!(menu_actions(&tabs, id(99)), TabMenuActions::default());
    }

    #[test]
    fn the_whole_strips_actions_are_each_tabs_actions_from_one_pass() {
        // Pinned tabs, a group run and loose tabs: every kind of neighbour in one strip.
        let tabs = [
            (id(1), true, None),
            (id(2), true, None),
            (id(3), false, group(7)),
            (id(4), false, group(7)),
            (id(5), false, None),
            (id(6), false, None),
        ];
        let all = menu_actions_all(&tabs);
        assert_eq!(all.len(), tabs.len());
        for (index, (tab, _, _)) in tabs.iter().enumerate() {
            assert_eq!(all[index], menu_actions(&tabs, *tab), "tab {index}");
        }
        // A strip with one tab, and the empty one, have an action each (none).
        assert_eq!(
            menu_actions_all(&[(id(1), false, None)]),
            [TabMenuActions::default()]
        );
        assert!(menu_actions_all(&[]).is_empty());
    }

    #[test]
    fn close_side_on_ungrouped_tabs_closes_the_ungrouped_run() {
        let tabs = [
            (id(1), false, None),
            (id(2), false, None),
            (id(3), false, group(1)),
            (id(4), false, None),
        ];
        assert_eq!(close_side_targets(&tabs, id(2), CloseSide::Right), [id(4)]);
    }

    #[test]
    fn duplicates_keep_the_first_and_ignore_fragments_and_new_tabs() {
        let tabs = [
            (id(1), "https://a.test/page#one"),
            (id(2), "https://b.test/"),
            (id(3), "https://a.test/page#two"),
            (id(4), "about:newtab"),
            (id(5), "about:newtab"),
            (id(6), "https://b.test/"),
        ];
        assert_eq!(duplicate_targets(&tabs), [id(3), id(6)]);
    }

    #[test]
    fn duplicates_keep_the_first_pinned_then_strip_order() {
        // The strip has pinned first, so the pinned one is the keeper.
        let tabs = [
            (id(1), "https://a.test/"),
            (id(2), "https://a.test/"),
            (id(3), "https://a.test/"),
        ];
        assert_eq!(duplicate_targets(&tabs), [id(2), id(3)]);
    }

    #[test]
    fn auto_close_boundaries_and_exemptions() {
        let after = Duration::from_secs(24 * 60 * 60);
        let now = at(2 * 24 * 60 * 60);
        let base = AutoCloseTab {
            id: id(1),
            last_active: Some(now - after),
            pinned: false,
            active: false,
            loading: false,
            audible: false,
            grouped: false,
            has_pending_request: false,
        };
        // Exactly at the boundary: kept.
        assert!(auto_close_targets(&[base], after, now).is_empty());
        // One second older: closed.
        let old = AutoCloseTab {
            last_active: Some(now - after - Duration::from_secs(1)),
            ..base
        };
        assert_eq!(auto_close_targets(&[old], after, now), [id(1)]);
        for exempt in [
            AutoCloseTab {
                pinned: true,
                ..old
            },
            AutoCloseTab {
                active: true,
                ..old
            },
            AutoCloseTab {
                loading: true,
                ..old
            },
            AutoCloseTab {
                audible: true,
                ..old
            },
            AutoCloseTab {
                grouped: true,
                ..old
            },
            AutoCloseTab {
                has_pending_request: true,
                ..old
            },
            // No known age: kept, never read as "just now".
            AutoCloseTab {
                last_active: None,
                ..old
            },
        ] {
            assert!(
                auto_close_targets(&[exempt], after, now).is_empty(),
                "{exempt:?}"
            );
        }
        // A clock that went backwards keeps the tab.
        let future = AutoCloseTab {
            last_active: Some(now + Duration::from_secs(60)),
            ..old
        };
        assert!(auto_close_targets(&[future], after, now).is_empty());
    }

    #[test]
    fn insertion_index_edges() {
        use NewTabPosition::{AfterOpener, End, Start};
        assert_eq!(insertion_index(Start, 5, None, 2), 2);
        assert_eq!(insertion_index(Start, 0, None, 0), 0);
        assert_eq!(insertion_index(End, 5, None, 2), 5);
        assert_eq!(insertion_index(AfterOpener, 5, Some(1), 2), 2);
        assert_eq!(insertion_index(AfterOpener, 5, Some(4), 2), 5);
        // A pinned opener: the new tab lands after the pinned region.
        assert_eq!(insertion_index(AfterOpener, 5, Some(0), 2), 2);
        // No opener (a menu command): the end.
        assert_eq!(insertion_index(AfterOpener, 5, None, 2), 5);
        // Pinned count beyond the strip is clamped.
        assert_eq!(insertion_index(Start, 2, None, 9), 2);
    }
}
