// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Cleaned links outside a page: "Copy clean link" in the page menu, and links other apps hand
//! to the browser. The rules are in `mercury-url-clean`; the switches come from the privacy
//! settings (`settings::apply_everywhere`).

use std::cell::Cell;

use mercury_url_clean::{Options, Purpose, clean_link};

thread_local! {
    static OPTIONS: Cell<Options> = const { Cell::new(Options::ALL) };
}

/// The switches the privacy settings chose, for links this module cleans.
pub(crate) fn set_options(options: Options) {
    OPTIONS.with(|cell| cell.set(options));
}

pub(crate) fn options() -> Options {
    OPTIONS.with(Cell::get)
}

/// The address to open for a link from another app: cleaned under the switches, or the input
/// as it was when they are all off or the address is not `http(s)`.
pub(crate) fn for_opening(url: &str) -> String {
    clean_link(url, Purpose::Navigate, options()).unwrap_or_else(|| url.to_owned())
}

/// The address "Copy clean link" copies: cleaned for copying, whatever the switches say. None
/// when there is nothing to remove.
pub(crate) fn clean_copy(url: &str) -> Option<String> {
    clean_link(url, Purpose::Copy, Options::ALL)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACKED: &str = "https://a.example/p?utm_source=x&id=7";

    fn with_options<T>(options: Options, check: impl FnOnce() -> T) -> T {
        set_options(options);
        let result = check();
        set_options(Options::ALL);
        result
    }

    #[test]
    fn for_opening_cleans_with_the_switches_on() {
        with_options(Options::ALL, || {
            assert_eq!(for_opening(TRACKED), "https://a.example/p?id=7");
        });
    }

    #[test]
    fn for_opening_returns_the_input_when_the_switches_are_off() {
        let off = Options {
            strip_params: false,
            debounce: false,
            de_amp: false,
        };
        with_options(off, || assert_eq!(for_opening(TRACKED), TRACKED));
    }

    #[test]
    fn for_opening_returns_a_non_web_address_as_it_was() {
        with_options(Options::ALL, || {
            assert_eq!(
                for_opening("file:///tmp/a?utm_source=x"),
                "file:///tmp/a?utm_source=x"
            );
        });
    }

    #[test]
    fn clean_copy_ignores_the_switches() {
        let off = Options {
            strip_params: false,
            debounce: false,
            de_amp: false,
        };
        with_options(off, || {
            assert_eq!(
                clean_copy(TRACKED).as_deref(),
                Some("https://a.example/p?id=7")
            );
        });
    }
}
