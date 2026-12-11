/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-2, EB12). The context menu's details: the selection and link
// text (clamped), the page and frame URLs, the media state and the editable state.

//! The data of the page context menu (TXT-2 T6) and the helpers of the password hooks.

use embedder_traits::{
    ContextMenuDetails, DateTimeKind, DateTimePickerRequest, EditableDetails,
    EmbedderControlRequest, InputMethodType, MAX_CONTEXT_SELECTION_CHARS, MAX_LINK_TEXT_CHARS,
    MediaDetails, MediaKind, clamp_chars,
};
use js::context::JSContext;
use script_bindings::codegen::GenericBindings::HTMLMediaElementBinding::HTMLMediaElementMethods;
use script_bindings::codegen::GenericBindings::HTMLElementBinding::HTMLElementMethods;
use script_bindings::codegen::GenericBindings::HTMLInputElementBinding::HTMLInputElementMethods;
use script_bindings::codegen::GenericBindings::NodeBinding::NodeMethods;
use script_bindings::inheritance::Castable;
use script_bindings::root::{Dom, DomRoot};
use url::Url;

use crate::dom::document::Document;
use crate::dom::element::Element;
use crate::dom::document::document_embedder_controls::ControlElement;
use crate::dom::document::editing::EditingContext;
use crate::dom::html::form_controls::htmlinputelement::HTMLInputElement;
use crate::dom::html::form_controls::htmltextareaelement::HTMLTextAreaElement;
use crate::dom::html::form_controls::input_type::InputType;
use crate::dom::html::form_controls::text_control::TextControlElement;
use crate::dom::inputevent::HitTestResult;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::{Node, NodeTraits};
use crate::dom::types::{HTMLAnchorElement, HTMLMediaElement, HTMLVideoElement};

/// The picker request for a date/time input, or `None` for any other type. The value is the
/// input's sanitised value (empty when invalid); min, max and step are the attributes verbatim.
pub(crate) fn date_time_request(input: &HTMLInputElement) -> Option<DateTimePickerRequest> {
    let kind = match *input.input_type() {
        InputType::Date(_) => DateTimeKind::Date,
        InputType::Time(_) => DateTimeKind::Time,
        InputType::Month(_) => DateTimeKind::Month,
        InputType::Week(_) => DateTimeKind::Week,
        InputType::DatetimeLocal(_) => DateTimeKind::DatetimeLocal,
        _ => return None,
    };
    let attribute = |name: &str| {
        input
            .upcast::<Element>()
            .get_attribute_string_value(&html5ever::LocalName::from(name))
            .filter(|value| !value.is_empty())
    };
    Some(DateTimePickerRequest {
        kind,
        value: input.Value().to_string(),
        min: attribute("min"),
        max: attribute("max"),
        step: attribute("step"),
    })
}

/// Asks the browser to show the picker of `input` (a date/time input).
pub(crate) fn show_date_time_picker(cx: &mut JSContext, input: &HTMLInputElement) {
    let Some(request) = date_time_request(input) else {
        return;
    };
    input
        .owner_document()
        .embedder_controls()
        .show_embedder_control(
            cx,
            ControlElement::DateTimeInput(Dom::from_ref(input)),
            EmbedderControlRequest::DateTimePicker(request),
            None,
        );
}

/// Hides the picker of `input` if it is open (the input left the document).
pub(crate) fn hide_date_time_picker(input: &HTMLInputElement) {
    input
        .owner_document()
        .embedder_controls()
        .hide_embedder_control(input.upcast());
}

/// A picker answer through the input's own value sanitisation. `None` when the answer is
/// invalid for the input's kind, or sanitises to nothing while the input had a value (both are
/// ignored, as the spec says the answer is never trusted).
pub(crate) fn sanitise_picker_value(
    input: &HTMLInputElement,
    answer: Option<String>,
) -> Option<script_bindings::str::DOMString> {
    let answer = answer?;
    let mut value = script_bindings::str::DOMString::from(answer);
    input.sanitize_value(&mut value);
    if value.is_empty() && !input.Value().is_empty() {
        return None;
    }
    Some(value)
}

