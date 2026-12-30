// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The plan into the window (task 7): one function writes the `MainWindow` properties of the
//! `ChromePlan` and hands it to the feed, so the layout, the tab row, the hub, the dock, the dial
//! and the traffic-light inset always agree with each other and with the stored settings.

use mercury_ui::MainWindow;
use mercury_ui::window_layout::{ChromePlan, WindowFeed};

/// The height of the chrome row that the traffic lights are in: the tab row in Classic, the
/// toolbar in Mercury.
#[cfg(target_os = "macos")]
pub(super) fn controls_row_height(window: &MainWindow) -> f32 {
    use slint::Global as _;
    let metrics = mercury_ui::ChromeMetrics::get(window);
    match window.get_layout() {
        mercury_ui::WindowLayout::Classic => metrics.get_tab_row_height(),
        mercury_ui::WindowLayout::Mercury => metrics.get_toolbar_height(),
    }
}

/// Writes `chrome` into the window and the feed.
pub(crate) fn push(window: &MainWindow, feed: &WindowFeed, chrome: &ChromePlan) {
    window.set_layout(chrome.layout.to_slint());
    window.set_tab_row_shown(chrome.show_tab_row);
    window.set_hub_shown(chrome.show_hub);
    window.set_dock_shown(chrome.show_dock);
    window.set_dial_shown(chrome.show_dial);
    // The traffic lights are inside the first chrome row only when the OS title bar is gone.
    window.set_window_controls_inset(if chrome.integrated_title_bar {
        super::chrome::controls_inset()
    } else {
        0.0
    });
    #[cfg(target_os = "macos")]
    if chrome.integrated_title_bar {
        super::chrome::centre_traffic_lights(controls_row_height(window));
    }
    feed.set_plan(window, chrome);
    // The dock's initial band (the session value) is settled at once; later changes animate
    // through the driver's timer.
    if let Some(switch) = super::current() {
        if switch.dock.shrunk() != chrome.dock_starts_shrunk {
            switch.dock.reset(window, chrome.dock_starts_shrunk);
        }
        window.set_dock_band(switch.dock.reserved_band());
    }
}

#[cfg(test)]
mod tests {
    use mercury_ui::window_layout::{WindowChrome, WindowFeed};
    use mercury_ui::{MainWindow, WindowLayout};

    use crate::settings::SettingsHandle;

    fn window() -> (MainWindow, WindowFeed) {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        let feed = WindowFeed::install(&window, mercury_ui::ring_bands::metrics());
        (window, feed)
    }

    #[test]
    fn default_settings_push_the_mercury_plan_when_live() {
        let (window, feed) = window();
        let settings = SettingsHandle::start(None);
        crate::layout_switch::push_plan(&window, &feed, &settings, &WindowChrome::default(), true);
        assert_eq!(window.get_layout(), WindowLayout::Mercury);
        assert!(!window.get_tab_row_shown());
        assert!(window.get_hub_shown());
        assert!(window.get_dock_shown());
        assert!(window.get_dial_shown());
    }

    #[test]
    fn not_live_pushes_todays_window() {
        let (window, feed) = window();
        let settings = SettingsHandle::start(None);
        crate::layout_switch::push_plan(&window, &feed, &settings, &WindowChrome::default(), false);
        assert_eq!(window.get_layout(), WindowLayout::Classic);
        assert!(window.get_tab_row_shown());
        assert!(!window.get_hub_shown());
        assert!(!window.get_dock_shown());
        assert!(!window.get_dial_shown());
        assert_eq!(window.get_window_controls_inset(), 0.0);
    }

    #[test]
    fn a_settings_change_to_classic_shows_the_tab_row() {
        let (window, feed) = window();
        let settings = SettingsHandle::start(None);
        crate::layout_switch::push_plan(&window, &feed, &settings, &WindowChrome::default(), true);
        assert!(!window.get_tab_row_shown(), "Mercury hides the row");
        settings.update(|settings| settings.appearance.layout = "classic".to_owned());
        crate::layout_switch::push_plan(&window, &feed, &settings, &WindowChrome::default(), true);
        assert_eq!(window.get_layout(), WindowLayout::Classic);
        assert!(window.get_tab_row_shown());
    }

    #[test]
    fn mercury_with_neither_dock_nor_hub_shows_the_tab_row() {
        let (window, feed) = window();
        let settings = SettingsHandle::start(None);
        settings.update(|settings| {
            settings.appearance.tab_groups.dock = false;
            settings.appearance.tab_groups.ring = false;
        });
        crate::layout_switch::push_plan(&window, &feed, &settings, &WindowChrome::default(), true);
        assert!(!window.get_dock_shown());
        assert!(!window.get_hub_shown());
        assert!(window.get_tab_row_shown());
    }

    #[test]
    fn a_session_dock_shrunk_reaches_the_plan() {
        let (window, feed) = window();
        let settings = SettingsHandle::start(None);
        let session = WindowChrome {
            dock_shrunk: Some(true),
            dial_corner: Some("bottom_left".to_owned()),
        };
        crate::layout_switch::push_plan(&window, &feed, &settings, &session, true);
        // No layout is installed in this test, so only the plan itself is checked.
        let plan = mercury_ui::window_layout::plan(
            &settings.settings().appearance,
            &session,
            true,
            crate::layout_switch::platform(),
        );
        assert!(plan.dock_starts_shrunk);
        assert_eq!(
            plan.dial_corner,
            mercury_ui::corner_dial::corner_from_name("bottom_left").expect("a corner")
        );
    }
}
