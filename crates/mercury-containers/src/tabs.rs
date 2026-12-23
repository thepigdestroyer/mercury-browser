// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Which tab is in which container, with no tab type and no engine.
//!
//! [`TabContainers`] stores explicit assignments only: a tab with no entry is in
//! the default container, and an assignment back to the default removes the
//! entry. Entries keep insertion order, so the tab list a caller builds from the
//! map is deterministic. The key is any `Copy + Eq + Hash` value (the app uses
//! `TabId`); a caller must [`TabContainers::forget`] a tab when it closes or
//! [`TabContainers::retain`] the live ones, because a reused key would otherwise
//! inherit the closed tab's container.
//!
//! This is the model behind the tab colour line, the address-bar chip and the
//! "reopen in container" command: the desktop layer rebuilds a tab's web view
//! when its container changes, never reusing it across partitions (spec D5).

use std::hash::Hash;

use crate::container::ContainerId;

/// A mapping from tabs to containers for one window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabContainers<K: Copy + Eq + Hash> {
    default: ContainerId,
    entries: Vec<(K, ContainerId)>,
}

impl<K: Copy + Eq + Hash> TabContainers<K> {
    /// An empty map whose unassigned tabs are in `default`.
    pub fn new(default: ContainerId) -> Self {
        Self {
            default,
            entries: Vec::new(),
        }
    }

    /// The container unassigned tabs are in.
    pub fn default_container(&self) -> ContainerId {
        self.default
    }

    /// Changes the default and returns every tab whose container changed.
    ///
    /// `open_tabs` must be the window's complete tab list: the map only knows
    /// explicitly assigned tabs, so without it changing the default would
    /// silently reinterpret every unassigned tab. The returned tabs are exactly
    /// the ones whose `container_of` changed -- the caller must rebuild their
    /// web views in the new partition (spec D5). Explicit assignments to other
    /// containers are untouched; an explicit assignment equal to the new
    /// default is stored as no entry and is not reported (its container did not
    /// change). Changing to the current default reports nothing.
    pub fn set_default(
        &mut self,
        container: ContainerId,
        open_tabs: impl IntoIterator<Item = K>,
    ) -> Vec<K> {
        let previous = std::mem::replace(&mut self.default, container);
        // Unassigned tabs change with the default; explicit tabs keep their
        // container (an entry equal to the new default merely becomes implicit).
        let affected: Vec<K> = if previous == container {
            Vec::new()
        } else {
            open_tabs
                .into_iter()
                .filter(|tab| self.assigned_container_of(*tab).is_none())
                .collect()
        };
        self.entries.retain(|(_, assigned)| *assigned != container);
        affected
    }

    /// How many tabs have an explicit assignment.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no tab has an explicit assignment (all are in the default).
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Puts a tab in a container and returns its previous explicit container.
    ///
    /// Assigning the default removes the entry. `Some` means the tab had an
    /// explicit assignment before, even if it is the same container again: the
    /// caller then knows it may have to rebuild the web view.
    pub fn assign(&mut self, tab: K, container: ContainerId) -> Option<ContainerId> {
        if let Some(index) = self.index_of(tab) {
            let previous = self.entries[index].1;
            if container == self.default {
                self.entries.remove(index);
            } else {
                self.entries[index].1 = container;
            }
            Some(previous)
        } else {
            if container != self.default {
                self.entries.push((tab, container));
            }
            None
        }
    }

    /// The container of a tab: its explicit one, or the default.
    pub fn container_of(&self, tab: K) -> ContainerId {
        self.assigned_container_of(tab).unwrap_or(self.default)
    }

    /// The explicit container of a tab, `None` when it is in the default.
    pub fn assigned_container_of(&self, tab: K) -> Option<ContainerId> {
        self.entries
            .iter()
            .find(|(key, _)| *key == tab)
            .map(|(_, container)| *container)
    }

