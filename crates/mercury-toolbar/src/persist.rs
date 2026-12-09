// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The saved toolbar shape, and the repairs a damaged or newer file gets when it loads.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::item::ToolbarItem;
use crate::layout::{MAX_ITEMS_PER_REGION, ToolbarLayout, ToolbarRegion};

/// The longest id a note shows, in characters. A damaged file can hold any string.
const NOTE_ID_CHARS: usize = 32;

/// The `appearance.toolbar` object of `settings.json`: the two ordered id lists, as saved.
///
/// The ids are strings on purpose (open-ended values): a file written by a later Mercury that
/// knows more items still loads here. An id this version does not know is dropped with a
/// [`ToolbarNote`] when the layout is read back, and the older version saves the repaired file.
///
/// `Default` is the default layout, not two empty lists, so a settings file without a
/// `toolbar` key gets today's toolbar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredToolbar {
    /// The items before the address field.
    pub leading: Vec<String>,
    /// The items after the address field.
    pub trailing: Vec<String>,
}

impl Default for StoredToolbar {
    fn default() -> Self {
        Self::from_layout(&ToolbarLayout::default())
    }
}

impl StoredToolbar {
    /// The saved form of a layout.
    pub fn from_layout(layout: &ToolbarLayout) -> Self {
        Self {
            leading: layout
                .leading()
                .iter()
                .map(|item| item.id().to_owned())
                .collect(),
            trailing: layout
                .trailing()
                .iter()
                .map(|item| item.id().to_owned())
                .collect(),
        }
    }

    /// The layout these lists name, repaired, with one note per change.
    ///
    /// The rules, in this order:
    ///
    /// 1. an id this version does not know is dropped;
    /// 2. a repeated id is dropped (the first occurrence, across both regions, wins);
    /// 3. items past [`MAX_ITEMS_PER_REGION`] in one region are dropped;
    /// 4. the browser menu in the leading region is moved to the end of trailing;
    /// 5. a missing browser menu is appended to trailing; when trailing is full, its last item
    ///    is dropped first.
    pub fn into_layout(self) -> (ToolbarLayout, Vec<ToolbarNote>) {
        let mut notes = Vec::new();
        let mut seen = HashSet::new();
        let leading = read_region(&self.leading, ToolbarRegion::Leading, &mut seen, &mut notes);
        let trailing = read_region(
            &self.trailing,
            ToolbarRegion::Trailing,
            &mut seen,
            &mut notes,
        );
        let mut leading = cap_region(leading, ToolbarRegion::Leading, &mut notes);
        let mut trailing = cap_region(trailing, ToolbarRegion::Trailing, &mut notes);

        move_leading_menu(&mut leading, &mut trailing, &mut notes);

        finish(leading, trailing, notes)
    }
}

/// Applies the required-browser-menu rules to repaired regions.
fn finish(
    leading: Vec<ToolbarItem>,
    mut trailing: Vec<ToolbarItem>,
    mut notes: Vec<ToolbarNote>,
) -> (ToolbarLayout, Vec<ToolbarNote>) {
    if !trailing.contains(&ToolbarItem::BrowserMenu) {
        make_room(&mut trailing, &mut notes);
        trailing.push(ToolbarItem::BrowserMenu);
        notes.push(ToolbarNote::BrowserMenuRestored);
    }
    (ToolbarLayout::from_regions(leading, trailing), notes)
}

/// Moves a browser menu found in leading to the end of trailing: one change, one note.
fn move_leading_menu(
    leading: &mut Vec<ToolbarItem>,
    trailing: &mut Vec<ToolbarItem>,
    notes: &mut Vec<ToolbarNote>,
) {
    let Some(index) = leading
        .iter()
        .position(|item| *item == ToolbarItem::BrowserMenu)
    else {
        return;
    };
    leading.remove(index);
    notes.push(ToolbarNote::BrowserMenuMovedToTrailing);
    make_room(trailing, notes);
    trailing.push(ToolbarItem::BrowserMenu);
}

