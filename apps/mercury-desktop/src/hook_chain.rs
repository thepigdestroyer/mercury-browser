// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The window-level input hooks in the order `keyboard.rs` runs them.
//!
//! `keyboard.rs`' winit closure stays a list of short calls; the decisions are here, over plain
//! values and the host traits of `input_hooks.rs`, so they are tested without a window:
//!
//! | Call | Where in the `KeyboardInput` arm | What |
//! | --- | --- | --- |
//! | [`early`] | first, before `downloads::handle_key` | the ⌥ group-key machine |
//! | [`f6`] | after `controls::handle_key` and `history_ui::handle_key`, before the browser shortcuts | the F6 region order |
//! | [`modifiers`] | `ModifiersChanged` | the ⌥ machine sees the modifier state |
//! | [`reset`] | `Focused(false)`, `CloseRequested`, `Occluded(true)` | forget everything transient |
//!
//! With no host registered (`input_hooks`) every call passes the event on and does nothing new.

use std::cell::RefCell;
use std::rc::Rc;

use mercury_ui::MainWindow;
use slint::winit_030::winit;
use talaria_core::BrowserController;
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{ModifiersState, PhysicalKey};

use crate::focus_regions::{self, F6Event, F6Memory};
use crate::input_hooks::{FocusHost, focus_host};
use crate::option_hook;

thread_local! {
    static F6: RefCell<F6Memory> = RefCell::new(F6Memory::default());
}

/// What the hook does with one classified F6 event. `blocked`: a sheet covers the page or an IME
/// composition is open, so F6 passes on unchanged.
pub(crate) fn f6_decide(
    memory: &mut F6Memory,
    event: F6Event,
    host: Option<&dyn FocusHost>,
    blocked: bool,
) -> bool {
    match event {
        F6Event::Pass => false,
        F6Event::FollowUp => true,
        F6Event::Press { backwards } => {
            let Some(host) = host else {
                return false;
            };
            if blocked || !focus_regions::run(host, backwards) {
                return false;
            }
            memory.consumed();
            true
        }
    }
}

/// The first stage of the `KeyboardInput` arm: the ⌥ group-key machine. `true` consumes the event
/// (`PreventDefault`).
pub(crate) fn early(
    window: &MainWindow,
    controller: &Rc<RefCell<BrowserController>>,
    web_view_focused: bool,
    event: &KeyEvent,
    modifiers: ModifiersState,
    is_synthetic: bool,
) -> bool {
    option_hook::key_parts(
        window,
        controller,
        web_view_focused,
        &event.physical_key,
        event.state,
        event.repeat,
        modifiers,
        is_synthetic,
    )
}

/// F6 and ⇧F6, after the popups and the suggestion list had their turn. `true` consumes.
pub(crate) fn f6(
    controller: &RefCell<BrowserController>,
    event: &KeyEvent,
    modifiers: ModifiersState,
    is_synthetic: bool,
) -> bool {
    f6_parts(
        controller,
        &event.physical_key,
        event.state,
        event.repeat,
        modifiers,
        is_synthetic,
    )
}

/// [`f6`] over the parts of a winit key event (one cannot be built in a test).
fn f6_parts(
    controller: &RefCell<BrowserController>,
    physical: &PhysicalKey,
    state: ElementState,
    repeat: bool,
    modifiers: ModifiersState,
    is_synthetic: bool,
) -> bool {
    let classified = F6.with(|f6| {
        f6.borrow_mut()
            .event(physical, state, repeat, modifiers, is_synthetic)
    });
    if classified == F6Event::Pass {
        return false;
    }
    let sheet = match controller.try_borrow() {
        Ok(controller) => crate::page_requests::sheet_shown(&controller),
        Err(_) => true,
    };
    let blocked = sheet || crate::ime::composition_active();
    let host = focus_host();
    // The memory is borrowed only to record the decision: the host is called outside it.
    let mut memory = F6.with(|f6| std::mem::take(&mut *f6.borrow_mut()));
    let consumed = f6_decide(&mut memory, classified, host.as_deref(), blocked);
    F6.with(|f6| *f6.borrow_mut() = memory);
    consumed
}

/// `WindowEvent::ModifiersChanged`: the ⌥ machine sees the new state.
pub(crate) fn modifiers(
    window: &MainWindow,
    controller: &Rc<RefCell<BrowserController>>,
    web_view_focused: bool,
    state: ModifiersState,
) {
    option_hook::modifiers(window, controller, web_view_focused, state);
}

