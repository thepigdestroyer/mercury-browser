// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Article extraction from real page shapes.

use mercury_reader::{Article, extract};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("read the fixture")
}

/// The text with every whitespace run collapsed, for "contains" checks that do not
/// depend on paragraph layout.
fn flat(article: &Article) -> String {
    article
        .text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_blog_post_keeps_the_article_and_drops_the_chrome() {
    let html = fixture("blog-post.html");
    let article = extract(&html, Some("https://green.example/recipes/bread")).expect("an article");
    assert_eq!(article.title, "How to Bake Bread");
    assert_eq!(article.byline.as_deref(), Some("Ada Baker"));
    assert_eq!(article.site_name.as_deref(), Some("Green Kitchen"));
    assert_eq!(
        article.excerpt.as_deref(),
        Some("A simple sourdough loaf, step by step.")
    );
    assert_eq!(article.language.as_deref(), Some("en"));
    assert_eq!(article.url, "https://green.example/recipes/bread");
    let text = flat(&article);
    assert!(text.contains("Sourdough begins with a starter."), "{text}");
    assert!(text.contains("Shape the loaf"), "{text}");
    for gone in ["Popular", "Copyright", "Recipes", "Ten tips", "dataLayer"] {
        assert!(!text.contains(gone), "{gone} survived: {text}");
    }
    assert_eq!(article.toc.len(), 1);
    assert_eq!(article.toc[0].text, "Shaping");
    assert_eq!(article.toc[0].level, 2);
    assert!(article.word_count > 40, "{}", article.word_count);
}

#[test]
fn comments_are_not_part_of_the_article() {
    let html = fixture("article-with-comments.html");
    let article =
        extract(&html, Some("https://travel.example/notes/lighthouse")).expect("an article");
    assert_eq!(article.title, "The Lighthouse");
    assert_eq!(article.site_name.as_deref(), Some("travel.example"));
    let text = flat(&article);
    assert!(
        text.contains("We reached the lighthouse at dusk."),
        "{text}"
    );
    assert!(!text.contains("Great story"), "{text}");
    assert!(!text.contains("Thanks for sharing"), "{text}");
}

#[test]
fn the_table_of_contents_lists_the_headings_in_order() {
    let html = fixture("table-of-contents.html");
    let article = extract(&html, Some("https://sea.example/tides")).expect("an article");
    assert_eq!(article.title, "Understanding Tides");
    let toc: Vec<_> = article
        .toc
        .iter()
        .map(|heading| (heading.text.as_str(), heading.level))
        .collect();
    assert_eq!(toc, [("The Moon", 2), ("Spring Tides", 3), ("The Sun", 2)]);
    assert!(!flat(&article).contains("Contents"));
    assert!(
        article.content_html.contains("id=\"one\""),
        "{}",
        article.content_html
    );
    assert!(
        article.toc.iter().all(|heading| !heading.id.is_empty()),
        "every heading has an id: {:?}",
        article.toc
    );
}

#[test]
fn a_page_with_no_article_gives_none() {
    let html = fixture("no-article.html");
    assert_eq!(extract(&html, None), None);
    assert_eq!(extract("", None), None);
    assert_eq!(extract("<html><body><h1>Hi</h1></body></html>", None), None);
}

#[test]
fn the_title_falls_back_to_the_first_heading() {
    let article = extract(
        "<html><body><article><h1>Just a Heading</h1><p>A paragraph with enough words in it to count as an article, with commas, and more text.</p><p>Another paragraph, also long enough to score, with a second sentence.</p></article></body></html>",
        None,
    )
    .expect("an article");
    assert_eq!(article.title, "Just a Heading");
}
