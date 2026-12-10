/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: a11y-1 item 4 (`layout-glue`), EE3 and EE4. This whole file is Mercury's own: upstream
// Servo 0.8 damages the accessibility tree for a change of `role` and of the data of a text node
// only. See `.superpowers/sdd/lane-a11y-1-brief.md`, item 4.

//! Which DOM changes make a node's accessibility properties stale.
//!
//! `mercury-a11y` computes a node's role, name, description, states, value and relations from its
//! attributes, its native state and its value, so every change to one of those has to damage the
//! node (`AccessibilityDamage::Node`), or the tree keeps the old answer until the node is damaged
//! for another reason. The damage is lazy: [`Node::add_pending_accessibility_damage`] records
//! nothing unless the document's accessibility is active, so a page pays for what is here (a name
//! comparison) only while an assistive technology is attached.
//!
//! * [`damage_for_attribute_change`]: called once, from `Element::attribute_mutated`, for every
//!   attribute that is set, changed or removed. It damages the node for the attributes in
//!   [`affects_accessibility`]. Other elements that name themselves by an `id` or `for` that changed
//!   are found in layout, not here: layout remembers the `id`/`for` each node had and recomputes the
//!   elements that look others up by id when one changed, once per update (`semantics.rs`), where a
//!   script-side search would cost a walk of the document for every changed id.
//! * [`damage_for_state_change`]: called from `Element::set_state`, the one place the native state
//!   flags (`:checked`, `:disabled`, `:invalid`, `:indeterminate`, `:required`, `:read-write`,
//!   `:open`, `:modal`, ...) change, with the flag that changed; only the flags that become
//!   accessibility state damage the node (`hover`, `focus` and `active` do not).
//! * [`damage_for_value_change`]: called from the places where the *value* of a form control changes
//!   without an attribute changing (the text a user typed, a range input's number, a select's
//!   selection). Every site is listed in `.superpowers/sdd/a11y-1-logs/notes/item4.md`.

use html5ever::LocalName;
use js::context::{JSContext, NoGC};
use layout_api::AccessibilityDamage;
use stylo_dom::ElementState;

use crate::dom::node::Node;
// Mercury: A11Y-2 EE6-C. Selection.
use layout_api::{AccessibilitySelection, ControlSelection, DomSelectionEnds};
use servo_base::text::Utf16CodeUnits;

use crate::dom::bindings::inheritance::Castable;
use crate::dom::document::Document;
use crate::dom::html::form_controls::htmlinputelement::HTMLInputElement;
use crate::dom::html::form_controls::htmltextareaelement::HTMLTextAreaElement;
use crate::dom::html::form_controls::text_control::TextControlElement;
use crate::dom::html::form_controls::text_input::SelectionDirection;
use crate::dom::selection_range::RootedSelectionBoundary;
use crate::dom::text::Text;

/// Whether a change to the attribute with this name can change what `mercury-a11y` computes for the
/// node: every `aria-*` attribute, the attributes that name, describe or give a state to a native
/// element, and those that say which elements refer to which.
fn affects_accessibility(name: &LocalName) -> bool {
    let name: &str = name;
    if name.starts_with("aria-") {
        return true;
    }
    matches!(
        name,
        "role" |
            "alt" |
            "title" |
            "for" |
            "id" |
            "value" |
            "placeholder" |
            "type" |
            "hidden" |
            "disabled" |
            "checked" |
            "selected" |
            "open" |
            "href" |
            "required" |
            "readonly" |
            "min" |
            "max" |
            "step" |
            "inert" |
            "multiple" |
            "contenteditable" |
            "tabindex" |
            "name" |
            "label" |
            "summary" |
            "scope" |
            "span" |
            "colspan" |
            "rowspan" |
            "headers"
    )
}

/// Damage a node's accessibility properties after one of its attributes changed.
///
/// Called for every mutation of every attribute; a name that does not matter costs one comparison.
pub(crate) fn damage_for_attribute_change(node: &Node, name: &LocalName, cx: &mut JSContext) {
    if affects_accessibility(name) {
        node.add_pending_accessibility_damage(cx.no_gc(), AccessibilityDamage::Node);
    }
}

