// SPDX-License-Identifier: MPL-2.0
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mercury_ui::MainWindow;
use slint::ComponentHandle;
use talaria_core::{
    BrowserCommand, BrowserController, BrowserEvent, LoadState, PointerButtonAction,
};

use crate::tab_close::finish_closing_tab;
use crate::ui_sync::{pointer_button_from_ui, sync_ui};

pub(crate) fn connect_ui_callbacks(
    window: &MainWindow,
    controller: Rc<RefCell<BrowserController>>,
    web_view_focused: Rc<Cell<bool>>,
) {
    crate::page_requests::connect_page_request_callbacks(window, Rc::clone(&controller)); // dialogs
    crate::site_security::connect_site_security_callbacks(window, Rc::clone(&controller)); // site-security
    let navigate_controller = Rc::clone(&controller);
    let navigate_window = window.as_weak();
    window.on_navigate(move |address| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        // An address the user typed: a download it leads to was asked for (downloads-ui lane).
        let tab_id = navigate_controller.borrow().active_tab_id();
        crate::downloads::note_typed_navigation(tab_id, address.as_str());
        if let Some(blocked) = crate::phishing::check_url(address.as_str()) {
            let Some(window) = navigate_window.upgrade() else {
                return;
            };
            window.invoke_keep_address_draft();
            navigate_controller.borrow_mut().handle_event(
                tab_id,
                BrowserEvent::LoadStateChanged {
                    state: LoadState::Failed {
                        message: format!(
                            "Blocked by Mercury Phishing & Malware Protection ({})",
                            blocked.matched_entry
                        ),
                    },
                },
            );
            sync_ui(&window, &navigate_controller.borrow());
            window.window().request_redraw();
            return;
        }
        let result = navigate_controller
            .borrow_mut()
            .queue_navigation(address.as_str());
        let Some(window) = navigate_window.upgrade() else {
            return;
        };

        // tabs-plus: a navigation from anywhere ends the address draft; text that could not be
        // opened stays for the user to fix.
        if result.is_ok() {
            window.invoke_accept_address_draft();
            // omnibox-plus: a typed search is remembered (no private window exists yet).
            crate::omnibox_plus::note_typed_search(address.as_str(), false);
        } else {
            window.invoke_keep_address_draft();
        }
        if let Err(error) = result {
            let tab_id = navigate_controller.borrow().active_tab_id();
            navigate_controller.borrow_mut().handle_event(
                tab_id,
                BrowserEvent::LoadStateChanged {
                    state: LoadState::Failed {
                        message: error.to_string(),
                    },
                },
            );
        }
        sync_ui(&window, &navigate_controller.borrow());
        window.window().request_redraw();
    });

    let back_controller = Rc::clone(&controller);
    let back_window = window.as_weak();
    window.on_go_back(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        back_controller
            .borrow_mut()
            .queue_command(BrowserCommand::GoBack);
        if let Some(window) = back_window.upgrade() {
            window.invoke_accept_address_draft(); // tabs-plus
            window.window().request_redraw();
        }
    });

    let forward_controller = Rc::clone(&controller);
    let forward_window = window.as_weak();
    window.on_go_forward(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        forward_controller
            .borrow_mut()
            .queue_command(BrowserCommand::GoForward);
        if let Some(window) = forward_window.upgrade() {
            window.invoke_accept_address_draft(); // tabs-plus
            window.window().request_redraw();
        }
    });

    let reload_controller = Rc::clone(&controller);
    let reload_window = window.as_weak();
    window.on_reload(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        reload_controller
            .borrow_mut()
            .queue_command(BrowserCommand::Reload);
        if let Some(window) = reload_window.upgrade() {
            window.invoke_accept_address_draft(); // tabs-plus
            window.window().request_redraw();
        }
    });

    // nav-basics: the toolbar's ✕ while the page loads (the same button as Reload).
    let stop_controller = Rc::clone(&controller);
    let stop_window = window.as_weak();
    window.on_stop(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        stop_controller
            .borrow_mut()
            .queue_command(BrowserCommand::Stop);
        if let Some(window) = stop_window.upgrade() {
            window.window().request_redraw();
        }
    });

    let new_tab_controller = Rc::clone(&controller);
    let new_tab_window = window.as_weak();
    window.on_new_tab(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        new_tab_controller.borrow_mut().open_tab();
        if let Some(window) = new_tab_window.upgrade() {
            sync_ui(&window, &new_tab_controller.borrow());
            window.window().request_redraw();
        }
    });

    let select_tab_controller = Rc::clone(&controller);
    let select_tab_window = window.as_weak();
    window.on_select_tab(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        if select_tab_controller.borrow_mut().select_tab_at(index)
            && let Some(window) = select_tab_window.upgrade()
        {
            sync_ui(&window, &select_tab_controller.borrow());
            window.window().request_redraw();
        }
    });

    let close_tab_controller = Rc::clone(&controller);
    let close_tab_window = window.as_weak();
    window.on_close_tab(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let outcome = close_tab_controller.borrow_mut().close_tab_at(index);
        if let Some(window) = close_tab_window.upgrade() {
            // tabs: closing the last tab quits
            finish_closing_tab(&window, &close_tab_controller.borrow(), outcome);
            window.window().request_redraw();
        }
    });

    let pointer_moved_controller = Rc::clone(&controller);
    let pointer_moved_window = window.as_weak();
    window.on_web_view_pointer_moved(move |x, y| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        pointer_moved_controller
            .borrow_mut()
            .queue_command(BrowserCommand::PointerMoved { x, y });
        if let Some(window) = pointer_moved_window.upgrade() {
            window.window().request_redraw();
        }
    });

    let pointer_button_controller = Rc::clone(&controller);
    let pointer_button_window = window.as_weak();
    window.on_web_view_pointer_button(move |button, pressed, x, y| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        // nav-basics: a ⌘-click or middle-click on a link opens it in a tab, and is then not
        // given to the page.
        if let Some(window) = pointer_button_window.upgrade()
            && crate::nav::pointer_down_opens_a_tab(
                &window,
                &pointer_button_controller,
                pointer_button_from_ui(button),
                pressed,
            )
        {
            return;
        }
        let tab_id = pointer_button_controller.borrow().active_tab_id();
        if crate::activation::is_activating_pointer_event(pressed) {
            crate::activation::note_user_activation(tab_id, std::time::Instant::now()); // activation (tabs lane)
        }
        let action = if pressed {
            PointerButtonAction::Down
        } else {
            PointerButtonAction::Up
        };
        pointer_button_controller
            .borrow_mut()
            .queue_command(BrowserCommand::PointerButton {
                action,
                // controls: a macOS Control-click becomes a secondary click.
                button: crate::controls::pointer_button(pointer_button_from_ui(button), action),
                x,
                y,
            });
        if let Some(window) = pointer_button_window.upgrade() {
            window.window().request_redraw();
        }
    });

    let scroll_controller = Rc::clone(&controller);
    let scroll_window = window.as_weak();
    window.on_web_view_scrolled(move |delta_x, delta_y, x, y| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        scroll_controller
            .borrow_mut()
            .queue_command(BrowserCommand::Scrolled {
                delta_x,
                delta_y,
                x,
                y,
            });
        if let Some(window) = scroll_window.upgrade() {
            window.window().request_redraw();
        }
    });

    let pointer_left_controller = Rc::clone(&controller);
    let pointer_left_window = window.as_weak();
    window.on_web_view_pointer_left(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        pointer_left_controller
            .borrow_mut()
            .queue_command(BrowserCommand::PointerLeft);
        if let Some(window) = pointer_left_window.upgrade() {
            window.window().request_redraw();
        }
    });

    let focus_controller = controller;
    let focus_window = window.as_weak();
    window.on_web_view_focus_changed(move |focused| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        web_view_focused.set(focused);
        if !focused {
            // txt-1: the page no longer has the keyboard; its composition ends before it is told.
            crate::ime::dismiss_composition(&focus_controller);
        }
        focus_controller
            .borrow_mut()
            .queue_command(BrowserCommand::FocusChanged { focused });
        if let Some(window) = focus_window.upgrade() {
            // txt-1: the input method follows the focus, but never in a password field.
            crate::secure_input::page_focus_changed(&window, focused);
            window.window().request_redraw();
        }
    });
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use talaria_core::TabId;

    use crate::activation::{consume_user_activation, note_user_activation};

    /// The page's `mousedown` handler uses the press's activation; the release must not give
    /// its `click` handler another one.
    #[test]
    fn one_click_is_one_activation() {
        let tab = TabId::new(77);
        let now = Instant::now();
        let mut consumed = Vec::new();
        for pressed in [true, false] {
            if crate::activation::is_activating_pointer_event(pressed) {
                note_user_activation(tab, now);
            }
            consumed.push(consume_user_activation(tab, now));
        }

        assert_eq!(consumed, vec![true, false]);
    }

    // nav-basics
    /// The toolbar's Stop button (the Reload button while the page loads) reaches the
    /// controller. Nothing is connected here: a window without `on_stop` fails this.
    #[test]
    fn the_toolbar_stop_button_stops_the_active_tab() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        use mercury_ui::MainWindow;
        use talaria_core::{BrowserCommand, BrowserController, BrowserEvent};

        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        let controller = Rc::new(RefCell::new(BrowserController::default()));
        super::connect_ui_callbacks(&window, Rc::clone(&controller), Rc::new(Cell::new(false)));
        // A tab the engine has answered for accepts page commands.
        let tab = controller.borrow().active_tab_id();
        controller.borrow_mut().handle_event(
            tab,
            BrowserEvent::AddressChanged {
                url: "https://a.test/".to_owned(),
            },
        );
        assert_eq!(controller.borrow_mut().next_command(), None);

        window.invoke_stop();

        let queued = controller
            .borrow_mut()
            .next_command()
            .expect("Stop was queued for the tab");
        assert_eq!(queued.into_command(), BrowserCommand::Stop);
    }

    // tabs-plus
    /// A suggestion, the history window, Home and bookmarks navigate without the field's
    /// Return; Back, Forward and Reload too. After any of them the field follows the page again.
    #[test]
    fn navigating_any_other_way_ends_the_address_draft() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        use mercury_ui::MainWindow;
        use talaria_core::{BrowserController, BrowserEvent};

        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        let controller = Rc::new(RefCell::new(BrowserController::default()));
        super::connect_ui_callbacks(&window, Rc::clone(&controller), Rc::new(Cell::new(false)));
        let tab = controller.borrow().active_tab_id();
        let commit = |url: &str| {
            controller.borrow_mut().handle_event(
                tab,
                BrowserEvent::AddressChanged {
                    url: url.to_owned(),
                },
            );
            crate::ui_sync::sync_ui(&window, &controller.borrow());
        };
        commit("https://a.test/");

        // The user leaves text in the field, which then loses focus.
        window.set_address("exa".into());
        window.invoke_navigate("https://example.test/".into());
        commit("https://example.test/");
        assert_eq!(window.get_address(), "https://example.test/");

        window.set_address("half typed".into());
        window.invoke_go_back();
        commit("https://a.test/");
        assert_eq!(window.get_address(), "https://a.test/");

        window.set_address("half typed".into());
        window.invoke_reload();
        commit("https://a.test/#reloaded");
        assert_eq!(window.get_address(), "https://a.test/#reloaded");

        // Return on text that is no address (no search engine here): the text stays to fix.
        window.set_address("not an address".into());
        window.invoke_navigate("not an address".into());
        crate::ui_sync::sync_ui(&window, &controller.borrow());
        assert_eq!(window.get_address(), "not an address");
    }
}
