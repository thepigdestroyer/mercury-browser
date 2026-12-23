// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Searching the settings window: every row, the section it lives in and the words that find
//! it.
//!
//! This is not the search engines ([`crate::SearchEngine`], `search.rs`): nothing here touches
//! an engine, a keyword or a URL template. It answers "where is the setting for …?" for the
//! settings window's own search field.

use std::cmp::Reverse;

use crate::settings::truncated;

/// A section of the settings window, in the order the window lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingsSection {
    /// Start-up, the home page, zoom and search engines.
    General,
    /// Theme, layout, toolbar and the tab-group controls' look.
    Appearance,
    /// Group keys, switching behaviour and Orbit previews.
    TabGroups,
    /// Blocking, HTTPS-only and what is cleared when the browser quits.
    Privacy,
    /// Where downloads go and what happens to a PDF.
    Downloads,
    /// Saving passwords, the never-save list, saved logins and the generator.
    Passwords,
    /// Per-site permissions and protocol handlers.
    SiteSettings,
    /// Web features and the interface language.
    Advanced,
    /// Tab placement, switching and saved groups.
    Tabs,
    /// Stored site data and exceptions.
    SiteData,
}

impl SettingsSection {
    /// Every section, in the order the window shows them.
    pub const ALL: [SettingsSection; 10] = [
        SettingsSection::General,
        SettingsSection::Appearance,
        SettingsSection::TabGroups,
        SettingsSection::Privacy,
        SettingsSection::Downloads,
        SettingsSection::Passwords,
        SettingsSection::SiteSettings,
        SettingsSection::Advanced,
        SettingsSection::Tabs,
        SettingsSection::SiteData,
    ];

    /// The title the window shows above the section.
    pub fn title(self) -> &'static str {
        match self {
            SettingsSection::General => "General",
            SettingsSection::Appearance => "Appearance",
            SettingsSection::TabGroups => "Tab groups",
            SettingsSection::Privacy => "Privacy and security",
            SettingsSection::Downloads => "Downloads",
            SettingsSection::Passwords => "Passwords",
            SettingsSection::SiteSettings => "Site settings",
            SettingsSection::Advanced => "Advanced",
            SettingsSection::Tabs => "Tabs",
            SettingsSection::SiteData => "Site data",
        }
    }

    /// Its place in the window's list, starting at 0.
    pub fn index(self) -> usize {
        match self {
            SettingsSection::General => 0,
            SettingsSection::Appearance => 1,
            SettingsSection::TabGroups => 2,
            SettingsSection::Privacy => 3,
            SettingsSection::Downloads => 4,
            SettingsSection::Passwords => 5,
            SettingsSection::SiteSettings => 6,
            SettingsSection::Advanced => 7,
            SettingsSection::Tabs => 8,
            SettingsSection::SiteData => 9,
        }
    }
}

/// One row of the settings window that a search can find.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsEntry {
    /// The row's stable id: the same string the settings window uses for the control
    /// (`startup`, `https-only`), or `<area>.<name>` for a row that is not a stored field
    /// (`passwords.saved-logins`).
    pub id: &'static str,
    /// The section the row is in.
    pub section: SettingsSection,
    /// The row's label, as the window shows it.
    pub title: &'static str,
    /// Other words that should find the row: synonyms, and the stored field's name.
    pub keywords: &'static [&'static str],
}

