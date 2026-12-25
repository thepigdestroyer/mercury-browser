// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The address bar's smart rows: what the suggestion list shows beyond history and bookmarks for
//! the text in the field. Pure: engines, open tabs and recent searches come in as data, so every
//! rule here is a table test in this file without a window or a database.

use mercury_omnibox::Context;
use mercury_store::RecentSearch;
use talaria_core::{
    AtCandidate, CompletionMode, OmniboxPlatform as Platform, OpenTab, ReturnKeys,
    SWITCH_TO_TAB_ROWS, Scope, ScopeNames, SearchModes, TabCompletion, Typed,
    switch_to_tab_matches,
};

use crate::history_ui::suggestions::{Emphasis, Row, RowKind};

/// Recent-search rows shown at most.
pub(crate) const RECENT_ROWS: usize = 8;

/// What the history rows are narrowed to by a scope word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScopeFilter {
    Bookmarks,
    History,
}

/// Rows for the list that do not come from the history store.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Extra {
    /// Rows above the search row.
    pub(crate) top: Vec<Row>,
    /// Rows after the history and bookmark suggestions.
    pub(crate) bottom: Vec<Row>,
    /// Rows at the very end that appear only when nothing else would (recent searches for a
    /// prefix: a history match is a better row than a remembered search).
    pub(crate) fallback_bottom: Vec<Row>,
    /// Narrow the history suggestions to one kind of page (a scope word).
    pub(crate) scope_filter: Option<ScopeFilter>,
    /// Drop the history suggestions and the search row: a scope lists only its own rows.
    pub(crate) replace_suggestions: bool,
}

/// Everything [`extra_rows`] reads, bundled so tests can vary one part.
pub(crate) struct ExtraInput<'a> {
    pub(crate) modes: &'a SearchModes,
    pub(crate) tabs: &'a [OpenTab],
    pub(crate) recent: &'a [RecentSearch],
    pub(crate) context: &'a Context,
}

/// A browser action offered by the `@actions` scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Action {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
}

/// What `@actions` offers, in menu order; `@actions <word>` filters the labels.
pub(crate) const ACTIONS: &[Action] = &[
    Action {
        id: "mute",
        label: "Mute tab",
    },
    Action {
        id: "search-tabs",
        label: "Search tabs",
    },
    Action {
        id: "downloads",
        label: "Show downloads",
    },
    Action {
        id: "clear-data",
        label: "Clear browsing data",
    },
    Action {
        id: "settings",
        label: "Open settings",
    },
];

/// The row for a smart answer (`14`, `3.10685596119 mi`, `9:00 PM`); choosing it copies the
/// answer and navigates nowhere.
pub(crate) fn answer_row(text: &str, context: &Context) -> Option<Row> {
    let answer = mercury_omnibox::answer(text, context)?;
    let second = answer
        .detail
        .clone()
        .unwrap_or_else(|| format!("= {}", answer.query));
    Some(row(
        Emphasis::plain(&answer.text),
        Emphasis::plain(&second),
        answer.copy,
        RowKind::Answer,
    ))
}

/// One "Switch to tab" row for an open tab.
fn tab_row(tab: &OpenTab) -> Row {
    let title = if tab.title.trim().is_empty() {
        &tab.url
    } else {
        &tab.title
    };
    row(
        Emphasis::plain(title),
        Emphasis::plain(&format!("Switch to tab · {}", display_url(&tab.url))),
        tab.id.value().to_string(),
        RowKind::SwitchToTab,
    )
}

/// Up to [`SWITCH_TO_TAB_ROWS`] "Switch to tab" rows for `typed`, an exact address first.
pub(crate) fn switch_rows(typed: &str, tabs: &[OpenTab]) -> Vec<Row> {
    switch_to_tab_matches(typed, tabs, SWITCH_TO_TAB_ROWS)
        .into_iter()
        .filter_map(|found| tabs.iter().find(|tab| tab.id == found.tab))
        .map(tab_row)
        .collect()
}

/// The rows of `@tabs` with no query: every open tab the list may offer, in strip order.
fn all_tab_rows(tabs: &[OpenTab]) -> Vec<Row> {
    tabs.iter()
        .filter(|tab| !tab.is_active && !tab.url.starts_with("about:"))
        .take(SWITCH_TO_TAB_ROWS)
        .map(tab_row)
        .collect()
}

