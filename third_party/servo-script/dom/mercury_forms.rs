/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-2, EB12). The context menu's details: the selection and link
// text (clamped), the page and frame URLs, the media state and the editable state.

//! The data of the page context menu (TXT-2 T6) and the helpers of the password hooks.

use embedder_traits::{
    ContextMenuDetails, DateTimeKind, DateTimePickerRequest, EditableDetails,
    EmbedderControlId, EmbedderControlRequest, FieldFocus, InputMethodType,
    MAX_CONTEXT_SELECTION_CHARS, MAX_LINK_TEXT_CHARS, MediaDetails, MediaKind, PasswordSubmission,
    clamp_chars,
};
use js::context::JSContext;
use script_bindings::codegen::GenericBindings::HTMLMediaElementBinding::HTMLMediaElementMethods;
use script_bindings::codegen::GenericBindings::HTMLElementBinding::HTMLElementMethods;
use script_bindings::codegen::GenericBindings::HTMLFormElementBinding::HTMLFormElementMethods;
use script_bindings::codegen::GenericBindings::HTMLInputElementBinding::HTMLInputElementMethods;
use script_bindings::codegen::GenericBindings::NodeBinding::NodeMethods;
use script_bindings::inheritance::Castable;
use script_bindings::root::{Dom, DomRoot};
use script_bindings::str::DOMString;
use url::Url;

use crate::dom::document::Document;
use crate::dom::element::Element;
use crate::dom::document::document_embedder_controls::ControlElement;
use crate::dom::document::editing::EditingContext;
use crate::dom::html::form_controls::htmlinputelement::HTMLInputElement;
use crate::dom::html::form_controls::htmlformelement::{FormControl, HTMLFormElement};
use crate::dom::html::form_controls::htmltextareaelement::HTMLTextAreaElement;
use crate::dom::html::form_controls::input_type::InputType;
use crate::dom::html::form_controls::text_control::TextControlElement;
use crate::dom::inputevent::HitTestResult;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::{Node, NodeTraits};
use crate::dom::types::{HTMLAnchorElement, HTMLElement, HTMLMediaElement, HTMLVideoElement};
use crate::dom::window::Window;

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
        .hide_embedder_control_for_element(input.upcast());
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
    // Not `input.sanitize_value`, which also stores the result: the answer would then never differ
    // from the input's value, and an invalid one would empty it.
    input
        .input_type()
        .as_specific()
        .sanitize_value(input, &mut value);
    if value.is_empty() && !input.Value().is_empty() {
        return None;
    }
    Some(value)
}

// passwords (EC47)
//
// The three hooks of R6 section 6: a focused field, a submitted password form and a fill. Every
// message takes the origin from the document itself, never from script, and carries no value
// (the Debug of the types prints flags and lengths only).

/// Serialises a site as the browser shows it ("scheme://host", "null" for an opaque one).
fn site_string(site: &net_traits::pub_domains::Site) -> String {
    match site {
        net_traits::pub_domains::Site::Opaque(_) => "null".to_owned(),
        net_traits::pub_domains::Site::Tuple { scheme, host } => format!("{scheme}://{host}"),
    }
}

/// The top-level site of `document` and whether the document's own site differs from it (a
/// cross-site frame; false for a top-level document).
pub(crate) fn site_and_cross_site(document: &Document) -> (Option<String>, bool) {
    let Some(top_level_site) = document.determine_the_network_partition_key() else {
        return (None, false);
    };
    let top_level_site = site_string(&top_level_site);
    let document_site = net_traits::pub_domains::Site::from_origin(
        &document.origin().immutable().clone(),
    );
    let is_cross_site_frame =
        !document.window().is_top_level() && site_string(&document_site) != top_level_site;
    (Some(top_level_site), is_cross_site_frame)
}

/// The origin of `document`, serialised (the shell checks a credential against it).
pub(crate) fn document_origin(document: &Document) -> String {
    document.origin().immutable().ascii_serialization().into_owned()
}

/// Any non-empty, visible password control in `form`.
pub(crate) fn form_has_password(form: &HTMLFormElement) -> bool {
    form_controls_in_tree_order(form)
        .into_iter()
        .filter_map(|element| element.downcast::<HTMLInputElement>().map(DomRoot::from_ref))
        .any(|input| is_password(&input) && !input.Value().is_empty() && is_rendered(&input))
}

fn form_controls_in_tree_order(form: &HTMLFormElement) -> Vec<DomRoot<Element>> {
    form.upcast::<Node>()
        .traverse_preorder(ShadowIncluding::No)
        .filter_map(|node| node.downcast::<Element>().map(DomRoot::from_ref))
        .filter(|element| {
            element
                .downcast::<HTMLInputElement>()
                .is_some_and(|input| {
                    FormControl::form_owner(input).is_some_and(|owner| &*owner == form)
                })
        })
        .collect()
}

fn is_password(input: &HTMLInputElement) -> bool {
    matches!(*input.input_type(), InputType::Password(_))
}

/// The input's type is one a credential may fill.
fn is_fillable(input: &HTMLInputElement) -> bool {
    matches!(
        *input.input_type(),
        InputType::Password(_) |
            InputType::Text(_) |
            InputType::Email(_) |
            InputType::Tel(_) |
            InputType::Search(_) |
            InputType::Url(_) |
            InputType::Number(_)
    )
}