    /// Drops a tab's assignment (it is in the default afterwards) and returns
    /// the one it had.
    pub fn forget(&mut self, tab: K) -> Option<ContainerId> {
        self.index_of(tab).map(|index| self.entries.remove(index).1)
    }

    /// Keeps only assignments whose tab is still open and returns the dropped
    /// tabs, in insertion order.
    ///
    /// Call this when tabs close (or with the window's live tab list): a key is
    /// only a number, so a reused id would otherwise inherit the closed tab's
    /// container. [`Self::forget`] does the same for one tab.
    pub fn retain(&mut self, mut keep: impl FnMut(K) -> bool) -> Vec<K> {
        let mut removed = Vec::new();
        self.entries.retain(|(tab, _)| {
            if keep(*tab) {
                true
            } else {
                removed.push(*tab);
                false
            }
        });
        removed
    }

    /// Drops every tab of `container` and returns them in insertion order.
    pub fn forget_all_in(&mut self, container: ContainerId) -> Vec<K> {
        let mut removed = Vec::new();
        self.entries.retain(|(tab, assigned)| {
            if *assigned == container {
                removed.push(*tab);
                false
            } else {
                true
            }
        });
        removed
    }

    /// Moves every tab of `from` to `to` and returns how many moved. Moving to
    /// the default removes the entries; moving a container to itself moves
    /// nothing.
    pub fn move_all(&mut self, from: ContainerId, to: ContainerId) -> usize {
        if from == to {
            return 0;
        }
        let mut moved = 0;
        if to == self.default {
            self.entries.retain(|(_, assigned)| {
                if *assigned == from {
                    moved += 1;
                    false
                } else {
                    true
                }
            });
        } else {
            for (_, assigned) in &mut self.entries {
                if *assigned == from {
                    *assigned = to;
                    moved += 1;
                }
            }
        }
        moved
    }

    /// How many tabs are explicitly in `container`. For the default this is
    /// not the whole answer: unassigned tabs are in it too, and the caller's tab
    /// list knows them.
    pub fn count_in(&self, container: ContainerId) -> usize {
        self.entries
            .iter()
            .filter(|(_, assigned)| *assigned == container)
            .count()
    }

    /// Every explicitly assigned tab of `container`, in insertion order.
    pub fn tabs_in(&self, container: ContainerId) -> Vec<K> {
        self.entries
            .iter()
            .filter(|(_, assigned)| *assigned == container)
            .map(|(tab, _)| *tab)
            .collect()
    }

