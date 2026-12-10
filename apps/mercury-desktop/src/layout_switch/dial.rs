// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The corner dial's driver (task 8): the bridge's callbacks carried out on the controller and the
//! window. The geometry and the fan's data are the feed's (`window_layout::feed`); this file only
//! decides what a click or a key does: show a tab (and close the fan), close one, mute one, move
//! the keyboard focus, and write the chosen corner back to the session.

use std::cell::RefCell;
use std::rc::Rc;

use mercury_ui::corner_dial::corner_from_slint;
use mercury_ui::{DialBridge, MainWindow};
use slint::ComponentHandle;
use talaria_core::{BrowserController, GroupId};

use crate::ui_sync::sync_ui;

/// Whether the dial must be hidden: the page is full screen, the plan does not offer the dial, or
/// its fan cannot fit the page area.
pub(crate) fn suppressed(chrome_hidden: bool, offered: bool, fan_fits: bool) -> bool {
    chrome_hidden || !offered || !fan_fits
}

/// What the dial does when it is used.
pub(crate) struct DialDriver {
    controller: Rc<RefCell<BrowserController>>,
}

impl DialDriver {
    /// Connects every dial callback once.
    pub(crate) fn install(
        window: &MainWindow,
        controller: Rc<RefCell<BrowserController>>,
    ) -> Rc<DialDriver> {
        let driver = Rc::new(DialDriver { controller });
        let bridge = window.global::<DialBridge>();
        let weak = window.as_weak();

        bridge.on_toggled({
            let weak = weak.clone();
            move |open| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                if open {
                    // Opening builds the fan: the rows must be current first.
                    crate::layout_switch::sync_rows(&window);
                }
            }
        });

        bridge.on_corner_changed({
            let weak = weak.clone();
            move |corner| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let corner = corner_from_slint(corner);
                crate::layout_switch::dial_corner_changed(&window, corner);
            }
        });

        bridge.on_close_requested({
            let weak = weak.clone();
            move || {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                window.global::<DialBridge>().set_expanded(false);
            }
        });

        bridge.on_tab_activated({
            let weak = weak.clone();
            let controller = Rc::clone(&driver.controller);
            move |tab| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let Some(tab) = crate::tab_strip::id_from_ui(tab) else {
                    return;
                };
                if controller.borrow_mut().select_tab(tab) {
                    window.global::<DialBridge>().set_expanded(false);
                    sync_ui(&window, &controller.borrow());
                }
            }
        });

        bridge.on_tab_hovered({
            let weak = weak.clone();
            move |tab| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let caption = crate::layout_switch::dial_caption(&window, tab);
                window
                    .global::<DialBridge>()
                    .set_caption(caption.unwrap_or_default());
            }
        });

        bridge.on_group_activated({
            let weak = weak.clone();
            let controller = Rc::clone(&driver.controller);
            move |group| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let Ok(group) = u64::try_from(group) else {
                    return;
                };
                if controller.borrow_mut().select_group(GroupId::new(group)) {
                    window.global::<DialBridge>().set_expanded(false);
                    sync_ui(&window, &controller.borrow());
                }
            }
        });

        bridge.on_tab_close({
            let weak = weak.clone();
            let controller = Rc::clone(&driver.controller);
            move |tab| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let Some(tab) = crate::tab_strip::id_from_ui(tab) else {
                    return;
                };
                let outcome = controller.borrow_mut().close_tab(tab);
                crate::tab_close::finish_closing_tab(&window, &controller.borrow(), outcome);
                window.window().request_redraw();
            }
        });

        bridge.on_tab_mute({
            let weak = weak.clone();
            let controller = Rc::clone(&driver.controller);
            move |tab| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                let Some(tab) = crate::tab_strip::id_from_ui(tab) else {
                    return;
                };
                if controller.borrow_mut().toggle_audio_muted(tab) {
                    sync_ui(&window, &controller.borrow());
                }
            }
        });

        bridge.on_focus_moved({
            let weak = weak.clone();
            move |tab| {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                let _slint = crate::callback_scope::InSlintCallback::enter();
                window.global::<DialBridge>().set_focused_tab(tab);
            }
        });

        driver
    }

    /// View ▸ Show Tab Dial (⌘⇧E): opens or closes the fan, when the dial is offered here.
    pub(crate) fn toggle(&self, window: &MainWindow) {
        let dial = window.global::<DialBridge>();
        if dial.get_suppressed() {
            return;
        }
        let open = !dial.get_expanded();
        dial.set_expanded(open);
        if open {
            crate::layout_switch::sync_rows(window);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use mercury_ui::{DialBridge, DialCornerKind, MainWindow};
    use slint::ComponentHandle;
    use talaria_core::{BrowserController, TabId};

    use super::*;

    fn setup(count: usize) -> (MainWindow, Rc<RefCell<BrowserController>>, Vec<TabId>) {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        let mut controller = BrowserController::default();
        let mut ids = vec![controller.active_tab_id()];
        for _ in 1..count {
            ids.push(controller.open_tab());
        }
        let controller = Rc::new(RefCell::new(controller));
        DialDriver::install(&window, Rc::clone(&controller));
        (window, controller, ids)
    }

    #[test]
    fn is_suppressed_in_page_full_screen() {
        assert!(suppressed(true, true, true), "page full screen");
        assert!(!suppressed(false, true, true), "offered and it fits");
        assert!(suppressed(false, false, true), "the plan does not offer it");
        assert!(suppressed(false, true, false), "the fan cannot fit");
    }

    #[test]
    fn the_corner_kind_maps_to_the_session_name() {
        for (kind, name) in [
            (DialCornerKind::TopLeft, "top_left"),
            (DialCornerKind::TopRight, "top_right"),
            (DialCornerKind::BottomLeft, "bottom_left"),
            (DialCornerKind::BottomRight, "bottom_right"),
        ] {
            assert_eq!(
                mercury_ui::corner_dial::corner_name(corner_from_slint(kind)),
                name
            );
        }
    }

    #[test]
    fn activating_a_tab_selects_it_and_collapses_the_fan() {
        let (window, controller, ids) = setup(3);
        let bridge = window.global::<DialBridge>();
        bridge.set_expanded(true);
        bridge.invoke_tab_activated(crate::tab_strip::id_for_ui(ids[2]));
        assert_eq!(controller.borrow().active_tab_id(), ids[2]);
        assert!(!bridge.get_expanded(), "showing a tab closes the fan");
    }

    #[test]
    fn a_close_request_collapses_the_fan() {
        let (window, _controller, _ids) = setup(2);
        let bridge = window.global::<DialBridge>();
        bridge.set_expanded(true);
        bridge.invoke_close_requested();
        assert!(!bridge.get_expanded());
    }
}