/// The engine and scope words an `@` prefix can mean, as rows that fill the field when chosen.
pub(crate) fn completion_rows(candidates: &[AtCandidate]) -> Vec<Row> {
    candidates
        .iter()
        .map(|candidate| {
            let description = match &candidate.mode {
                CompletionMode::Engine { .. } => "Search engine",
                CompletionMode::Scope(scope) => match scope {
                    Scope::Tabs => "Scope: open tabs",
                    Scope::Bookmarks => "Scope: bookmarks",
                    Scope::History => "Scope: history",
                    Scope::Actions => "Scope: browser actions",
                },
            };
            row(
                Emphasis::plain(&candidate.text),
                Emphasis::plain(description),
                format!("{} ", candidate.text),
                RowKind::Completion,
            )
        })
        .collect()
}

/// The actions whose label contains `query`, ignoring case; all of them for an empty query.
pub(crate) fn action_rows(query: &str) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    ACTIONS
        .iter()
        .filter(|action| action.label.to_lowercase().contains(&query))
        .map(|action| {
            row(
                Emphasis::plain(action.label),
                Emphasis::plain("Browser action"),
                action.id.to_owned(),
                RowKind::Action,
            )
        })
        .collect()
}

/// The action with `id`, if it is one of [`ACTIONS`].
pub(crate) fn action(id: &str) -> Option<Action> {
    ACTIONS.iter().copied().find(|action| action.id == id)
}

/// Recent searches whose term starts with `prefix` (ignoring case), newest first, at most
/// [`RECENT_ROWS`], each with a delete button.
pub(crate) fn recent_rows(recent: &[RecentSearch], prefix: &str) -> Vec<Row> {
    let prefix = prefix.trim().to_lowercase();
    recent
        .iter()
        .filter(|search| search.term.to_lowercase().starts_with(&prefix))
        .take(RECENT_ROWS)
        .map(|search| Row {
            can_delete: true,
            ..row(
                Emphasis::plain(&search.term),
                Emphasis::plain("Recent search"),
                search.term.clone(),
                RowKind::RecentSearch,
            )
        })
        .collect()
}

/// The extra rows for `text` in the field.
pub(crate) fn extra_rows(text: &str, input: &ExtraInput<'_>) -> Extra {
    let mut extra = Extra::default();
    let Ok(typed) = input.modes.interpret(text) else {
        return extra;
    };
    match typed {
        Typed::Scope { scope, query } => match scope {
            Scope::Tabs => {
                extra.replace_suggestions = true;
                extra.top = if query.trim().is_empty() {
                    all_tab_rows(input.tabs)
                } else {
                    switch_rows(&query, input.tabs)
                };
            }
            Scope::Bookmarks => extra.scope_filter = Some(ScopeFilter::Bookmarks),
            Scope::History => extra.scope_filter = Some(ScopeFilter::History),
            Scope::Actions => {
                extra.replace_suggestions = true;
                extra.top = action_rows(&query);
            }
        },
        Typed::Search { .. } => {
            if let Some(answer) = answer_row(text, input.context) {
                extra.top.push(answer);
            }
            extra.top.extend(switch_rows(text, input.tabs));
            if text.trim_start().starts_with('@') {
                extra.bottom = completion_rows(&input.modes.at_candidates(text));
            } else if extra.top.is_empty() {
                extra.fallback_bottom = recent_rows(input.recent, text);
            }
        }
        Typed::Address(url) => {
            extra.top = switch_rows(url.as_str(), input.tabs);
        }
    }
    extra
}

/// A URL as a row shows it: without the scheme and a trailing slash on a bare host.
fn display_url(url: &str) -> String {
    let shown = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    match shown.strip_suffix('/') {
        Some(host) if !host.contains('/') => host.to_owned(),
        _ => shown.to_owned(),
    }
}

fn row(title: Emphasis, url: Emphasis, target: String, kind: RowKind) -> Row {
    Row {
        is_search: false,
        is_bookmark: false,
        kind,
        can_delete: false,
        title,
        url,
        target,
        typed: false,
    }
}

/// The modifier keys of a Return press, as the core's Return table reads them.
pub(crate) fn return_keys(shift: bool, alt: bool, ctrl: bool, meta: bool) -> ReturnKeys {
    ReturnKeys {
        shift,
        alt,
        ctrl,
        meta,
    }
}

/// The platform whose Return table applies.
pub(crate) const fn platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::Mac
    } else {
        Platform::Other
    }
}

/// The address-bar scope words (editable later; the defaults for now).
pub(crate) fn scope_names() -> ScopeNames {
    ScopeNames::default()
}

/// What Tab completes `text` to, if anything.
pub(crate) fn tab_completion(modes: &SearchModes, text: &str) -> Option<TabCompletion> {
    modes.complete_with_tab(text)
}

