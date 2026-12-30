// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What the View menu says about the tab pill. The layout switch writes it with [`set_menu_state`]
//! whenever the plan or the pill's size changes; `menus::sync` and the native menu read it with
//! [`menu_state`].

use std::cell::Cell;

/// The layout facts behind the View menu's tab items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LayoutMenuState {
    /// The pill is on screen, so "Show Tabs" has a list to open.
    pub(crate) pill_available: bool,
    /// The pill is kept small: the item reads "Enlarge Tab Bar".
    pub(crate) pill_small: bool,
}

thread_local! {
    static STATE: Cell<LayoutMenuState> = const { Cell::new(LayoutMenuState {
        pill_available: false,
        pill_small: false,
    }) };
}

/// The last state set on this thread; before the first, there is no pill.
pub(crate) fn menu_state() -> LayoutMenuState {
    STATE.with(Cell::get)
}

pub(crate) fn set_menu_state(state: LayoutMenuState) {
    STATE.with(|stored| stored.set(state));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_state_set_is_the_one_read() {
        assert_eq!(menu_state(), LayoutMenuState::default());
        let state = LayoutMenuState {
            pill_available: true,
            pill_small: true,
        };
        set_menu_state(state);
        assert_eq!(menu_state(), state);
    }
}
