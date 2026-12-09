// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Text fragments: the `#:~:text=` part of a link (`MD25`).
//!
//! A link can point at a phrase instead of an element:
//! `https://example.com/page#:~:text=prefix-,start,end,-suffix`. Parsing and
//! matching live here so that they are tested once; the page script that
//! highlights the range is the engine half (`X-CE2`). Matching is
//! case-insensitive, prefers a match that begins and ends at word boundaries,
//! and works on the plain text, so it can be reused for any document.

use std::ops::Range;

/// One `text=` directive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextFragment {
    /// Text that must come just before the match.
    pub prefix: Option<String>,
    /// The text to find.
    pub start: String,
    /// Text that must follow `start`; the match ends after it.
    pub end: Option<String>,
    /// Text that must come just after the match.
    pub suffix: Option<String>,
}

/// Parses the `text=` directives out of a URL fragment (with or without the
/// leading `#`). Anything that is not a well-formed text directive is ignored.
pub fn parse_fragment_directives(fragment: &str) -> Vec<TextFragment> {
    let fragment = fragment.strip_prefix('#').unwrap_or(fragment);
    let Some((_, directives)) = fragment.split_once(":~:") else {
        return Vec::new();
    };
    directives
        .split('&')
        .filter_map(|directive| {
            let (key, value) = directive.split_once('=')?;
            if key != "text" {
                return None;
            }
            parse_text_directive(value)
        })
        .collect()
}

/// `[prefix-,]start[,end][,-suffix]`, still percent-encoded.
fn parse_text_directive(value: &str) -> Option<TextFragment> {
    let parts: Vec<&str> = value.split(',').collect();
    let mut rest = &parts[..];
    let mut prefix = None;
    let mut suffix = None;
    if rest.len() >= 2 && rest[0].ends_with('-') {
        prefix = Some(percent_decode(&rest[0][..rest[0].len() - 1]));
        rest = &rest[1..];
    }
    if rest.len() >= 2 && rest[rest.len() - 1].starts_with('-') {
        suffix = Some(percent_decode(&rest[rest.len() - 1][1..]));
        rest = &rest[..rest.len() - 1];
    }
    let start = percent_decode(rest.first()?);
    if start.is_empty() {
        return None;
    }
    let end = rest
        .get(1)
        .map(|end| percent_decode(end))
        .filter(|end| !end.is_empty());
    Some(TextFragment {
        prefix: prefix.filter(|prefix| !prefix.is_empty()),
        start,
        end,
        suffix: suffix.filter(|suffix| !suffix.is_empty()),
    })
}

/// Decodes `%XX` escapes as UTF-8 (`+` stays a plus: fragments are not queries).
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = |byte: u8| match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                b'A'..=b'F' => Some(byte - b'A' + 10),
                _ => None,
            };
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Finds the first match of `fragment` in `text`, as a byte range.
///
/// A match at a word boundary is preferred; if none is, the first match is
/// returned. `prefix` and `suffix`, when given, must be adjacent to the match.
pub fn match_fragment(text: &str, fragment: &TextFragment) -> Option<Range<usize>> {
    if fragment.start.is_empty() {
        return None;
    }
    let mut from = 0;
    let mut first = None;
    while let Some(start) = find_ci(text, &fragment.start, from) {
        let start_end = start + fragment.start.len();
        let range = match &fragment.end {
            Some(end) => match find_ci(text, end, start_end) {
                Some(end_start) => start..end_start + end.len(),
                None => {
                    from = next_boundary(text, start);
                    continue;
                }
            },
            None => start..start_end,
        };
        let prefix_ok = fragment
            .prefix
            .as_ref()
            .is_none_or(|prefix| ends_with_ci(&text[..start], prefix));
        let suffix_ok = fragment
            .suffix
            .as_ref()
            .is_none_or(|suffix| starts_with_ci(&text[range.end..], suffix));
        if prefix_ok && suffix_ok {
            let at_boundaries = at_word_start(text, range.start) && at_word_end(text, range.end);
            if at_boundaries {
                return Some(range);
            }
            first.get_or_insert(range);
        }
        from = next_boundary(text, start);
    }
    first
}

fn next_boundary(text: &str, index: usize) -> usize {
    text[index..]
        .chars()
        .next()
        .map_or(text.len(), |c| index + c.len_utf8())
}

fn at_word_start(text: &str, index: usize) -> bool {
    text[..index]
        .chars()
        .next_back()
        .is_none_or(|c| !is_word(c))
}

fn at_word_end(text: &str, index: usize) -> bool {
    text[index..].chars().next().is_none_or(|c| !is_word(c))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn starts_with_ci(haystack: &str, needle: &str) -> bool {
    let mut haystack = haystack.chars();
    needle.chars().all(|wanted| {
        haystack
            .next()
            .is_some_and(|found| found == wanted || found.eq_ignore_ascii_case(&wanted))
    })
}

fn ends_with_ci(haystack: &str, needle: &str) -> bool {
    let count = needle.chars().count();
    let mut boundaries: Vec<usize> = haystack.char_indices().map(|(index, _)| index).collect();
    boundaries.push(haystack.len());
    if boundaries.len() < count + 1 {
        return false;
    }
    let start = boundaries[boundaries.len() - 1 - count];
    starts_with_ci(&haystack[start..], needle)
}

fn find_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    if from > haystack.len() {
        return None;
    }
    haystack[from..]
        .char_indices()
        .map(|(offset, _)| from + offset)
        .find(|&index| starts_with_ci(&haystack[index..], needle))
}
