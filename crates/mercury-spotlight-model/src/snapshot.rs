// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! One snapshot of what should be in the index.

use std::collections::HashSet;

use crate::index::ProfileKey;
use crate::page::{Domain, Item, Page};

/// The most items in one snapshot.
pub const MAX_ITEMS: usize = 2_000;

/// The most history items in one snapshot (bookmarks may use the rest of [`MAX_ITEMS`]).
pub const MAX_HISTORY_ITEMS: usize = 1_000;

/// The items that should be in the index, in the order they are offered: bookmarks first, then
/// history. Built by [`snapshot()`]; compared by [`diff()`](crate::diff).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    items: Vec<Item>,
}

impl Snapshot {
    /// The items, bookmarks first.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// How many items there are.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether there is nothing to index.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The item with `identifier`, if this snapshot has it (a Spotlight result is resolved
    /// through this).
    pub fn find(&self, identifier: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.identifier == identifier)
    }
}

/// The snapshot for the store's pages: `bookmarks` first (each kept once by URL), then
/// `history`, up to [`MAX_ITEMS`] in all and [`MAX_HISTORY_ITEMS`] history items.
///
/// `profile` namespaces every item identifier (see [`ProfileKey`]), so two profiles' snapshots
/// never share an identifier. Pages that may not be indexed ([`is_indexable`]) are skipped, and
/// a URL that is in both lists appears once, as its bookmark: the user chose to keep it, and one
/// result is enough. Bookmarks are not capped below the total, so a full bookmark list can leave
/// no room for history.
pub fn snapshot(profile: &ProfileKey, bookmarks: &[Page<'_>], history: &[Page<'_>]) -> Snapshot {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for page in bookmarks {
        if items.len() == MAX_ITEMS {
            break;
        }
        if let Some(item) = Item::new(Domain::Bookmarks, profile, page)
            && seen.insert(item.identifier.clone())
        {
            items.push(item);
        }
    }
    let mut history_items = 0;
    for page in history {
        if items.len() == MAX_ITEMS || history_items == MAX_HISTORY_ITEMS {
            break;
        }
        if let Some(item) = Item::new(Domain::History, profile, page)
            && seen.insert(item.identifier.clone())
        {
            history_items += 1;
            items.push(item);
        }
    }
    Snapshot { items }
}
