// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The dock's settle timer (task 8). The dock draws the requested band at once; the web view
//! follows the SETTLED one, exactly once, when the 180 ms animation ends (`DockState::tick`). This
//! driver owns the window's `DockState` and one single-shot `slint::Timer`, re-armed after every
//! change and stopped once the band is settled: no timer runs while the dock is idle.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mercury_ui::MainWindow;
use mercury_ui::group_dock::{DockState, SHRINK_MS};
use slint::{ComponentHandle, Timer, TimerMode};
use talaria_core::{BrowserController, GroupId};

/// A few ms after the animation's own end, so the tick never lands a frame early.
pub(crate) const SETTLE_SLACK_MS: u32 = 10;

/// The clock the settle runs on. The tests give a fake one so that 180 ms can be checked exactly.
pub(crate) trait Clock {
    fn now_ms(&self) -> u64;
}

/// Milliseconds since the process started.
#[derive(Debug)]
pub(crate) struct ProcessClock {
    start: Instant,
}

impl ProcessClock {
    fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Clock for ProcessClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// A clock the test moves by hand.
#[derive(Debug, Default)]
pub(crate) struct FakeClock(RefCell<u64>);

impl FakeClock {
    /// Moves the clock forward by `ms`.
    #[cfg(test)]
    fn advance(&self, ms: u64) {
        *self.0.borrow_mut() += ms;
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> u64 {
        *self.0.borrow()
    }
}

impl Clock for Rc<FakeClock> {
    fn now_ms(&self) -> u64 {
        FakeClock::now_ms(self)
    }
}

/// The settled band of the dock, the request drawn now, and the timer that settles it.
pub(crate) struct DockDriver {
    state: RefCell<DockState>,
    timer: Timer,
    clock: Box<dyn Clock>,
    /// Set while the single-shot timer is armed (a second one would tick twice).
    armed: RefCell<bool>,
    /// The band last written into the window by a settle.
    settled: RefCell<Option<f32>>,
}

impl DockDriver {
    /// Follows the dock's in-out `shrunk` (the user's request: a click on the dock's own button or
    /// a drag of it), carries out what the dock asks for, arms the settle timer and runs it.
    pub(crate) fn install(
        window: &MainWindow,
        controller: Rc<RefCell<BrowserController>>,
        web_view_focused: Rc<std::cell::Cell<bool>>,
    ) -> Rc<DockDriver> {
        let shrunk = window.global::<mercury_ui::DockBridge>().get_shrunk();
        let driver = Rc::new(DockDriver {
            state: RefCell::new(DockState::new(shrunk)),
            timer: Timer::default(),
            clock: Box::new(ProcessClock::new()),
            armed: RefCell::new(false),
            settled: RefCell::new(None),
        });
        let weak = window.as_weak();
        let bridge = window.global::<mercury_ui::DockBridge>();
        bridge.on_shrunk_changed({
            let weak = weak.clone();
            move |shrunk| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                if let Some(switch) = crate::layout_switch::current() {
                    switch.dock.set(&window, shrunk);
                }
            }
        });

        // A pill (a group) was chosen: show its most recent tab.
        bridge.on_pill_activated({
            let weak = weak.clone();
            let controller = Rc::clone(&controller);
            move |group| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let Ok(group) = u64::try_from(group) else {
                    return;
                };
                if controller.borrow_mut().select_group(GroupId::new(group)) {
                    crate::ui_sync::sync_ui(&window, &controller.borrow());
                }
            }
        });

        // A chip (a tab) was chosen: show it.
        bridge.on_tab_activated({
            let weak = weak.clone();
            let controller = Rc::clone(&controller);
            move |tab| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let Some(tab) = crate::tab_strip::id_from_ui(tab) else {
                    return;
                };
                if controller.borrow_mut().select_tab(tab) {
                    crate::ui_sync::sync_ui(&window, &controller.borrow());
                }
            }
        });

