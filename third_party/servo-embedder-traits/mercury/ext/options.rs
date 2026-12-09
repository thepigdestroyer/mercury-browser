/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane. Add types here only, never in a shared file.

use std::fmt;

use malloc_size_of::malloc_size_of_is_0;
use malloc_size_of_derive::MallocSizeOf;
use serde::{Deserialize, Serialize};

/// The level of isolated-world support the engine has (OD-34): 1 is EE21's content-script
/// global; 2 will be EE22's Xray-lite. The shell refuses to enable a password-manager extension
/// while this is below 2. Reachable as `servo::ISOLATED_WORLD_LEVEL`.
pub const ISOLATED_WORLD_LEVEL: u8 = 1;

/// When an injected script runs in a document (EE20).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum RunAt {
    /// Before the parser starts, after the window proxy exists: before every page script.
    DocumentStart,
    /// At the start of the task that fires `DOMContentLoaded`, before the event.
    DocumentEnd,
    /// Right after the `load` event is dispatched.
    #[default]
    DocumentIdle,
}

malloc_size_of_is_0!(RunAt);

/// The JavaScript world a script runs in (EE21).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum ScriptWorld {
    /// The page's own world.
    #[default]
    Main,
    /// A content-script global, separate from the page (EE21).
    Isolated,
    /// An isolated world for `userScripts` (EE36): treated as `Isolated` until it lands.
    UserScript,
}

malloc_size_of_is_0!(ScriptWorld);

/// The origin a user style sheet is applied with (EE20).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum CssOrigin {
    /// What the injection asked for. Servo 0.8 applies user sheets with `Origin::User`; an
    /// author-origin hook needs layout work, so this is applied as a user sheet with one
    /// `warn!` per sheet (spec D7).
    #[default]
    Author,
    /// The user origin.
    User,
}

malloc_size_of_is_0!(CssOrigin);

/// The maximum number of patterns or globs in one list, and the maximum length of one.
pub const MAX_PATTERNS_PER_LIST: usize = 1_000;
/// The maximum length in bytes of one match pattern or glob.
pub const MAX_PATTERN_BYTES: usize = 2_048;

/// A list of [`InjectionOptions`] fields, for [`InjectionError`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatternList {
    Matches,
    ExcludeMatches,
    IncludeGlobs,
    ExcludeGlobs,
}

impl PatternList {
    pub fn name(self) -> &'static str {
        match self {
            Self::Matches => "matches",
            Self::ExcludeMatches => "exclude_matches",
            Self::IncludeGlobs => "include_globs",
            Self::ExcludeGlobs => "exclude_globs",
        }
    }
}

/// Why [`InjectionOptions::validate`] refused an injection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InjectionError {
    /// More entries in a list than [`MAX_PATTERNS_PER_LIST`].
    TooManyPatterns { list: PatternList, count: usize },
    /// One pattern or glob longer than [`MAX_PATTERN_BYTES`].
    PatternTooLong { list: PatternList, length: usize },
}

impl fmt::Display for InjectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::TooManyPatterns { list, count } => write!(
                formatter,
                "{} has {count} entries; at most {MAX_PATTERNS_PER_LIST} are allowed",
                list.name()
            ),
            Self::PatternTooLong { list, length } => write!(
                formatter,
                "an entry of {} is {length} bytes; at most {MAX_PATTERN_BYTES} are allowed",
                list.name()
            ),
        }
    }
}

impl std::error::Error for InjectionError {}

/// What one injected script or style sheet asks for (EE20, spec section 3.1).
///
/// `None` of these on a [`UserScript`](crate::user_contents::UserScript) or
/// [`UserStyleSheet`](crate::user_contents::UserStyleSheet) is the legacy behaviour: every URL,
/// at `<head>` insertion for scripts and the user origin for styles.
#[derive(Clone, Debug, Default, Deserialize, Eq, MallocSizeOf, PartialEq, Serialize)]
pub struct InjectionOptions {
    /// The extension that registered it, if any (a plain user script has none).
    pub extension_id: Option<String>,
    /// Match patterns (section 4.1); empty matches nothing for a new-style injection.
    pub matches: Vec<String>,
    /// Match patterns that take a URL out again.
    pub exclude_matches: Vec<String>,
    /// Globs a URL string must match, when any are given.
    pub include_globs: Vec<String>,
    /// Globs that take a URL string out again.
    pub exclude_globs: Vec<String>,
    /// When to run a script.
    pub run_at: RunAt,
    /// Whether every frame gets it; `false` is the top frame only.
    pub all_frames: bool,
    /// Whether `about:blank`/`srcdoc`/`data:`/`blob:` documents are matched against the
    /// creator's URL.
    pub match_about_blank: bool,
    /// Whether those documents are matched against the origin only when the creator's URL is
    /// not used.
    pub match_origin_as_fallback: bool,
    /// The world a script runs in (scripts only).
    pub world: ScriptWorld,
    /// The origin of a style sheet (style sheets only; spec D7).
    pub css_origin: CssOrigin,
    /// Whether `file:` documents get it (the shell sets it from the user's toggle).
    pub allow_file_access: bool,
}

