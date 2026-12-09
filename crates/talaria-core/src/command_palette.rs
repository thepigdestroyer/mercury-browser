// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The command palette's model (R13 W3-2, MJ11): what a row is, and how what the user typed
//! ranks the rows.
//!
//! There is no command list here and no UI: the app builds a [`PaletteItem`] for every row it
//! can offer (a command from the menus model, an open tab, a bookmark), draws the rows itself
//! and runs the picked one by its `id`. The registry of commands is the menus model's (W3-5
//! owns it), so this module never holds a second copy of a command's name or shortcut.
//!
//! **Matching.** A query matches a candidate when every character of the query appears in the
//! candidate, in order (a subsequence), ignoring case. The matched characters are the earliest
//! such subsequence, except that when the first query character also occurs at a word start that
//! can hold the whole query, the match starts there (so `refresh` highlights `Refresh` in
//! `Hard Refresh`, not the `r` of `Hard`); if the word start cannot hold it, the earliest match
//! is kept. Runs of white space in the query count as one space, and the ends are
//! trimmed, so `"  new   tab "` is `"new tab"`. Because the space is matched like any other
//! character, `"new tab"` does not match `"NewTab"`. Case is folded one character at a time
//! (the first character of the character's lowercase form), so `"CAFÉ"` matches `"café"` but
//! `"STRASSE"` does not match `"straße"` (ß lowercases to itself, not to `ss`).
//!
//! **Scoring.** Every matched character is worth [`MATCH`]; a character matched directly after
//! the previous one adds [`CONSECUTIVE`]; a character matched at the start of the candidate or
//! after a character that is not alphanumeric adds [`BOUNDARY`]; a candidate that is the query
//! adds [`EXACT`], and one that starts with it adds [`PREFIX`]. Higher is better; the constants
//! are private so their exact values can change, but the order they produce is pinned by the
//! tests.
//!
//! **Ranking.** [`rank_items`] keeps every item whose title or one of whose keywords matches.
//! A row whose title matches always ranks above a row that only matches a keyword; within
//! each, the score decides, and equal scores keep the order the caller gave. An empty query
//! lists the items in that order with score 0. At most `limit` rows are returned.
//!
//! The model is pure and bounded: matching is linear in the candidate's length, and a query
//! longer than [`MAX_QUERY_CHARS`] is refused instead of read.

/// The longest query the matcher reads, in characters. A longer one matches nothing: it is
/// never a command, and reading it costs work for no answer.
pub const MAX_QUERY_CHARS: usize = 256;

/// Every matched character is worth this much.
const MATCH: i32 = 1;
/// A character matched directly after the previous matched one.
const CONSECUTIVE: i32 = 2;
/// A character matched at the start of the candidate or after a non-alphanumeric character.
const BOUNDARY: i32 = 3;
/// The whole candidate is the query.
const EXACT: i32 = 100;
/// The candidate starts with the query.
const PREFIX: i32 = 50;

/// One row the palette can show.
///
/// The app makes one per command, tab or bookmark. `id` is what it acts on when the row is
/// picked; nothing here interprets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteItem {
    /// A stable id of what the row does or opens (`"zoom-in"`, `"tab:42"`, `"bookmark:7"`).
    pub id: String,
    /// The row's main text, and the first thing a query is matched against: a command's
    /// name, a tab's title, a bookmark's title.
    pub title: String,
    /// Words that match as well but are not shown: aliases, a menu path, a URL. A match here
    /// never ranks above a match in the title.
    pub keywords: Vec<String>,
}

impl PaletteItem {
    /// A row with no keywords.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            keywords: Vec::new(),
        }
    }
}

/// One query matched against one candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuzzyMatch {
    /// Higher is better; see the module documentation for what adds to it.
    pub score: i32,
    /// The matched character positions in the candidate, in characters (not bytes),
    /// ascending. Empty for an empty query.
    pub positions: Vec<usize>,
}

/// One item that matched, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteMatch {
    /// The item's index in the slice given to [`rank_items`].
    pub index: usize,
    /// The item's best score (the title's when its title matched, else the best keyword's).
    pub score: i32,
    /// The matched character positions in the item's title, for highlighting; empty when only
    /// a keyword matched.
    pub title_positions: Vec<usize>,
}

