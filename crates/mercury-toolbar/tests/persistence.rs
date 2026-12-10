// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Saving the toolbar as JSON and repairing what comes back.

use mercury_toolbar::{
    MAX_ITEMS_PER_REGION, StoredToolbar, ToolbarItem, ToolbarLayout, ToolbarNote, ToolbarRegion,
};

fn stored(leading: &[&str], trailing: &[&str]) -> StoredToolbar {
    StoredToolbar {
        leading: leading.iter().map(|id| (*id).to_owned()).collect(),
        trailing: trailing.iter().map(|id| (*id).to_owned()).collect(),
    }
}

fn edited_layout() -> ToolbarLayout {
    let mut layout = ToolbarLayout::default();
    layout
        .place(ToolbarItem::NewTab, ToolbarRegion::Leading, 0)
        .unwrap();
    layout
        .place(ToolbarItem::BrowserMenu, ToolbarRegion::Trailing, 0)
        .unwrap();
    layout.remove(ToolbarItem::Downloads).unwrap();
    layout
        .place(ToolbarItem::FlexibleSpace, ToolbarRegion::Trailing, 1)
        .unwrap();
    layout
}

#[test]
fn a_layout_round_trips_through_json() {
    for layout in [ToolbarLayout::default(), edited_layout()] {
        let text = serde_json::to_string(&StoredToolbar::from_layout(&layout)).unwrap();
        let read: StoredToolbar = serde_json::from_str(&text).unwrap();
        let (back, notes) = read.into_layout();
        assert_eq!(back, layout);
        assert!(notes.is_empty(), "{notes:?}");
    }
}

#[test]
fn the_json_shape_is_the_documented_one() {
    let text =
        serde_json::to_string(&StoredToolbar::from_layout(&ToolbarLayout::default())).unwrap();
    assert_eq!(
        text,
        r#"{"leading":["back","forward","reload"],"trailing":["downloads","browser_menu"]}"#
    );
}

#[test]
fn a_missing_key_is_the_default_layout() {
    let read: StoredToolbar = serde_json::from_str("{}").unwrap();
    assert_eq!(read, StoredToolbar::default());
    let (layout, notes) = read.into_layout();
    assert_eq!(layout, ToolbarLayout::default());
    assert!(notes.is_empty());
}

#[test]
fn explicit_empty_lists_keep_only_the_browser_menu() {
    let (layout, notes) = stored(&[], &[]).into_layout();
    assert!(layout.leading().is_empty());
    assert_eq!(layout.trailing(), [ToolbarItem::BrowserMenu]);
    assert_eq!(notes, [ToolbarNote::BrowserMenuRestored]);
}

#[test]
fn an_unknown_id_is_dropped_with_a_note() {
    let (layout, notes) = stored(&["back", "future_item"], &["browser_menu"]).into_layout();
    assert_eq!(layout.leading(), [ToolbarItem::Back]);
    assert_eq!(
        notes,
        [ToolbarNote::UnknownItem {
            id: "future_item".to_owned(),
            region: ToolbarRegion::Leading,
        }]
    );
    assert_eq!(notes[0].field(), "appearance.toolbar.leading");
}

#[test]
fn the_address_is_an_unknown_id() {
    let (layout, notes) = stored(&["address"], &["browser_menu"]).into_layout();
    assert!(layout.leading().is_empty());
    assert_eq!(
        notes,
        [ToolbarNote::UnknownItem {
            id: "address".to_owned(),
            region: ToolbarRegion::Leading,
        }]
    );
}

#[test]
fn a_long_id_is_shortened_in_display_only() {
    let long = "x".repeat(100);
    let (_, notes) = stored(&[long.as_str()], &["browser_menu"]).into_layout();
    let ToolbarNote::UnknownItem { id, .. } = &notes[0] else {
        panic!("expected an unknown item, got {:?}", notes[0]);
    };
    assert_eq!(id, &long);
    let shown = notes[0].to_string();
    assert!(shown.contains('…'), "{shown}");
    assert!(!shown.contains(&long), "{shown}");
}

#[test]
fn a_duplicate_is_dropped_across_regions() {
    let (layout, notes) = stored(&["back", "back"], &["back", "browser_menu"]).into_layout();
    assert_eq!(layout.leading(), [ToolbarItem::Back]);
    assert_eq!(layout.trailing(), [ToolbarItem::BrowserMenu]);
    assert_eq!(
        notes,
        [
            ToolbarNote::DuplicateItem {
                id: "back".to_owned(),
                region: ToolbarRegion::Leading,
            },
            ToolbarNote::DuplicateItem {
                id: "back".to_owned(),
                region: ToolbarRegion::Trailing,
            },
        ]
    );
    assert_eq!(notes[0].field(), "appearance.toolbar.leading");
    assert_eq!(notes[1].field(), "appearance.toolbar.trailing");
}

