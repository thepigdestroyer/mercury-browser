// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Finds the article in a page and returns it as an [`Article`].
//!
//! The algorithm is readability-style, not the readability algorithm: non-content
//! elements are removed first, then every element is scored by how much prose it holds
//! (paragraphs, length, commas) against how much of it is links, with a weight for
//! telling class and id names. The best element and its qualifying siblings become the
//! article, which is then cleaned, given heading ids and read for its metadata.
//!
//! Everything is deterministic and depends only on the HTML and the URL passed in.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::html::{Document, Element, Node, parse};

/// The article found on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Article {
    /// The page's URL, or an empty string when the caller has none.
    pub url: String,
    /// The article's title.
    pub title: String,
    /// The author, when the page says who wrote it.
    pub byline: Option<String>,
    /// The site's name.
    pub site_name: Option<String>,
    /// A short summary.
    pub excerpt: Option<String>,
    /// The document's language (`<html lang>`).
    pub language: Option<String>,
    /// The cleaned article HTML (sanitise it before showing it).
    pub content_html: String,
    /// The article as plain text, blocks separated by a newline.
    pub text: String,
    /// Words in [`Article::text`].
    pub word_count: usize,
    /// The headings under the title, in document order, with their ids.
    pub toc: Vec<Heading>,
}

/// A heading of the article, as listed in the table of contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// 2 to 6 (`h1` is the title).
    pub level: u8,
    /// The heading's text.
    pub text: String,
    /// The id the heading has in [`Article::content_html`].
    pub id: String,
}

/// Extracts the article from `html`; `url` is the page's address, used to resolve
/// nothing here but kept on the article for the sanitiser and the reader page.
///
/// Returns `None` when the page has no article of at least a paragraph or two.
pub fn extract(html: &str, url: Option<&str>) -> Option<Article> {
    let mut document = parse(html);
    let metadata = Metadata::read(&document);
    let language = document
        .find("html")
        .and_then(|html| html.attr("lang"))
        .map(|lang| lang.trim().to_owned())
        .filter(|lang| !lang.is_empty());
    clean(&mut document.children);

    let scored = score_elements(&document);
    let scores: HashMap<Vec<usize>, f64> = scored
        .iter()
        .map(|scored| (scored.path.clone(), scored.score))
        .collect();
    let best = scored
        .iter()
        .filter(|scored| scored.score > 0.0)
        .max_by(|a, b| a.score.partial_cmp(&b.score).unwrap_or(Ordering::Equal))?;
    let mut best_path = best.path.clone();
    let mut best_score = best.score;

    // A bare paragraph is not a container: its parent is.
    if let Some(Node::Element(element)) = node_at(&document, &best_path)
        && matches!(
            element.name.as_str(),
            "p" | "pre" | "td" | "blockquote" | "li"
        )
        && !best_path.is_empty()
    {
        best_path.pop();
        best_score = scores.get(&best_path).copied().unwrap_or(best_score);
    }
    let Some(Node::Element(best_element)) = node_at(&document, &best_path) else {
        return None;
    };
    let best_class = element_class(best_element);

    let mut article = Element::new("article");
    if best_path.is_empty() {
        article = best_element.clone();
    } else {
        let parent_path = &best_path[..best_path.len() - 1];
        let Some(Node::Element(parent)) = node_at(&document, parent_path) else {
            return None;
        };
        for (index, child) in parent.children.iter().enumerate() {
            let Node::Element(child) = child else {
                continue;
            };
            let mut child_path = parent_path.to_vec();
            child_path.push(index);
            let score = scores
                .get(&child_path)
                .copied()
                .unwrap_or(f64::NEG_INFINITY);
            let same_class = !best_class.is_empty() && element_class(child) == best_class;
            if child_path == best_path || score >= best_score * 0.25 || same_class {
                article.children.push(Node::Element(child.clone()));
            }
        }
    }

    final_clean(&mut article.children);
    let mut toc = Vec::new();
    assign_heading_ids(&mut article, &mut toc);

    let text = block_text(&article);
    let word_count = text.split_whitespace().count();
    if text.chars().count() < 100 {
        return None;
    }
    let paragraphs = paragraph_count(&article);
    if paragraphs == 0 && text.chars().count() < 200 {
        return None;
    }

    let title = metadata
        .title
        .clone()
        .or_else(|| {
            document
                .find("h1")
                .map(|heading| normalize(&heading.text_content()))
        })
        .filter(|title| !title.is_empty())?;
    let byline = metadata
        .author
        .clone()
        .or_else(|| byline_in(&article))
        .filter(|byline| !byline.is_empty());
    let site_name = metadata.site_name.clone().or_else(|| {
        url.and_then(host_of)
            .map(|host| host.trim_start_matches("www.").to_owned())
    });
    let excerpt = metadata
        .description
        .clone()
        .or_else(|| first_paragraph(&article))
        .map(|excerpt| truncate(&excerpt, 200));

    Some(Article {
        url: url.unwrap_or_default().to_owned(),
        title,
        byline,
        site_name,
        excerpt,
        language,
        content_html: crate::sanitize::sanitize(
            &article.serialize(),
            &crate::sanitize::SanitizeOptions {
                base_url: url.map(str::to_owned),
            },
        ),
        text,
        word_count,
        toc,
    })
}

