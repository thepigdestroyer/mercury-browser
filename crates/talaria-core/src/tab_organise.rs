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
pub fn close_side_targets(tabs: &[StripTab], target: TabId, side: CloseSide) -> Vec<TabId> {
    let Some(index) = tabs.iter().position(|(id, _, _)| *id == target) else {
        return Vec::new();
    };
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
    /// When the tab last was active (or when it was restored).
    pub last_active: SystemTime,
    pub pinned: bool,
    pub active: bool,
    /// Playing sound, or muted: the user may still want it.
    pub audible: bool,
    pub grouped: bool,
    /// A form, dialog or permission prompt waits on the tab.
    pub has_pending_request: bool,
}

/// The tabs to close for age: older than `after`, except the ones the user would miss (pinned,
/// active, audible, grouped) or that are busy (a pending request). Exactly at `after` a tab is
/// kept; it closes only once strictly older.
pub fn auto_close_targets(tabs: &[AutoCloseTab], after: Duration, now: SystemTime) -> Vec<TabId> {
    tabs.iter()
        .filter(|tab| {
            !tab.pinned
                && !tab.active
                && !tab.audible
                && !tab.grouped
                && !tab.has_pending_request
                && now
                    .duration_since(tab.last_active)
                    .is_ok_and(|age| age > after)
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
        // A pinned target has no run left of it but keeps everything.
        assert_eq!(close_side_targets(&tabs, id(1), CloseSide::Right), []);
        assert!(close_side_targets(&tabs, id(99), CloseSide::Left).is_empty());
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
            last_active: now - after,
            pinned: false,
            active: false,
            audible: false,
            grouped: false,
            has_pending_request: false,
        };
        // Exactly at the boundary: kept.
        assert!(auto_close_targets(&[base], after, now).is_empty());
        // One second older: closed.
        let old = AutoCloseTab {
            last_active: now - after - Duration::from_secs(1),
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
        ] {
            assert!(
                auto_close_targets(&[exempt], after, now).is_empty(),
                "{exempt:?}"
            );
        }
        // A clock that went backwards keeps the tab.
        let future = AutoCloseTab {
            last_active: now + Duration::from_secs(60),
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