/// The native state flags that `mercury-a11y` reads (see `HostState::native_flags`).
fn accessibility_state() -> ElementState {
    ElementState::CHECKED |
        ElementState::INDETERMINATE |
        ElementState::DISABLED |
        ElementState::INVALID |
        ElementState::REQUIRED |
        ElementState::READWRITE |
        ElementState::OPEN |
        ElementState::MODAL |
        ElementState::INERT
}

/// Damage a node's accessibility properties after one of its native state flags changed (`which` is
/// the flag or flags that did).
pub(crate) fn damage_for_state_change(node: &Node, which: ElementState, no_gc: &NoGC) {
    if which.intersects(accessibility_state()) {
        node.add_pending_accessibility_damage(no_gc, AccessibilityDamage::Node);
    }
}

/// Damage a node's accessibility properties after the value of the control changed without an
/// attribute changing: the text of a text field, the number of a range input, the selected option of
/// a `<select>`.
pub(crate) fn damage_for_value_change(node: &Node, no_gc: &NoGC) {
    node.add_pending_accessibility_damage(no_gc, AccessibilityDamage::Node);
}

// Mercury: A11Y-2 EE6-C. Selection.
//
// The accessibility tree carries a text selection on the Label of a text node (clipped to its
// runs) and on a text control (its own selection, with its direction). Script knows both at each
// reflow: the document selection's ends, and the focused text control's range. Offsets are
// UTF-32 offsets in the node's text, the unit of the text runs (`mercury_a11y::text`).

/// The selection of this reflow, for layout to put on the text runs.
pub(crate) fn selection_state(document: &Document) -> AccessibilitySelection {
    let document_ends = document.selection().and_then(|selection| {
        Some(DomSelectionEnds {
            anchor: selection_end(&selection.composed_anchor_position()?)?,
            focus: selection_end(&selection.composed_focus_position()?)?,
        })
    });
    let control = document
        .focus_handler()
        .focused_area()
        .element()
        .and_then(control_selection);
    AccessibilitySelection {
        document: document_ends,
        control,
    }
}

/// One end of the document selection as `(node, UTF-32 offset)`, or `None` when it is not in a text
/// node (an element end is a child index, which the text runs do not map).
fn selection_end(boundary: &RootedSelectionBoundary) -> Option<(style::dom::OpaqueNode, usize)> {
    let text = boundary.container.downcast::<Text>()?;
    let data = text.upcast::<crate::dom::characterdata::CharacterData>().data();
    let offset =
        Utf16CodeUnits(boundary.offset).to_utf32_code_units_in(data.as_str());
    Some((boundary.container.upcast::<Node>().to_opaque(), offset.0 as usize))
}

/// The focused text control's selection, with its direction; `None` for anything else and for a
/// password (whose value and runs are never exposed, D7).
fn control_selection(element: &crate::dom::element::Element) -> Option<ControlSelection> {
    let control: &dyn TextControlElement = if let Some(input) =
        element.downcast::<HTMLInputElement>()
    {
        input
    } else if let Some(textarea) = element.downcast::<HTMLTextAreaElement>() {
        textarea
    } else {
        return None;
    };
    if control.is_password_field() {
        return None;
    }
    let value = control.value_text();
    let text_input = control.text_input();
    let start = text_input
        .selection_start_utf16()
        .to_utf32_code_units_in(&value.str())
        .0 as usize;
    let end = text_input
        .selection_end_utf16()
        .to_utf32_code_units_in(&value.str())
        .0 as usize;
    let backward = text_input.selection_direction() == SelectionDirection::Backward;
    Some(ControlSelection {
        node: element.upcast::<Node>().to_opaque(),
        start: start.min(end),
        end: start.max(end),
        backward,
    })
}

/// Damage a node's accessibility properties after its selection changed: the Label or control
/// must be recomputed so that its `text_selection` is the new one.
pub(crate) fn damage_for_selection_change(node: &Node) {
    let document = node.owner_doc();
    if document.accessibility_active() {
        document
            .accessibility_data_mut()
            .add_pending_accessibility_damage_for_node(node, AccessibilityDamage::Node);
    }
}
