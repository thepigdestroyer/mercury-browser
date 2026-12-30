// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The layout switch, desktop side (lane layout-switch, plan tasks 7 to 9): pushes the plan into
//! the window, feeds the dock and the dial, runs the dock's settle timer, saves the per-window
//! choices and answers the View menu.
//!
//! - [`connect`] runs once from `main.rs`: it installs the [`WindowFeed`], the hub ring and the two
//!   drivers, subscribes to the settings, pushes the plan, and returns a [`LayoutSwitch`] that
//!   `post_run::RunEnd` holds for the run (like the other connectors).
//! - [`push_plan`] is the one place that writes the plan into the window; [`menu_state`] is what
//!   the View menu reads, set beside it and whenever the dock changes.
//! - The dock's settle timer ([`dock::DockDriver`]) resizes the web view once, 180 ms after a
//!   shrink or an expand, never per animation frame.
//! - The per-window `dock_shrunk` / `dial_corner` are written back through [`crate::session`].
//!
//! The three functions the menus and the shortcuts call ([`show_tab_ring`], [`toggle_dock`],
//! [`toggle_dial`]) act on the window they are given; without a live layout they do nothing.

use std::cell::RefCell;
use std::rc::Rc;

use mercury_ui::window_layout::{ChromePlan, WindowChrome, WindowFeed};
use mercury_ui::{MainWindow, settings_sections::TAB_GROUP_INTERFACE_LIVE};
use slint::ComponentHandle;
use talaria_core::BrowserController;

mod chrome; // task 7: the integrated title bar and the window drag
mod dial; // task 8: the dial's driver
mod dock; // task 8: the dock's settle timer
mod menu_state; // task 9
// slice B: Orbit's glue and the input-hooks seams over it
mod focus_host;
pub(crate) mod orbit_glue;
mod push; // task 7: the plan into the window
mod ring_host;
mod rows; // task 8: the rows every overlay is built from

pub(crate) use chrome::{
    apply_title_bar_attributes, integrated_title_bar, native_title_bar_from_env,
};
pub(crate) use dial::DialDriver;
pub(crate) use dock::DockDriver;
pub(crate) use menu_state::{LayoutMenuState, menu_state, set_menu_state};

use crate::cli::LaunchOptions;
use crate::settings::SettingsHandle;

/// What keeps the layout alive for the run: the feed (it owns the bridge handlers and models),
/// the hub ring, the rows, the dock and dial drivers, and the plan last pushed.
pub(crate) struct LayoutSwitch {
    /// The browser the callbacks act on.
    controller: Rc<RefCell<BrowserController>>,
    feed: Rc<WindowFeed>,
    /// The ring's controller, kept for the run (dropping it disconnects the popover).
    hub: mercury_ui::hub_ring::HubRing,
    rows: rows::SharedRows,
    dock: Rc<DockDriver>,
    dial: Rc<DialDriver>,
    plan: RefCell<ChromePlan>,
    /// Whether `MERCURY_LAYOUT_SWITCH_LIVE` showed the interface in an automated run.
    live: bool,
}

thread_local! {
    /// The layout of this window, once `connect` ran: the callbacks and the menu read it.
    static LAYOUT: RefCell<Option<Rc<LayoutSwitch>>> = const { RefCell::new(None) };
}

/// Runs `f` on the window's layout, if one is installed.
pub(crate) fn with_layout<R>(f: impl FnOnce(&LayoutSwitch) -> R) -> Option<R> {
    LAYOUT.with(|layout| layout.borrow().as_ref().map(|layout| f(layout)))
}

/// The layout of this window, if one is installed.
pub(crate) fn current() -> Option<Rc<LayoutSwitch>> {
    LAYOUT.with(|layout| layout.borrow().clone())
}

/// Whether the interface is live here: the shipped flag, or (an automated run only) the
/// debug-only `MERCURY_LAYOUT_SWITCH_LIVE`, so the screenshot matrix can be seen before the flag
/// is flipped. It never changes during a run.
pub(crate) fn interface_live(options: &LaunchOptions) -> bool {
    live_here(options)
}

fn live_here(options: &LaunchOptions) -> bool {
    if TAB_GROUP_INTERFACE_LIVE {
        return true;
    }
    options.is_automated() && std::env::var_os("MERCURY_LAYOUT_SWITCH_LIVE").is_some()
}

/// The platform of this run, for the plan's integrated title bar.
pub(crate) fn platform() -> mercury_ui::window_layout::Platform {
    if cfg!(target_os = "macos") {
        mercury_ui::window_layout::Platform::MacOs
    } else {
        mercury_ui::window_layout::Platform::Other
    }
}