/// The details of the page context menu: what Mercury's own entries need.
pub(crate) fn context_menu_details(
    cx: &mut JSContext,
    document: &Document,
    hit: &HitTestResult,
    editing: &EditingContext,
    anchor: Option<&HTMLAnchorElement>,
) -> Box<ContextMenuDetails> {
    let window = document.window();
    let is_password = editing
        .event_target()
        .downcast::<HTMLInputElement>()
        .is_some_and(|input| input.is_password_field());

    // A password field carries no text, neither as a selection nor as a link.
    let selection_text = if is_password {
        None
    } else {
        editing
            .selection_content(cx)
            .map(|text| clamp_chars(&text, MAX_CONTEXT_SELECTION_CHARS))
    };
    let link_text = if is_password {
        None
    } else {
        anchor.map(|anchor| {
            let text = anchor
                .upcast::<Node>()
                .GetTextContent()
                .unwrap_or_default();
            clamp_chars(&text.str(), MAX_LINK_TEXT_CHARS)
        })
    };

    // The page's URL is the top level's when it is local: a frame cannot claim another page.
    let page_url = if window.is_top_level() {
        Some(document.url().into_url())
    } else {
        window
            .top_level_document_if_local()
            .map(|top| top.url().into_url())
    };

    Box::new(ContextMenuDetails {
        selection_text,
        link_text,
        page_url,
        frame_url: Some(document.url().into_url()),
        is_top_level_frame: window.is_top_level(),
        media: media_details(&hit.node),
        editable: editable_details(&hit.node),
        is_password,
    })
}

/// The media element under the pointer and its state: the nearest `<video>` or `<audio>`
/// ancestor, its current source and its flags.
fn media_details(node: &Node) -> Option<MediaDetails> {
    // Shadow-including: the hit may be inside the UA shadow tree of the media controls.
    let media_node = node
        .inclusive_ancestors(ShadowIncluding::Yes)
        .find(|node| node.is::<HTMLMediaElement>())?;
    let media = media_node.downcast::<HTMLMediaElement>()?;
    let kind = if media_node.is::<HTMLVideoElement>() {
        MediaKind::Video
    } else {
        MediaKind::Audio
    };
    Some(MediaDetails {
        kind,
        // `currentSrc` is absolute and empty before a source is chosen.
        src: Url::parse(&media.CurrentSrc().to_string()).ok(),
        paused: media.Paused(),
        muted: media.Muted(),
        looping: media.Loop(),
        controls: media.Controls(),
    })
}

/// The editable state of the hit node, when it is editable or inside an editing host.
fn editable_details(node: &Node) -> Option<EditableDetails> {
    let host = node.editing_host_of()?;
    let element = host.downcast::<Element>()?;

    let input = node
        .inclusive_ancestors(ShadowIncluding::No)
        .find_map(|node| node.downcast::<HTMLInputElement>().map(DomRoot::from_ref));
    let textarea = node
        .inclusive_ancestors(ShadowIncluding::No)
        .find_map(|node| node.downcast::<HTMLTextAreaElement>().map(DomRoot::from_ref));

    let input_type = input
        .as_ref()
        .and_then(|input| InputMethodType::try_from(&*input.input_type()).ok());
    let read_only = input
        .as_ref()
        .is_some_and(|input| input.read_only_or_disabled())
        || textarea
            .as_ref()
            .is_some_and(|textarea| textarea.read_only_or_disabled())
        || element
            .downcast::<crate::dom::types::HTMLElement>()
            .is_some_and(|element| element.ContentEditable().str() == "false");
    let multiline = textarea.is_some() || (input.is_none() && host.is::<crate::dom::types::HTMLElement>());

    Some(EditableDetails {
        input_type,
        // `spellcheck` is not exposed by this Servo's HTMLElement binding yet.
        spellcheck: None,
        multiline,
        read_only,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mod_is_not_empty() {
        // Real tests need a document; the context menu's are engine tests
        // (`third_party/servo/tests/mercury_context_menu.rs`).
        let _ = clamp_chars("a", 1);
    }
}