    /// Every explicit assignment, in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (K, ContainerId)> + '_ {
        self.entries
            .iter()
            .map(|(tab, container)| (*tab, *container))
    }

    /// The position of a tab's entry, if it has one.
    fn index_of(&self, tab: K) -> Option<usize> {
        self.entries.iter().position(|(key, _)| *key == tab)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unassigned_tab_is_in_the_default_container() {
        let map = TabContainers::<u32>::new(ContainerId::DEFAULT);
        assert_eq!(map.container_of(7), ContainerId::DEFAULT);
        assert_eq!(map.assigned_container_of(7), None);
        assert!(map.is_empty());
        assert_eq!(map.len(), 0);
    }

    #[test]
    fn assigning_returns_the_previous_explicit_container() {
        let mut map = TabContainers::<u32>::new(ContainerId::DEFAULT);
        let work = ContainerId::new(1);
        assert_eq!(map.assign(7, work), None);
        assert_eq!(map.assign(7, work), Some(work));
        assert_eq!(map.assign(7, ContainerId::DEFAULT), Some(work));
        assert_eq!(map.container_of(7), ContainerId::DEFAULT);
        assert_eq!(map.len(), 0);
    }

    #[test]
    fn forgetting_and_moving_all_keep_the_map_consistent() {
        let mut map = TabContainers::<char>::new(ContainerId::DEFAULT);
        let work = ContainerId::new(1);
        let shopping = ContainerId::new(2);
        map.assign('a', work);
        map.assign('b', work);
        map.assign('c', shopping);
        assert_eq!(map.tabs_in(work), vec!['a', 'b']);
        assert_eq!(map.count_in(work), 2);
        // The default never has explicit entries, so nothing is dropped.
        assert!(map.forget_all_in(ContainerId::DEFAULT).is_empty());
        assert_eq!(map.len(), 3);
        assert_eq!(map.move_all(work, shopping), 2);
        assert_eq!(map.count_in(work), 0);
        assert_eq!(map.tabs_in(shopping), vec!['a', 'b', 'c']);
        assert_eq!(map.forget('a'), Some(shopping));
        assert_eq!(map.forget('a'), None);
        assert_eq!(map.forget_all_in(shopping), vec!['b', 'c']);
        assert!(map.is_empty());
    }

    #[test]
    fn retaining_live_tabs_clears_entries_for_reused_keys() {
        let mut map = TabContainers::<u32>::new(ContainerId::DEFAULT);
        let work = ContainerId::new(1);
        map.assign(7, work);
        map.assign(8, work);
        assert_eq!(map.retain(|tab| tab == 8), vec![7]);
        assert_eq!(map.assigned_container_of(7), None);
        // 7 is a recycled id: it must not inherit the old container.
        assert_eq!(map.assign(7, ContainerId::new(2)), None);
    }

    #[test]
    fn moving_a_container_to_itself_reports_no_moves() {
        let mut map = TabContainers::<u32>::new(ContainerId::DEFAULT);
        let work = ContainerId::new(1);
        map.assign(1, work);
        map.assign(2, work);
        assert_eq!(map.move_all(work, work), 0);
        assert_eq!(map.tabs_in(work), vec![1, 2]);
        assert_eq!(map.move_all(ContainerId::DEFAULT, ContainerId::DEFAULT), 0);
    }

    #[test]
    fn moving_to_the_default_removes_the_entries() {
        let mut map = TabContainers::<u32>::new(ContainerId::DEFAULT);
        let work = ContainerId::new(1);
        map.assign(1, work);
        map.assign(2, work);
        assert_eq!(map.move_all(work, ContainerId::DEFAULT), 2);
        assert!(map.is_empty());
    }

    #[test]
    fn setting_the_default_reports_every_reinterpreted_tab() {
        let mut map = TabContainers::<u32>::new(ContainerId::DEFAULT);
        let work = ContainerId::new(1);
        let shopping = ContainerId::new(2);
        map.assign(1, work);
        map.assign(2, shopping);

        // 1 stays in Work, 2 was already in Shopping (its entry becomes
        // implicit), 3 and 4 were unassigned and used to mean Personal.
        assert_eq!(map.set_default(shopping, [1, 2, 3, 4]), vec![3, 4]);
        assert_eq!(map.default_container(), shopping);
        assert_eq!(map.container_of(1), work);
        assert_eq!(map.assigned_container_of(2), None);
        assert_eq!(map.container_of(2), shopping);

        // The same default again reinterprets nothing.
        assert!(map.set_default(shopping, [1, 2, 3, 4]).is_empty());

        // Back to a fresh default: every unassigned tab is reported again.
        let banking = ContainerId::new(3);
        map.assign(4, banking);
        assert_eq!(map.set_default(banking, [1, 2, 3, 4]), vec![2, 3]);
        assert_eq!(map.assigned_container_of(4), None);
        assert_eq!(map.container_of(4), banking);
    }

    #[test]
    fn iteration_is_in_insertion_order() {
        let mut map = TabContainers::<u32>::new(ContainerId::DEFAULT);
        let work = ContainerId::new(1);
        let shopping = ContainerId::new(2);
        map.assign(3, work);
        map.assign(1, shopping);
        map.assign(3, shopping);
        assert_eq!(
            map.iter().collect::<Vec<_>>(),
            vec![(3, shopping), (1, shopping)]
        );
    }
}
