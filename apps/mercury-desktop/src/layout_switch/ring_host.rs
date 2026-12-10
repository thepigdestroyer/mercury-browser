// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The ⌃⇥ hold's host (slice B, plan B3b): input-hooks' `RingHost` over the hub ring's
//! controller (`LayoutSwitch::hub`). The hold cycles the ring's focus without activating
//! anything; releasing ⌃ commits the focused tab (if it is not the active one) and closes; ⌘ or ⌥
//! abandons it.
//!
//! `open_held` is the one path that also shows the popover: the hook has no other way in, so it
//! calls the window's `show-tab-ring()` (the same public function the hub button uses), then
//! tells the controller it opened (its `opened()` resets the focus onto the active tab) and puts
//! it in the held look.

use std::cell::Cell;
use std::rc::Rc;

use mercury_ui::hub_ring::HubRing;
use mercury_ui::{HubRingBridge, MainWindow};
use slint::ComponentHandle;
use talaria_core::BrowserController;

use crate::input_hooks::RingHost;
use crate::layout_switch::orbit_glue::{Offered, orbit};

/// Runs `f` on the hub ring's controller, if the layout is installed.
fn with_hub<R>(f: impl FnOnce(&HubRing) -> R) -> Option<R> {
    crate::layout_switch::with_layout(|switch| f(&switch.hub))
}

pub(crate) struct RingSeam {
    pub(crate) window: slint::Weak<MainWindow>,
    pub(crate) controller: Rc<std::cell::RefCell<BrowserController>>,
    pub(crate) offered: Rc<Cell<Offered>>,
}

impl RingSeam {
    fn window(&self) -> Option<MainWindow> {
        self.window.upgrade()
    }
}

impl RingHost for RingSeam {
    fn available(&self) -> bool {
        let offered = self.offered.get();
        if !offered.live || !offered.ring {
            return false;
        }
        if orbit().is_some_and(|orbit| orbit.is_open()) {
            return false;
        }
        let Ok(controller) = self.controller.try_borrow() else {
            return false;
        };
        !crate::page_requests::sheet_shown(&controller)
    }

    fn is_open(&self) -> bool {
        self.window()
            .is_some_and(|window| window.global::<HubRingBridge>().get_hub_open())
    }

    fn open_held(&self) {
        let Some(window) = self.window() else {
            return;
        };
        window.invoke_show_tab_ring();
        with_hub(|hub| {
            hub.opened();
            hub.set_held(true);
        });
    }

    fn cycle(&self, backwards: bool) {
        with_hub(|hub| hub.cycle(backwards));
    }

    fn commit_and_close(&self) {
        with_hub(HubRing::commit_and_close);
    }

    fn close(&self) {
        with_hub(HubRing::close);
    }

    fn option_key(&self, key: char) {
        with_hub(|hub| hub.option_key(key));
    }
}
