// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What kind of window a run is: a normal profile, a guest window or a private window.
//!
//! These are the rules shared by the profile path, the settings, the keychain and the
//! registry. A guest or private run has a temporary profile: nothing it writes survives it.

use crate::colour::ProfileColour;

/// The name of a guest window in menus and messages.
pub const GUEST_NAME: &str = "Guest";
/// The name of a private window in menus and messages.
pub const PRIVATE_NAME: &str = "Private";
/// The colour shown for a guest window (the registry has no entry for it).
pub const GUEST_COLOUR: ProfileColour = ProfileColour::Graphite;

/// How a run was started, as far as profiles are concerned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// A normal profile from the registry.
    #[default]
    Regular,
    /// A guest window: a temporary profile, normal look, no keychain.
    Guest,
    /// A private window: a temporary profile, private look and policy.
    Private,
}

impl Mode {
    /// Whether the profile is temporary and removed when the run ends.
    pub fn is_temporary(self) -> bool {
        !matches!(self, Self::Regular)
    }

    /// Whether the private palette and policy apply (only a private window).
    pub fn is_private(self) -> bool {
        matches!(self, Self::Private)
    }

    /// Whether the login keychain may be used (not in guest or private windows).
    pub fn may_use_keychain(self) -> bool {
        matches!(self, Self::Regular)
    }

    /// Whether the run writes to the profile registry (only a normal one).
    pub fn writes_registry(self) -> bool {
        matches!(self, Self::Regular)
    }

    /// Whether the session is saved and restored (only a normal one).
    pub fn keeps_session(self) -> bool {
        matches!(self, Self::Regular)
    }

    /// The name to show for a temporary window; `None` for a normal profile, whose registry
    /// entry has its own.
    pub fn temporary_name(self) -> Option<&'static str> {
        match self {
            Self::Regular => None,
            Self::Guest => Some(GUEST_NAME),
            Self::Private => Some(PRIVATE_NAME),
        }
    }

    /// The colour of a temporary window; `None` for a normal profile.
    pub fn temporary_colour(self) -> Option<ProfileColour> {
        match self {
            Self::Regular => None,
            Self::Guest => Some(GUEST_COLOUR),
            // The private palette is fixed and does not use a profile colour.
            Self::Private => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_normal_runs_keep_anything() {
        for mode in [Mode::Guest, Mode::Private] {
            assert!(mode.is_temporary());
            assert!(!mode.may_use_keychain());
            assert!(!mode.writes_registry());
            assert!(!mode.keeps_session());
        }
        assert!(!Mode::Regular.is_temporary());
        assert!(Mode::Regular.may_use_keychain());
        assert!(Mode::Regular.writes_registry());
        assert!(Mode::Regular.keeps_session());
    }

    #[test]
    fn only_the_private_window_is_private() {
        assert!(Mode::Private.is_private());
        assert!(!Mode::Guest.is_private());
        assert!(!Mode::Regular.is_private());
    }

    #[test]
    fn temporary_windows_have_names() {
        assert_eq!(Mode::Guest.temporary_name(), Some("Guest"));
        assert_eq!(Mode::Private.temporary_name(), Some("Private"));
        assert_eq!(Mode::Regular.temporary_name(), None);
        assert_eq!(Mode::Guest.temporary_colour(), Some(GUEST_COLOUR));
        assert_eq!(Mode::Private.temporary_colour(), None);
    }
}
