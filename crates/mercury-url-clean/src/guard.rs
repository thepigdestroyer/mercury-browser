// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The loop guard: a page that keeps navigating back to a tracked address would be rewritten
//! again and again. The same source address rewritten twice within ten seconds is let through
//! unchanged the third time.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use url::Url;

/// How long a rewrite is remembered.
pub const GUARD_WINDOW: Duration = Duration::from_secs(10);
/// Rewrites of one source address allowed inside the window.
const ALLOWED_PER_WINDOW: usize = 2;
/// The most rewrites remembered at once.
const REMEMBERED: usize = 64;

/// One tab's memory of what it rewrote. Holds a hash of each source address, never the address.
#[derive(Debug, Default)]
pub struct RewriteGuard {
    recent: VecDeque<(u64, Duration)>,
}

impl RewriteGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `source` may be rewritten now. `now` is any clock that only goes forward. A
    /// permitted rewrite is remembered; a refused one is not.
    pub fn permit(&mut self, source: &Url, now: Duration) -> bool {
        self.recent
            .retain(|(_, at)| now.saturating_sub(*at) < GUARD_WINDOW);
        let mut hasher = DefaultHasher::new();
        source.as_str().hash(&mut hasher);
        let key = hasher.finish();
        if self.recent.iter().filter(|(seen, _)| *seen == key).count() >= ALLOWED_PER_WINDOW {
            return false;
        }
        if self.recent.len() >= REMEMBERED {
            self.recent.pop_front();
        }
        self.recent.push_back((key, now));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("the test URL is valid")
    }

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    #[test]
    fn the_third_rewrite_of_one_address_inside_the_window_is_refused() {
        let mut guard = RewriteGuard::new();
        let source = url("https://a.example/?utm_source=x");
        assert!(guard.permit(&source, seconds(0)));
        assert!(guard.permit(&source, seconds(1)));
        assert!(!guard.permit(&source, seconds(2)));
        assert!(!guard.permit(&source, seconds(5)));
    }

    #[test]
    fn it_permits_again_once_the_window_has_passed() {
        let mut guard = RewriteGuard::new();
        let source = url("https://a.example/?utm_source=x");
        assert!(guard.permit(&source, seconds(0)));
        assert!(guard.permit(&source, seconds(1)));
        assert!(!guard.permit(&source, seconds(9)));
        assert!(guard.permit(&source, seconds(11)));
    }

    #[test]
    fn other_addresses_are_independent() {
        let mut guard = RewriteGuard::new();
        let source = url("https://a.example/?utm_source=x");
        assert!(guard.permit(&source, seconds(0)));
        assert!(guard.permit(&source, seconds(0)));
        assert!(!guard.permit(&source, seconds(0)));
        assert!(guard.permit(&url("https://a.example/?utm_source=y"), seconds(0)));
    }

    #[test]
    fn the_memory_is_bounded() {
        let mut guard = RewriteGuard::new();
        for index in 0..1000 {
            assert!(guard.permit(&url(&format!("https://a.example/?n={index}")), seconds(0)));
        }
        assert!(guard.recent.len() <= REMEMBERED);
    }
}
