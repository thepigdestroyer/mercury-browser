// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The toolbar's two regions and the rules that keep a layout valid.

use std::fmt;

use crate::item::ToolbarItem;

/// The most items one toolbar region holds, the browser menu included.
pub const MAX_ITEMS_PER_REGION: usize = 24;

/// One of the two regions around the address field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ToolbarRegion {
    /// The items before the address field.
    Leading,
    /// The items after the address field.
    Trailing,
}

impl ToolbarRegion {
    /// Both regions, in visual order.
    pub const ALL: [ToolbarRegion; 2] = [Self::Leading, Self::Trailing];

    /// The id used in notes and in the interface: `"leading"` or `"trailing"`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Leading => "leading",
            Self::Trailing => "trailing",
        }
    }
}

/// Why a toolbar edit was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarEditError {
    /// The browser menu must stay on the toolbar.
    NotRemovable,
    /// The browser menu lives in the trailing region only.
    CannotLead,
    /// The target region already holds [`MAX_ITEMS_PER_REGION`] items.
    RegionFull,
}

impl fmt::Display for ToolbarEditError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRemovable => write!(formatter, "the browser menu cannot be removed"),
            Self::CannotLead => write!(formatter, "the browser menu stays after the address field"),
            Self::RegionFull => write!(
                formatter,
                "this part of the toolbar is full ({MAX_ITEMS_PER_REGION} items)"
            ),
        }
    }
}

impl std::error::Error for ToolbarEditError {}

/// The toolbar's items in their two regions, in the order they are drawn.
///
/// The leading region is drawn before the address field and the trailing region after it. An
/// item in neither region is not on the toolbar: it is in the customise palette, which is how
/// visibility is stored.
///
/// Every method keeps these invariants:
///
/// - no item appears twice;
/// - each region holds at most [`MAX_ITEMS_PER_REGION`] items;
/// - [`ToolbarItem::BrowserMenu`] appears exactly once, in the trailing region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolbarLayout {
    leading: Vec<ToolbarItem>,
    trailing: Vec<ToolbarItem>,
}

impl Default for ToolbarLayout {
    /// Today's toolbar as items: back, forward and reload before the address field; downloads
    /// and the browser menu after it.
    fn default() -> Self {
        Self {
            leading: vec![ToolbarItem::Back, ToolbarItem::Forward, ToolbarItem::Reload],
            trailing: vec![ToolbarItem::Downloads, ToolbarItem::BrowserMenu],
        }
    }
}

impl ToolbarLayout {
    /// The items before the address field, in order.
    pub fn leading(&self) -> &[ToolbarItem] {
        &self.leading
    }

    /// The items after the address field, in order.
    pub fn trailing(&self) -> &[ToolbarItem] {
        &self.trailing
    }

    /// The items of one region, in order.
    pub fn region(&self, region: ToolbarRegion) -> &[ToolbarItem] {
        match region {
            ToolbarRegion::Leading => &self.leading,
            ToolbarRegion::Trailing => &self.trailing,
        }
    }

