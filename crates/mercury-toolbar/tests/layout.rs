// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The layout model: placing, moving, removing, and the invariants.

use std::collections::HashSet;

use mercury_toolbar::{
    MAX_ITEMS_PER_REGION, ToolbarEditError, ToolbarItem, ToolbarLayout, ToolbarRegion,
};

/// Every invariant the type promises, checked through the public API.
fn assert_valid(layout: &ToolbarLayout) {
    let mut seen = HashSet::new();
    for item in layout.items() {
        assert!(seen.insert(item), "{item:?} appears twice");
    }
    assert!(
        layout.leading().len() <= MAX_ITEMS_PER_REGION,
        "leading: {}",
        layout.leading().len()
    );
    assert!(
        layout.trailing().len() <= MAX_ITEMS_PER_REGION,
        "trailing: {}",
        layout.trailing().len()
    );
    assert_eq!(
        layout
            .items()
            .filter(|item| *item == ToolbarItem::BrowserMenu)
            .count(),
        1,
        "exactly one browser menu"
    );
    assert!(layout.trailing().contains(&ToolbarItem::BrowserMenu));
    assert_eq!(layout.len(), layout.items().count());
}

#[test]
fn the_default_is_todays_toolbar() {
    let layout = ToolbarLayout::default();
    assert_eq!(
        layout.leading(),
        [ToolbarItem::Back, ToolbarItem::Forward, ToolbarItem::Reload]
    );
    assert_eq!(
        layout.trailing(),
        [ToolbarItem::Downloads, ToolbarItem::BrowserMenu]
    );
    assert_eq!(layout.items().count(), 5);
    assert!(!layout.is_empty());
    assert_valid(&layout);
}

#[test]
fn place_inserts_at_the_index_in_each_region() {
    let mut layout = ToolbarLayout::default();
    layout
        .place(ToolbarItem::NewTab, ToolbarRegion::Leading, 0)
        .unwrap();
    assert_eq!(layout.leading()[0], ToolbarItem::NewTab);
    layout
        .place(ToolbarItem::Find, ToolbarRegion::Trailing, 1)
        .unwrap();
    assert_eq!(
        layout.trailing(),
        [
            ToolbarItem::Downloads,
            ToolbarItem::Find,
            ToolbarItem::BrowserMenu
        ]
    );
    assert_valid(&layout);
}

#[test]
fn place_moves_an_item_between_regions() {
    let mut layout = ToolbarLayout::default();
    layout
        .place(ToolbarItem::Back, ToolbarRegion::Trailing, 0)
        .unwrap();
    assert_eq!(
        layout.region_of(ToolbarItem::Back),
        Some(ToolbarRegion::Trailing)
    );
    assert!(!layout.leading().contains(&ToolbarItem::Back));
    assert_eq!(layout.trailing()[0], ToolbarItem::Back);
    assert_valid(&layout);
}

#[test]
fn place_reorders_inside_a_region() {
    let mut layout = ToolbarLayout::default();
    layout
        .place(ToolbarItem::Reload, ToolbarRegion::Leading, 0)
        .unwrap();
    assert_eq!(
        layout.leading(),
        [ToolbarItem::Reload, ToolbarItem::Back, ToolbarItem::Forward]
    );
    assert_valid(&layout);
}

#[test]
fn place_clamps_an_index_past_the_end() {
    let mut layout = ToolbarLayout::default();
    layout
        .place(ToolbarItem::Home, ToolbarRegion::Leading, 99)
        .unwrap();
    assert_eq!(*layout.leading().last().unwrap(), ToolbarItem::Home);
    assert_valid(&layout);
}

#[test]
fn the_browser_menu_cannot_lead() {
    let mut layout = ToolbarLayout::default();
    assert_eq!(
        layout.place(ToolbarItem::BrowserMenu, ToolbarRegion::Leading, 0),
        Err(ToolbarEditError::CannotLead)
    );
    assert_valid(&layout);
}

#[test]
fn the_browser_menu_can_move_inside_trailing() {
    let mut layout = ToolbarLayout::default();
    layout
        .place(ToolbarItem::BrowserMenu, ToolbarRegion::Trailing, 0)
        .unwrap();
    assert_eq!(layout.trailing()[0], ToolbarItem::BrowserMenu);
    assert_valid(&layout);
}