/// Installs the layout on `window` and keeps it for the run.
pub(crate) fn connect(
    window: &MainWindow,
    controller: Rc<RefCell<BrowserController>>,
    settings: &Rc<SettingsHandle>,
    options: &LaunchOptions,
    web_view_focused: Rc<std::cell::Cell<bool>>,
) -> Rc<LayoutSwitch> {
    let feed = Rc::new(WindowFeed::install(
        window,
        mercury_ui::ring_bands::metrics(),
    ));
    let rows = rows::SharedRows::new(window);
    let live = live_here(options);

    // Orbit exists now (slice B): the ring's "See everything" opens it. The action runs at
    // click time, after `orbit_glue::connect` has installed the controller.
    let orbit_window = window.as_weak();
    let open_orbit: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(window) = orbit_window.upgrade() {
            orbit_glue::toggle(&window);
        }
    });
    let actions = crate::hub_ring::main_window_actions(
        window,
        Rc::clone(&controller),
        Rc::clone(&web_view_focused),
        Some(open_orbit),
    );
    let hub = crate::hub_ring::install(window, Rc::clone(&controller), actions);
    let dock = DockDriver::install(window, Rc::clone(&controller), Rc::clone(&web_view_focused));
    let dial = DialDriver::install(window, Rc::clone(&controller));

    // The integrated title bar's drag area: empty chrome moves or zooms the window.
    let drag_weak = window.as_weak();
    window.on_window_drag_requested(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(window) = drag_weak.upgrade() else {
            return;
        };
        chrome::drag(window.window());
    });
    let zoom_weak = window.as_weak();
    window.on_window_zoom_requested(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(window) = zoom_weak.upgrade() else {
            return;
        };
        chrome::zoom(window.window());
    });

    let switch = Rc::new(LayoutSwitch {
        controller: Rc::clone(&controller),
        feed,
        hub,
        rows,
        dock,
        dial,
        plan: RefCell::new(ChromePlan::todays_window()),
        live,
    });

    LAYOUT.with(|layout| *layout.borrow_mut() = Some(Rc::clone(&switch)));

    // The snapshot cap, now and on every change of the setting (below).
    set_snapshot_cap(settings);

    push_plan(
        window,
        &switch.feed,
        settings,
        &session_chrome(window),
        live,
    );

    let weak = window.as_weak();
    let settings_for_push = Rc::downgrade(settings);
    let switch_for_settings = Rc::clone(&switch);
    settings.subscribe(move || {
        let (Some(window), Some(settings)) = (weak.upgrade(), settings_for_push.upgrade()) else {
            return;
        };
        set_snapshot_cap(&settings);
        push_plan(
            &window,
            &switch_for_settings.feed,
            &settings,
            &session_chrome(&window),
            switch_for_settings.live,
        );
    });
    switch
}

/// The snapshot cap from the settings, in bytes.
fn set_snapshot_cap(settings: &SettingsHandle) {
    let megabytes = settings.settings().appearance.tab_groups.snapshot_cap_mb;
    let bytes = usize::from(megabytes).saturating_mul(1024 * 1024);
    crate::tab_snapshots::set_cap_bytes(bytes);
}

/// The window's own session values, read from the session file's saved layout.
pub(crate) fn session_chrome(window: &MainWindow) -> WindowChrome {
    let saved = crate::session::saved_layout(window);
    WindowChrome {
        dock_shrunk: saved.dock_shrunk,
        dial_corner: saved.dial_corner,
    }
}

/// Pushes the plan for these settings and session values into the window.
pub(crate) fn push_plan(
    window: &MainWindow,
    feed: &WindowFeed,
    settings: &SettingsHandle,
    session: &WindowChrome,
    interface_live: bool,
) {
    let appearance = settings.settings().appearance;
    let chrome = mercury_ui::window_layout::plan(&appearance, session, interface_live, platform());
    push::push(window, feed, &chrome);
    menu_plan_changed(&chrome);
    if let Some(switch) = current() {
        *switch.plan.borrow_mut() = chrome;
    }
}

/// The window's one [`crate::hub_ring::RowStyle`], rebuilt only when the palette changed.
pub(crate) fn rows_style(window: &MainWindow) -> crate::hub_ring::RowStyle {
    match current() {
        Some(switch) => switch.rows.style(window),
        None => crate::hub_ring::RowStyle::from_window(window),
    }
}

