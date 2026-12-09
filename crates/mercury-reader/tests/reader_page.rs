// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The reader page renderer.

use mercury_reader::{Article, Heading, ReaderFont, ReaderPage, ReaderStyle, ReaderTheme};

fn heading(level: u8, text: &str) -> Heading {
    Heading {
        level,
        text: text.to_owned(),
        id: text.to_lowercase().replace(' ', "-"),
    }
}

fn article(content_html: &str) -> Article {
    Article {
        url: "https://a.example/dir/page.html".to_owned(),
        title: "A Title".to_owned(),
        byline: Some("Ada".to_owned()),
        site_name: Some("Example".to_owned()),
        excerpt: None,
        language: Some("en".to_owned()),
        content_html: content_html.to_owned(),
        text: "text".to_owned(),
        word_count: 230,
        toc: Vec::new(),
    }
}

#[test]
fn it_renders_a_complete_document() {
    let article = article("<p>hello</p>");
    let page = ReaderPage::new(&article).render();
    assert!(
        page.starts_with("<!doctype html>"),
        "{}",
        &page[..20.min(page.len())]
    );
    assert!(page.contains("<html lang=\"en\""), "{page}");
    assert!(page.contains("<title>A Title</title>"), "{page}");
    assert!(page.contains("<p>hello</p>"), "{page}");
    assert!(page.trim_end().ends_with("</html>"), "{page}");
}

#[test]
fn the_title_and_metadata_are_escaped() {
    let mut article = article("<p>x</p>");
    article.title = "A < B & \"C\"".to_owned();
    article.byline = Some("<script>evil()</script>".to_owned());
    article.site_name = Some("Site <b>".to_owned());
    let page = ReaderPage::new(&article).render();
    assert!(page.contains("A &lt; B &amp; \"C\""), "{page}");
    assert!(!page.contains("<script>evil()"), "{page}");
    assert!(page.contains("Site &lt;b&gt;"), "{page}");
}

#[test]
fn the_theme_and_font_reach_the_page() {
    let article = article("<p>x</p>");
    let style = ReaderStyle {
        theme: ReaderTheme::Dark,
        font: ReaderFont::Sans,
        ..ReaderStyle::new()
    };
    let page = ReaderPage::new(&article).style(style).render();
    assert!(page.contains("data-theme=\"dark\""), "{page}");
    assert!(page.contains("--reader-font: -apple-system"), "{page}");
    let sepia = ReaderPage::new(&article)
        .style(ReaderStyle {
            theme: ReaderTheme::Sepia,
            ..ReaderStyle::new()
        })
        .render();
    assert!(sepia.contains("data-theme=\"sepia\""), "{sepia}");
}

#[test]
fn style_values_are_clamped() {
    let article = article("<p>x</p>");
    let page = ReaderPage::new(&article)
        .style(ReaderStyle {
            font_size_px: 100,
            line_height_tenths: 30,
            max_width_px: 100,
            ..ReaderStyle::new()
        })
        .render();
    assert!(page.contains("--reader-font-size: 32px"), "{page}");
    assert!(page.contains("--reader-line-height: 2.2"), "{page}");
    assert!(page.contains("--reader-width: 400px"), "{page}");

    let page = ReaderPage::new(&article)
        .style(ReaderStyle {
            font_size_px: 4,
            line_height_tenths: 1,
            max_width_px: 9999,
            ..ReaderStyle::new()
        })
        .render();
    assert!(page.contains("--reader-font-size: 12px"), "{page}");
    assert!(page.contains("--reader-line-height: 1.2"), "{page}");
    assert!(page.contains("--reader-width: 1200px"), "{page}");
}

#[test]
fn the_table_of_contents_needs_three_headings() {
    let mut article = article("<h2>a</h2><h2>b</h2><h2>c</h2>");
    article.toc = vec![heading(2, "A"), heading(3, "B"), heading(2, "C")];
    let page = ReaderPage::new(&article).render();
    assert!(page.contains("class=\"reader-toc\""), "{page}");
    assert!(page.contains("<a href=\"#a\">A</a>"), "{page}");

    article.toc = vec![heading(2, "A")];
    let page = ReaderPage::new(&article).render();
    assert!(!page.contains("class=\"reader-toc\""), "{page}");
}

#[test]
fn a_script_in_the_content_is_removed() {
    let article = article("<p>ok</p><script>alert(1)</script><img src=x onerror=y>");
    let page = ReaderPage::new(&article).render();
    assert!(!page.contains("<script>"), "{page}");
    assert!(!page.contains("onerror"), "{page}");
    assert!(page.contains("<p>ok</p>"), "{page}");
}

#[test]
fn relative_links_are_resolved_against_the_article_url() {
    let article = article("<a href=\"other.html\">o</a>");
    let page = ReaderPage::new(&article).render();
    assert!(
        page.contains("href=\"https://a.example/dir/other.html\""),
        "{page}"
    );
}

#[test]
fn the_reading_time_is_at_least_one_minute() {
    let mut article = article("<p>x</p>");
    for (words, minutes) in [(0, 1), (1, 1), (230, 1), (231, 2), (460, 2), (461, 3)] {
        article.word_count = words;
        assert_eq!(
            ReaderPage::new(&article).reading_minutes(),
            minutes,
            "{words}"
        );
    }
}
