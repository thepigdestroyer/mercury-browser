// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The index changes between two snapshots.

use std::collections::{HashMap, HashSet};

use crate::page::Item;
use crate::snapshot::Snapshot;

/// What the index needs: items to add or replace (by identifier) and identifiers to delete.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Items to index (new or changed), in snapshot order.
    pub upsert: Vec<Item>,
    /// Identifiers to remove, sorted.
    pub remove: Vec<String>,
}

impl Changes {
    /// Whether the index is already right.
    pub fn is_empty(&self) -> bool {
        self.upsert.is_empty() && self.remove.is_empty()
    }
}

/// The smallest set of changes that turns an index holding `before` into one holding `after`.
///
/// Items are compared whole (domain, title, description, URL) by identifier, so a renamed
/// bookmark or a URL that moved from history to bookmarks is an upsert of the same identifier,
/// not a delete and an add. A removal names one item by its identifier, which starts with the
/// profile key, so it reaches only this profile's item even when the system index is shared.
pub fn diff(before: &Snapshot, after: &Snapshot) -> Changes {
    let old: HashMap<&str, &Item> = before
        .items()
        .iter()
        .map(|item| (item.identifier.as_str(), item))
        .collect();
    let upsert = after
        .items()
        .iter()
        .filter(|item| old.get(item.identifier.as_str()).copied() != Some(item))
        .cloned()
        .collect();
    let kept: HashSet<&str> = after
        .items()
        .iter()
        .map(|item| item.identifier.as_str())
        .collect();
    let mut remove: Vec<String> = before
        .items()
        .iter()
        .filter(|item| !kept.contains(item.identifier.as_str()))
        .map(|item| item.identifier.clone())
        .collect();
    remove.sort();
    Changes { upsert, remove }
}