/// The `typed` rows of a scope's own list are `SwitchToTab`s; a completion goes back to the
/// field. Used by the tests and by the chosen-row dispatch.
#[cfg(test)]
fn kind_of(rows: &[Row]) -> Vec<RowKind> {
    rows.iter().map(|row| row.kind).collect()
}

#[cfg(test)]
mod tests {
    use mercury_store::RecentSearch;
    use talaria_core::{EngineEntry, OpenTab, ScopeNames, SearchModes, TabId};

    use super::*;

    fn ctx() -> Context {
        Context {
            now_unix_secs: 1_795_348_800,
            local_zone: "Europe/London".into(),
            clock24: false,
        }
    }

    fn engines() -> Vec<EngineEntry> {
        vec![
            EngineEntry {
                id: "duckduckgo".into(),
                name: "DuckDuckGo".into(),
                keyword: "@duckduckgo".into(),
                url_template: "https://duckduckgo.com/?q={searchTerms}".into(),
            },
            EngineEntry {
                id: "wikipedia".into(),
                name: "Wikipedia (en)".into(),
                keyword: "@wikipedia".into(),
                url_template:
                    "https://en.wikipedia.org/w/index.php?title=Special:Search&search={searchTerms}"
                        .into(),
            },
            EngineEntry {
                id: "docs".into(),
                name: "Docs".into(),
                keyword: "d".into(),
                url_template: "https://docs.test/search?q={searchTerms}".into(),
            },
        ]
    }

    fn modes() -> SearchModes {
        SearchModes::new(engines(), "duckduckgo", ScopeNames::default())
    }

    fn tabs() -> Vec<OpenTab> {
        vec![
            OpenTab {
                id: TabId::new(1),
                title: "Rust Book".into(),
                url: "https://doc.rust-lang.org/book/".into(),
                is_active: true,
            },
            OpenTab {
                id: TabId::new(2),
                title: "Rust by Example".into(),
                url: "https://doc.rust-lang.org/rust-by-example/".into(),
                is_active: false,
            },
            OpenTab {
                id: TabId::new(3),
                title: "Cargo Guide".into(),
                url: "https://doc.rust-lang.org/cargo/".into(),
                is_active: false,
            },
        ]
    }

    fn recent() -> Vec<RecentSearch> {
        vec![
            RecentSearch {
                term: "rust book".into(),
                engine_id: Some("duckduckgo".into()),
                count: 2,
                last_at_ms: 2,
            },
            RecentSearch {
                term: "ruby gems".into(),
                engine_id: None,
                count: 1,
                last_at_ms: 1,
            },
            RecentSearch {
                term: "cargo".into(),
                engine_id: None,
                count: 1,
                last_at_ms: 0,
            },
        ]
    }

    fn extra(text: &str) -> Extra {
        let tabs = tabs();
        let recent = recent();
        let context = ctx();
        extra_rows(
            text,
            &ExtraInput {
                modes: &modes(),
                tabs: &tabs,
                recent: &recent,
                context: &context,
            },
        )
    }

    #[test]
    fn an_answer_comes_first() {
        let found = extra("2*(3+4)");
        assert_eq!(found.top[0].kind, RowKind::Answer);
        assert_eq!(found.top[0].title.before, "14");
        assert_eq!(found.top[0].target, "14");
        assert_eq!(found.top[0].url.before, "= 2*(3+4)");

        let conversion = extra("5 km to mi");
        assert_eq!(conversion.top[0].title.before, "3.10685596119 mi");
        assert_eq!(conversion.top[0].target, "3.10685596119 mi");

        let time = extra("time in tokyo");
        assert_eq!(time.top[0].title.before, "9:00 PM");
        assert_eq!(time.top[0].url.before, "Tokyo · Sun 22 Nov · UTC+9");

        // Not maths: no answer row, and the recent searches take its place.
        let plain = extra("hello world");
        assert!(plain.top.is_empty());
        assert!(plain.bottom.is_empty());
        assert!(plain.fallback_bottom.is_empty());
    }

    #[test]
    fn an_at_prefix_lists_scopes_then_engines() {
        let candidates = extra("@").bottom;
        let titles: Vec<&str> = candidates
            .iter()
            .map(|row| row.title.before.as_str())
            .collect();
        assert_eq!(
            titles,
            [
                "@tabs",
                "@bookmarks",
                "@history",
                "@actions",
                "@duckduckgo",
                "@wikipedia"
            ]
        );
        assert!(
            candidates
                .iter()
                .all(|row| row.kind == RowKind::Completion && row.target.ends_with(' '))
        );
        assert_eq!(candidates[0].target, "@tabs ");
        assert_eq!(candidates[4].url.before, "Search engine");

        let unique = extra("@wik").bottom;
        assert_eq!(unique.len(), 1);
        assert_eq!(unique[0].title.before, "@wikipedia");
        assert_eq!(extra("@zzz").bottom.len(), 0);
        // A whole keyword with a query is a search, not a completion.
        assert!(extra("@wikipedia rust").bottom.is_empty());
    }

