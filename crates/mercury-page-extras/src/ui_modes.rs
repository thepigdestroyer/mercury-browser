// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Share mode and hide-UI modes (MU18): the browser's own view modes, as a pure state
//! machine. This is not the page's fullscreen request (that stays the engine's): here the
//! *browser* hides its chrome because the user asked.
//!
//! - [`UiMode::Normal`]: everything shown.
//! - [`UiMode::HideToolbar`]: the toolbar and bookmarks bar hidden, the tab strip kept.
//! - [`UiMode::HideAll`]: all chrome hidden, the page fills the window; a key or the pointer
//!   at the top edge reveals the chrome temporarily.
//! - [`UiMode::Share`]: all chrome hidden plus a floating exit chip, for screenshots and
//!   screen sharing.
//!
//! The mode is a view state and is not persisted: [`UiModeState::exit`] (Escape) always
//! returns to Normal.

/// Which parts of the window's chrome are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChromeVisibility {
    /// The tab strip.
    pub tab_strip: bool,
    /// The toolbar (address field and buttons).
    pub toolbar: bool,
    /// The bookmarks bar.
    pub bookmarks_bar: bool,
    /// The status bar at the bottom.
    pub status_bar: bool,
}

impl ChromeVisibility {
    /// Everything shown.
    pub const fn all() -> Self {
        Self {
            tab_strip: true,
            toolbar: true,
            bookmarks_bar: true,
            status_bar: true,
        }
    }

    /// Only the page.
    pub const fn page_only() -> Self {
        Self {
            tab_strip: false,
            toolbar: false,
            bookmarks_bar: false,
            status_bar: false,
        }
    }
}

/// The window's view mode (MU18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiMode {
    /// Everything shown.
    #[default]
    Normal,
    /// The toolbar and bookmarks bar are hidden; the tab strip stays.
    HideToolbar,
    /// All chrome is hidden.
    HideAll,
    /// All chrome is hidden, with an exit chip, for sharing.
    Share,
}

impl UiMode {
    /// The mode's chrome, before any temporary reveal.
    pub const fn visibility(self) -> ChromeVisibility {
        match self {
            Self::Normal => ChromeVisibility::all(),
            Self::HideToolbar => ChromeVisibility {
                tab_strip: true,
                toolbar: false,
                bookmarks_bar: false,
                status_bar: true,
            },
            Self::HideAll | Self::Share => ChromeVisibility::page_only(),
        }
    }
}

/// The mode and its temporary reveal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UiModeState {
    mode: UiMode,
    revealed: bool,
}

impl UiModeState {
    /// Normal, nothing revealed.
    pub const fn new() -> Self {
        Self {
            mode: UiMode::Normal,
            revealed: false,
        }
    }

    /// The mode.
    pub const fn mode(&self) -> UiMode {
        self.mode
    }

    /// The chrome to show now: the mode's own, or all of it while a hidden mode is
    /// temporarily revealed.
    pub const fn visibility(&self) -> ChromeVisibility {
        if self.revealed && matches!(self.mode, UiMode::HideAll | UiMode::Share) {
            ChromeVisibility::all()
        } else {
            self.mode.visibility()
        }
    }

    /// The "Hide Toolbar" toggle: hides the toolbar and bookmarks bar, or returns to Normal
    /// when that mode is already on.
    pub fn toggle_hide_toolbar(&mut self) {
        self.switch(if self.mode == UiMode::HideToolbar {
            UiMode::Normal
        } else {
            UiMode::HideToolbar
        });
    }

    /// The "Hide All" toggle: hides all chrome, or returns to Normal when it is already on.
    pub fn toggle_hide_all(&mut self) {
        self.switch(if self.mode == UiMode::HideAll {
            UiMode::Normal
        } else {
            UiMode::HideAll
        });
    }

    /// Enters share mode.
    pub fn enter_share(&mut self) {
        self.switch(UiMode::Share);
    }