// ---- metadata ----

#[derive(Debug, Default)]
struct Metadata {
    title: Option<String>,
    site_name: Option<String>,
    description: Option<String>,
    author: Option<String>,
}

impl Metadata {
    fn read(document: &Document) -> Self {
        let mut metadata = Metadata::default();
        let document_title = document
            .find("title")
            .map(|title| normalize(&title.text_content()))
            .filter(|title| !title.is_empty());
        metadata.title = meta_content(document, &["og:title", "twitter:title"])
            .or_else(|| document_title.map(|title| strip_site_suffix(&title).to_owned()));
        metadata.site_name = meta_content(document, &["og:site_name"]);
        metadata.description = meta_content(document, &["description", "og:description"]);
        metadata.author = meta_content(document, &["author", "article:author"]);
        metadata
    }
}

/// The content of the first `<meta>` whose `property` or `name` is one of `keys`.
fn meta_content(document: &Document, keys: &[&str]) -> Option<String> {
    fn walk(element: &Element, keys: &[&str]) -> Option<String> {
        if element.name == "meta"
            && let Some(key) = element.attr("property").or_else(|| element.attr("name"))
            && keys.iter().any(|wanted| key.eq_ignore_ascii_case(wanted))
            && let Some(content) = element.attr("content")
        {
            let content = normalize(content);
            if !content.is_empty() {
                return Some(content);
            }
        }
        element.children.iter().find_map(|child| match child {
            Node::Element(child) => walk(child, keys),
            Node::Text(_) => None,
        })
    }
    document.children.iter().find_map(|child| match child {
        Node::Element(element) => walk(element, keys),
        Node::Text(_) => None,
    })
}

/// `How to Bake Bread | Green Kitchen` -> `How to Bake Bread`.
fn strip_site_suffix(title: &str) -> &str {
    if let Some((left, _)) = title.rsplit_once(" | ")
        && !left.trim().is_empty()
    {
        return left.trim();
    }
    for separator in [" - ", " — ", " :: ", " » "] {
        if let Some((left, right)) = title.rsplit_once(separator)
            && !left.trim().is_empty()
            && right.trim().chars().count() <= 30
        {
            return left.trim();
        }
    }
    title
}

fn host_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split_once(':').map_or(host, |(host, _)| host);
    (!host.is_empty()).then_some(host)
}

// ---- removing and cleaning ----

const DROP_TAGS: &[&str] = &[
    "script", "style", "noscript", "template", "iframe", "object", "embed", "svg", "canvas",
    "form", "input", "button", "select", "textarea", "option", "link", "meta", "head", "title",
    "audio", "video", "source", "track", "map", "dialog", "menu", "nav", "aside", "footer",
];

const DROP_ROLES: &[&str] = &[
    "navigation",
    "banner",
    "complementary",
    "contentinfo",
    "search",
    "menu",
    "menubar",
    "dialog",
];

const JUNK_WORDS: &[&str] = &[
    "nav",
    "menu",
    "footer",
    "sidebar",
    "side-bar",
    "comment",
    "share",
    "social",
    "advert",
    "ad-",
    "ads",
    "banner",
    "cookie",
    "modal",
    "popup",
    "promo",
    "related",
    "subscribe",
    "newsletter",
    "breadcrumb",
    "pagination",
    "pager",
    "masthead",
    "toolbar",
    "skip-link",
];

const POSITIVE_WORDS: &[&str] = &[
    "article", "content", "main", "entry", "post", "body", "text", "prose", "story",
];

