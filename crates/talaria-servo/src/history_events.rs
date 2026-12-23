// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The events history recording needs, built from Servo's notifications.

use talaria_core::BrowserEvent;
use url::Url;

use crate::runtime::display_url;

/// `PageCommitted` for a session-history change: the current entry's URL and the position.
/// `None` if `current` is not an entry.
pub(crate) fn page_committed(entries: &[Url], current: usize) -> Option<BrowserEvent> {
    entries.get(current).map(|url| BrowserEvent::PageCommitted {
        url: display_url(url),
        history_length: entries.len(),
        history_index: current,
    })
}

/// `HistoryEntries`: every session-history entry's URL, oldest first, and the current position.
pub(crate) fn history_entries(entries: &[Url], current: usize) -> BrowserEvent {
    BrowserEvent::HistoryEntries {
        urls: entries.iter().map(display_url).collect(),
        current,
    }
}

/// `PageTitleAt` for a title reported while the web view showed `url`.
pub(crate) fn page_title_at(url: Option<&Url>, title: Option<String>) -> BrowserEvent {
    BrowserEvent::PageTitleAt {
        url: url.map(display_url).unwrap_or_default(),
        title,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn the_history_lists_every_entry_with_the_current_position() {
        let entries = [
            url("https://a.test/"),
            url("https://b.test/"),
            url("https://c.test/"),
        ];

        assert_eq!(
            history_entries(&entries, 1),
            BrowserEvent::HistoryEntries {
                urls: vec![
                    "https://a.test/".to_owned(),
                    "https://b.test/".to_owned(),
                    "https://c.test/".to_owned(),
                ],
                current: 1,
            }
        );
    }

    #[test]
    fn the_new_tab_page_entry_is_an_empty_address_in_the_list() {
        assert_eq!(
            history_entries(&[url("about:blank"), url("https://b.test/")], 0),
            BrowserEvent::HistoryEntries {
                urls: vec![String::new(), "https://b.test/".to_owned()],
                current: 0,
            }
        );
    }

    #[test]
    fn an_out_of_range_position_is_passed_on_for_the_core_to_clamp() {
        assert_eq!(
            history_entries(&[url("https://a.test/")], 5),
            BrowserEvent::HistoryEntries {
                urls: vec!["https://a.test/".to_owned()],
                current: 5,
            }
        );
    }

    #[test]
    fn a_commit_names_the_current_entry_and_its_position() {
        let entries = [url("https://a.test/"), url("https://b.test/")];

        assert_eq!(
            page_committed(&entries, 1),
            Some(BrowserEvent::PageCommitted {
                url: "https://b.test/".to_owned(),
                history_length: 2,
                history_index: 1,
            })
        );
        assert_eq!(page_committed(&entries, 2), None);
    }

    #[test]
    fn the_new_tab_page_is_shown_as_an_empty_address_as_elsewhere() {
        assert_eq!(
            page_committed(&[url("about:blank")], 0),
            Some(BrowserEvent::PageCommitted {
                url: String::new(),
                history_length: 1,
                history_index: 0,
            })
        );
    }

    #[test]
    fn a_title_carries_the_web_views_url() {
        assert_eq!(
            page_title_at(Some(&url("https://a.test/x")), Some("X".to_owned())),
            BrowserEvent::PageTitleAt {
                url: "https://a.test/x".to_owned(),
                title: Some("X".to_owned()),
            }
        );
        assert_eq!(
            page_title_at(None, None),
            BrowserEvent::PageTitleAt {
                url: String::new(),
                title: None,
            }
        );
    }
}
