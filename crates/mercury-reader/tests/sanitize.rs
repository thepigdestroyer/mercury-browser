// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The allowlist sanitiser.

use mercury_reader::sanitize::{SanitizeOptions, sanitize};

fn clean(html: &str) -> String {
    sanitize(html, &SanitizeOptions::default())
}

fn clean_with_base(html: &str, base: &str) -> String {
    sanitize(html, &SanitizeOptions::with_base(base))
}

#[test]
fn dangerous_elements_are_dropped_with_their_content() {
    let out = clean(
        "<p>a</p><script>alert(1)</script><style>p{}</style><iframe src=x>inner</iframe><form><input value=y>text</form><p>b</p>",
    );
    assert_eq!(out, "<p>a</p><p>b</p>");
}

#[test]
fn allowed_structure_is_kept() {
    let out = clean("<h2 id=\"one\">One</h2><blockquote><p>q</p></blockquote><ul><li>x</li></ul>");
    assert_eq!(
        out,
        "<h2 id=\"one\">One</h2><blockquote><p>q</p></blockquote><ul><li>x</li></ul>"
    );
}

#[test]
fn an_unknown_element_is_unwrapped() {
    assert_eq!(
        clean("<custom-tag><p>kept</p></custom-tag><font>text</font>"),
        "<p>kept</p>text"
    );
}

#[test]
fn event_handlers_styles_and_classes_are_dropped() {
    let out = clean("<p class=\"x\" style=\"color:red\" onclick=\"evil()\" data-y=\"z\">t</p>");
    assert_eq!(out, "<p>t</p>");
}

#[test]
fn javascript_urls_are_dropped_in_every_spelling() {
    for href in [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        "java\tscript:alert(1)",
        " java\nscript:alert(1) ",
        "vbscript:x",
        "data:text/html,<script>",
    ] {
        let out = clean_with_base(&format!("<a href=\"{href}\">x</a>"), "https://a.example/");
        assert_eq!(out, "<a>x</a>", "{href:?}");
    }
}

#[test]
fn ordinary_schemes_are_kept() {
    let out = clean(
        "<a href=\"https://a.example/x?a=1&amp;b=2\">x</a><a href=\"mailto:a@b.example\">m</a><a href=\"tel:+1\">t</a>",
    );
    assert_eq!(
        out,
        "<a href=\"https://a.example/x?a=1&amp;b=2\">x</a><a href=\"mailto:a@b.example\">m</a><a href=\"tel:+1\">t</a>"
    );
}

#[test]
fn relative_links_are_resolved_against_the_base() {
    assert_eq!(
        clean_with_base(
            "<a href=\"other.html\">o</a>",
            "https://a.example/dir/page.html"
        ),
        "<a href=\"https://a.example/dir/other.html\">o</a>"
    );
    assert_eq!(
        clean_with_base(
            "<a href=\"/root.html\">r</a>",
            "https://a.example/dir/page.html"
        ),
        "<a href=\"https://a.example/root.html\">r</a>"
    );
    assert_eq!(
        clean_with_base("<a href=\"//cdn.example/x\">c</a>", "https://a.example/"),
        "<a href=\"https://cdn.example/x\">c</a>"
    );
}

#[test]
fn a_relative_link_without_a_base_is_dropped() {
    assert_eq!(clean("<a href=\"other.html\">o</a>"), "<a>o</a>");
}

#[test]
fn fragment_links_are_kept_even_with_a_base() {
    assert_eq!(
        clean_with_base("<a href=\"#two\">two</a>", "https://a.example/x"),
        "<a href=\"#two\">two</a>"
    );
}

#[test]
fn images_keep_only_http_sources() {
    let out = clean_with_base(
        "<img src=\"http://a.example/x.png\" alt=\"a\" width=\"10\" height=\"20\"><img src=\"data:image/png;base64,AAAA\"><img src=\"rel.png\">",
        "https://a.example/dir/",
    );
    assert_eq!(
        out,
        "<img src=\"http://a.example/x.png\" alt=\"a\" width=\"10\" height=\"20\"><img><img src=\"https://a.example/dir/rel.png\">"
    );
}

#[test]
fn table_cell_spans_must_be_numbers() {
    assert_eq!(
        clean("<table><tr><td colspan=\"2\" rowspan=\"x\">a</td></tr></table>"),
        "<table><tr><td colspan=\"2\">a</td></tr></table>"
    );
}

#[test]
fn text_and_attribute_values_cannot_become_markup() {
    let out = clean("<p title=\"&quot;&gt;&lt;script&gt;\">a &lt; b &amp; c</p>");
    assert_eq!(out, "<p title=\"&quot;>&lt;script>\">a &lt; b &amp; c</p>");
    assert!(!out.contains("<script>"));
}

#[test]
fn ids_are_kept_only_in_the_plain_form_the_table_of_contents_uses() {
    assert_eq!(
        clean("<h2 id=\"fine-id_1:x.y\">a</h2>"),
        "<h2 id=\"fine-id_1:x.y\">a</h2>"
    );
    assert_eq!(clean("<h2 id=\"has space\">a</h2>"), "<h2>a</h2>");
    assert_eq!(clean("<h2 id=\"quote&#34;id\">a</h2>"), "<h2>a</h2>");
}