const NEGATIVE_WORDS: &[&str] = &[
    "comment", "meta", "footer", "sidebar", "ad-", "advert", "nav", "menu", "share", "promo",
    "related", "banner", "cookie",
];

fn class_and_id(element: &Element) -> String {
    format!(
        "{} {}",
        element.attr("class").unwrap_or_default(),
        element.attr("id").unwrap_or_default()
    )
    .to_ascii_lowercase()
}

fn element_class(element: &Element) -> String {
    element
        .attr("class")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn matches_any(name: &str, words: &[&str]) -> bool {
    words.iter().any(|word| name.contains(word))
}

fn is_junk(element: &Element) -> bool {
    matches_any(&class_and_id(element), JUNK_WORDS)
}

fn should_drop(element: &Element) -> bool {
    if DROP_TAGS.contains(&element.name.as_str()) {
        return true;
    }
    if let Some(role) = element.attr("role")
        && DROP_ROLES
            .iter()
            .any(|dropped| role.trim().eq_ignore_ascii_case(dropped))
    {
        return true;
    }
    if element.has_attr("hidden")
        || element
            .attr("aria-hidden")
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
    {
        return true;
    }
    if let Some(style) = element.attr("style") {
        let style = style.to_ascii_lowercase().replace(' ', "");
        if style.contains("display:none") || style.contains("visibility:hidden") {
            return true;
        }
    }
    // Never drop a page's main landmarks because of their class names.
    if matches!(element.name.as_str(), "main" | "article") {
        return false;
    }
    is_junk(element)
}

fn clean(children: &mut Vec<Node>) {
    let old = std::mem::take(children);
    for node in old {
        match node {
            Node::Text(text) => {
                if !text.is_empty() {
                    children.push(Node::Text(text));
                }
            }
            Node::Element(mut element) => {
                if should_drop(&element) {
                    continue;
                }
                clean(&mut element.children);
                children.push(Node::Element(element));
            }
        }
    }
}

/// The last pass over the article: junk again, then link-heavy and empty blocks.
fn final_clean(children: &mut Vec<Node>) {
    let old = std::mem::take(children);
    for node in old {
        match node {
            Node::Text(text) => {
                if !text.trim().is_empty() {
                    children.push(Node::Text(text));
                }
            }
            Node::Element(mut element) => {
                if should_drop(&element) {
                    continue;
                }
                final_clean(&mut element.children);
                let text: String = element.text_content();
                let text_len = text.chars().count();
                let link_len = link_text(element.children.iter()).chars().count();
                let density = if text_len == 0 {
                    0.0
                } else {
                    link_len as f64 / text_len as f64
                };
                if text_len > 0 && density > 0.5 && text_len < 200 {
                    continue;
                }
                let has_media = element.children.iter().any(|child| {
                    matches!(child, Node::Element(element) if matches!(element.name.as_str(), "img" | "br" | "hr"))
                });
                if text.trim().is_empty() && !has_media {
                    continue;
                }
                children.push(Node::Element(element));
            }
        }
    }
}

fn link_text<'a>(nodes: impl Iterator<Item = &'a Node>) -> String {
    let mut text = String::new();
    for node in nodes {
        match node {
            // Bare text is not link text; only text inside an anchor counts.
            Node::Text(_) => {}
            Node::Element(element) => {
                if element.name == "a" {
                    text.push_str(&element.text_content());
                } else {
                    text.push_str(&link_text(element.children.iter()));
                }
            }
        }
    }
    text
}

// ---- scoring ----

#[derive(Debug)]
struct Scored {
    path: Vec<usize>,
    score: f64,
}

