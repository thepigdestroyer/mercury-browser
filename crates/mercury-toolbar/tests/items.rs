// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The item registry: ids, the spec table, and the two special kinds.

use std::collections::HashSet;

use mercury_toolbar::ToolbarItem;

#[test]
fn every_id_is_unique_and_round_trips() {
    let ids: HashSet<&str> = ToolbarItem::ALL.iter().map(|item| item.id()).collect();
    assert_eq!(ids.len(), ToolbarItem::ALL.len());
    for item in ToolbarItem::ALL {
        assert_eq!(ToolbarItem::from_id(item.id()), Some(item));
    }
}

#[test]
fn the_registry_is_the_spec_table() {
    let ids: Vec<&str> = ToolbarItem::ALL.iter().map(|item| item.id()).collect();
    assert_eq!(
        ids,
        [
            "back",
            "forward",
            "reload",
            "home",
            "new_tab",
            "tab_search",
            "tab_overview",
            "sidebar_toggle",
            "bookmarks",
            "history",
            "downloads",
            "find",
            "zoom",
            "share",
            "settings",
            "space",
            "flexible_space",
            "browser_menu",
        ]
    );
}

#[test]
fn the_browser_menu_is_the_only_item_that_cannot_be_removed() {
    for item in ToolbarItem::ALL {
        assert_eq!(
            item.removable(),
            item != ToolbarItem::BrowserMenu,
            "{item:?}"
        );
    }
}

#[test]
fn spacers_are_space_and_flexible_space() {
    for item in ToolbarItem::ALL {
        assert_eq!(
            item.is_spacer(),
            matches!(item, ToolbarItem::Space | ToolbarItem::FlexibleSpace),
            "{item:?}"
        );
    }
}

#[test]
fn unknown_ids_are_none() {
    for id in ["", "address", "BACK", "back ", "security", "future_item"] {
        assert_eq!(ToolbarItem::from_id(id), None, "{id:?}");
    }
}