fn is_rendered(input: &HTMLInputElement) -> bool {
    input
        .upcast::<Node>()
        .border_box_without_reflow()
        .is_some()
}

fn send_text_message(window: &Window, message: embedder_traits::TextMsg) {
    window.send_to_embedder(embedder_traits::EmbedderMsg::Mercury(
        Some(window.webview_id()),
        embedder_traits::MercuryEmbedderMsg::Text(message),
    ));
}

/// Tells the browser that `input` got focus, pairing it with the `InputMethod` control
/// `control` raised for the same focus. Sent for the types a credential may fill, and for any
/// input of a form that has a password control.
pub(crate) fn field_focused(
    cx: &mut JSContext,
    document: &Document,
    control: EmbedderControlId,
    input: &HTMLInputElement,
) {
    let form_has_password = input
        .form_owner()
        .is_some_and(|form| form_has_password(&form));
    if !is_fillable(input) && !form_has_password {
        return;
    }
    let input_type = match InputMethodType::try_from(&*input.input_type()) {
        Ok(input_type) => input_type,
        Err(_) => return,
    };
    let (top_level_site, is_cross_site_frame) = site_and_cross_site(document);
    let origin = document_origin(document);
    document
        .embedder_controls()
        .remember_focus_origin(control, &origin);
    let focus = FieldFocus {
        document: u64::from(document.window().pipeline_id()),
        control,
        input_type,
        name: input
            .upcast::<Element>()
            .get_attribute_string_value(&html5ever::local_name!("name")),
        id: input
            .upcast::<Element>()
            .get_attribute_string_value(&html5ever::local_name!("id")),
        autocomplete: input
            .upcast::<Element>()
            .get_attribute_string_value(&html5ever::local_name!("autocomplete")),
        origin,
        top_level_site,
        is_cross_site_frame,
        user_initiated: document.window().has_transient_activation(),
        form_has_password,
    };
    let _ = cx;
    send_text_message(&document.window(), embedder_traits::TextMsg::FieldFocus(Box::new(focus)));
}

/// Tells the browser that the form was submitted with a non-empty password control (after the
/// submit event was not cancelled and validation passed). Nothing is sent otherwise.
pub(crate) fn password_form_submitted(
    cx: &mut JSContext,
    form: &HTMLFormElement,
    had_user_activation: bool,
) {
    let controls: Vec<_> = form_controls_in_tree_order(form)
        .into_iter()
        .filter_map(|element| element.downcast::<HTMLInputElement>().map(DomRoot::from_ref))
        .collect();

    let mut password: Option<(String, usize)> = None;
    let mut new_password = None;
    for (index, input) in controls.iter().enumerate() {
        if !is_password(input) || input.Value().is_empty() || !is_rendered(input) {
            continue;
        }
        let value = input.Value().to_string();
        match &password {
            None => password = Some((value, index)),
            Some((first, _)) if *first != value => {
                new_password = Some(value);
                break;
            },
            _ => {},
        }
    }
    let Some((password, password_index)) = password else {
        return;
    };

    // The nearest preceding text, email or tel input in tree order, visible.
    let username = controls
        .iter()
        .take(password_index)
        .rev()
        .find(|input| {
            matches!(
                *input.input_type(),
                InputType::Text(_) | InputType::Email(_) | InputType::Tel(_)
            ) && is_rendered(input)
        })
        .map(|input| input.Value().to_string());

    let document = form.owner_document();
    let (top_level_site, is_cross_site_frame) = site_and_cross_site(&document);
    let action_url = document
        .url()
        .into_url()
        .join(&form.Action().str())
        .ok();
    let submission = PasswordSubmission {
        document: u64::from(document.window().pipeline_id()),
        origin: document_origin(&document),
        top_level_site,
        is_cross_site_frame,
        action_url,
        username,
        password,
        new_password,
        had_user_activation,
    };
    let _ = cx;
    send_text_message(
        &document.window(),
        embedder_traits::TextMsg::PasswordSubmitted(Box::new(submission)),
    );
}

/// Fills `element` with `text` if it is still the field that was focused: connected, enabled,
/// not read-only, rendered, a fillable type, and in the document whose origin was recorded at
/// focus time. Sets the value through the user-agent path and fires trusted `input` then
/// `change`. Returns whether anything was filled.
pub(crate) fn fill_credential(
    cx: &mut JSContext,
    element: &HTMLElement,
    origin_at_focus: &str,
    text: String,
) -> bool {
    let Some(input) = element.downcast::<HTMLInputElement>() else {
        return false;
    };
    let document = input.owner_document();
    let checks = input.upcast::<Node>().is_connected()
        && !input.is_read_only_or_disabled()
        && is_rendered(&input)
        && is_fillable(&input)
        && document_origin(&document) == origin_at_focus;
    if !checks {
        return false;
    }
    if input.SetValue(cx, DOMString::from(text)).is_err() {
        return false;
    }
    input.fire_value_change_events(
        cx,
        crate::dom::html::form_controls::input_type::ValueChangeEvents::Input |
            crate::dom::html::form_controls::input_type::ValueChangeEvents::Change,
    );
    true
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
        .is_some_and(|input| input.is_read_only_or_disabled())
        || textarea
            .as_ref()
            .is_some_and(|textarea| textarea.is_read_only_or_disabled())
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
