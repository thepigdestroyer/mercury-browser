// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! What the new tab start page tells an assistive technology: the search field's name, and one
//! button per tile named by its title (or its URL when it has none), including a full row of
//! MAX_TILES tiles. The harness is inline, so the build script gives test builds Slint's debug info
//! (`SLINT_EMIT_DEBUG_INFO`) for `ElementHandle` to see its elements.

mod common;

use common::a11y;
use i_slint_backend_testing::AccessibleRole;
use slint::{ModelRc, VecModel};

slint::slint! {
    import { NewTabPage, NewTabTileData } from "../ui/new-tab/new-tab-page.slint";

    export component Harness inherits Window {
        in property <[NewTabTileData]> tiles;
        width: 900px;
        height: 600px;

        page := NewTabPage {
            width: parent.width;
            height: parent.height;
            tiles: root.tiles;
        }
    }
}

fn tile(title: &str, url: &str, initial: &str) -> NewTabTileData {
    NewTabTileData {
        title: title.into(),
        url: url.into(),
        source: 1,
        initial: initial.into(),
    }
}

fn tiles(tiles: Vec<NewTabTileData>) -> ModelRc<NewTabTileData> {
    ModelRc::new(VecModel::from(tiles))
}

#[test]
fn the_start_page_names_its_search_field_and_every_tile() {
    a11y::init();
    let harness = Harness::new().expect("the harness builds");
    harness.set_tiles(tiles(vec![
        tile("Mercury", "https://mercury.example/", "M"),
        tile("", "https://untitled.example/", "U"),
    ]));
    a11y::open_window(&harness, 900.0, 600.0);

    // The search field is a text input with its own name, not the placeholder.
    let field = a11y::control(
        &harness,
        AccessibleRole::TextInput,
        "Search or enter address",
    );
    assert_eq!(field.accessible_label().unwrap(), "Search or enter address");

    // A tile is a button named by its title, or by its URL when it has none.
    let titled = a11y::control(&harness, AccessibleRole::Button, "Mercury");
    assert_eq!(titled.accessible_label().unwrap(), "Mercury");
    let untitled = a11y::control(
        &harness,
        AccessibleRole::Button,
        "https://untitled.example/",
    );
    assert_eq!(
        untitled.accessible_label().unwrap(),
        "https://untitled.example/"
    );

    // A full row: every one of the MAX_TILES tiles is in the tree with its own name.
    let max = talaria_core::MAX_TILES;
    harness.set_tiles(tiles(
        (0..max)
            .map(|i| tile(&format!("Site {i}"), &format!("https://s{i}.example/"), "S"))
            .collect(),
    ));
    for i in 0..max {
        let handle = a11y::control(&harness, AccessibleRole::Button, &format!("Site {i}"));
        assert_eq!(handle.accessible_label().unwrap(), format!("Site {i}"));
    }
}