#[test]
fn the_browser_menu_cannot_be_removed() {
    let mut layout = ToolbarLayout::default();
    assert_eq!(
        layout.remove(ToolbarItem::BrowserMenu),
        Err(ToolbarEditError::NotRemovable)
    );
    assert_valid(&layout);
}

#[test]
fn remove_is_idempotent_for_the_other_items() {
    let mut layout = ToolbarLayout::default();
    layout.remove(ToolbarItem::Downloads).unwrap();
    assert!(!layout.contains(ToolbarItem::Downloads));
    layout.remove(ToolbarItem::Downloads).unwrap();
    assert_valid(&layout);
}

#[test]
fn reset_restores_the_default() {
    let mut layout = ToolbarLayout::default();
    layout
        .place(ToolbarItem::Settings, ToolbarRegion::Leading, 0)
        .unwrap();
    layout.remove(ToolbarItem::Downloads).unwrap();
    layout.reset();
    assert_eq!(layout, ToolbarLayout::default());
}

#[test]
fn region_of_and_contains_follow_the_lists() {
    let mut layout = ToolbarLayout::default();
    assert_eq!(
        layout.region_of(ToolbarItem::Back),
        Some(ToolbarRegion::Leading)
    );
    assert_eq!(
        layout.region_of(ToolbarItem::BrowserMenu),
        Some(ToolbarRegion::Trailing)
    );
    assert_eq!(layout.region_of(ToolbarItem::Share), None);
    assert!(layout.contains(ToolbarItem::Downloads));
    assert!(!layout.contains(ToolbarItem::Share));
    layout
        .place(ToolbarItem::Share, ToolbarRegion::Leading, 0)
        .unwrap();
    assert_eq!(
        layout.region_of(ToolbarItem::Share),
        Some(ToolbarRegion::Leading)
    );
    for region in ToolbarRegion::ALL {
        assert_eq!(
            layout.region(region).len(),
            match region {
                ToolbarRegion::Leading => layout.leading().len(),
                ToolbarRegion::Trailing => layout.trailing().len(),
            }
        );
    }
}

#[test]
fn from_v1_follows_the_old_home_button() {
    assert_eq!(ToolbarLayout::from_v1(false), ToolbarLayout::default());
    let layout = ToolbarLayout::from_v1(true);
    assert_eq!(
        layout.leading(),
        [
            ToolbarItem::Back,
            ToolbarItem::Forward,
            ToolbarItem::Reload,
            ToolbarItem::Home
        ]
    );
    assert_valid(&layout);
}

#[test]
fn a_saved_toolbar_is_not_migrated_twice() {
    // The first load of a v1 file: no toolbar key, so the old home-button flag migrates it.
    let migrated = ToolbarLayout::from_saved_or_v1(None, true);
    assert!(migrated.contains(ToolbarItem::Home));
    // The migrated toolbar is saved; the next load sees it and must ignore the old flag.
    assert_eq!(
        ToolbarLayout::from_saved_or_v1(Some(migrated.clone()), true),
        migrated
    );
    // A v2 edit (home removed) survives even though the old flag is still true.
    let mut edited = migrated;
    edited.remove(ToolbarItem::Home).unwrap();
    assert_eq!(
        ToolbarLayout::from_saved_or_v1(Some(edited.clone()), true),
        edited
    );
    assert!(!ToolbarLayout::from_saved_or_v1(Some(edited), true).contains(ToolbarItem::Home));
}

#[test]
fn random_operations_keep_the_invariants() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        seed >> 33
    };
    let mut layout = ToolbarLayout::default();
    for _ in 0..500 {
        let item = ToolbarItem::ALL[(next() as usize) % ToolbarItem::ALL.len()];
        let region = if next() % 2 == 0 {
            ToolbarRegion::Leading
        } else {
            ToolbarRegion::Trailing
        };
        let index = (next() as usize) % 30;
        let result = layout.place(item, region, index);
        if item == ToolbarItem::BrowserMenu && region == ToolbarRegion::Leading {
            assert_eq!(result, Err(ToolbarEditError::CannotLead));
        }
        assert_valid(&layout);
    }
}

#[test]
fn every_item_has_a_home_region() {
    let mut layout = ToolbarLayout::default();
    for item in ToolbarItem::ALL {
        if item == ToolbarItem::BrowserMenu {
            continue;
        }
        layout.place(item, ToolbarRegion::Leading, 0).unwrap();
    }
    assert_eq!(layout.leading().len(), ToolbarItem::ALL.len() - 1);
    assert_valid(&layout);
}
