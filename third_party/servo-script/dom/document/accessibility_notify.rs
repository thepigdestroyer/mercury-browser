/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: A11Y-2 EE8 (`live-notify`). This whole file is Mercury's own: upstream Servo 0.8 has no
// `ariaNotify` (no `ARIANotifyMixin`). See `.superpowers/sdd/lane-a11y-2-brief.md` section 6.

//! `ariaNotify()`: the announcements a page asks for, queued for the next reflow.
//!
//! A call is a no-op unless accessibility is active for the document (so a page cannot use it to
//! learn that assistive technology is attached), and it never costs more than a bounded queue:
//! [`MAX_QUEUED`] announcements, each cut to [`MAX_CHARACTERS`]. Layout turns each queued
//! announcement into a transient live node of the root and removes it in the next update
//! (`servo-layout`'s `accessibility/live.rs`).
//!
//! No content is ever logged (D9).

use layout_api::Announcement;
use malloc_size_of_derive::MallocSizeOf;

use crate::dom::document::Document;

/// The most announcements kept between two reflows; later ones are dropped silently.
pub(crate) const MAX_QUEUED: usize = 64;
/// The longest announcement kept, in characters.
pub(crate) const MAX_CHARACTERS: usize = 1_000;

/// The queue of `ariaNotify` announcements of one document.
#[derive(Clone, Debug, Default, MallocSizeOf)]
pub(crate) struct AnnouncementQueue {
    entries: Vec<(String, bool)>,
}

impl AnnouncementQueue {
    /// Add one announcement (trimmed to [`MAX_CHARACTERS`]) unless the queue is full.
    pub(crate) fn push(&mut self, text: &str, high: bool) {
        if self.entries.len() >= MAX_QUEUED {
            return;
        }
        let text: String = text.chars().take(MAX_CHARACTERS).collect();
        self.entries.push((text, high));
    }

    /// Take everything queued, oldest first.
    pub(crate) fn drain(&mut self) -> Vec<Announcement> {
        std::mem::take(&mut self.entries)
            .into_iter()
            .map(|(text, high)| Announcement { text, high })
            .collect()
    }
}

/// `Element.prototype.ariaNotify` and `Document.prototype.ariaNotify`: queue an announcement.
pub(crate) fn queue(document: &Document, announcement: &str, high: bool) {
    if !document.accessibility_active() {
        return;
    }
    document
        .accessibility_data_mut()
        .queue_announcement(announcement, high);
}

/// Take the queued announcements for the reflow request.
pub(crate) fn drain(document: &Document) -> Vec<Announcement> {
    document.accessibility_data_mut().drain_announcements()
}

#[cfg(test)]
mod tests {
    use super::{AnnouncementQueue, MAX_CHARACTERS, MAX_QUEUED};

    #[test]
    fn the_queue_is_bounded_and_trims() {
        let mut queue = AnnouncementQueue::default();
        for i in 0..MAX_QUEUED + 1 {
            queue.push(&format!("announcement {i}"), i % 2 == 0);
        }
        let kept = queue.drain();
        assert_eq!(kept.len(), MAX_QUEUED, "the 65th announcement is dropped");
        assert_eq!(kept[0].text, "announcement 0");
        assert_eq!(kept[MAX_QUEUED - 1].text, format!("announcement {}", MAX_QUEUED - 1));
        assert!(kept[0].high);

        let mut queue = AnnouncementQueue::default();
        let long = "é".repeat(2_000);
        queue.push(&long, false);
        let kept = queue.drain();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text.chars().count(), MAX_CHARACTERS);
        assert!(!kept[0].high);

        // Draining empties it.
        assert!(queue.drain().is_empty());
    }
}
