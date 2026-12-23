// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The rows every overlay is built from (task 8): one `hub_ring::rows_with` call per sync, reused
//! for the dock, the dial and (in slice B) Orbit, plus the dial's rest face taken from the active
//! tab.
//! The single [`RowStyle`] lives here too: it is rebuilt only when the scheme or the palette
//! changes, and every colour of the overlays is read through it.

use std::cell::RefCell;
use std::time::SystemTime;

use mercury_ui::window_layout::{DialFace, WindowRows};
use mercury_ui::{ChromePalette, MainWindow};
use slint::ComponentHandle;
use talaria_core::{BrowserController, LoadState};

use crate::hub_ring::{RowSettings, RowStyle};

/// What the style depends on: the scheme and the colours the overlays are drawn from.
#[derive(Clone, Debug, PartialEq)]
struct StyleKey {
    dark: bool,
    popup_background: slint::Color,
    text: slint::Color,
}

impl StyleKey {
    fn of(window: &MainWindow) -> StyleKey {
        let palette = window.global::<ChromePalette>();
        StyleKey {
            dark: palette.get_dark(),
            popup_background: palette.get_popup_background(),
            text: palette.get_text(),
        }
    }
}

/// The one style and its key, so it is rebuilt only on a theme change.
pub(crate) struct SharedRows {
    style: RefCell<RowStyle>,
    key: RefCell<StyleKey>,
    /// The ring input of the last rows call, so a sync while the ring is open reuses it
    /// (one `hub_ring::rows` per sync).
    last_input: RefCell<Option<mercury_ui::hub_ring::HubRingInput>>,
}

impl SharedRows {
    pub(crate) fn new(window: &MainWindow) -> Self {
        Self {
            style: RefCell::new(RowStyle::from_window(window)),
            key: RefCell::new(StyleKey::of(window)),
            last_input: RefCell::new(None),
        }
    }

    /// The style for the window's live palette, rebuilt only if it changed.
    pub(crate) fn style(&self, window: &MainWindow) -> RowStyle {
        let current = StyleKey::of(window);
        if *self.key.borrow() != current {
            *self.style.borrow_mut() = RowStyle::from_window(window);
            *self.key.borrow_mut() = current;
        }
        *self.style.borrow()
    }

    /// The ring's input: one `hub_ring::rows_with` call, previews included (the ring is about to
    /// show them).
    pub(crate) fn hub_input(
        &self,
        window: &MainWindow,
        controller: &BrowserController,
    ) -> mercury_ui::hub_ring::HubRingInput {
        self.rows(window, controller, true)
    }

    /// One rows call; the tab snapshots (a pixel copy each) only while the ring is open.
    fn rows(
        &self,
        window: &MainWindow,
        controller: &BrowserController,
        previews: bool,
    ) -> mercury_ui::hub_ring::HubRingInput {
        let style = self.style(window);
        let settings = RowSettings {
            previews,
            // "See everything" is drawn while Orbit is on in this window (slice B).
            orbit_available: crate::layout_switch::with_layout(|switch| {
                switch.plan.borrow().orbit_enabled
            })
            .unwrap_or(false),
            ..RowSettings::default()
        };
        let input = crate::hub_ring::rows_with(controller, SystemTime::now(), &style, &settings);
        *self.last_input.borrow_mut() = Some(input.clone());
        input
    }

    /// The ring input of the last rows call (the same one, not a second build).
    pub(crate) fn last_hub_input(&self) -> Option<mercury_ui::hub_ring::HubRingInput> {
        self.last_input.borrow().clone()
    }

    /// The rows of the window now: one `hub_ring::rows`, then the dial's face.
    pub(crate) fn window_rows(
        &self,
        window: &MainWindow,
        controller: &BrowserController,
    ) -> WindowRows {
        let style = self.style(window);
        // The ring's previews are only needed while it is open.
        let previews = window.global::<mercury_ui::HubRingBridge>().get_hub_open();
        let input = self.rows(window, controller, previews);
        WindowRows {
            groups: input.groups,
            tabs: input.tabs,
            dark: style.dark,
            // The dock centres in the window's content width.
            container_width: window
                .window()
                .size()
                .to_logical(window.window().scale_factor())
                .width,
            // The dial overlays the page, so its fan is fitted to the page area.
            area: (window.get_web_view_width(), window.get_web_view_height()),
            // ⌥ key badges: the ⌥ hook is input-hooks' (slice B).
            held: false,
            show_keys: false,
            // No reduce-motion setting in this version (the components' property says so).
            reduce_motion: false,
            dial: dial_face(controller, &style),
        }
    }
}