impl InjectionOptions {
    /// Refuse a list over [`MAX_PATTERNS_PER_LIST`] or an entry over [`MAX_PATTERN_BYTES`].
    pub fn validate(&self) -> Result<(), InjectionError> {
        for (list, entries) in [
            (PatternList::Matches, &self.matches),
            (PatternList::ExcludeMatches, &self.exclude_matches),
            (PatternList::IncludeGlobs, &self.include_globs),
            (PatternList::ExcludeGlobs, &self.exclude_globs),
        ] {
            if entries.len() > MAX_PATTERNS_PER_LIST {
                return Err(InjectionError::TooManyPatterns {
                    list,
                    count: entries.len(),
                });
            }
            if let Some(entry) = entries.iter().find(|entry| entry.len() > MAX_PATTERN_BYTES) {
                return Err(InjectionError::PatternTooLong {
                    list,
                    length: entry.len(),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(matches: Vec<String>) -> InjectionOptions {
        InjectionOptions {
            matches,
            ..Default::default()
        }
    }

    #[test]
    fn defaults_are_the_legacy_choices() {
        let options = InjectionOptions::default();
        assert_eq!(options.run_at, RunAt::DocumentIdle);
        assert_eq!(options.world, ScriptWorld::Main);
        assert_eq!(options.css_origin, CssOrigin::Author);
        assert!(!options.all_frames);
        assert!(!options.match_about_blank);
        assert!(!options.allow_file_access);
        assert!(options.matches.is_empty());
        assert!(options.validate().is_ok());
    }

    #[test]
    fn a_list_at_the_cap_passes_and_one_over_it_fails() {
        let at_cap = options(vec![
            "https://example.com/".to_owned();
            MAX_PATTERNS_PER_LIST
        ]);
        assert_eq!(at_cap.validate(), Ok(()));
        let over = options(vec![
            "https://example.com/".to_owned();
            MAX_PATTERNS_PER_LIST + 1
        ]);
        assert_eq!(
            over.validate(),
            Err(InjectionError::TooManyPatterns {
                list: PatternList::Matches,
                count: MAX_PATTERNS_PER_LIST + 1,
            })
        );
    }

    #[test]
    fn a_pattern_at_the_cap_passes_and_one_over_it_fails() {
        let at_cap = options(vec!["a".repeat(MAX_PATTERN_BYTES)]);
        assert_eq!(at_cap.validate(), Ok(()));
        let over = options(vec!["a".repeat(MAX_PATTERN_BYTES + 1)]);
        assert_eq!(
            over.validate(),
            Err(InjectionError::PatternTooLong {
                list: PatternList::Matches,
                length: MAX_PATTERN_BYTES + 1,
            })
        );
    }

    #[test]
    fn every_list_is_checked() {
        let long = "x".repeat(MAX_PATTERN_BYTES + 1);
        let mut exclude_matches = InjectionOptions::default();
        exclude_matches.exclude_matches = vec![long.clone()];
        let mut include_globs = InjectionOptions::default();
        include_globs.include_globs = vec![long.clone()];
        let mut exclude_globs = InjectionOptions::default();
        exclude_globs.exclude_globs = vec![long];

        for (list, options) in [
            (PatternList::ExcludeMatches, exclude_matches),
            (PatternList::IncludeGlobs, include_globs),
            (PatternList::ExcludeGlobs, exclude_globs),
        ] {
            assert!(
                matches!(options.validate(), Err(InjectionError::PatternTooLong { list: l, .. }) if l == list),
                "{list:?} was not checked"
            );
        }
    }

    #[test]
    fn the_error_names_the_list_and_never_page_data() {
        let error = InjectionError::PatternTooLong {
            list: PatternList::Matches,
            length: 9,
        };
        assert_eq!(
            error.to_string(),
            "an entry of matches is 9 bytes; at most 2048 are allowed"
        );
    }
}
