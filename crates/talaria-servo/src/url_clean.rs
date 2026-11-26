// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Cleaning the address of a page's top-level navigation: the rules are in `mercury-url-clean`,
//! the engine applies the rewrite (`NavigationRequest::allow_rewritten`).

use std::cell::RefCell;
use std::time::Duration;

use log::info;
use mercury_url_clean::{Cleaner, Options, Purpose, RewriteGuard, Step};
use url::Url;

use crate::exit_clearing::EngineSwitches;
use crate::page_requests::page_request_clock;

/// One tab's link cleaning: the switches the browser changes while the engine runs, and the tab's
/// loop guard.
pub(crate) struct TabLinkCleaning {
    switches: EngineSwitches,
    guard: RefCell<RewriteGuard>,
}

impl TabLinkCleaning {
    pub(crate) fn new(switches: EngineSwitches) -> Self {
        Self {
            switches,
            guard: RefCell::new(RewriteGuard::new()),
        }
    }

    /// The address a top-level navigation to `target` loads instead, or None to load `target`.
    pub(crate) fn rewrite(&self, target: &Url) -> Option<Url> {
        decide(
            Cleaner::bundled(),
            &mut self.guard.borrow_mut(),
            self.switches.link_cleaning(),
            target,
            page_request_clock(),
        )
    }
}

/// The cleaned address of a top-level navigation to `target`, when cleaning changes it and the
/// guard allows it; None otherwise. Only http(s) addresses are cleaned.
pub(crate) fn decide(
    cleaner: &Cleaner,
    guard: &mut RewriteGuard,
    options: Options,
    target: &Url,
    now: Duration,
) -> Option<Url> {
    if !matches!(target.scheme(), "http" | "https") {
        return None;
    }
    let cleaned = cleaner.clean(target, Purpose::Navigate, options);
    if !cleaned.changed() {
        return None;
    }
    if !guard.permit(target, now) {
        return None;
    }
    info!(
        "cleaned a navigation to {}: {}",
        target.host_str().unwrap_or("an unknown host"),
        step_kinds(&cleaned.steps)
    );
    Some(cleaned.url)
}

fn step_kinds(steps: &[Step]) -> String {
    steps
        .iter()
        .map(|step| match step {
            Step::Debounced { .. } => "redirect",
            Step::DeAmp { .. } => "amp",
            Step::Stripped(_) => "tracking parameters",
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("a valid URL")
    }

    #[test]
    fn a_tracked_address_gives_the_clean_one() {
        let cleaned = decide(
            Cleaner::bundled(),
            &mut RewriteGuard::new(),
            Options::ALL,
            &url("https://news.example/a?utm_source=x&id=7"),
            Duration::ZERO,
        );

        assert_eq!(cleaned, Some(url("https://news.example/a?id=7")));
    }

    #[test]
    fn nothing_is_rewritten_when_all_three_switches_are_off() {
        let off = Options {
            strip_params: false,
            debounce: false,
            de_amp: false,
        };
        let cleaned = decide(
            Cleaner::bundled(),
            &mut RewriteGuard::new(),
            off,
            &url("https://news.example/a?utm_source=x&id=7"),
            Duration::ZERO,
        );

        assert_eq!(cleaned, None);
    }

    #[test]
    fn a_clean_address_is_left_alone() {
        let cleaned = decide(
            Cleaner::bundled(),
            &mut RewriteGuard::new(),
            Options::ALL,
            &url("https://news.example/a?id=7"),
            Duration::ZERO,
        );

        assert_eq!(cleaned, None);
    }

    #[test]
    fn a_third_rewrite_of_the_same_source_within_ten_seconds_is_let_through() {
        let mut guard = RewriteGuard::new();
        let target = url("https://news.example/a?utm_source=x&id=7");
        let rewrite = |guard: &mut RewriteGuard, secs: u64| {
            decide(
                Cleaner::bundled(),
                guard,
                Options::ALL,
                &target,
                Duration::from_secs(secs),
            )
        };

        assert!(rewrite(&mut guard, 0).is_some());
        assert!(rewrite(&mut guard, 1).is_some());
        assert_eq!(rewrite(&mut guard, 2), None);
    }

    #[test]
    fn only_web_addresses_are_cleaned() {
        for text in ["file:///tmp/a?utm_source=x", "about:blank?utm_source=x"] {
            let cleaned = decide(
                Cleaner::bundled(),
                &mut RewriteGuard::new(),
                Options::ALL,
                &url(text),
                Duration::ZERO,
            );

            assert_eq!(cleaned, None, "{text}");
        }
    }
}