/// Focus lost, window closing, window hidden: forget everything transient.
pub(crate) fn reset(window: &MainWindow, controller: &Rc<RefCell<BrowserController>>) {
    option_hook::reset(window, controller);
    F6.with(|f6| f6.borrow_mut().reset());
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use winit::keyboard::KeyCode;

    use super::*;
    use crate::input_hooks::Region;

    const NONE: ModifiersState = ModifiersState::empty();

    struct FakeFocus {
        regions: Vec<Region>,
        current: Cell<Option<Region>>,
        focused: RefCell<Vec<Region>>,
    }

    impl FocusHost for FakeFocus {
        fn regions(&self) -> Vec<Region> {
            self.regions.clone()
        }
        fn current(&self) -> Option<Region> {
            self.current.get()
        }
        fn focus(&self, region: Region) {
            self.current.set(Some(region));
            self.focused.borrow_mut().push(region);
        }
    }

    fn focus_host_with(current: Option<Region>) -> FakeFocus {
        FakeFocus {
            regions: vec![Region::Address, Region::Tabs, Region::Pill, Region::Page],
            current: Cell::new(current),
            focused: RefCell::new(Vec::new()),
        }
    }

    fn classify(memory: &mut F6Memory, state: ElementState, mods: ModifiersState) -> F6Event {
        memory.event(&PhysicalKey::Code(KeyCode::F6), state, false, mods, false)
    }

    #[test]
    fn f6_moves_the_focus_and_consumes_the_press_and_its_up() {
        let mut memory = F6Memory::default();
        let host = focus_host_with(Some(Region::Tabs));

        let press = classify(&mut memory, ElementState::Pressed, NONE);
        assert!(f6_decide(&mut memory, press, Some(&host), false));
        assert_eq!(*host.focused.borrow(), vec![Region::Pill]);

        let up = classify(&mut memory, ElementState::Released, NONE);
        assert!(f6_decide(&mut memory, up, Some(&host), false));
    }

    #[test]
    fn shift_f6_goes_backwards() {
        let mut memory = F6Memory::default();
        let host = focus_host_with(Some(Region::Tabs));
        let press = classify(&mut memory, ElementState::Pressed, ModifiersState::SHIFT);
        assert!(f6_decide(&mut memory, press, Some(&host), false));
        assert_eq!(*host.focused.borrow(), vec![Region::Address]);
    }

    #[test]
    fn f6_passes_without_a_host_and_its_up_passes_too() {
        let mut memory = F6Memory::default();
        let press = classify(&mut memory, ElementState::Pressed, NONE);
        assert!(!f6_decide(&mut memory, press, None, false));
        let up = classify(&mut memory, ElementState::Released, NONE);
        assert!(!f6_decide(&mut memory, up, None, false));
    }

    #[test]
    fn f6_passes_while_a_sheet_or_a_composition_blocks_it() {
        let mut memory = F6Memory::default();
        let host = focus_host_with(Some(Region::Address));
        let press = classify(&mut memory, ElementState::Pressed, NONE);
        assert!(!f6_decide(&mut memory, press, Some(&host), true));
        assert!(host.focused.borrow().is_empty());
        let up = classify(&mut memory, ElementState::Released, NONE);
        assert!(!f6_decide(&mut memory, up, Some(&host), true));
    }

    #[test]
    fn f6_with_a_modifier_is_not_ours() {
        let mut memory = F6Memory::default();
        let host = focus_host_with(None);
        for mods in [
            ModifiersState::SUPER,
            ModifiersState::CONTROL,
            ModifiersState::ALT,
        ] {
            let event = classify(&mut memory, ElementState::Pressed, mods);
            assert!(
                !f6_decide(&mut memory, event, Some(&host), false),
                "{mods:?}"
            );
        }
        assert!(host.focused.borrow().is_empty());
    }

    #[test]
    fn a_host_with_no_regions_leaves_f6_to_the_page() {
        let mut memory = F6Memory::default();
        let host = FakeFocus {
            regions: Vec::new(),
            current: Cell::new(None),
            focused: RefCell::new(Vec::new()),
        };
        let press = classify(&mut memory, ElementState::Pressed, NONE);
        assert!(!f6_decide(&mut memory, press, Some(&host), false));
    }

    /// The production part of `keyboard.rs`: a later edit that moves F6 before a popup's keys, or
    /// the ⌥ hook after the downloads list, fails here.
    #[test]
    fn the_stages_run_in_their_order() {
        let source = include_str!("keyboard.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("the file has a production part");
        let at = |needle: &str| {
            production
                .find(needle)
                .unwrap_or_else(|| panic!("keyboard.rs no longer contains `{needle}`"))
        };
        let early = at("hook_chain::early(");
        let downloads = at("downloads::handle_key(");
        let controls = at("controls::handle_key(");
        let history = at("history_ui::handle_key(");
        let f6 = at("hook_chain::f6(");
        let shortcuts = at("handle_browser_shortcut(");
        assert!(early < downloads, "the ⌥ hook sees every key first");
        assert!(downloads < controls && controls < history);
        assert!(
            history < f6,
            "F6 must not take a key from a popup or the suggestions"
        );
        assert!(f6 < shortcuts);
    }
}