/// Every searchable row, in the order the window shows them: section by section, top to
/// bottom.
const ENTRIES: &[SettingsEntry] = &[
    // General
    SettingsEntry {
        id: "startup",
        section: SettingsSection::General,
        title: "On start-up, open",
        keywords: &[
            "start",
            "startup",
            "new tab",
            "home page",
            "restore session",
            "previous session",
            "begin",
        ],
    },
    SettingsEntry {
        id: "homepage",
        section: SettingsSection::General,
        title: "Home page",
        keywords: &["start page", "home", "url", "address", "website"],
    },
    SettingsEntry {
        id: "open-at-login",
        section: SettingsSection::General,
        title: "Open Mercury Browser at login",
        keywords: &["startup", "login items", "macos"],
    },
    SettingsEntry {
        id: "default-zoom",
        section: SettingsSection::General,
        title: "Default page zoom",
        keywords: &["zoom", "scale", "text size", "magnify", "font size"],
    },
    SettingsEntry {
        id: "search-engine",
        section: SettingsSection::General,
        title: "Search engine",
        keywords: &[
            "search",
            "engine",
            "address bar",
            "duckduckgo",
            "google",
            "bing",
        ],
    },
    // Read-only: the window shows this row switched off and disabled, so it is indexed to
    // explain it, not to change it (`apply_toggle` refuses the id).
    SettingsEntry {
        id: "search-suggestions",
        section: SettingsSection::General,
        title: "Show search suggestions while typing",
        keywords: &["suggestions", "autocomplete", "address bar", "search"],
    },
    // Appearance
    SettingsEntry {
        id: "theme",
        section: SettingsSection::Appearance,
        title: "Theme",
        keywords: &[
            "dark mode",
            "light mode",
            "colour scheme",
            "color scheme",
            "appearance",
            "system",
        ],
    },
    SettingsEntry {
        id: "show-home-button",
        section: SettingsSection::Appearance,
        title: "Show the home button",
        keywords: &["toolbar", "home", "button"],
    },
    SettingsEntry {
        id: "show-bookmarks-bar",
        section: SettingsSection::Appearance,
        title: "Show the bookmarks bar",
        keywords: &["bookmarks", "favourites", "bar", "toolbar"],
    },
    SettingsEntry {
        id: "command-click-opens-tab",
        section: SettingsSection::Appearance,
        title: "Open links in a new tab with ⌘-click",
        keywords: &["command", "click", "link"],
    },
    SettingsEntry {
        id: "new-tab-becomes-active",
        section: SettingsSection::Appearance,
        title: "Make a new tab active when it opens",
        keywords: &["foreground", "activate"],
    },
    SettingsEntry {
        id: "warn-before-quitting",
        section: SettingsSection::Appearance,
        title: "Warn before quitting with several tabs",
        keywords: &["quit", "confirm", "close"],
    },
    SettingsEntry {
        id: "palette",
        section: SettingsSection::Appearance,
        title: "Palette",
        keywords: &[
            "colours", "colors", "signal", "forest", "abyss", "glacier", "ember",
        ],
    },
    SettingsEntry {
        id: "layout",
        section: SettingsSection::Appearance,
        title: "Layout",
        keywords: &[
            "classic",
            "mercury",
            "sidebar",
            "compact",
            "vertical tabs",
            "density",
        ],
    },
    SettingsEntry {
        id: "dock",
        section: SettingsSection::Appearance,
        title: "Group dock",
        keywords: &["groups", "dock", "sidebar", "tab groups"],
    },
    SettingsEntry {
        id: "dock-starts",
        section: SettingsSection::Appearance,
        title: "Dock starts",
        keywords: &["groups", "dock", "open", "shrunk"],
    },
    SettingsEntry {
        id: "ring",
        section: SettingsSection::Appearance,
        title: "Ring from the toolbar hub",
        keywords: &["hub", "ring", "tab groups", "status flags"],
    },
    SettingsEntry {
        id: "orbit",
        section: SettingsSection::Appearance,
        title: "Orbit overview",
        keywords: &["orbit", "overview", "tab groups"],
    },
    SettingsEntry {
        id: "orbit-pinch",
        section: SettingsSection::Appearance,
        title: "Pinch to open Orbit",
        keywords: &["orbit", "pinch", "gesture", "zoom"],
    },
    SettingsEntry {
        id: "keys",
        section: SettingsSection::Appearance,
        title: "Group keys (⌥ + letter)",
        keywords: &["group keys", "option", "shortcut", "tab groups"],
    },
    SettingsEntry {
        id: "dial",
        section: SettingsSection::Appearance,
        title: "Corner dial",
        keywords: &["dial", "corner", "groups", "loading"],
    },
    SettingsEntry {
        id: "dial-corner",
        section: SettingsSection::Appearance,
        title: "Dial corner",
        keywords: &["dial", "corner", "position"],
    },
    SettingsEntry {
        id: "snapshot-cap",
        section: SettingsSection::Appearance,
        title: "Memory for Orbit previews",
        keywords: &["memory", "previews", "orbit", "cap", "megabytes"],
    },
    // Tab groups, in the window's order: beside names, the switch, then the hold time.
    SettingsEntry {
        id: "show-beside-names",
        section: SettingsSection::TabGroups,
        title: "Show keys beside names",
        keywords: &["group keys", "keys", "names", "show", "option"],
    },
    SettingsEntry {
        id: "capture",
        section: SettingsSection::TabGroups,
        title: "When ⌥ switches groups",
        keywords: &[
            "option",
            "switch",
            "group keys",
            "behaviour",
            "behavior",
            "capture",
            "text fields",
        ],
    },
    SettingsEntry {
        id: "hold",
        section: SettingsSection::TabGroups,
        title: "Hold time",
        keywords: &["hold", "delay", "group keys", "option", "duration"],
    },
    // Privacy and security
    SettingsEntry {
        id: "block-ads-and-trackers",
        section: SettingsSection::Privacy,
        title: "Block ads and trackers",
        keywords: &["adblock", "tracking", "filter lists", "content blocker"],
    },
    SettingsEntry {
        id: "update-filter-lists",
        section: SettingsSection::Privacy,
        title: "Update filter lists automatically",
        keywords: &[
            "filter lists",
            "update",
            "publishers",
            "adblock",
            "blocklists",
        ],
    },
    SettingsEntry {
        id: "block-popups",
        section: SettingsSection::Privacy,
        title: "Block pop-up windows",
        keywords: &["popups", "pop-up", "windows"],
    },
    SettingsEntry {
        id: "https-only",
        section: SettingsSection::Privacy,
        title: "Load pages over HTTPS only",
        keywords: &["https", "secure", "insecure", "tls", "site-security"],
    },
    SettingsEntry {
        id: "clear-history-on-exit",
        section: SettingsSection::Privacy,
        title: "Browsing and download history",
        keywords: &["clear on exit", "history", "quit"],
    },
    SettingsEntry {
        id: "clear-cookies-on-exit",
        section: SettingsSection::Privacy,
        title: "Cookies and site data",
        keywords: &["clear on exit", "cookies", "site data", "storage", "quit"],
    },
    SettingsEntry {
        id: "clear-cache-on-exit",
        section: SettingsSection::Privacy,
        title: "Cached files",
        keywords: &["clear on exit", "cache", "files", "quit"],
    },
    SettingsEntry {
        id: "clear-browsing-data",
        section: SettingsSection::Privacy,
        title: "Clear browsing data…",
        keywords: &["delete", "history", "cookies", "cache", "erase"],
    },
    // Downloads
    SettingsEntry {
        id: "download-directory",
        section: SettingsSection::Downloads,
        title: "Save downloads in",
        keywords: &["downloads folder", "path", "directory", "location"],
    },
    SettingsEntry {
        id: "ask-where-to-save",
        section: SettingsSection::Downloads,
        title: "Ask where to save each download",
        keywords: &["downloads", "save as", "prompt", "folder"],
    },
    SettingsEntry {
        id: "keep-finished",
        section: SettingsSection::Downloads,
        title: "Remove finished downloads",
        keywords: &["keep", "clear", "automatic"],
    },
    SettingsEntry {
        id: "pdf",
        section: SettingsSection::Downloads,
        title: "PDF files",
        keywords: &["pdf", "viewer", "download", "open", "document"],
    },
    // Passwords
    SettingsEntry {
        id: "offer-to-save-passwords",
        section: SettingsSection::Passwords,
        title: "Offer to save passwords",
        keywords: &["passwords", "save", "autofill", "keychain", "login"],
    },
    SettingsEntry {
        id: "passwords.never-save",
        section: SettingsSection::Passwords,
        title: "Never save passwords for",
        keywords: &["passwords", "sites", "blocklist", "never"],
    },
    SettingsEntry {
        id: "passwords.saved-logins",
        section: SettingsSection::Passwords,
        title: "Saved logins",
        keywords: &[
            "passwords",
            "logins",
            "search",
            "import",
            "export",
            "site",
            "user name",
        ],
    },
    SettingsEntry {
        id: "passwords.generator",
        section: SettingsSection::Passwords,
        title: "Password generator",
        keywords: &["passwords", "generate", "random", "length", "symbols"],
    },
    SettingsEntry {
        id: "site-settings.defaults",
        section: SettingsSection::SiteSettings,
        title: "Site permissions",
        keywords: &["rules", "camera", "microphone", "location", "defaults"],
    },
    SettingsEntry {
        id: "site-settings.handlers",
        section: SettingsSection::SiteSettings,
        title: "Protocol handlers",
        keywords: &["mailto", "links", "web apps"],
    },
    // Advanced
    SettingsEntry {
        id: "experimental-web-features",
        section: SettingsSection::Advanced,
        title: "Experimental web features",
        keywords: &["web platform", "flags", "experimental", "features"],
    },
    SettingsEntry {
        id: "gpu-canvas",
        section: SettingsSection::Advanced,
        title: "Draw canvases on the GPU",
        keywords: &[
            "canvas",
            "gpu",
            "acceleration",
            "graphics",
            "hardware acceleration",
            "webgl",
        ],
    },
    SettingsEntry {
        id: "swipe-navigation",
        section: SettingsSection::Advanced,
        title: "Swipe with two fingers to go back and forward",
        keywords: &["trackpad", "gesture", "navigation"],
    },
    SettingsEntry {
        id: "language",
        section: SettingsSection::Advanced,
        title: "Language",
        keywords: &["language", "locale", "english", "translation", "interface"],
    },
    SettingsEntry {
        id: "new-tab-position",
        section: SettingsSection::Tabs,
        title: "Open new tabs",
        keywords: &["position", "opener", "start", "end"],
    },
    SettingsEntry {
        id: "switch-to-new-tab",
        section: SettingsSection::Tabs,
        title: "Switch to a new tab at once",
        keywords: &["select", "activate", "background"],
    },
    SettingsEntry {
        id: "return-to-opener",
        section: SettingsSection::Tabs,
        title: "Return to the opener when a tab closes",
        keywords: &["previous", "parent"],
    },
    SettingsEntry {
        id: "auto-close-after",
        section: SettingsSection::Tabs,
        title: "Close idle tabs",
        keywords: &["automatic", "inactive"],
    },
    SettingsEntry {
        id: "site-data.sites",
        section: SettingsSection::SiteData,
        title: "Stored site data",
        keywords: &["cookies", "storage", "indexeddb", "remove"],
    },
    SettingsEntry {
        id: "site-data.exceptions",
        section: SettingsSection::SiteData,
        title: "Certificate exceptions",
        keywords: &["https", "hsts", "revoke"],
    },
];

