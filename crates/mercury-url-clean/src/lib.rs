// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Link cleaning that needs no engine (url-clean lane, R13 W1-2): tracking parameters are
//! removed, bounce-tracking wrappers and AMP viewer addresses are unwrapped to the real
//! destination, and "Copy clean link" has its own list. The rules are data (`data/*.json`,
//! compiled in); see `data/README.md` for their sources and licences.
//!
//! Only `http` and `https` addresses are ever changed. Nothing here reads the network or logs a
//! URL.

mod amp;
mod data;
mod debounce;
mod guard;
mod params;
mod pattern;

use std::collections::HashSet;
use std::sync::OnceLock;

use url::Url;

pub use amp::canonical_of_amp_page;
pub use data::{DataError, Sources};
pub use guard::{GUARD_WINDOW, RewriteGuard};
pub use pattern::Pattern;

use debounce::{DebounceRule, Kind};
use params::ParamRule;

/// Wrappers taken off one address, at most (a wrapper around a wrapper).
pub const MAX_HOPS: usize = 5;
/// Longer addresses are left alone.
pub const MAX_URL_BYTES: usize = 8192;

/// Which kinds of cleaning are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Remove tracking parameters.
    pub strip_params: bool,
    /// Unwrap bounce-tracking links.
    pub debounce: bool,
    /// Unwrap AMP viewer and cache addresses.
    pub de_amp: bool,
}

impl Options {
    /// Everything on: the defaults, and what the explicit "Copy clean link" uses.
    pub const ALL: Options = Options {
        strip_params: true,
        debounce: true,
        de_amp: true,
    };
    pub const NONE: Options = Options {
        strip_params: false,
        debounce: false,
        de_amp: false,
    };

    pub fn any(self) -> bool {
        self.strip_params || self.debounce || self.de_amp
    }
}

impl Default for Options {
    fn default() -> Self {
        Options::ALL
    }
}

/// What the cleaned address is for. A copied link also loses the parameters that are not safe to
/// remove from a navigation (the copy-only list).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Navigate,
    Copy,
}

/// One thing cleaning did. Names only, never values: this is what may be logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Debounced {
        from_host: String,
    },
    DeAmp {
        from_host: String,
    },
    /// The (lower-case) names of the parameters removed.
    Stripped(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    pub url: Url,
    pub steps: Vec<Step>,
}

impl Cleaned {
    pub fn changed(&self) -> bool {
        !self.steps.is_empty()
    }
}

/// The compiled rules.
#[derive(Debug)]
pub struct Cleaner {
    debounce: Vec<DebounceRule>,
    /// Scoped (Brave), general and copy-only rules, in that order.
    params: Vec<ParamRule>,
}

impl Cleaner {
    /// The rules compiled into the crate, parsed once. A rule file that does not parse (the tests
    /// make sure none does) would give a cleaner with no rules, never a panic.
    pub fn bundled() -> &'static Cleaner {
        static BUNDLED: OnceLock<Cleaner> = OnceLock::new();
        BUNDLED.get_or_init(|| {
            Cleaner::from_sources(&data::BUNDLED).unwrap_or_else(|error| {
                log::error!("the link-cleaning rules are unusable: {error}");
                Cleaner {
                    debounce: Vec::new(),
                    params: Vec::new(),
                }
            })
        })
    }

    pub fn from_sources(sources: &Sources<'_>) -> Result<Cleaner, DataError> {
        let mut params = data::parse_param_rules("clean-urls.json", sources.scoped, false)?;
        params.extend(data::parse_param_rules(
            "general-params.json",
            sources.general,
            false,
        )?);
        params.extend(data::parse_param_rules(
            "copy-clean.json",
            sources.copy,
            true,
        )?);
        Ok(Cleaner {
            debounce: data::parse_debounce_rules(sources.debounce)?,
            params,
        })
    }

    /// `url` with every wrapper taken off (up to [`MAX_HOPS`]) and the tracking parameters
    /// removed, as far as `options` allow. A URL that is not `http(s)` or is too long comes back
    /// as it is.
    pub fn clean(&self, url: &Url, purpose: Purpose, options: Options) -> Cleaned {
        let mut current = url.clone();
        let mut steps = Vec::new();
        if !matches!(url.scheme(), "http" | "https") || url.as_str().len() > MAX_URL_BYTES {
            return Cleaned {
                url: current,
                steps,
            };
        }
        if options.debounce || options.de_amp {
            let mut visited = HashSet::from([current.to_string()]);
            for _ in 0..MAX_HOPS {
                let Some((next, kind)) = debounce::unwrap_once(
                    &current,
                    &self.debounce,
                    options.debounce,
                    options.de_amp,
                ) else {
                    break;
                };
                if !visited.insert(next.to_string()) {
                    break;
                }
                let from_host = current.host_str().unwrap_or_default().to_owned();
                steps.push(match kind {
                    Kind::Debounce => Step::Debounced { from_host },
                    Kind::DeAmp => Step::DeAmp { from_host },
                });
                current = next;
            }
        }
        if options.strip_params {
            let (stripped, removed) = params::strip(&current, &self.params, purpose);
            if !removed.is_empty() {
                current = stripped;
                steps.push(Step::Stripped(removed));
            }
        }
        Cleaned {
            url: current,
            steps,
        }
    }
}

