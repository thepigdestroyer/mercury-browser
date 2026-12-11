/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: A11Y-2 (EE8). New file: `ariaNotify()` for `Element` and `Document` (ARIANotify.webidl).
// The announcement is queued on the document's `AccessibilityData` and drained into the next
// reflow request; layout turns each one into a transient live node. See
// `.superpowers/sdd/lane-a11y-2-brief.md` section 6.

//! The `ariaNotify()` announcement queue.
//!
//! `element.ariaNotify(text, {priority})` and `document.ariaNotify(text, {priority})` append to a
//! bounded queue on the document ([`MAX_ANNOUNCEMENTS`] entries of at most
//! [`MAX_ANNOUNCEMENT_CHARACTERS`] characters; older entries are dropped silently). The queue is
//! drained at the next reflow into `ReflowRequestAccessibility::announcements`, and layout adds a
//! transient live node per announcement.
//!
//! Nothing happens unless accessibility is active for the document: a page cannot learn that an
//! assistive technology is attached (the method returns `undefined` either way), and an inactive
//! page pays nothing. The text is never logged (decision D9).

use crate::dom::document::Document;
use layout_api::RestyleReason;
use script_bindings::str::DOMString;

/// The most announcements that may wait for one reflow.
pub(crate) const MAX_ANNOUNCEMENTS: usize = 64;

/// The most characters of one announcement that are kept.
pub(crate) const MAX_ANNOUNCEMENT_CHARACTERS: usize = 1000;

/// Queue `text` to be announced after the next reflow; `high` is `priority: "high"` (assertive).
pub(crate) fn queue(document: &Document, text: DOMString, high: bool) {
    if !document.accessibility_active() {
        return;
    }
    document
        .accessibility_data_mut()
        .queue_announcement(String::from(text.str()), high);
    // The announcement is drained at the next reflow, and `ariaNotify()` changes nothing that
    // would cause one: ask for a rendering update (the next frame restyles and reflows) so an
    // otherwise idle page still delivers it.
    document.add_restyle_reason(RestyleReason::DOMChanged);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::document::accessibility_data::AccessibilityData;

    #[test]
    fn the_queue_is_bounded_and_keeps_the_newest() {
        let data = AccessibilityData::default();
        for i in 0..(MAX_ANNOUNCEMENTS + 1) {
            data.queue_announcement(i.to_string(), i % 2 == 0);
        }
        let drained = data.drain_announcements();
        assert_eq!(drained.len(), MAX_ANNOUNCEMENTS);
        assert_eq!(drained.first().map(|announcement| announcement.text.as_str()), Some("1"));
        assert_eq!(drained.last().map(|announcement| announcement.text.as_str()), Some("64"));
        assert!(data.drain_announcements().is_empty());
    }

    #[test]
    fn the_queue_trims_a_long_announcement() {
        let data = AccessibilityData::default();
        data.queue_announcement("x".repeat(MAX_ANNOUNCEMENT_CHARACTERS * 2), true);
        let drained = data.drain_announcements();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].text.chars().count(), MAX_ANNOUNCEMENT_CHARACTERS);
        assert!(drained[0].high);
    }
}
