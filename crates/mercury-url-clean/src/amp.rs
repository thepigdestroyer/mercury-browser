// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! De-AMP by the page itself: a document whose `<html>` element carries the `amp` (or `⚡`)
//! attribute names the publisher's page in `<link rel="canonical">`. This reads that from the
//! start of the document text. It is not wired into a navigation yet: that needs the response
//! body of the main document (R14c, PB1).

use url::Url;

/// How much of the document is read: the `<html>` and `<head>` of any real page are in it.
const READ_LIMIT: usize = 64 * 1024;

/// The canonical address of the AMP document `html` (the page at `page`), when it is one and the
/// canonical address is a different `http(s)` page.
pub fn canonical_of_amp_page(html: &str, page: &Url) -> Option<Url> {
    let mut end = html.len().min(READ_LIMIT);
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    let text = &html[..end];
    let lower = text.to_ascii_lowercase();
    let (_, html_tag) = tag_named(text, &lower, 0, "<html")?;
    if !has_attribute(html_tag, &["amp", "⚡", "⚡️"]) {
        return None;
    }
    let mut from = 0;
    while let Some((start, tag)) = tag_named(text, &lower, from, "<link") {
        from = start + 5;
        if attribute(tag, "rel").is_some_and(|rel| {
            rel.split_ascii_whitespace()
                .any(|word| word.eq_ignore_ascii_case("canonical"))
        }) && let Some(href) = attribute(tag, "href")
        {
            let canonical = page.join(href.trim()).ok()?;
            return (matches!(canonical.scheme(), "http" | "https")
                && canonical.host_str().is_some()
                && canonical != *page)
                .then_some(canonical);
        }
    }
    None
}

/// The first tag from byte `from` on that starts with `name` (lower-case, `<` included) and is not
/// the start of a longer name, from its `<` to its `>`. `lower` is `text` in ASCII lower case.
fn tag_named<'a>(text: &'a str, lower: &str, from: usize, name: &str) -> Option<(usize, &'a str)> {
    let mut search = from;
    while let Some(found) = lower.get(search..)?.find(name) {
        let start = search + found;
        let after = start + name.len();
        let longer_name = lower[after..]
            .chars()
            .next()
            .is_some_and(|next| next.is_ascii_alphanumeric() || next == '-');
        if !longer_name {
            let end = quote_aware_end(&text[start..])?;
            return Some((start, &text[start..start + end]));
        }
        search = after;
    }
    None
}

/// The length of a tag up to and including its closing `>`, skipping a `>` inside quotes.
fn quote_aware_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (index, character) in tag.char_indices() {
        match (quote, character) {
            (None, '"' | '\'') => quote = Some(character),
            (Some(open), close) if open == close => quote = None,
            (None, '>') => return Some(index + 1),
            _ => {}
        }
    }
    None
}

/// The attributes of a tag as (name, value) pairs, names lower-cased.
fn attributes(tag: &str) -> Vec<(String, Option<String>)> {
    let body = tag.trim_start_matches('<');
    let body = body.trim_end_matches('>').trim_end_matches('/');
    let mut pairs = Vec::new();
    let mut rest = body
        .trim_start_matches(|character: char| !character.is_whitespace())
        .trim_start();
    while !rest.is_empty() {
        let name_end = rest
            .find(|character: char| character.is_whitespace() || character == '=')
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_lowercase();
        rest = rest[name_end..].trim_start();
        let mut value = None;
        if let Some(after_equals) = rest.strip_prefix('=') {
            let after_equals = after_equals.trim_start();
            let (taken, remainder) = match after_equals.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let inner = &after_equals[1..];
                    match inner.find(quote) {
                        Some(close) => (&inner[..close], &inner[close + 1..]),
                        None => (inner, ""),
                    }
                }
                _ => {
                    let end = after_equals
                        .find(char::is_whitespace)
                        .unwrap_or(after_equals.len());
                    (&after_equals[..end], &after_equals[end..])
                }
            };
            value = Some(taken.to_owned());
            rest = remainder.trim_start();
        }
        if !name.is_empty() {
            pairs.push((name, value));
        }
    }
    pairs
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    attributes(tag)
        .into_iter()
        .find(|(candidate, _)| candidate == name)
        .and_then(|(_, value)| value)
}

fn has_attribute(tag: &str, names: &[&str]) -> bool {
    attributes(tag)
        .iter()
        .any(|(candidate, _)| names.iter().any(|name| candidate == name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Url {
        Url::parse("https://amp.example/a/amp").expect("valid")
    }

    fn canonical(html: &str) -> Option<String> {
        canonical_of_amp_page(html, &page()).map(String::from)
    }

    #[test]
    fn the_lightning_bolt_and_the_amp_attribute_both_mark_an_amp_page() {
        for html_tag in [
            "<html ⚡ lang=en>",
            "<html amp>",
            "<HTML AMP lang=\"en\">",
            "<html ⚡️>",
        ] {
            let html = format!(
                "<!doctype html>{html_tag}<head><link rel=\"canonical\" href=\"https://pub.example/a\"></head>"
            );
            assert_eq!(
                canonical(&html),
                Some("https://pub.example/a".to_owned()),
                "{html_tag}"
            );
        }
    }

    #[test]
    fn a_page_that_is_not_amp_is_left_alone() {
        let html = "<html lang=en><head><link rel=canonical href=https://pub.example/a></head>";
        assert_eq!(canonical(html), None);
        assert_eq!(
            canonical("<htmlx amp><link rel=canonical href=https://p.example/>"),
            None
        );
    }

    #[test]
    fn quoting_case_and_rel_lists_do_not_matter() {
        let html = "<html amp><LINK REL='Canonical nofollow' HREF='https://pub.example/a?x=1'>";
        assert_eq!(
            canonical(html),
            Some("https://pub.example/a?x=1".to_owned())
        );
    }

    #[test]
    fn a_relative_canonical_address_is_resolved_against_the_page() {
        let html = "<html amp><link rel=canonical href=\"/story\">";
        assert_eq!(
            canonical(html),
            Some("https://amp.example/story".to_owned())
        );
    }

    #[test]
    fn the_page_itself_a_non_web_scheme_and_no_canonical_give_nothing() {
        assert_eq!(
            canonical("<html amp><link rel=canonical href=\"https://amp.example/a/amp\">"),
            None
        );
        assert_eq!(
            canonical("<html amp><link rel=canonical href=\"javascript:alert(1)\">"),
            None
        );
        assert_eq!(
            canonical("<html amp><link rel=stylesheet href=\"/a.css\">"),
            None
        );
        assert_eq!(canonical("<html amp>"), None);
        assert_eq!(canonical(""), None);
    }

    #[test]
    fn a_greater_than_sign_inside_a_quoted_value_does_not_end_the_tag() {
        let html = "<html amp data-x=\"a>b\"><link rel=canonical href=\"https://pub.example/a\">";
        assert_eq!(canonical(html), Some("https://pub.example/a".to_owned()));
    }

    #[test]
    fn only_the_start_of_the_document_is_read() {
        let mut html = String::from("<html amp>");
        html.push_str(&"x".repeat(READ_LIMIT));
        html.push_str("<link rel=canonical href=\"https://pub.example/a\">");
        assert_eq!(canonical(&html), None);
        // a multi-byte character across the limit does not panic
        let mut html = String::from("<html amp>");
        html.push_str(&"é".repeat(READ_LIMIT));
        assert_eq!(canonical(&html), None);
    }
}