/// Every searchable row, in window order.
pub fn entries() -> &'static [SettingsEntry] {
    ENTRIES
}

/// The row with `id`, if the window has one.
pub fn entry(id: &str) -> Option<&'static SettingsEntry> {
    ENTRIES.iter().find(|entry| entry.id == id)
}

/// One search result: the row and how well it matched. A higher score is a better match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsHit {
    /// The row that matched.
    pub entry: &'static SettingsEntry,
    /// The match score; only the order between hits is meaningful.
    pub score: u32,
}

/// The longest query searched, in bytes. A longer one is cut at a character boundary.
pub const MAX_QUERY_BYTES: usize = 200;

/// The most hits [`search`] returns.
pub const MAX_RESULTS: usize = 20;

/// The rows that match every word of `query`, best first, at most [`MAX_RESULTS`].
///
/// Matching ignores case. Each word must appear in the row's title, one of its keywords, its
/// section's title or its id (split on `-` and `.`). An empty query, or one of only spaces,
/// finds nothing. The field a word matches ranks title > keyword > section title > id part,
/// at every strength (an exact title word outranks an exact keyword, and so on); a multi-word
/// query that appears as a phrase gets a further bonus. Ties keep the window's order.
pub fn search(query: &str) -> Vec<SettingsHit> {
    let query = truncated(query, MAX_QUERY_BYTES).to_lowercase();
    let terms: Vec<&str> = query.split_whitespace().collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<SettingsHit> = ENTRIES
        .iter()
        .filter_map(|entry| {
            Some(SettingsHit {
                entry,
                score: score(entry, &terms)?,
            })
        })
        .collect();
    hits.sort_by_key(|hit| Reverse(hit.score));
    hits.truncate(MAX_RESULTS);
    hits
}

