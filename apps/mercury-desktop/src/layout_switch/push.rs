// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The plan into the window: one function writes the `MainWindow` properties of the `ChromePlan`,
//! so the layout, the tab row, the tab pill and the traffic-light inset always agree with each
//! other and with the stored settings.

use mercury_ui::MainWindow;
use mercury_ui::window_layout::ChromePlan;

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

/// Writes `chrome` into the window.
pub(super) fn push(window: &MainWindow, chrome: &ChromePlan) {
    window.set_layout(chrome.layout.to_slint());
    window.set_tab_row_shown(chrome.show_tab_row);
    window.set_pill_shown(chrome.show_pill);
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
}

#[cfg(test)]
mod tests {
    use mercury_ui::window_layout::WindowChrome;
    use mercury_ui::{MainWindow, WindowLayout};

    use crate::layout_switch::{menu_state, push_plan};
    use crate::settings::SettingsHandle;

    fn window() -> MainWindow {
        crate::settings::tests::init_slint();
        MainWindow::new().expect("the main window can be created")
    }

    #[test]
    fn default_settings_push_the_mercury_plan_when_live() {
        let window = window();
        push_plan(
            &window,
            &SettingsHandle::start(None),
            &WindowChrome::default(),
            true,
        );
        assert_eq!(window.get_layout(), WindowLayout::Mercury);
        assert!(!window.get_tab_row_shown());
        assert!(window.get_pill_shown());
        assert!(menu_state().pill_available);
    }

    #[test]
    fn not_live_pushes_todays_window() {
        let window = window();
        push_plan(
            &window,
            &SettingsHandle::start(None),
            &WindowChrome::default(),
            false,
        );
        assert_eq!(window.get_layout(), WindowLayout::Classic);
        assert!(window.get_tab_row_shown());
        assert!(!window.get_pill_shown());
        assert_eq!(window.get_window_controls_inset(), 0.0);
        assert!(!menu_state().pill_available);
    }

    #[test]
    fn a_settings_change_to_classic_shows_the_tab_row() {
        let window = window();
        let settings = SettingsHandle::start(None);
        push_plan(&window, &settings, &WindowChrome::default(), true);
        assert!(!window.get_tab_row_shown(), "Mercury hides the row");
        settings.update(|settings| settings.appearance.layout = "classic".to_owned());
        push_plan(&window, &settings, &WindowChrome::default(), true);
        assert_eq!(window.get_layout(), WindowLayout::Classic);
        assert!(window.get_tab_row_shown());
    }

    #[test]
    fn mercury_without_the_pill_shows_the_tab_row() {
        let window = window();
        let settings = SettingsHandle::start(None);
        settings.update(|settings| settings.appearance.tab_groups.dock = false);
        push_plan(&window, &settings, &WindowChrome::default(), true);
        assert!(!window.get_pill_shown());
        assert!(window.get_tab_row_shown());
    }

    #[test]
    fn a_pill_that_was_kept_small_stays_small() {
        let window = window();
        let session = WindowChrome {
            pill_small: Some(true),
        };
        push_plan(&window, &SettingsHandle::start(None), &session, true);
        assert!(menu_state().pill_small);
    }
}