        // The x of a chip: close its tab (Cmd+W's pinned rule first).
        bridge.on_tab_close({
            let weak = weak.clone();
            let controller = Rc::clone(&controller);
            let web_view_focused = Rc::clone(&web_view_focused);
            move |tab| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let Some(tab) = crate::tab_strip::id_from_ui(tab) else {
                    return;
                };
                if crate::tab_strip::step_off_pinned_tab(
                    &window,
                    &controller,
                    &web_view_focused,
                    tab,
                ) {
                    return;
                }
                let outcome = controller.borrow_mut().close_tab(tab);
                crate::tab_close::finish_closing_tab(&window, &controller.borrow(), outcome);
            }
        });

        // The + of a pill: a new tab in that group.
        bridge.on_new_tab_in({
            let weak = weak.clone();
            let controller = Rc::clone(&controller);
            move |group| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let Ok(group) = u64::try_from(group) else {
                    return;
                };
                let opened = controller.borrow_mut().open_tab();
                let group = GroupId::new(group);
                let index = controller.borrow().group_tabs(group).len();
                let _ = controller
                    .borrow_mut()
                    .move_tab_to_group(opened, Some(group), index);
                crate::ui_sync::sync_ui(&window, &controller.borrow());
                window.invoke_focus_address_bar();
            }
        });

        driver.arm(window);
        driver
    }

    /// The same driver on a test clock.
    #[cfg(test)]
    fn with_clock(shrunk: bool, clock: Box<dyn Clock>) -> DockDriver {
        DockDriver {
            state: RefCell::new(DockState::new(shrunk)),
            timer: Timer::default(),
            clock,
            armed: RefCell::new(false),
            settled: RefCell::new(Some(mercury_ui::group_dock::reserved_band_height(shrunk))),
        }
    }

    /// Flips the dock's band (View ▸ Shrink Dock / Show Dock, ⌃⌘B).
    pub(crate) fn toggle(&self, window: &MainWindow) {
        let now = self.clock.now_ms();
        let shrunk = self.state.borrow_mut().toggle(now);
        self.changed(window, shrunk);
    }

    /// Sets the dock's band (the dock's own button, or a restored session value).
    pub(crate) fn set(&self, window: &MainWindow, shrunk: bool) {
        let now = self.clock.now_ms();
        self.state.borrow_mut().set(shrunk, now);
        self.changed(window, shrunk);
    }

    /// After a request: the dock draws it now and the settle timer is armed.
    fn changed(&self, window: &MainWindow, shrunk: bool) {
        window.global::<mercury_ui::DockBridge>().set_shrunk(shrunk);
        // The choice is per window: saved for the next run.
        crate::session::set_dock_shrunk(window, shrunk);
        crate::layout_switch::menu_dock_changed();
        self.arm(window);
    }

    /// (Re-)arms the single-shot timer while the band animates; stops it otherwise.
    fn arm(&self, window: &MainWindow) {
        if !self.state.borrow().animating() {
            self.timer.stop();
            *self.armed.borrow_mut() = false;
            return;
        }
        if *self.armed.borrow() {
            return;
        }
        let weak = window.as_weak();
        self.timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(u64::from(SHRINK_MS) + u64::from(SETTLE_SLACK_MS)),
            move || {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                crate::layout_switch::with_layout(|switch| switch.dock.tick(&window));
            },
        );
        *self.armed.borrow_mut() = true;
    }

    /// One look at the clock, from the timer (or a test): writes the settled band once, or re-arms
    /// while the animation is still running.
    pub(crate) fn tick(&self, window: &MainWindow) {
        let band = self.state.borrow_mut().tick(self.clock.now_ms());
        match band {
            Some(band) => {
                self.timer.stop();
                *self.armed.borrow_mut() = false;
                *self.settled.borrow_mut() = Some(band);
                window.set_dock_band(band);
            }
            None if self.state.borrow().animating() => self.arm(window),
            None => {
                self.timer.stop();
                *self.armed.borrow_mut() = false;
            }
        }
    }

    /// Puts the dock in `shrunk` at once, settled (the start of a run, or a restored session
    /// value): no animation, one band.
    pub(crate) fn reset(&self, window: &MainWindow, shrunk: bool) {
        *self.state.borrow_mut() = DockState::new(shrunk);
        self.timer.stop();
        *self.armed.borrow_mut() = false;
        window.global::<mercury_ui::DockBridge>().set_shrunk(shrunk);
        window.set_dock_band(self.state.borrow().reserved_band());
        crate::layout_switch::menu_dock_changed();
    }

    /// What the user asked for (the band drawn now), for the menu.
    pub(crate) fn shrunk(&self) -> bool {
        self.state.borrow().shrunk()
    }

    /// The band the web view is sized for (the settled one).
    pub(crate) fn reserved_band(&self) -> f32 {
        self.state.borrow().reserved_band()
    }

    /// The dock was toggled at `now`: flips the drawn band and returns the settled band the web
    /// view gets from `tick` at `now`, if it is due.
    #[cfg(test)]
    fn toggle_at(&self, now: u64) -> Option<f32> {
        self.state.borrow_mut().toggle(now);
        self.state.borrow_mut().tick(now)
    }
}

#[cfg(test)]
mod tests {
    use mercury_ui::group_dock::reserved_band_height;

    use super::*;

    fn driver(shrunk: bool) -> (DockDriver, Rc<FakeClock>) {
        let clock = Rc::new(FakeClock::default());
        (
            DockDriver::with_clock(shrunk, Box::new(Rc::clone(&clock))),
            clock,
        )
    }

    /// The next tick's band, if any (what the window would be told).
    fn tick(driver: &DockDriver) -> Option<f32> {
        driver.state.borrow_mut().tick(driver.clock.now_ms())
    }