#[test]
fn duplicates_are_dropped_before_the_cap() {
    // 26 raw entries, cycled over the 17 non-menu items: the spec drops duplicates first, so
    // every one fits and no cap note is emitted. Capping the raw list first would drop two.
    let ids: Vec<String> = ToolbarItem::ALL
        .iter()
        .filter(|item| **item != ToolbarItem::BrowserMenu)
        .map(|item| item.id().to_owned())
        .cycle()
        .take(MAX_ITEMS_PER_REGION + 2)
        .collect();
    let (layout, notes) = StoredToolbar {
        leading: ids,
        trailing: vec!["browser_menu".to_owned()],
    }
    .into_layout();
    assert_eq!(layout.leading().len(), ToolbarItem::ALL.len() - 1);
    assert_eq!(layout.trailing(), [ToolbarItem::BrowserMenu]);
    assert!(
        !notes
            .iter()
            .any(|note| matches!(note, ToolbarNote::TooManyItems { .. })),
        "{notes:?}"
    );
    assert_eq!(
        notes
            .iter()
            .filter(|note| matches!(note, ToolbarNote::DuplicateItem { .. }))
            .count(),
        9
    );
}

#[test]
fn unknown_ids_past_the_raw_cap_do_not_discard_known_items() {
    // A file from a later Mercury: 23 ids this version does not know, then two it does. The raw
    // list is 25 long, but unknown ids are dropped first, so both known items fit.
    let mut leading = vec!["future_item".to_owned(); MAX_ITEMS_PER_REGION - 1];
    leading.push("back".to_owned());
    leading.push("forward".to_owned());
    let (layout, notes) = StoredToolbar {
        leading,
        trailing: vec!["browser_menu".to_owned()],
    }
    .into_layout();
    assert_eq!(layout.leading(), [ToolbarItem::Back, ToolbarItem::Forward]);
    assert_eq!(layout.trailing(), [ToolbarItem::BrowserMenu]);
    assert!(
        !notes
            .iter()
            .any(|note| matches!(note, ToolbarNote::TooManyItems { .. })),
        "{notes:?}"
    );
    assert_eq!(
        notes
            .iter()
            .filter(|note| matches!(note, ToolbarNote::UnknownItem { .. }))
            .count(),
        MAX_ITEMS_PER_REGION - 1
    );
}

#[test]
fn a_browser_menu_in_leading_moves_to_trailing() {
    let (layout, notes) = stored(&["browser_menu", "back"], &[]).into_layout();
    assert_eq!(layout.leading(), [ToolbarItem::Back]);
    assert_eq!(layout.trailing(), [ToolbarItem::BrowserMenu]);
    assert_eq!(notes, [ToolbarNote::BrowserMenuMovedToTrailing]);
    assert_eq!(notes[0].field(), "appearance.toolbar.trailing");
}

#[test]
fn a_missing_browser_menu_is_restored_at_the_end() {
    let (layout, notes) = stored(&["back"], &["downloads"]).into_layout();
    assert_eq!(
        layout.trailing(),
        [ToolbarItem::Downloads, ToolbarItem::BrowserMenu]
    );
    assert_eq!(notes, [ToolbarNote::BrowserMenuRestored]);
}

#[test]
fn malformed_json_of_the_wrong_type_is_an_error_not_a_panic() {
    for text in [
        r#"{"leading": 1}"#,
        r#"{"leading": null}"#,
        r#"{"trailing": 7}"#,
        r#"{"trailing": {}}"#,
    ] {
        assert!(
            serde_json::from_str::<StoredToolbar>(text).is_err(),
            "{text} should not parse"
        );
    }

    #[derive(serde::Deserialize)]
    struct WithToolbar {
        #[serde(default)]
        toolbar: StoredToolbar,
    }

    assert!(serde_json::from_str::<WithToolbar>(r#"{"toolbar": 7}"#).is_err());
    let read: WithToolbar = serde_json::from_str("{}").unwrap();
    assert_eq!(read.toolbar, StoredToolbar::default());
}

#[test]
fn every_note_names_a_toolbar_field() {
    let notes = [
        ToolbarNote::UnknownItem {
            id: "x".to_owned(),
            region: ToolbarRegion::Leading,
        },
        ToolbarNote::DuplicateItem {
            id: "back".to_owned(),
            region: ToolbarRegion::Trailing,
        },
        ToolbarNote::TooManyItems {
            region: ToolbarRegion::Trailing,
            dropped: 1,
        },
        ToolbarNote::BrowserMenuMovedToTrailing,
        ToolbarNote::BrowserMenuRestored,
        ToolbarNote::BrowserMenuDisplaced {
            item: ToolbarItem::Downloads,
        },
    ];
    for note in notes {
        assert!(
            note.field().starts_with("appearance.toolbar."),
            "{note:?}: {}",
            note.field()
        );
        assert!(!note.to_string().is_empty());
    }
}