/// The dial's rest face from the active tab: its group's colour, its favicon (or the host's first
/// letter), and its load state.
fn dial_face(controller: &BrowserController, style: &RowStyle) -> DialFace {
    let state = controller.active_state();
    let group = controller
        .group_of(controller.active_tab_id())
        .and_then(|id| controller.group(id));
    let host = url_host(state.url());
    let loading = matches!(state.load_state(), LoadState::Loading);
    DialFace {
        active_colour: group
            .map(|group| crate::hub_ring::group_row_colour(group.colour, style))
            .unwrap_or_default(),
        favicon: state
            .page_icon()
            .map(crate::ui_sync::slint_image_from_page_icon),
        fallback_letter: host
            .chars()
            .next()
            .map(|first| first.to_uppercase().to_string())
            .unwrap_or_default()
            .into(),
        loading,
        // Servo reports no load progress: -1 (unknown) while loading, as the ring's rows do.
        progress: if loading { -1.0 } else { 0.0 },
        // The dial's accessible name (corner_dial::dial_label): "Tab dial", the group, the load.
        label: mercury_ui::corner_dial::dial_label(
            group.map(|group| group.name.as_str()),
            loading,
            -1.0,
        ),
    }
}

/// The host of an address, for the dial's fallback letter.
fn url_host(address: &str) -> String {
    url::Url::parse(address)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_owned))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use mercury_ui::ChromeTheme;
    use talaria_core::BrowserEvent;

    use super::*;

    fn window(theme: ChromeTheme) -> MainWindow {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        window.global::<ChromePalette>().set_theme(theme);
        window
    }

    /// The width of every dock pill the window holds now.
    fn pill_widths(window: &MainWindow) -> Vec<f32> {
        use slint::Model;
        window
            .global::<mercury_ui::DockBridge>()
            .get_pills()
            .iter()
            .map(|pill| pill.width)
            .collect()
    }

    #[test]
    fn one_rows_call_per_sync_writes_nothing_when_nothing_changed() {
        let window = window(ChromeTheme::Light);
        let shared = SharedRows::new(&window);
        let feed = mercury_ui::window_layout::WindowFeed::install(
            &window,
            mercury_ui::ring_bands::metrics(),
        );
        let mut controller = BrowserController::default();
        let first = controller.active_tab_id();
        controller.open_tab();
        controller
            .create_group(&[first], Some("Work"), None, SystemTime::now())
            .expect("a group");
        let rows = shared.window_rows(&window, &controller);
        feed.set_rows(&window, &rows);
        let before = pill_widths(&window);
        assert!(!before.is_empty());
        // The same rows again: the feed's key check leaves every model alone.
        feed.set_rows(&window, &rows);
        assert_eq!(pill_widths(&window), before);
    }

    #[test]
    fn dial_face_has_the_active_groups_colour() {
        let window = window(ChromeTheme::Light);
        let shared = SharedRows::new(&window);
        let mut controller = BrowserController::default();
        let tab = controller.active_tab_id();
        let rose = talaria_core::GroupColour::Preset(talaria_core::GroupPreset::Rose);
        let group = controller
            .create_group(&[tab], Some("Work"), Some(rose), SystemTime::now())
            .expect("the group is made");
        let rows = shared.window_rows(&window, &controller);
        let style = shared.style(&window);
        assert_eq!(
            rows.dial.active_colour,
            crate::hub_ring::group_row_colour(rose, &style)
        );
        assert_eq!(rows.dial.label, "Tab dial, Work");
        assert!(!rows.dial.loading);
        // The group's tab is the active one, so the dial faces it.
        assert_eq!(controller.group_of(tab), Some(group));
    }

    #[test]
    fn dial_face_follows_the_active_tab() {
        let window = window(ChromeTheme::Light);
        let shared = SharedRows::new(&window);
        let mut controller = BrowserController::default();
        let first = controller.active_tab_id();
        let second = controller.open_tab();
        assert!(controller.handle_event(
            second,
            BrowserEvent::AddressChanged {
                url: "https://example.test/".into()
            }
        ));
        controller.select_tab(second);
        let rows = shared.window_rows(&window, &controller);
        assert_eq!(rows.dial.fallback_letter, "E");
        controller.select_tab(first);
        let rows = shared.window_rows(&window, &controller);
        assert_eq!(rows.dial.fallback_letter, "");
    }
}
