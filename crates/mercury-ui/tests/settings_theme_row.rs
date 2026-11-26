// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#![cfg(feature = "test-support")]
//! The Theme row of the Appearance section at the narrowest settings window (560 px, lane
//! `polish-1`, task 5). The combo must fit inside the page's padding and keep a usable width, so
//! a narrow window never clips the list it controls.

mod common;

use common::a11y;
use i_slint_backend_testing::AccessibleRole as Role;
use mercury_settings::AppearanceSettings;
use mercury_ui::settings_sections::{appearance, section};
use mercury_ui::SettingsWindow;
use mercury_appearance::panels::layout_panel::layout_panel;

/// The narrowest settings window (`min-width: 560px`), tall enough for the Appearance section.
const NARROW: (f32, f32) = (560.0, 800.0);

/// The page's padding on each side (`padding: 24px` of the settings page).
const PAGE_PADDING: f32 = 24.0;

/// The narrowest a list may be and still be usable.
const MIN_COMBO_WIDTH: f32 = 140.0;

#[test]
fn the_theme_list_fits_the_narrowest_settings_window() {
    a11y::init();
    let window = SettingsWindow::new().expect("a window");
    window.set_section(section::APPEARANCE);
    window.set_theme_index(0);
    window.set_show_bookmarks_bar(true);
    appearance::fill(
        &window,
        &layout_panel(&AppearanceSettings::default(), true),
    );
    a11y::open_window(&window, NARROW.0, NARROW.1);

    let (width, _) = a11y::window_size(&window);
    let nodes = a11y::reading_order(&window);
    let theme = a11y::node_in(&nodes, Role::Combobox, "Theme");
    let rect = theme.rect();

    assert!(
        rect.right() <= width - PAGE_PADDING,
        "the Theme list ends at {} px, past the page's right edge at {} px",
        rect.right(),
        width - PAGE_PADDING
    );
    assert!(
        rect.width >= MIN_COMBO_WIDTH,
        "the Theme list is {} px wide, narrower than {MIN_COMBO_WIDTH} px",
        rect.width
    );
}