    /// Every item on the toolbar, leading region then trailing region.
    pub fn items(&self) -> impl Iterator<Item = ToolbarItem> + '_ {
        self.leading.iter().chain(self.trailing.iter()).copied()
    }

    /// Whether the item is on the toolbar.
    pub fn contains(&self, item: ToolbarItem) -> bool {
        self.region_of(item).is_some()
    }

    /// The region the item is in, or `None` when it is not on the toolbar.
    pub fn region_of(&self, item: ToolbarItem) -> Option<ToolbarRegion> {
        if self.leading.contains(&item) {
            Some(ToolbarRegion::Leading)
        } else if self.trailing.contains(&item) {
            Some(ToolbarRegion::Trailing)
        } else {
            None
        }
    }

    /// How many items are on the toolbar.
    pub fn len(&self) -> usize {
        self.leading.len() + self.trailing.len()
    }

    /// Whether the toolbar holds no items.
    ///
    /// Always `false` for a layout built by this crate: the browser menu is required.
    pub fn is_empty(&self) -> bool {
        self.leading.is_empty() && self.trailing.is_empty()
    }

    /// Puts the item at `index` in the region, moving it first if it is already on the toolbar.
    ///
    /// `index` is the position among the region's items after the move and is clamped to the
    /// region's length, so an index past the end means "last". The address field is not an item
    /// and has no index.
    ///
    /// # Errors
    ///
    /// [`ToolbarEditError::CannotLead`] for the browser menu in the leading region, and
    /// [`ToolbarEditError::RegionFull`] when the item is not already in the target region and
    /// that region holds [`MAX_ITEMS_PER_REGION`] items.
    pub fn place(
        &mut self,
        item: ToolbarItem,
        region: ToolbarRegion,
        index: usize,
    ) -> Result<(), ToolbarEditError> {
        if item == ToolbarItem::BrowserMenu && region == ToolbarRegion::Leading {
            return Err(ToolbarEditError::CannotLead);
        }
        let source = self.region_of(item);
        if source != Some(region) && self.region(region).len() >= MAX_ITEMS_PER_REGION {
            return Err(ToolbarEditError::RegionFull);
        }
        if let Some(source) = source {
            self.region_mut(source)
                .retain(|candidate| *candidate != item);
        }
        let index = index.min(self.region(region).len());
        self.region_mut(region).insert(index, item);
        Ok(())
    }

    /// Takes the item off the toolbar; nothing happens when it is not there.
    ///
    /// # Errors
    ///
    /// [`ToolbarEditError::NotRemovable`] for the browser menu.
    pub fn remove(&mut self, item: ToolbarItem) -> Result<(), ToolbarEditError> {
        if !item.removable() {
            return Err(ToolbarEditError::NotRemovable);
        }
        if let Some(region) = self.region_of(item) {
            self.region_mut(region)
                .retain(|candidate| *candidate != item);
        }
        Ok(())
    }

    /// Restores the default layout.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The layout the version 1 settings imply.
    ///
    /// Version 1 stored only `show_home_button`. When it was on, the home item goes after
    /// reload in the leading region; when it was off, the result is [`Default`].
    ///
    /// This is a one-shot constructor, not a merge: call it only when the file has no
    /// `appearance.toolbar` key. [`from_saved_or_v1`](Self::from_saved_or_v1) is that guard.
    pub fn from_v1(show_home_button: bool) -> Self {
        let mut layout = Self::default();
        if show_home_button {
            let index = layout
                .leading
                .iter()
                .position(|item| *item == ToolbarItem::Reload)
                .map_or(layout.leading.len(), |position| position + 1);
            layout.leading.insert(index, ToolbarItem::Home);
        }
        layout
    }

    /// The layout a settings file implies: `saved` when the file already has an
    /// `appearance.toolbar`, else the version 1 migration of `show_home_button`.
    ///
    /// The migration runs once. Once a file stores a toolbar, the old home-button flag is
    /// never read again, so a later edit (home removed or moved) is not clobbered on load.
    pub fn from_saved_or_v1(saved: Option<Self>, show_home_button: bool) -> Self {
        saved.unwrap_or_else(|| Self::from_v1(show_home_button))
    }

    /// Builds a layout from lists that have already been repaired.
    ///
    /// Crate-internal: [`StoredToolbar::into_layout`](crate::StoredToolbar::into_layout) is the
    /// only caller, and it guarantees the invariants first.
    pub(crate) fn from_regions(leading: Vec<ToolbarItem>, trailing: Vec<ToolbarItem>) -> Self {
        debug_assert!(
            trailing.contains(&ToolbarItem::BrowserMenu),
            "the repair keeps the browser menu"
        );
        debug_assert!(
            leading.len() <= MAX_ITEMS_PER_REGION && trailing.len() <= MAX_ITEMS_PER_REGION,
            "the repair caps both regions"
        );
        Self { leading, trailing }
    }

    fn region_mut(&mut self, region: ToolbarRegion) -> &mut Vec<ToolbarItem> {
        match region {
            ToolbarRegion::Leading => &mut self.leading,
            ToolbarRegion::Trailing => &mut self.trailing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_region_refuses_a_new_item_but_still_reorders() {
        // The registry has fewer items than the cap, so the full state is built directly: this
        // tests the cap check, not the no-duplicates invariant.
        let mut layout = ToolbarLayout {
            leading: vec![ToolbarItem::Back; MAX_ITEMS_PER_REGION],
            trailing: vec![ToolbarItem::BrowserMenu],
        };
        assert_eq!(
            layout.place(ToolbarItem::Forward, ToolbarRegion::Leading, 0),
            Err(ToolbarEditError::RegionFull)
        );
        assert_eq!(
            layout.place(ToolbarItem::Back, ToolbarRegion::Leading, 5),
            Ok(())
        );
    }

    #[test]
    fn a_full_region_refuses_a_move_from_the_other_region() {
        // Built directly: the registry has fewer items than the cap. Back is already on the
        // toolbar, so only the cross-region cap check can refuse this move; without it the
        // trailing region would hold a 25th item.
        let mut trailing = vec![ToolbarItem::Space; MAX_ITEMS_PER_REGION - 1];
        trailing.push(ToolbarItem::BrowserMenu);
        let mut layout = ToolbarLayout {
            leading: vec![ToolbarItem::Back],
            trailing,
        };
        assert_eq!(
            layout.place(ToolbarItem::Back, ToolbarRegion::Trailing, 0),
            Err(ToolbarEditError::RegionFull)
        );
        assert_eq!(layout.trailing().len(), MAX_ITEMS_PER_REGION);
        assert_eq!(layout.leading(), [ToolbarItem::Back]);
    }
}