    /// Escape, or the share chip: always back to Normal. Whether it changed anything.
    pub fn exit(&mut self) -> bool {
        if self.mode == UiMode::Normal && !self.revealed {
            return false;
        }
        self.mode = UiMode::Normal;
        self.revealed = false;
        true
    }

    /// A key, or the pointer at the top edge, while a hidden mode is on: shows the chrome
    /// temporarily. Whether it changed anything (false in Normal or when already revealed).
    pub fn reveal(&mut self) -> bool {
        if self.revealed || !matches!(self.mode, UiMode::HideAll | UiMode::Share) {
            return false;
        }
        self.revealed = true;
        true
    }

    /// Hides the temporarily revealed chrome again. Whether it changed anything.
    pub fn hide_again(&mut self) -> bool {
        if !self.revealed {
            return false;
        }
        self.revealed = false;
        true
    }

    /// Whether the share mode's exit chip is shown (always in share mode, revealed or not).
    pub const fn share_chip(&self) -> bool {
        matches!(self.mode, UiMode::Share)
    }

    fn switch(&mut self, mode: UiMode) {
        self.mode = mode;
        self.revealed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_shows_its_chrome() {
        assert_eq!(UiMode::Normal.visibility(), ChromeVisibility::all());
        assert_eq!(
            UiMode::HideToolbar.visibility(),
            ChromeVisibility {
                tab_strip: true,
                toolbar: false,
                bookmarks_bar: false,
                status_bar: true,
            }
        );
        assert_eq!(UiMode::HideAll.visibility(), ChromeVisibility::page_only());
        assert_eq!(UiMode::Share.visibility(), ChromeVisibility::page_only());
    }

    #[test]
    fn toggles_return_to_normal() {
        let mut state = UiModeState::new();
        state.toggle_hide_toolbar();
        assert_eq!(state.mode(), UiMode::HideToolbar);
        state.toggle_hide_all();
        assert_eq!(state.mode(), UiMode::HideAll);
        state.toggle_hide_all();
        assert_eq!(state.mode(), UiMode::Normal);
        state.toggle_hide_toolbar();
        state.toggle_hide_toolbar();
        assert_eq!(state.mode(), UiMode::Normal);
    }

    #[test]
    fn escape_always_returns_to_normal() {
        let mut state = UiModeState::new();
        assert!(!state.exit());
        for enter in [
            UiModeState::toggle_hide_toolbar as fn(&mut UiModeState),
            UiModeState::toggle_hide_all,
            UiModeState::enter_share,
        ] {
            enter(&mut state);
            assert!(state.exit());
            assert_eq!(state.mode(), UiMode::Normal);
        }
    }

    #[test]
    fn a_hidden_mode_reveals_temporarily() {
        let mut state = UiModeState::new();
        assert!(!state.reveal(), "nothing to reveal in Normal");
        state.toggle_hide_all();
        assert!(state.reveal());
        assert_eq!(state.visibility(), ChromeVisibility::all());
        assert!(!state.reveal(), "already revealed");
        assert!(state.hide_again());
        assert_eq!(state.visibility(), ChromeVisibility::page_only());
        assert!(!state.hide_again());
    }

    #[test]
    fn hide_toolbar_does_not_reveal() {
        let mut state = UiModeState::new();
        state.toggle_hide_toolbar();
        assert!(!state.reveal());
        assert_eq!(state.visibility(), UiMode::HideToolbar.visibility());
    }

    #[test]
    fn the_share_chip_is_only_in_share_mode() {
        let mut state = UiModeState::new();
        assert!(!state.share_chip());
        state.toggle_hide_all();
        assert!(!state.share_chip());
        state.enter_share();
        assert!(state.share_chip());
        state.reveal();
        assert!(state.share_chip(), "the chip stays while revealed");
        state.exit();
        assert!(!state.share_chip());
    }
}