fn score_elements(document: &Document) -> Vec<Scored> {
    fn walk(node: &Node, path: &mut Vec<usize>, depth: usize, out: &mut Vec<Scored>) {
        let Node::Element(element) = node else {
            return;
        };
        out.push(Scored {
            path: path.clone(),
            score: element_score(element, depth),
        });
        for (index, child) in element.children.iter().enumerate() {
            path.push(index);
            walk(child, path, depth + 1, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    let mut path = Vec::new();
    for (index, child) in document.children.iter().enumerate() {
        path.push(index);
        walk(child, &mut path, 0, &mut out);
        path.pop();
    }
    out
}

fn element_score(element: &Element, depth: usize) -> f64 {
    let text = element.text_content();
    let text_len = text.chars().count();
    if text_len < 80 {
        return f64::NEG_INFINITY;
    }
    let link_len = link_text(element.children.iter()).chars().count();
    let density = link_len as f64 / text_len as f64;
    if density > 0.6 {
        return -20.0;
    }
    let paragraphs = paragraph_count(element);
    let commas = text.matches(',').count();
    let base = paragraphs as f64 * 4.0
        + (text_len as f64 / 80.0).min(20.0)
        + commas as f64 * 0.3
        + depth as f64 * 0.3;
    base * (1.0 - density) + class_weight(element)
}

/// Paragraph-like descendants with real text in them.
fn paragraph_count(element: &Element) -> usize {
    fn walk(node: &Node, count: &mut usize) {
        if let Node::Element(element) = node {
            if matches!(
                element.name.as_str(),
                "p" | "pre" | "td" | "blockquote" | "li"
            ) && element.text_content().trim().chars().count() >= 20
            {
                *count += 1;
            }
            for child in &element.children {
                walk(child, count);
            }
        }
    }
    let mut count = 0;
    for child in &element.children {
        walk(child, &mut count);
    }
    count
}

fn class_weight(element: &Element) -> f64 {
    let name = class_and_id(element);
    if name.trim().is_empty() {
        return 0.0;
    }
    let mut weight = 0.0;
    if matches_any(&name, POSITIVE_WORDS) {
        weight += 25.0;
    }
    if matches_any(&name, NEGATIVE_WORDS) {
        weight -= 25.0;
    }
    weight
}

fn node_at<'a>(document: &'a Document, path: &[usize]) -> Option<&'a Node> {
    let (first, rest) = path.split_first()?;
    let mut node = document.children.get(*first)?;
    for index in rest {
        let Node::Element(element) = node else {
            return None;
        };
        node = element.children.get(*index)?;
    }
    Some(node)
}

// ---- the article's own content ----

fn is_heading(name: &str) -> Option<u8> {
    match name {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

fn heading_slug(text: &str) -> String {
    let mut slug = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            slug.extend(c.to_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_owned()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
}

fn assign_heading_ids(element: &mut Element, toc: &mut Vec<Heading>) {
    for child in &mut element.children {
        let Node::Element(child) = child else {
            continue;
        };
        if let Some(level) = is_heading(&child.name)
            && level >= 2
        {
            let text = normalize(&child.text_content());
            if text.is_empty() {
                continue;
            }
            let id = child
                .attr("id")
                .filter(|id| valid_id(id))
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    let slug = heading_slug(&text);
                    if slug.is_empty() {
                        format!("reader-heading-{}", toc.len() + 1)
                    } else {
                        slug
                    }
                });
            child.set_attr("id", id.clone());
            toc.push(Heading { level, text, id });
        }
        assign_heading_ids(child, toc);
    }
}

const BLOCK_ELEMENTS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "div",
    "dl",
    "dd",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "td",
    "th",
    "tr",
    "ul",
];

fn block_text(element: &Element) -> String {
    fn walk(element: &Element, out: &mut String) {
        for child in &element.children {
            match child {
                Node::Text(text) => out.push_str(text),
                Node::Element(child) => {
                    if child.name == "br" {
                        out.push('\n');
                    } else if BLOCK_ELEMENTS.contains(&child.name.as_str()) {
                        out.push_str("\n\n");
                        walk(child, out);
                        out.push_str("\n\n");
                    } else {
                        walk(child, out);
                    }
                }
            }
        }
    }
    let mut raw = String::new();
    walk(element, &mut raw);
    // One block per line, with whitespace runs collapsed inside each.
    raw.lines()
        .map(normalize)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Collapses every whitespace run to one space and trims.
pub fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn byline_in(element: &Element) -> Option<String> {
    let name = class_and_id(element);
    if matches_any(&name, &["byline", "author", "dateline", "written-by"]) {
        let text = normalize(&element.text_content());
        if !text.is_empty() {
            return Some(truncate(&text, 120));
        }
    }
    element.children.iter().find_map(|child| match child {
        Node::Element(child) => byline_in(child),
        Node::Text(_) => None,
    })
}

fn first_paragraph(element: &Element) -> Option<String> {
    for child in &element.children {
        match child {
            Node::Element(child) if child.name == "p" => {
                let text = normalize(&child.text_content());
                if text.chars().count() >= 20 {
                    return Some(text);
                }
            }
            Node::Element(child) => {
                if let Some(found) = first_paragraph(child) {
                    return Some(found);
                }
            }
            Node::Text(_) => {}
        }
    }
    None
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
