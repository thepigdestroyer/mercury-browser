/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-2, EB13). Copy fidelity: the HTML beside the plain text, and the
// sanitised HTML a page's paste event can read. The wrapper rule is Gecko's `nsDocumentEncoder`
// "context" idea (the rule only, no code copied).

//! The rich side of Copy, Cut and Paste (TXT-2 T4).
//!
//! [`selection_html`] serialises the selection together with the inline ancestors it sits in, so
//! a copied word keeps its bold or its link. The wrapping rule is [`wrapper_tags`], pure and
//! tested. On paste, [`sanitised_html`] runs the page's HTML through the Sanitizer's default
//! configuration before the page's own `paste` handler can read it.

use embedder_traits::{MAX_COPIED_HTML_BYTES, MAX_RAW_IMAGE_PIXELS, RawImage};
use html5ever::serialize::{HtmlSerializer, SerializeOpts, TraversalScope};
use js::context::JSContext;
use pixels::{SnapshotAlphaMode, SnapshotPixelFormat};
use script_bindings::codegen::GenericBindings::DocumentBinding::DocumentMethods;
use script_bindings::codegen::GenericBindings::RangeBinding::RangeMethods;
use script_bindings::codegen::GenericBindings::SelectionBinding::SelectionMethods;
use script_bindings::codegen::GenericBindings::WindowBinding::WindowMethods;
use script_bindings::inheritance::Castable;
use script_bindings::root::DomRoot;
use script_bindings::str::DOMString;

use crate::dom::bindings::codegen::Bindings::SanitizerBinding::SetHTMLOptions;
use crate::dom::documentfragment::DocumentFragment;
use crate::dom::element::Element;
use crate::dom::html::embedded_content::htmlimageelement::HTMLImageElement;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::Node;
use crate::dom::sanitizer::Sanitizer;
use crate::dom::selection::Selection;
use crate::dom::servoparser::serialize_html_fragment;
use crate::dom::window::Window;

/// The inline-formatting elements a copied fragment is wrapped in (spec D4, the Gecko context
/// rule). Anything else - a block, a table - ends the wrapper chain.
const INLINE_FORMATTING_TAGS: &[&str] = &[
    "a", "b", "i", "u", "s", "em", "strong", "code", "kbd", "samp", "sub", "sup", "mark", "small",
    "span", "font",
];

/// The tags to wrap a copied fragment with, innermost first: `ancestor_names` are the names of
/// the common ancestor and its ancestors outward. Inline-formatting names are kept until the
/// first block (or any non-formatting) name.
pub(crate) fn wrapper_tags(ancestor_names: &[&str]) -> Vec<String> {
    ancestor_names
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .take_while(|name| INLINE_FORMATTING_TAGS.contains(&name.as_str()))
        .collect()
}

/// Refuses HTML over the copy cap (spec §7); the caller falls back to text only.
pub(crate) fn cap_html(html: String) -> Option<String> {
    (html.len() <= MAX_COPIED_HTML_BYTES).then_some(html)
}

/// The selection as HTML: the range's contents serialised, wrapped in its inline ancestors and
/// prefixed with the charset meta, or `None` for a collapsed range or over the cap.
pub(crate) fn selection_html(cx: &mut JSContext, selection: &Selection) -> Option<String> {
    if selection.RangeCount() == 0 {
        return None;
    }
    let range = selection.GetRangeAt(cx, 0).ok()?;
    if range.collapsed() {
        return None;
    }
    let fragment = range.CloneContents(cx).ok()?;

    let mut writer = Vec::new();
    let mut serializer = HtmlSerializer::new(&mut writer, SerializeOpts::default());
    serialize_html_fragment(
        cx,
        &DomRoot::upcast::<Node>(fragment),
        &mut serializer,
        TraversalScope::ChildrenOnly(None),
        false,
        Vec::new(),
    )
    .ok()?;
    let contents = String::from_utf8(writer).ok()?;

    let common_ancestor = range.CommonAncestorContainer();
    let names: Vec<String> = common_ancestor
        .inclusive_ancestors(ShadowIncluding::No)
        .filter_map(|node| {
            node.downcast::<Element>()
                .map(|element| element.local_name().to_string())
        })
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let tags = wrapper_tags(&names);

    let mut html = String::from("<meta charset='utf-8'>");
    for tag in tags.iter().rev() {
        html.push('<');
        html.push_str(tag);
        html.push('>');
    }
    html.push_str(&contents);
    for tag in &tags {
        html.push_str("</");
        html.push_str(tag);
        html.push('>');
    }

    cap_html(html)
}

/// The straight RGBA8 pixels of a loaded image, or `None` when it is not loaded, empty or over
/// the 16 Mpixel cap (spec D5).
pub(crate) fn image_of(element: &HTMLImageElement) -> Option<RawImage> {
    raw_image(element.get_raster_image_data()?)
}

fn raw_image(mut snapshot: pixels::Snapshot) -> Option<RawImage> {
    let size = snapshot.size();
    if size.width == 0
        || size.height == 0
        || u64::from(size.width) * u64::from(size.height) > MAX_RAW_IMAGE_PIXELS
    {
        return None;
    }
    snapshot.transform(
        SnapshotAlphaMode::Transparent {
            premultiplied: false,
        },
        SnapshotPixelFormat::RGBA,
    );
    Some(RawImage {
        width: size.width,
        height: size.height,
        rgba: snapshot.as_raw_bytes().to_vec(),
    })
}

/// Runs `html` through the Sanitizer's default configuration and returns it serialised, for a
/// page's paste event; `None` when the HTML cannot be parsed or sanitised.
pub(crate) fn sanitised_html(cx: &mut JSContext, window: &Window, html: &str) -> Option<String> {
    let document = window.Document();
    let context = DomRoot::upcast::<Element>(document.GetBody()?);
    let target = DomRoot::upcast::<Node>(DocumentFragment::new(cx, &document));
    let options = SetHTMLOptions::default();
    Sanitizer::set_and_filter_html(cx, &target, &context, DOMString::from(html), &options, true)
        .ok()?;
    Some(
        target
            .html_serialize(cx, TraversalScope::ChildrenOnly(None), false, Vec::new())
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_tags_keeps_inline_ancestors_up_to_a_block() {
        assert_eq!(wrapper_tags(&["b", "a", "p", "body"]), vec!["b", "a"]);
    }

    #[test]
    fn wrapper_tags_stops_at_block_even_when_inline_follows() {
        assert_eq!(wrapper_tags(&["span", "div", "b"]), vec!["span"]);
    }

    #[test]
    fn wrapper_tags_of_a_text_in_a_block_is_empty() {
        assert!(wrapper_tags(&["p"]).is_empty());
    }

    #[test]
    fn cap_html_refuses_over_a_mebibyte() {
        assert_eq!(cap_html("a".repeat(MAX_COPIED_HTML_BYTES + 1)), None);
        assert!(cap_html("a".repeat(MAX_COPIED_HTML_BYTES)).is_some());
    }

    #[test]
    fn an_oversized_image_is_not_copied() {
        let snapshot = pixels::Snapshot::from_vec(
            euclid::default::Size2D::new(5000, 5000),
            SnapshotPixelFormat::RGBA,
            SnapshotAlphaMode::Opaque,
            Vec::new(),
        );
        assert!(raw_image(snapshot).is_none());
    }
}