    #[test]
    fn the_band_changes_exactly_once_after_shrink_ms() {
        let (driver, clock) = driver(false);

        // A request at t=0 flips the drawn band at once; the web view's band does not move.
        assert!(driver.toggle_at(0).is_none());
        assert!(driver.shrunk());
        assert_eq!(driver.reserved_band(), reserved_band_height(false));

        // Before the 180 ms, a tick (an early timer) gives nothing.
        clock.advance(u64::from(SHRINK_MS) - 1);
        assert_eq!(
            tick(&driver),
            None,
            "a tick before the deadline changes nothing"
        );
        // At the deadline it gives the new band, exactly once.
        clock.advance(1);
        assert_eq!(tick(&driver), Some(reserved_band_height(true)));
        assert_eq!(tick(&driver), None, "a second tick has nothing left to do");
        assert_eq!(driver.reserved_band(), reserved_band_height(true));
    }

    #[test]
    fn toggling_twice_quickly_ends_in_the_last_state_and_resizes_once() {
        let (driver, clock) = driver(false);
        // Shrink, then open again, both before the deadline: the band is the one it started at,
        // so the web view is not resized at all.
        driver.toggle_at(0);
        clock.advance(50);
        assert_eq!(
            driver.toggle_at(50),
            None,
            "the reversal is not settled yet"
        );
        clock.advance(u64::from(SHRINK_MS));
        assert_eq!(tick(&driver), None, "back where it was: nothing to resize");
        assert!(!driver.shrunk());

        // Then one real change: exactly one resize.
        clock.advance(10);
        driver.toggle_at(clock.now_ms());
        clock.advance(u64::from(SHRINK_MS));
        assert_eq!(tick(&driver), Some(reserved_band_height(true)));
        assert_eq!(tick(&driver), None);
    }

    #[test]
    fn a_request_while_settled_resizes_at_the_next_settle() {
        let (driver, clock) = driver(true);
        clock.advance(1000);
        driver.toggle_at(clock.now_ms());
        clock.advance(u64::from(SHRINK_MS) - 1);
        assert_eq!(tick(&driver), None);
        clock.advance(1);
        assert_eq!(tick(&driver), Some(reserved_band_height(false)));
    }
}

#[cfg(test)]
mod handlers {
    use std::cell::Cell;

    use mercury_ui::{DockBridge, MainWindow};
    use slint::ComponentHandle;
    use talaria_core::{BrowserController, TabActivation, TabId};

    use super::*;

    fn setup(count: usize) -> (MainWindow, Rc<RefCell<BrowserController>>, Vec<TabId>) {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        let mut controller = BrowserController::default();
        let mut ids = vec![controller.active_tab_id()];
        for _ in 1..count {
            ids.push(
                controller
                    .open_tab_with(None, TabActivation::Background)
                    .expect("a blank tab opens"),
            );
        }
        let controller = Rc::new(RefCell::new(controller));
        DockDriver::install(&window, Rc::clone(&controller), Rc::new(Cell::new(false)));
        (window, controller, ids)
    }

    #[test]
    fn tab_close_follows_the_pinned_rule() {
        let (window, controller, ids) = setup(2);
        assert!(controller.borrow_mut().set_tab_pinned(ids[1], true));
        let pinned = ids[1];
        assert_eq!(
            controller.borrow().tabs().next().map(|tab| tab.id()),
            Some(pinned),
            "a pinned tab is first"
        );

        // A pinned tab that is not active is left alone (the selection does not jump for it).
        let active = controller.borrow().active_tab_id();
        assert_ne!(active, pinned);
        window
            .global::<DockBridge>()
            .invoke_tab_close(crate::tab_strip::id_for_ui(pinned));
        assert!(controller.borrow().tabs().any(|tab| tab.id() == pinned));
        assert_eq!(controller.borrow().active_tab_id(), active);

        // The ACTIVE pinned tab is not closed either: an unpinned one is selected instead
        // (Cmd+W's rule).
        controller.borrow_mut().select_tab(pinned);
        window
            .global::<DockBridge>()
            .invoke_tab_close(crate::tab_strip::id_for_ui(pinned));
        assert!(controller.borrow().tabs().any(|tab| tab.id() == pinned));
        assert_ne!(controller.borrow().active_tab_id(), pinned);

        // An unpinned chip closes its tab.
        let unpinned = controller.borrow().active_tab_id();
        window
            .global::<DockBridge>()
            .invoke_tab_close(crate::tab_strip::id_for_ui(unpinned));
        assert!(!controller.borrow().tabs().any(|tab| tab.id() == unpinned));
    }

    #[test]
    fn new_tab_in_a_group_joins_the_group() {
        let (window, controller, ids) = setup(2);
        let group = controller
            .borrow_mut()
            .create_group(&ids[0..1], Some("Work"), None, std::time::SystemTime::now())
            .expect("a group");
        let before = controller.borrow().group_tabs(group).len();
        window
            .global::<DockBridge>()
            .invoke_new_tab_in(group.value() as i32);
        assert_eq!(controller.borrow().group_tabs(group).len(), before + 1);
    }
}