/// Frees the last place of a full region for the browser menu, noting the item it drops.
fn make_room(trailing: &mut Vec<ToolbarItem>, notes: &mut Vec<ToolbarNote>) {
    if trailing.len() >= MAX_ITEMS_PER_REGION
        && let Some(displaced) = trailing.pop()
    {
        notes.push(ToolbarNote::BrowserMenuDisplaced { item: displaced });
    }
}

/// Reads one region's ids, dropping the unknown and repeated ones and noting each drop.
fn read_region(
    ids: &[String],
    region: ToolbarRegion,
    seen: &mut HashSet<ToolbarItem>,
    notes: &mut Vec<ToolbarNote>,
) -> Vec<ToolbarItem> {
    let mut kept = Vec::new();
    for id in ids {
        let Some(item) = ToolbarItem::from_id(id) else {
            notes.push(ToolbarNote::UnknownItem {
                id: id.clone(),
                region,
            });
            continue;
        };
        if !seen.insert(item) {
            notes.push(ToolbarNote::DuplicateItem {
                id: item.id().to_owned(),
                region,
            });
            continue;
        }
        kept.push(item);
    }
    kept
}

/// Truncates one repaired region at [`MAX_ITEMS_PER_REGION`], noting how many it dropped.
fn cap_region(
    mut items: Vec<ToolbarItem>,
    region: ToolbarRegion,
    notes: &mut Vec<ToolbarNote>,
) -> Vec<ToolbarItem> {
    if items.len() > MAX_ITEMS_PER_REGION {
        let dropped = items.len() - MAX_ITEMS_PER_REGION;
        items.truncate(MAX_ITEMS_PER_REGION);
        notes.push(ToolbarNote::TooManyItems { region, dropped });
    }
    items
}

/// One repair the saved toolbar needed when it loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolbarNote {
    /// The id is not an item this version knows; it was dropped.
    UnknownItem {
        /// The dropped id, as the file had it.
        id: String,
        /// The region it was in.
        region: ToolbarRegion,
    },
    /// The id appeared more than once; this occurrence was dropped.
    DuplicateItem {
        /// The repeated id.
        id: String,
        /// The region the dropped occurrence was in.
        region: ToolbarRegion,
    },
    /// The region held more than [`MAX_ITEMS_PER_REGION`] items; the rest were dropped.
    TooManyItems {
        /// The region.
        region: ToolbarRegion,
        /// How many items were dropped.
        dropped: usize,
    },
    /// The browser menu was in the leading region; it was moved to the end of trailing.
    BrowserMenuMovedToTrailing,
    /// The browser menu was missing; it was added to the end of trailing.
    BrowserMenuRestored,
    /// The browser menu needed the last trailing place, so this item was dropped.
    BrowserMenuDisplaced {
        /// The dropped item.
        item: ToolbarItem,
    },
}

impl ToolbarNote {
    /// The settings field the repair belongs to, for the `Repair` the settings store shows.
    pub fn field(&self) -> &'static str {
        match self {
            Self::UnknownItem { region, .. }
            | Self::DuplicateItem { region, .. }
            | Self::TooManyItems { region, .. } => match region {
                ToolbarRegion::Leading => "appearance.toolbar.leading",
                ToolbarRegion::Trailing => "appearance.toolbar.trailing",
            },
            Self::BrowserMenuMovedToTrailing
            | Self::BrowserMenuRestored
            | Self::BrowserMenuDisplaced { .. } => "appearance.toolbar.trailing",
        }
    }
}

impl fmt::Display for ToolbarNote {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownItem { id, region } => write!(
                formatter,
                "{} is not a toolbar item this version knows; dropped it from the {} region",
                quoted_short(id),
                region.id()
            ),
            Self::DuplicateItem { id, region } => write!(
                formatter,
                "{} appears more than once; dropped this one from the {} region",
                quoted_short(id),
                region.id()
            ),
            Self::TooManyItems { region, dropped } => write!(
                formatter,
                "the {} region had more than {MAX_ITEMS_PER_REGION} items; dropped {dropped}",
                region.id()
            ),
            Self::BrowserMenuMovedToTrailing => write!(
                formatter,
                "the browser menu is required after the address field; moved it there"
            ),
            Self::BrowserMenuRestored => write!(
                formatter,
                "the browser menu is required; added it after the address field"
            ),
            Self::BrowserMenuDisplaced { item } => write!(
                formatter,
                "the browser menu needed the last place of the trailing region; removed {}",
                item.id()
            ),
        }
    }
}

