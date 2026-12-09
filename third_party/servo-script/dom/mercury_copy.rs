/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-2, EB13). Copy fidelity: the HTML beside the plain text, and
// sanitised HTML for a page's paste event. The wrapper rule is Gecko's `nsDocumentEncoder`
// "context" idea (rules only, no code copied).

//! The rich side of Copy, Cut and Paste (TXT-2 T4).
//!
//! `selection_html` serialises the selection with the inline ancestors it sits in, so a copied
//! word keeps its bold or its link. The wrapping rule is [`wrapper_tags`], pure and tested. On
//! paste, [`sanitised_html`] runs the page's HTML through the Sanitizer's default configuration
//! before the page's own `paste` handler can read it.
//!
//! Inline computed styles (colour, font) for cross-app paste are a later step: the walk is the
//! part most likely to move at a Servo bump. [`INLINE_COMPUTED_STYLES`] is the switch.

use js::context::JSContext;
use script_bindings::codegen::GenericBindings::NodeBinding::NodeMethods;
use script_bindings::codegen::GenericBindings::SelectionBinding::SelectionMethods;
use script_bindings::codegen::GenericBindings::RangeBinding::RangeMethods;
use script_bindings::inheritance::Castable;
use script_bindings::root::DomRoot;
use script_bindings::str::DOMString;

use crate::dom::bindings::codegen::Bindings::SanitizerBinding::SanitizerConfig;
use crate::dom::documentfragment::DocumentFragment;
use crate::dom::element::Element;
use crate::dom::html::embedded_content::htmlimageelement::HTMLImageElement;
use crate::dom::node::Node;
use crate::dom::node::NodeTraits;
use crate::dom::security::sanitizer::Sanitizer;
use crate::dom::selection::Selection;
use crate::dom::servoparser::ServoParser;
use crate::dom::window::Window;

/// Whether the copied HTML carries inline computed styles (colour, font). Off: the wrapper rule
/// keeps bold, italic, links and code, and the computed-style walk waits for the B1 bump.
pub(crate) const INLINE_COMPUTED_STYLES: bool = false;

/// The inline-formatting element names a copied fragment keeps as wrappers, innermost first,
/// from the ancestors of the range's common ancestor. Stops at the first block name: past it the
/// formatting belongs to a different paragraph.
pub(crate) fn wrapper_tags(ancestor_names: &[&str]) -> Vec<String> {
    const INLINE: [&str; 16] = [
        "a", "b", "i", "u", "s", "em", "strong", "code", "kbd", "samp", "sub", "sup", "mark",
        "small", "span", "font",
    ];
    ancestor_names
        .iter()
        .take_while(|name| INLINE.contains(&name.to_ascii_lowercase().as_str()))
        .map(|name| name.to_ascii_lowercase())
        .collect()
}

/// `html` unless it is over the copied-HTML cap (then the copy is text only).
pub(crate) fn cap_html(html: String) -> Option<String> {
    (html.len() <= embedder_traits::MAX_COPIED_HTML_BYTES).then_some(html)
}

/// The HTML of a document selection: the range's contents, wrapped in its inline ancestors,
/// with a charset prefix. `None` for a collapsed range.
pub(crate) fn selection_html(cx: &mut JSContext, selection: &Selection) -> Option<String> {
    debug_assert!(
        !INLINE_COMPUTED_STYLES,
        "inline computed styles need the computed-style walk, a later step"
    );
    if selection.RangeCount() == 0 {
        return None;
    }
    let range = selection.GetRangeAt(cx, 0).ok()?;
    if range.collapsed() {
        return None;
    }
    let fragment = range.CloneContents(cx).ok()?;

    // The element ancestors of the common ancestor, innermost first.
    let mut names = Vec::new();
    let mut node = Some(range.CommonAncestorContainer());
    while let Some(current) = node {
        if let Some(element) = current.downcast::<Element>() {
            names.push(element.local_name().to_string());
        }
        node = current.GetParentNode();
    }
    let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let wrappers = wrapper_tags(&name_refs);

    let contents = fragment
        .upcast::<Node>()
        .html_serialize(
            cx,
            html5ever::serialize::TraversalScope::ChildrenOnly(None),
            false,
            vec![],
        )
        .to_string();

    let mut html = String::from("<meta charset='utf-8'>");
    for wrapper in wrappers.iter().rev() {
        html.push_str(&format!("<{wrapper}>"));
    }
    html.push_str(&contents);
    for wrapper in &wrappers {
        html.push_str(&format!("</{wrapper}>"));
    }
    cap_html(html)
}

