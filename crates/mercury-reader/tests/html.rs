// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The HTML parser, tree and serialiser.

use mercury_reader::html::{decode_entities, escape_attribute, escape_text};
use mercury_reader::{Node, parse};

fn element_text(html: &str, name: &str) -> Option<String> {
    parse(html).find(name).map(|element| element.text_content())
}

#[test]
fn tags_and_attributes_in_every_quote_style() {
    let document = parse(r#"<div id="a" class='b c' data-x=bare checked><span>text</span></div>"#);
    let div = document.find("div").expect("a div");
    assert_eq!(div.attr("id"), Some("a"));
    assert_eq!(div.attr("class"), Some("b c"));
    assert_eq!(div.attr("data-x"), Some("bare"));
    assert_eq!(div.attr("checked"), Some(""));
    assert_eq!(div.find("span").unwrap().text_content(), "text");
}

#[test]
fn names_are_lower_cased() {
    let document = parse("<DIV CLASS=\"X\">a</DIV>");
    let div = document.find("div").expect("a div");
    assert_eq!(div.attr("class"), Some("X"));
    assert_eq!(div.text_content(), "a");
}

#[test]
fn comments_doctypes_and_processing_instructions_are_ignored() {
    let document =
        parse("<!doctype html><!-- a <b>comment</b> --><?xml version=\"1.0\"?><p>kept</p>");
    assert_eq!(document.children.len(), 1);
    assert_eq!(document.text_content(), "kept");
}

#[test]
fn raw_text_content_is_not_parsed() {
    let document = parse(
        "<head><style>p { color: red }</style><script>if (a < b) { document.write('<p>x</p>') }</script></head><p>body</p>",
    );
    let style = document.find("style").expect("a style element");
    assert_eq!(style.children.len(), 0, "{:?}", document.children);
    let script = document.find("script").expect("a script element");
    assert_eq!(script.children.len(), 0);
    assert_eq!(document.text_content(), "body");
}

#[test]
fn title_and_textarea_contents_are_text_with_entities_decoded() {
    assert_eq!(
        element_text("<title>A &amp; B</title>", "title").as_deref(),
        Some("A & B")
    );
    assert_eq!(
        element_text("<textarea><p>not a tag</p></textarea>", "textarea").as_deref(),
        Some("<p>not a tag</p>")
    );
}

#[test]
fn void_elements_have_no_children() {
    let document = parse("<p>a<br>b<img src=x>c<hr></p>");
    let p = document.find("p").expect("a p");
    let br = p
        .children
        .iter()
        .find_map(|child| match child {
            Node::Element(element) if element.name == "br" => Some(element),
            _ => None,
        })
        .expect("a br");
    assert!(br.children.is_empty());
    assert_eq!(p.text_content(), "abc");
}

#[test]
fn implied_end_tags() {
    let document = parse("<p>one<p>two<ul><li>a<li>b</ul>");
    assert_eq!(document.find("ul").unwrap().children.len(), 2);
    let paragraphs: Vec<_> = document
        .children
        .iter()
        .filter_map(|child| match child {
            Node::Element(element) if element.name == "p" => Some(element.text_content()),
            _ => None,
        })
        .collect();
    assert_eq!(paragraphs, ["one", "two"]);
}

#[test]
fn a_stray_end_tag_is_ignored() {
    let document = parse("</div><p>a</p></span>");
    assert_eq!(document.text_content(), "a");
}

#[test]
fn an_unclosed_element_is_closed_at_the_end() {
    let document = parse("<div><p>a");
    assert_eq!(document.find("div").unwrap().text_content(), "a");
}

#[test]
fn character_references() {
    assert_eq!(decode_entities("&amp;&lt;&gt;&quot;&apos;"), "&<>\"'");
    assert_eq!(decode_entities("caf&#233; &#x1F600;"), "café 😀");
    assert_eq!(decode_entities("&nbsp;x"), "\u{a0}x");
    assert_eq!(decode_entities("&unknown; &"), "&unknown; &");
    // Decoded once, not twice.
    assert_eq!(decode_entities("&amp;amp;"), "&amp;");
}

#[test]
fn the_serialiser_escapes_text_and_attributes() {
    assert_eq!(escape_text("a < b & c > d"), "a &lt; b &amp; c &gt; d");
    assert_eq!(
        escape_attribute("a \"b\" & <c>"),
        "a &quot;b&quot; &amp; &lt;c>"
    );
    let document = parse("<p title=\"&quot;x&quot;\">a &amp; b</p>");
    assert_eq!(
        document.serialize(),
        "<p title=\"&quot;x&quot;\">a &amp; b</p>"
    );
}

#[test]
fn unicode_text_survives() {
    let document = parse("<p>héllo <b>wörld</b> 日本</p>");
    assert_eq!(document.text_content(), "héllo wörld 日本");
    assert_eq!(document.serialize(), "<p>héllo <b>wörld</b> 日本</p>");
}
