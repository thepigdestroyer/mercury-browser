// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Private windows (W2-13): a second Mercury process with a temporary profile, a fixed look and
//! the private-mode rules.
//!
//! The mode is decided once, from the command line (`--private`), before anything reads it
//! (`start` in `main`). The rules live here as data ([`PrivateRules`]) so that every feature that
//! persists or shares something asks one place instead of growing its own `if private`.

use std::cell::Cell;

thread_local! {
    /// Whether this process is a private window. Set once by `start`; per thread so that tests
    /// never see each other's mode.
    static PRIVATE: Cell<bool> = const { Cell::new(false) };
}

/// What a private window does differently, as data. The fields are rules, not settings: nothing
/// can switch them the other way while private mode is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PrivateRules {
    /// Visits are never recorded in history (nor shown in its list).
    pub(crate) keep_history: bool,
    /// Copied links are cleaned of tracking parameters: on in a private window whatever the
    /// setting says (the setting can still turn it on in a normal one).
    pub(crate) clean_links: bool,
    /// The current page is never handed off to another device (Apple Handoff).
    pub(crate) allow_handoff: bool,
    /// Bookmarks and history are never indexed for Spotlight.
    pub(crate) index_in_spotlight: bool,
}

/// The rules of a private window.
pub(crate) const PRIVATE_RULES: PrivateRules = PrivateRules {
    keep_history: false,
    clean_links: true,
    allow_handoff: false,
    index_in_spotlight: false,
};

/// Records this run's mode. Call once, early, before anything asks.
pub(crate) fn start(private: bool) {
    PRIVATE.with(|mode| mode.set(private));
    if private {
        let rules = PRIVATE_RULES;
        log::info!(
            "private window: history {}, links cleaned {}, Handoff {}, Spotlight {}",
            rules.keep_history,
            rules.clean_links,
            rules.allow_handoff,
            rules.index_in_spotlight
        );
    }
}

/// Whether this process is a private window.
pub(crate) fn is_on() -> bool {
    PRIVATE.with(Cell::get)
}

/// The private rules, or `None` in a normal window.
pub(crate) fn rules() -> Option<PrivateRules> {
    is_on().then_some(PRIVATE_RULES)
}

/// Whether pages visited may be recorded: false in a private window.
pub(crate) fn keeps_history() -> bool {
    rules().is_none_or(|rules| rules.keep_history)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_window_has_no_private_rules() {
        start(false);

        assert!(!is_on());
        assert_eq!(rules(), None);
        assert!(keeps_history());
    }

    #[test]
    fn a_private_window_keeps_no_history_cleans_links_and_shares_nothing() {
        start(true);

        assert!(is_on());
        assert_eq!(
            rules(),
            Some(PrivateRules {
                keep_history: false,
                clean_links: true,
                allow_handoff: false,
                index_in_spotlight: false,
            })
        );
        assert!(!keeps_history());

        start(false); // leave the thread as it was for anything that runs after
    }

    #[test]
    fn the_rules_are_the_same_for_every_reader() {
        start(true);

        let rules = rules().expect("private rules");
        assert!(!rules.keep_history);
        assert!(
            rules.clean_links,
            "cleaning is on in private, whatever the setting"
        );
        assert!(!rules.allow_handoff);
        assert!(!rules.index_in_spotlight);

        start(false);
    }
}