/// The rows of the window now, from one `hub_ring::rows` call, and the feed's change check.
pub(crate) fn sync(window: &MainWindow, controller: &BrowserController) {
    let Some(switch) = current() else {
        return;
    };
    let rows = switch.rows.window_rows(window, controller);
    switch.feed.set_rows(window, &rows);
    // The ring is live while it is open: the same rows keep it in step with the tabs.
    if window.global::<mercury_ui::HubRingBridge>().get_hub_open()
        && let Some(input) = switch.rows.last_hub_input()
    {
        switch.hub.set_input(input);
    }
    // Page full screen hides the dial; leaving it puts the dial's own suppression back.
    let plan = switch.plan.borrow();
    let area = (window.get_web_view_width(), window.get_web_view_height());
    let fits =
        mercury_ui::corner_dial::DialGeometry::new(area.0, area.1).fan_fits(plan.dial_corner);
    window
        .global::<mercury_ui::DialBridge>()
        .set_suppressed(dial::suppressed(
            window.get_chrome_hidden(),
            plan.show_dial,
            fits,
        ));
}

/// The rows again, for a callback that changed the dial's own inputs (it opened): the same one
/// rows call, from the controller the window was installed with.
pub(crate) fn sync_rows(window: &MainWindow) {
    let Some(switch) = current() else {
        return;
    };
    let Ok(controller) = switch.controller.try_borrow() else {
        return;
    };
    let rows = switch.rows.window_rows(window, &controller);
    switch.feed.set_rows(window, &rows);
}

/// Puts what is placed from the window's size back in its place after a resize: the dock, and the
/// traffic lights, which AppKit moves to where its own title bar would have them.
pub(crate) fn window_resized(window: &MainWindow) {
    sync_rows(window);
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

/// The caption of the fanned dial for a hovered tab, from the fan the feed built.
pub(crate) fn dial_caption(window: &MainWindow, tab: i32) -> Option<mercury_ui::DialCaption> {
    let switch = current()?;
    let _ = window;
    switch.feed.caption(tab)
}

/// The dial was dragged to another corner: saved for the window and kept in the current plan, so
/// the next push does not put it back.
pub(crate) fn dial_corner_changed(window: &MainWindow, corner: mercury_settings::DialCorner) {
    let name = mercury_ui::corner_dial::corner_name(corner);
    crate::session::set_dial_corner(window, name);
    if let Some(switch) = current() {
        switch.plan.borrow_mut().dial_corner = corner;
    }
}

/// The dock changed (a shrink, a settle): the menu reads the new state next time it opens.
pub(crate) fn menu_dock_changed() {
    let Some(switch) = current() else {
        return;
    };
    let mut state = menu_state();
    state.dock_shrunk = switch.dock.shrunk();
    set_menu_state(state);
}

/// The plan changed: the menu follows it.
pub(crate) fn menu_plan_changed(chrome: &ChromePlan) {
    set_menu_state(LayoutMenuState {
        ring_available: chrome.show_hub,
        dock_available: chrome.show_dock,
        dock_shrunk: chrome.dock_starts_shrunk,
        dial_enabled: chrome.show_dial,
        orbit_enabled: chrome.orbit_enabled,
    });
}

/// View > Show Tab Ring.
pub(crate) fn show_tab_ring(window: &MainWindow, controller: &RefCell<BrowserController>) {
    // The ring's rows are rebuilt when it opens (the feed's are only for the dock and the dial).
    if let Some(switch) = current()
        && let Ok(controller) = controller.try_borrow()
    {
        let input = switch.rows.hub_input(window, &controller);
        switch.hub.set_input(input);
    }
    window.invoke_show_tab_ring();
}

/// View > Shrink Dock / Show Dock (⌃⌘B).
pub(crate) fn toggle_dock(window: &MainWindow, _controller: &RefCell<BrowserController>) {
    if let Some(switch) = current() {
        switch.dock.toggle(window);
    }
}

/// View > Show Tab Dial (⌘⇧E).
pub(crate) fn toggle_dial(window: &MainWindow, _controller: &RefCell<BrowserController>) {
    if let Some(switch) = current() {
        switch.dial.toggle(window);
    }
}

/// View > Orbit (⌥⌘E).
pub(crate) fn toggle_orbit(window: &MainWindow, _controller: &RefCell<BrowserController>) {
    orbit_glue::toggle(window);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_cap_reaches_tab_snapshots() {
        crate::settings::tests::init_slint();
        let settings = SettingsHandle::start(None);
        settings.update(|settings| settings.appearance.tab_groups.snapshot_cap_mb = 64);
        set_snapshot_cap(&settings);
        assert_eq!(crate::tab_snapshots::stats().cap_bytes, 64 * 1024 * 1024);
    }
}