/// `html` after the Sanitizer's default configuration, serialised; `None` when parsing or
/// sanitising fails (the HTML item is then dropped, never given to the page unfiltered).
pub(crate) fn sanitised_html(
    cx: &mut JSContext,
    window: &Window,
    context: &Element,
    html: &str,
) -> Option<String> {
    let document = context.owner_document();
    let fragment = DomRoot::upcast::<Node>(DocumentFragment::new(cx, &document));
    let children = ServoParser::parse_html_fragment(cx, context, DOMString::from(html), true);
    for child in children {
        fragment.AppendChild(cx, &child).ok()?;
    }
    let sanitizer = Sanitizer::new_with_proto(cx, window, None, SanitizerConfig::default());
    sanitizer.sanitize(cx, &fragment, false).ok()?;
    Some(fragment.html_serialize(
        cx,
        html5ever::serialize::TraversalScope::ChildrenOnly(None),
        false,
        vec![],
    )
    .to_string())
}

/// Whether an image of `width` x `height` pixels fits the raw-image cap.
pub(crate) fn fits_pixel_cap(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) <= embedder_traits::MAX_RAW_IMAGE_PIXELS
}

/// The image of a loaded `<img>` as straight RGBA8, if it is loaded, non-empty and within the
/// pixel cap. `None` for a broken, empty or oversized image (nothing is sent).
pub(crate) fn image_of(element: &HTMLImageElement) -> Option<embedder_traits::RawImage> {
    let snapshot = element.get_raster_image_data()?;
    let size = snapshot.size();
    let width = size.width;
    let height = size.height;
    if width == 0 || height == 0 || !fits_pixel_cap(width, height) {
        return None;
    }
    let mut rgba = snapshot.as_raw_bytes().to_vec();
    if snapshot.format() == pixels::SnapshotPixelFormat::BGRA {
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
    }
    if matches!(snapshot.alpha_mode().alpha(), pixels::Alpha::Premultiplied) {
        // Premultiplied alpha -> straight alpha, the form the pasteboard wants.
        for pixel in rgba.chunks_exact_mut(4) {
            let alpha = u32::from(pixel[3]);
            if alpha != 0 && alpha != 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255) / alpha).min(255) as u8;
                }
            }
        }
    }
    Some(embedder_traits::RawImage {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_tags_keeps_inline_ancestors_up_to_a_block() {
        assert_eq!(wrapper_tags(&["b", "a", "p", "body"]), ["b", "a"]);
    }

    #[test]
    fn wrapper_tags_stops_at_block_even_when_inline_follows() {
        assert_eq!(wrapper_tags(&["span", "div", "b"]), ["span"]);
    }

    #[test]
    fn wrapper_tags_of_a_text_in_a_block_is_empty() {
        assert!(wrapper_tags(&["p"]).is_empty());
    }

    #[test]
    fn an_oversized_image_is_not_copied() {
        assert!(fits_pixel_cap(2, 2));
        // Exactly 16 Mpixel (the cap) is allowed; one pixel more is not.
        assert!(fits_pixel_cap(4_096, 4_096));
        assert!(!fits_pixel_cap(5_000, 5_000));
        assert!(!fits_pixel_cap(4_097, 4_096));
    }

    #[test]
    fn cap_html_refuses_over_a_mebibyte() {
        let exactly = "a".repeat(embedder_traits::MAX_COPIED_HTML_BYTES);
        assert!(cap_html(exactly).is_some());
        let over = "a".repeat(embedder_traits::MAX_COPIED_HTML_BYTES + 1);
        assert_eq!(cap_html(over), None);
    }
}