/// The id as a quoted string, shortened to [`NOTE_ID_CHARS`] characters for display.
fn quoted_short(id: &str) -> String {
    let mut characters = id.chars();
    let kept: String = characters.by_ref().take(NOTE_ID_CHARS).collect();
    if characters.next().is_some() {
        format!("{kept:?}…")
    } else {
        format!("{kept:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_over_the_cap_is_truncated_after_repairs() {
        let mut notes = Vec::new();
        let kept = cap_region(
            vec![ToolbarItem::Space; MAX_ITEMS_PER_REGION + 2],
            ToolbarRegion::Leading,
            &mut notes,
        );
        assert_eq!(kept.len(), MAX_ITEMS_PER_REGION);
        assert_eq!(
            notes,
            [ToolbarNote::TooManyItems {
                region: ToolbarRegion::Leading,
                dropped: 2,
            }]
        );
    }

    #[test]
    fn a_region_at_the_cap_is_kept_whole() {
        let mut notes = Vec::new();
        let kept = cap_region(
            vec![ToolbarItem::Space; MAX_ITEMS_PER_REGION],
            ToolbarRegion::Trailing,
            &mut notes,
        );
        assert_eq!(kept.len(), MAX_ITEMS_PER_REGION);
        assert!(notes.is_empty());
    }

    #[test]
    fn moving_the_leading_menu_is_one_change_with_one_note() {
        let mut leading = vec![ToolbarItem::BrowserMenu, ToolbarItem::Back];
        let mut trailing = vec![ToolbarItem::Downloads];
        let mut notes = Vec::new();
        move_leading_menu(&mut leading, &mut trailing, &mut notes);
        assert_eq!(leading, [ToolbarItem::Back]);
        assert_eq!(
            trailing,
            [
                ToolbarItem::Downloads,
                ToolbarItem::BrowserMenu
            ]
        );
        assert_eq!(notes, [ToolbarNote::BrowserMenuMovedToTrailing]);
    }

    #[test]
    fn moving_the_leading_menu_into_a_full_region_displaces_one_item() {
        let mut leading = vec![ToolbarItem::BrowserMenu];
        let mut trailing = vec![ToolbarItem::Space; MAX_ITEMS_PER_REGION];
        trailing[0] = ToolbarItem::Downloads;
        let mut notes = Vec::new();
        move_leading_menu(&mut leading, &mut trailing, &mut notes);
        assert!(leading.is_empty());
        assert_eq!(trailing.len(), MAX_ITEMS_PER_REGION);
        assert_eq!(trailing.last(), Some(&ToolbarItem::BrowserMenu));
        assert_eq!(
            notes,
            [
                ToolbarNote::BrowserMenuMovedToTrailing,
                ToolbarNote::BrowserMenuDisplaced {
                    item: ToolbarItem::Space
                },
            ]
        );
    }

    #[test]
    fn a_full_trailing_region_makes_room_for_the_browser_menu() {
        // The registry has fewer items than the cap, so the full state is built directly: this
        // tests the required-item rule, not the no-duplicates invariant.
        let mut trailing = vec![ToolbarItem::Space; MAX_ITEMS_PER_REGION];
        trailing[0] = ToolbarItem::Downloads;
        let (layout, notes) = finish(Vec::new(), trailing, Vec::new());
        assert_eq!(layout.trailing().len(), MAX_ITEMS_PER_REGION);
        assert_eq!(layout.trailing().last(), Some(&ToolbarItem::BrowserMenu));
        assert_eq!(
            notes,
            [
                ToolbarNote::BrowserMenuDisplaced {
                    item: ToolbarItem::Space
                },
                ToolbarNote::BrowserMenuRestored,
            ]
        );
    }
}