/// Matches `query` against one candidate string, ignoring case, or `None` when the query's
/// characters are not all in it in order. An empty query matches every candidate with score 0.
///
/// The scoring is described in the module documentation. A query longer than
/// [`MAX_QUERY_CHARS`] does not match.
pub fn fuzzy_match(query: &str, candidate: &str) -> Option<FuzzyMatch> {
    let query = normalise(query);
    let wanted: Vec<char> = query.chars().map(fold).collect();
    if wanted.len() > MAX_QUERY_CHARS {
        return None;
    }
    let candidate: Vec<char> = candidate.chars().collect();
    let folded: Vec<char> = candidate.iter().copied().map(fold).collect();

    let positions = match_positions(&wanted, &folded)?;

    let mut score = 0;
    let mut previous = None;
    for &at in &positions {
        score += MATCH;
        if previous.is_some_and(|last| last + 1 == at) {
            score += CONSECUTIVE;
        }
        if is_word_start(&folded, at) {
            score += BOUNDARY;
        }
        previous = Some(at);
    }
    if !wanted.is_empty() {
        if folded == wanted {
            score += EXACT;
        } else if folded.starts_with(&wanted) {
            score += PREFIX;
        }
    }
    Some(FuzzyMatch { score, positions })
}

/// Ranks the items whose title or keywords match `query`, best first, at most `limit` of them.
///
/// Title matches come before keyword-only matches; then the score, higher first; equal scores
/// keep the caller's order. An empty query lists the first `limit` items with score 0.
pub fn rank_items(query: &str, items: &[PaletteItem], limit: usize) -> Vec<PaletteMatch> {
    let query = normalise(query);
    if query.chars().count() > MAX_QUERY_CHARS {
        return Vec::new();
    }
    if query.is_empty() {
        return items
            .iter()
            .take(limit)
            .enumerate()
            .map(|(index, _)| PaletteMatch {
                index,
                score: 0,
                title_positions: Vec::new(),
            })
            .collect();
    }
    let mut matches: Vec<PaletteMatch> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            if let Some(title) = fuzzy_match(&query, &item.title) {
                return Some(PaletteMatch {
                    index,
                    score: title.score,
                    title_positions: title.positions,
                });
            }
            item.keywords
                .iter()
                .filter_map(|keyword| fuzzy_match(&query, keyword))
                .max_by_key(|keyword| keyword.score)
                .map(|keyword| PaletteMatch {
                    index,
                    score: keyword.score,
                    title_positions: Vec::new(),
                })
        })
        .collect();
    matches.sort_by(|a, b| {
        a.title_positions
            .is_empty()
            .cmp(&b.title_positions.is_empty())
            .then(b.score.cmp(&a.score))
            .then(a.index.cmp(&b.index))
    });
    matches.truncate(limit);
    matches
}

/// The matched positions: the earliest subsequence of `wanted` in `candidate` from `from` on,
/// unless `wanted`'s first character also occurs at a word start that can hold the whole query,
/// in which case the match starts there instead.
fn match_positions(wanted: &[char], candidate: &[char]) -> Option<Vec<usize>> {
    let earliest = subsequence(wanted, candidate, 0)?;
    if wanted.is_empty() || is_word_start(candidate, earliest[0]) {
        return Some(earliest);
    }
    let word_start = (earliest[0] + 1..candidate.len())
        .find(|&at| candidate[at] == wanted[0] && is_word_start(candidate, at));
    match word_start {
        Some(at) => subsequence(wanted, candidate, at).or(Some(earliest)),
        None => Some(earliest),
    }
}

/// The earliest subsequence of `wanted` in `candidate`, starting the search at `from`.
fn subsequence(wanted: &[char], candidate: &[char], from: usize) -> Option<Vec<usize>> {
    let mut positions = Vec::with_capacity(wanted.len());
    let mut at = from;
    for character in wanted {
        let found = at
            + candidate
                .get(at..)?
                .iter()
                .position(|other| other == character)?;
        positions.push(found);
        at = found + 1;
    }
    Some(positions)
}

/// Whether the character at `at` begins a word: it is the first, or follows a character that is
/// not alphanumeric.
fn is_word_start(candidate: &[char], at: usize) -> bool {
    at == 0 || !candidate[at - 1].is_alphanumeric()
}

/// Trims the query and turns every run of white space into one space.
fn normalise(query: &str) -> String {
    let mut normalised = String::with_capacity(query.len());
    for word in query.split_whitespace() {
        if !normalised.is_empty() {
            normalised.push(' ');
        }
        normalised.push_str(word);
    }
    normalised
}

/// One character's case folded to one character, so positions stay aligned with the
/// candidate: the first character of its lowercase form.
fn fold(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}
