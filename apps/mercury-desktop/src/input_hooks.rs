// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The seams between the window-level input hooks in `keyboard.rs` and what they act on.
//!
//! The hooks (the ⌥ group keys, F6) decide *when*; the hosts below decide *what exists and how to
//! act*. The layout switch registers both when it connects. **With nothing registered every hook
//! passes the event on and does nothing.**
//!
//! The registry is a thread-local (the pattern of `option_keys.rs` and `ime.rs`): the winit hook,
//! the Slint callbacks and the timers all run on the main thread.

use std::cell::RefCell;
use std::rc::Rc;

use mercury_option_keys::{CardChange, CardView};

use crate::option_hook;
use crate::settings::SettingsHandle;

/// Shows the groups' keys and what they choose: the tab pill (`layout_switch/pill.rs`).
pub(crate) trait CardHost {
    /// Called after the machine returned (never inside `option_keys::with_machine`). `view` is
    /// what shows now.
    fn card_changed(&self, change: CardChange, view: CardView);
}

/// The F6 targets, in cycle order (the order the variants are declared in).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Region {
    /// The address field.
    Address,
    /// The tab strip.
    Tabs,
    /// The tab pill, whose list opens.
    Pill,
    /// The web view.
    Page,
}

/// Knows what is on screen and how to focus it.
pub(crate) trait FocusHost {
    /// The regions that exist and can take focus now, in the order of [`Region`]. Never empty
    /// while the window is shown (the address field always exists).
    fn regions(&self) -> Vec<Region>;
    /// The region that has the keyboard focus now (`None`: a popup, a sheet, Settings, anything
    /// not listed).
    fn current(&self) -> Option<Region>;
    /// Move the focus to `region`. For [`Region::Page`] this hands the keyboard to the web view
    /// (`web_view_focused` becomes true through the existing Slint focus callback).
    fn focus(&self, region: Region);
}

#[derive(Default)]
struct Hosts {
    card: Option<Rc<dyn CardHost>>,
    focus: Option<Rc<dyn FocusHost>>,
}

thread_local! {
    static HOSTS: RefCell<Hosts> = RefCell::new(Hosts::default());
}

pub(crate) fn register_card_host(host: Rc<dyn CardHost>) {
    HOSTS.with(|hosts| hosts.borrow_mut().card = Some(host));
}

pub(crate) fn register_focus_host(host: Rc<dyn FocusHost>) {
    HOSTS.with(|hosts| hosts.borrow_mut().focus = Some(host));
}

/// Forgets every host, so that a test starts without one.
#[cfg(test)]
pub(crate) fn clear_hosts() {
    HOSTS.with(|hosts| *hosts.borrow_mut() = Hosts::default());
}

pub(crate) fn card_host() -> Option<Rc<dyn CardHost>> {
    HOSTS.with(|hosts| hosts.borrow().card.clone())
}

pub(crate) fn focus_host() -> Option<Rc<dyn FocusHost>> {
    HOSTS.with(|hosts| hosts.borrow().focus.clone())
}

/// Reads the key settings once and follows every change. Called once from
/// `connect_native_keyboard_input`.
pub(crate) fn follow_settings(settings: &Rc<SettingsHandle>) {
    option_hook::set_settings(option_hook::HookSettings::from_settings(
        &settings.settings(),
    ));
    // Weak: the handle owns its listeners, and the listener must not keep the handle alive.
    let handle = Rc::downgrade(settings);
    settings.subscribe_while(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(settings) = handle.upgrade() else {
            return false;
        };
        option_hook::set_settings(option_hook::HookSettings::from_settings(
            &settings.settings(),
        ));
        true
    });
}
