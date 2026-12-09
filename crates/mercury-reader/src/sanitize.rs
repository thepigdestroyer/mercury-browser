// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Allowlist sanitiser for extracted article HTML.
//!
//! Extraction decides what the article is; this decides what may survive it. The
//! output is escaped by the HTML serialiser, so a page cannot smuggle markup
//! through text or attribute values, and the allowlist is closed: an element or
//! attribute not named here is unwrapped or dropped.

use crate::html::{Element, Node, parse};

/// What may be kept, besides the allowlist itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SanitizeOptions {
    /// The page's address, used to make relative links and images absolute.
    /// Without it a relative URL is dropped: the reader page has its own scheme.
    pub base_url: Option<String>,
}

impl SanitizeOptions {
    /// Options that resolve relative URLs against `base_url`.
    pub fn with_base(base_url: impl Into<String>) -> Self {
        Self {
            base_url: Some(base_url.into()),
        }
    }
}

/// Sanitises an HTML fragment.
pub fn sanitize(html: &str, options: &SanitizeOptions) -> String {
    let document = parse(html);
    filter_children(document.children, options)
        .iter()
        .map(Node::serialize)
        .collect()
}

/// Elements that may stay.
const ALLOWED: &[&str] = &[
    "p",
    "br",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "blockquote",
    "pre",
    "code",
    "em",
    "strong",
    "b",
    "i",
    "u",
    "s",
    "sub",
    "sup",
    "a",
    "img",
    "figure",
    "figcaption",
    "table",
    "thead",
    "tbody",
    "tr",
    "td",
    "th",
    "caption",
    "dl",
    "dt",
    "dd",
    "hr",
    "span",
    "div",
    "section",
    "article",
    "mark",
    "time",
    "abbr",
    "q",
    "cite",
    "small",
];

/// Elements whose content is dropped with them.
const DANGEROUS: &[&str] = &[
    "script", "style", "iframe", "frame", "frameset", "object", "embed", "applet", "form", "input",
    "button", "select", "textarea", "option", "template", "svg", "math", "link", "meta", "base",
    "param", "source", "track", "audio", "video", "canvas", "dialog", "slot", "noscript",
];

fn filter_children(children: Vec<Node>, options: &SanitizeOptions) -> Vec<Node> {
    let mut out = Vec::new();
    for node in children {
        match node {
            Node::Text(text) => out.push(Node::Text(text)),
            Node::Element(mut element) => {
                if DANGEROUS.contains(&element.name.as_str()) {
                    continue;
                }
                element.children = filter_children(element.children, options);
                if ALLOWED.contains(&element.name.as_str()) {
                    filter_attributes(&mut element, options);
                    out.push(Node::Element(element));
                } else {
                    // Unwrap: the element goes, its text stays.
                    out.extend(element.children);
                }
            }
        }
    }
    out
}

fn filter_attributes(element: &mut Element, options: &SanitizeOptions) {
    let name = element.name.clone();
    let mut kept: Vec<(String, String)> = Vec::new();
    for (key, value) in std::mem::take(&mut element.attrs) {
        let value = match (name.as_str(), key.as_str()) {
            (_, "id") if valid_id(&value) => value,
            (_, "lang") if !value.trim().is_empty() => value,
            (_, "dir") if matches!(value.as_str(), "ltr" | "rtl" | "auto") => value,
            ("a", "href") => match safe_href(&value, options) {
                Some(url) => url,
                None => continue,
            },
            (_, "title") => value,
            ("img", "src") => match safe_image(&value, options) {
                Some(url) => url,
                None => continue,
            },
            ("img", "alt") => value,
            ("img", "width" | "height") if digits(&value) => value,
            ("td" | "th", "colspan" | "rowspan") if digits(&value) => value,
            _ => continue,
        };
        kept.push((key, value));
    }
    element.attrs = kept;
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_digit())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
}

/// The lower-cased scheme of `value`, if it starts with one.
///
/// Control characters and whitespace are ignored first: browsers strip them out
/// of `java\tscript:`, so a check that did not would let one through.
fn scheme_of(value: &str) -> Option<String> {
    let normalized: String = value
        .chars()
        .filter(|c| !c.is_ascii_control() && !c.is_ascii_whitespace())
        .collect();
    let colon = normalized.find(':')?;
    if normalized[..colon].find(['/', '?', '#']).is_some() {
        return None;
    }
    let scheme = &normalized[..colon];
    if scheme.is_empty()
        || !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    Some(scheme.to_ascii_lowercase())
}

fn safe_href(value: &str, options: &SanitizeOptions) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if value.starts_with('#') {
        return Some(value.to_owned());
    }
    match scheme_of(value).as_deref() {
        Some("http" | "https" | "mailto" | "tel") => Some(value.to_owned()),
        Some(_) => None,
        None => resolve(options.base_url.as_deref()?, value),
    }
}

fn safe_image(value: &str, options: &SanitizeOptions) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    match scheme_of(value).as_deref() {
        Some("http" | "https") => Some(value.to_owned()),
        Some(_) => None,
        None => resolve(options.base_url.as_deref()?, value)
            .filter(|url| matches!(scheme_of(url).as_deref(), Some("http" | "https"))),
    }
}

/// Joins a relative URL to an absolute http(s) base. A fragment-only URL is the
/// caller's business (it is kept as it is, so a table of contents works).
fn resolve(base: &str, relative: &str) -> Option<String> {
    let (scheme, rest) = base.split_once("://")?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let path = &rest[authority_end..];
    if authority.is_empty() {
        return None;
    }
    if relative.starts_with("//") {
        return Some(format!("{scheme}:{relative}"));
    }
    if relative.starts_with('/') {
        return Some(format!("{scheme}://{authority}{relative}"));
    }
    if relative.starts_with('?') {
        return Some(format!("{scheme}://{authority}{path}{relative}"));
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    let directory = match path.rfind('/') {
        Some(index) => &path[..=index],
        None => "/",
    };
    Some(format!("{scheme}://{authority}{directory}{relative}"))
}