    #[test]
    fn a_scope_narrows_to_its_source() {
        let tabs_scope = extra("@tabs rust");
        assert!(tabs_scope.replace_suggestions);
        assert_eq!(kind_of(&tabs_scope.top), [RowKind::SwitchToTab; 2]);
        assert_eq!(tabs_scope.top[0].target, "2");
        assert_eq!(tabs_scope.top[0].title.before, "Rust by Example");
        assert_eq!(
            tabs_scope.top[0].url.before,
            "Switch to tab · doc.rust-lang.org/rust-by-example/"
        );

        // No query: every eligible tab (the active one is never offered).
        let all = extra("@tabs");
        assert_eq!(kind_of(&all.top), [RowKind::SwitchToTab; 2]);

        assert_eq!(
            extra("@bookmarks x").scope_filter,
            Some(ScopeFilter::Bookmarks)
        );
        assert_eq!(extra("@history x").scope_filter, Some(ScopeFilter::History));

        let actions = extra("@actions mute");
        assert!(actions.replace_suggestions);
        assert_eq!(actions.top.len(), 1);
        assert_eq!(actions.top[0].target, "mute");
        assert_eq!(actions.top[0].title.before, "Mute tab");
        let all_actions = extra("@actions");
        assert_eq!(all_actions.top.len(), ACTIONS.len());
        assert_eq!(
            all_actions
                .top
                .iter()
                .map(|row| row.target.as_str())
                .collect::<Vec<_>>(),
            ["mute", "search-tabs", "downloads", "clear-data", "settings"]
        );
    }

    #[test]
    fn matching_tabs_are_offered_before_history_and_an_exact_address_first() {
        let word = extra("rust");
        assert_eq!(kind_of(&word.top), [RowKind::SwitchToTab; 2]);

        let exact = extra("https://doc.rust-lang.org/cargo/");
        assert_eq!(exact.top.len(), 1);
        assert_eq!(exact.top[0].target, "3");

        // The active tab is never offered.
        let active = extra("https://doc.rust-lang.org/book/");
        assert!(active.top.is_empty());
    }

    #[test]
    fn recent_searches_fill_an_otherwise_empty_list_by_prefix() {
        let rows = recent_rows(&recent(), "RU");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title.before, "rust book");
        assert_eq!(rows[0].target, "rust book");
        assert!(rows[0].can_delete);
        assert_eq!(rows[0].kind, RowKind::RecentSearch);
        assert_eq!(rows[1].title.before, "ruby gems");

        assert!(recent_rows(&recent(), "bo").is_empty());
        assert_eq!(recent_rows(&recent(), "").len(), 3);

        // With text, they are the last resort: "ruby" matches one recent term and no tab.
        assert_eq!(extra("ruby").fallback_bottom.len(), 1);
        // ...never beside an answer or a tab row.
        assert!(extra("2+2").fallback_bottom.is_empty());
        assert!(extra("rust").fallback_bottom.is_empty());
    }

    #[test]
    fn return_keys_carry_every_modifier() {
        assert_eq!(
            return_keys(true, false, false, false),
            ReturnKeys {
                shift: true,
                alt: false,
                ctrl: false,
                meta: false
            }
        );
        let expected = if cfg!(target_os = "macos") {
            Platform::Mac
        } else {
            Platform::Other
        };
        assert_eq!(platform(), expected);
    }

    #[test]
    fn tab_completes_keywords_and_scope_words() {
        let modes = modes();
        let completion = tab_completion(&modes, "wikipedia").expect("a completion");
        assert_eq!(completion.text, "@wikipedia ");
        assert_eq!(
            tab_completion(&modes, "@wik").expect("a completion").text,
            "@wikipedia "
        );
        assert_eq!(
            tab_completion(&modes, "@ta").expect("a completion").text,
            "@tabs "
        );
        assert_eq!(
            tab_completion(&modes, "d").expect("a completion").text,
            "d "
        );
        assert!(tab_completion(&modes, "rust").is_none());
    }

    #[test]
    fn actions_are_found_by_id() {
        assert_eq!(action("mute").map(|action| action.label), Some("Mute tab"));
        assert!(action("nope").is_none());
    }
}
