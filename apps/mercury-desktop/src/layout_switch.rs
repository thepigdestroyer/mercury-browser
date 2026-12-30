// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The layout switch, desktop side: pushes the plan into the window, keeps the tab pill in step
//! with the tabs, saves the window's own choice and answers the View menu.
//!
//! - [`connect`] runs once from `main.rs`: it installs the pill's driver, subscribes to the
//!   settings and pushes the plan. This module holds the state for the run.
//! - [`push_plan`] is the one place that writes the plan into the window; [`menu_state`] is what
//!   the View menu reads, set beside it and whenever the pill's size changes.
//!
//! What the menus and the shortcuts call ([`toggle_tabs`], [`toggle_small`]) acts on the window it
//! is given; without the pill it does nothing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mercury_ui::window_layout::{Platform, WindowChrome};
use mercury_ui::{MainWindow, settings_sections::TAB_GROUP_INTERFACE_LIVE};
use slint::ComponentHandle;
use talaria_core::BrowserController;

mod chrome;
mod focus_host;
mod menu_state;
mod pill;
mod push;

pub(crate) use chrome::{
    apply_title_bar_attributes, integrated_title_bar, native_title_bar_from_env,
};
pub(crate) use menu_state::{LayoutMenuState, menu_state, set_menu_state};

use crate::cli::LaunchOptions;
use crate::settings::SettingsHandle;
use pill::PillDriver;

struct LayoutSwitch {
    controller: Rc<RefCell<BrowserController>>,
    pill: Rc<PillDriver>,
}

thread_local! {
    /// The layout of this window, once `connect` ran: the callbacks and the menu read it.
    static LAYOUT: RefCell<Option<Rc<LayoutSwitch>>> = const { RefCell::new(None) };
}

/// The layout of this window, if one is installed.
fn current() -> Option<Rc<LayoutSwitch>> {
    LAYOUT.with(|layout| layout.borrow().clone())
}

/// Whether the interface is live here: the shipped flag, or (an automated run only) the
/// debug-only `MERCURY_LAYOUT_SWITCH_LIVE`. It never changes during a run.
pub(crate) fn interface_live(options: &LaunchOptions) -> bool {
    TAB_GROUP_INTERFACE_LIVE
        || (options.is_automated() && std::env::var_os("MERCURY_LAYOUT_SWITCH_LIVE").is_some())
}

/// The platform of this run, for the plan's integrated title bar.
pub(crate) fn platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Other
    }
}

/// Installs the layout on `window` and keeps it for the run.
pub(crate) fn connect(
    window: &MainWindow,
    controller: Rc<RefCell<BrowserController>>,
    settings: &Rc<SettingsHandle>,
    options: &LaunchOptions,
    web_view_focused: Rc<Cell<bool>>,
) {
    let switch = Rc::new(LayoutSwitch {
        pill: PillDriver::install(window, Rc::clone(&controller), web_view_focused),
        controller,
    });
    LAYOUT.with(|layout| *layout.borrow_mut() = Some(Rc::clone(&switch)));
    if interface_live(options) {
        crate::input_hooks::register_card_host(Rc::new(pill::KeysOnPill {
            window: window.as_weak(),
            driver: Rc::downgrade(&switch.pill),
        }));
        crate::input_hooks::register_focus_host(Rc::new(focus_host::FocusSeam {
            window: window.as_weak(),
        }));
    }

    // The integrated title bar's drag area: empty chrome moves or zooms the window.
    let weak = window.as_weak();
    window.on_window_drag_requested(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = weak.upgrade() {
            chrome::drag(window.window());
        }
    });
    let weak = window.as_weak();
    window.on_window_zoom_requested(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = weak.upgrade() {
            chrome::zoom(window.window());
        }
    });

    let live = interface_live(options);
    push_plan(window, settings, &session_chrome(window), live);
    let (weak, settings_for_push) = (window.as_weak(), Rc::downgrade(settings));
    settings.subscribe(move || {
        if let (Some(window), Some(settings)) = (weak.upgrade(), settings_for_push.upgrade()) {
            push_plan(&window, &settings, &session_chrome(&window), live);
        }
    });
}

/// The window's own session values, read from the session file's saved layout.
fn session_chrome(window: &MainWindow) -> WindowChrome {
    WindowChrome {
        pill_small: crate::session::saved_layout(window).dock_shrunk,
    }
}

/// Pushes the plan for these settings and session values into the window.
pub(crate) fn push_plan(
    window: &MainWindow,
    settings: &SettingsHandle,
    session: &WindowChrome,
    interface_live: bool,
) {
    let appearance = settings.settings().appearance;
    let chrome = mercury_ui::window_layout::plan(&appearance, session, interface_live, platform());
    push::push(window, &chrome);
    if let Some(switch) = current() {
        switch.pill.keep_small(window, chrome.pill_small);
    }
    set_menu_state(LayoutMenuState {
        pill_available: chrome.show_pill,
        pill_small: chrome.pill_small,
    });
}

/// The tabs changed: the pill shows them as they are now.
pub(crate) fn sync(window: &MainWindow, controller: &BrowserController) {
    if let Some(switch) = current() {
        switch.pill.sync(window, controller);
    }
}

/// The theme or the screen changed, and the planets' pictures with it.
pub(crate) fn refresh(window: &MainWindow) {
    if let Some(switch) = current()
        && let Ok(controller) = switch.controller.try_borrow()
    {
        switch.pill.sync(window, &controller);
    }
}

/// Puts what depends on the window's size back in its place after a resize: the planets' pictures,
/// when the window is on another screen now, and the traffic lights, which AppKit moves to where
/// its own title bar would have them.
pub(crate) fn window_resized(window: &MainWindow) {
    refresh(window);
    #[cfg(target_os = "macos")]
    if window.get_window_controls_inset() > 0.0 {
        chrome::centre_traffic_lights(push::controls_row_height(window));
    }
}

/// Makes room for the traffic lights and centres them once the `NSWindow` is known, which it is not
/// yet when the first plan is pushed.
#[cfg(target_os = "macos")]
pub(crate) fn window_known(window: &MainWindow) {
    if window.get_window_controls_inset() > 0.0 {
        window.set_window_controls_inset(chrome::controls_inset());
        chrome::centre_traffic_lights(push::controls_row_height(window));
    }
}

/// The page is being read or typed in, or no longer: the pill makes room, or comes back.
pub(crate) fn page_in_use(window: &MainWindow, in_use: bool) {
    if let Some(switch) = current() {
        switch.pill.set_page_in_use(window, in_use);
    }
}

/// View > Show Tabs.
pub(crate) fn toggle_tabs(window: &MainWindow) {
    if let Some(switch) = current().filter(|_| window.get_pill_shown()) {
        switch.pill.toggle_panel(window);
    }
}

/// View > Shrink Tab Bar, and Enlarge Tab Bar while it is small.
pub(crate) fn toggle_small(window: &MainWindow) {
    if let Some(switch) = current().filter(|_| window.get_pill_shown()) {
        let small = !switch.pill.kept_small();
        switch.pill.keep_small(window, small);
        crate::session::set_dock_shrunk(window, small);
        set_menu_state(LayoutMenuState {
            pill_small: small,
            ..menu_state()
        });
    }
}