/// The score of `entry` for `terms`, or `None` unless every term matches.
fn score(entry: &SettingsEntry, terms: &[&str]) -> Option<u32> {
    let title = entry.title.to_lowercase();
    let section = entry.section.title().to_lowercase();
    let keywords: Vec<String> = entry
        .keywords
        .iter()
        .map(|keyword| keyword.to_lowercase())
        .collect();
    let id_parts: Vec<&str> = entry.id.split(['-', '.']).collect();

    let mut total = 0;
    for term in terms {
        // The ranges do not overlap: every title score is above every keyword score, every
        // keyword score above every section score, and every section score above every id
        // score. That keeps the documented title > keyword > section > id-part order at each
        // match strength (exact, prefix, word start, contains).
        let mut best = rank(&title, term, 100, 70, 50, 32);
        for keyword in &keywords {
            best = best.max(rank(keyword, term, 30, 24, 18, 12));
        }
        best = best.max(rank(&section, term, 10, 8, 6, 4));
        for part in &id_parts {
            if *part == *term {
                best = best.max(Some(2));
            } else if part.starts_with(*term) {
                best = best.max(Some(1));
            }
        }
        total += best?;
    }

    // "start page" should find the home page row even though "start" is a better word match
    // in the start-up row: a phrase match beats words scattered over several fields.
    if terms.len() > 1 {
        let phrase = terms.join(" ");
        if title.contains(&phrase) {
            total += 80;
        } else if keywords.iter().any(|keyword| keyword.contains(&phrase)) {
            total += 40;
        }
    }

    Some(total)
}

/// How well `needle` matches `haystack`, or `None` if it does not appear: `exact` when the
/// whole text is the needle, `prefix` at its start, `word` at the start of one of its words,
/// `contains` anywhere else.
fn rank(
    haystack: &str,
    needle: &str,
    exact: u32,
    prefix: u32,
    word: u32,
    contains: u32,
) -> Option<u32> {
    if !haystack.contains(needle) {
        return None;
    }
    if haystack == needle {
        Some(exact)
    } else if haystack.starts_with(needle) {
        Some(prefix)
    } else if starts_a_word(haystack, needle) {
        Some(word)
    } else {
        Some(contains)
    }
}

/// Whether `needle` appears in `haystack` at the start of a word (or at its start).
fn starts_a_word(haystack: &str, needle: &str) -> bool {
    haystack.match_indices(needle).any(|(at, _)| {
        haystack[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric())
    })
}