/// `text` cleaned with the bundled rules, or `None` when it is not an address or cleaning changes
/// nothing.
pub fn clean_link(text: &str, purpose: Purpose, options: Options) -> Option<String> {
    let url = Url::parse(text.trim()).ok()?;
    let cleaned = Cleaner::bundled().clean(&url, purpose, options);
    cleaned.changed().then(|| cleaned.url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("the test URL is valid")
    }

    fn sources<'a>(
        debounce: &'a str,
        scoped: &'a str,
        general: &'a str,
        copy: &'a str,
    ) -> Sources<'a> {
        Sources {
            debounce,
            scoped,
            general,
            copy,
        }
    }

    const WRAP: &str =
        r#"[{"include": ["*://w.example/*"], "exclude": [], "action": "redirect", "param": "u"}]"#;

    #[test]
    fn a_chain_of_wrappers_unwraps_up_to_the_hop_limit() {
        let cleaner = Cleaner::from_sources(&sources(WRAP, "[]", "[]", "[]")).expect("valid");
        let mut address = "https://news.example/a".to_owned();
        for _ in 0..3 {
            let encoded: String =
                url::form_urlencoded::byte_serialize(address.as_bytes()).collect();
            address = format!("https://w.example/go?u={encoded}");
        }
        let cleaned = cleaner.clean(&url(&address), Purpose::Navigate, Options::ALL);
        assert_eq!(cleaned.url.as_str(), "https://news.example/a");
        assert_eq!(cleaned.steps.len(), 3);

        let mut address = "https://news.example/a".to_owned();
        for _ in 0..(MAX_HOPS + 1) {
            let encoded: String =
                url::form_urlencoded::byte_serialize(address.as_bytes()).collect();
            address = format!("https://w.example/go?u={encoded}");
        }
        let cleaned = cleaner.clean(&url(&address), Purpose::Navigate, Options::ALL);
        assert_eq!(cleaned.steps.len(), MAX_HOPS);
        assert!(cleaned.url.as_str().starts_with("https://w.example/go?u="));
    }

    #[test]
    fn a_cycle_stops_at_the_first_repeat() {
        let json = r#"[
            {"include": ["*://a.example/*"], "exclude": [], "action": "redirect", "param": "u"},
            {"include": ["*://b.example/*"], "exclude": [], "action": "redirect", "param": "u"}
        ]"#;
        let cleaner = Cleaner::from_sources(&sources(json, "[]", "[]", "[]")).expect("valid");
        let cleaned = cleaner.clean(
            &url("https://a.example/x?u=https%3A%2F%2Fb.example%2Fy%3Fu%3Dhttps%253A%252F%252Fa.example%252Fx%253Fu%253Dhttps%25253A%25252F%25252Fb.example%25252Fy"),
            Purpose::Navigate,
            Options::ALL,
        );
        assert!(cleaned.steps.len() <= MAX_HOPS);
        assert!(cleaned.url.host_str().is_some());
    }

    #[test]
    fn options_choose_what_is_done() {
        let cleaner =
            Cleaner::from_sources(&sources(WRAP, "[]", r#"[{"params": ["utm_*"]}]"#, "[]"))
                .expect("valid");
        let wrapped = url("https://w.example/go?u=https%3A%2F%2Fnews.example%2Fa%3Futm_source%3Dx");
        let all = cleaner.clean(&wrapped, Purpose::Navigate, Options::ALL);
        assert_eq!(all.url.as_str(), "https://news.example/a");
        let no_strip = cleaner.clean(
            &wrapped,
            Purpose::Navigate,
            Options {
                strip_params: false,
                ..Options::ALL
            },
        );
        assert_eq!(no_strip.url.as_str(), "https://news.example/a?utm_source=x");
        let no_debounce = cleaner.clean(
            &wrapped,
            Purpose::Navigate,
            Options {
                debounce: false,
                ..Options::ALL
            },
        );
        assert_eq!(no_debounce.url, wrapped);
        assert!(
            !cleaner
                .clean(&wrapped, Purpose::Navigate, Options::NONE)
                .changed()
        );
    }

    #[test]
    fn something_that_is_not_http_or_is_too_long_is_left_alone() {
        let cleaner =
            Cleaner::from_sources(&sources("[]", "[]", r#"[{"params": ["utm_*"]}]"#, "[]"))
                .expect("valid");
        for text in [
            "file:///a?utm_source=x",
            "about:blank?utm_source=x",
            "data:text/plain,a?utm_source=x",
        ] {
            assert!(
                !cleaner
                    .clean(&url(text), Purpose::Navigate, Options::ALL)
                    .changed(),
                "{text}"
            );
        }
        let long = format!(
            "https://a.example/?utm_source=x&pad={}",
            "a".repeat(MAX_URL_BYTES)
        );
        assert!(
            !cleaner
                .clean(&url(&long), Purpose::Navigate, Options::ALL)
                .changed()
        );
    }

    #[test]
    fn a_broken_rule_file_is_an_error_not_a_panic() {
        assert!(Cleaner::from_sources(&sources("not json", "[]", "[]", "[]")).is_err());
        assert!(
            Cleaner::from_sources(&sources(
                "[]",
                "[]",
                r#"[{"include": ["bad"], "params": ["x"]}]"#,
                "[]"
            ))
            .is_err()
        );
        assert!(
            Cleaner::from_sources(&sources(
                "[]",
                "[]",
                r#"[{"params": [{"name": "a", "value_regex": "("}]}]"#,
                "[]"
            ))
            .is_err()
        );
    }

    #[test]
    fn clean_link_gives_something_only_when_it_changes_the_link() {
        assert_eq!(
            clean_link(
                " https://example.com/p?utm_source=x&id=7 ",
                Purpose::Copy,
                Options::ALL
            ),
            Some("https://example.com/p?id=7".to_owned())
        );
        assert_eq!(
            clean_link("https://example.com/p?id=7", Purpose::Copy, Options::ALL),
            None
        );
        assert_eq!(clean_link("not a url", Purpose::Copy, Options::ALL), None);
    }
}
