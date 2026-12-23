// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Share the page (MD23): what may be shared, and the share sheet behind a trait.

use std::cell::RefCell;

use talaria_core::{BrowserController, sanitize_page_text, strip_user_info};
use url::Url;

/// Longest title shared, in characters; a longer title is cut and ends in an ellipsis.
const MAX_TITLE_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShareItem {
    pub(crate) url: String,
    pub(crate) title: String,
}

/// The item to share for a page, or `None` for a page that is never shared.
pub(crate) fn share_item(url: &str, title: &str) -> Option<ShareItem> {
    let parsed = Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    Some(ShareItem {
        url: strip_user_info(url),
        title: share_title(title, parsed.host_str().unwrap_or_default()),
    })
}

/// The title on one line, trimmed and cut; the host name when the page has no title.
fn share_title(title: &str, host: &str) -> String {
    let sanitized = sanitize_page_text(title, false, MAX_TITLE_CHARS);
    let collapsed = sanitized.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        host.to_owned()
    } else {
        collapsed
    }
}

pub(crate) trait Sharer {
    /// True if the share sheet was shown.
    fn share(&self, item: &ShareItem) -> bool;
}

#[derive(Default)]
pub(crate) struct RecordingSharer {
    pub(crate) shared: RefCell<Vec<ShareItem>>,
}

impl Sharer for RecordingSharer {
    fn share(&self, item: &ShareItem) -> bool {
        self.shared.borrow_mut().push(item.clone());
        true
    }
}

/// Shares the active tab's page; false if it cannot be shared.
pub(crate) fn share_active_page(controller: &BrowserController, sharer: &dyn Sharer) -> bool {
    if controller.error_page(controller.active_tab_id()).is_some() {
        return false;
    }
    let state = controller.active_state();
    share_item(state.url(), state.page_title()).is_some_and(|item| sharer.share(&item))
}

#[cfg(test)]
mod tests {
    use talaria_core::{BrowserEvent, ErrorPageKind};

    use super::*;

    fn shared_url(url: &str) -> Option<String> {
        share_item(url, "A page").map(|item| item.url)
    }

    #[test]
    fn only_web_pages_are_shared() {
        for url in ["https://a.test/x", "http://a.test"] {
            assert!(share_item(url, "A page").is_some(), "{url}");
        }
        for url in [
            "mercury://settings",
            "about:blank",
            "file:///a.html",
            "data:text/html,x",
            "blob:https://a.test/1",
            "javascript:1",
            "",
            "not a url",
        ] {
            assert_eq!(share_item(url, "A page"), None, "{url}");
        }
    }

    #[test]
    fn user_info_is_stripped() {
        assert_eq!(
            shared_url("https://user:pw@a.test/p?q=1#f").as_deref(),
            Some("https://a.test/p?q=1#f")
        );
        assert_eq!(
            shared_url("https://user@a.test/").as_deref(),
            Some("https://a.test/")
        );
        let item = share_item("https://user:pw@a.test/", "pw user").expect("a web page");
        assert!(!item.url.contains("pw") && !item.url.contains("user"));
    }

    #[test]
    fn the_title_is_trimmed_collapsed_and_limited() {
        let title = |text: &str| share_item("https://a.test/", text).map(|item| item.title);
        assert_eq!(
            title("  Hello \n  there\tworld  ").as_deref(),
            Some("Hello there world")
        );
        assert_eq!(title("a\u{0}b").as_deref(), Some("ab"));

        let long = "x".repeat(300);
        let shortened = title(&long).expect("a web page");
        assert_eq!(shortened, format!("{}…", "x".repeat(200)));

        assert_eq!(
            share_item("https://a.test/x", "  \n ")
                .map(|item| item.title)
                .as_deref(),
            Some("a.test")
        );
    }

    #[test]
    fn error_pages_are_not_shared() {
        let mut controller = BrowserController::default();
        let tab = controller.active_tab_id();
        controller.handle_event(
            tab,
            BrowserEvent::AddressChanged {
                url: "https://a.test/x".to_owned(),
            },
        );
        controller.handle_event(
            tab,
            BrowserEvent::ErrorPageShown {
                kind: ErrorPageKind::Network,
                url: "https://a.test/x".to_owned(),
            },
        );
        let sharer = RecordingSharer::default();
        assert!(!share_active_page(&controller, &sharer));
        assert!(sharer.shared.borrow().is_empty());
    }

    #[test]
    fn share_active_page_gives_the_recording_sharer_the_active_tab() {
        let mut controller = BrowserController::default();
        let sharer = RecordingSharer::default();
        assert!(!share_active_page(&controller, &sharer), "a blank tab");
        assert!(sharer.shared.borrow().is_empty());

        let first = controller.active_tab_id();
        controller.handle_event(
            first,
            BrowserEvent::AddressChanged {
                url: "https://a.test/x?y=1".to_owned(),
            },
        );
        controller.handle_event(
            first,
            BrowserEvent::PageTitleChanged {
                title: Some("A page".to_owned()),
            },
        );
        controller.open_tab();
        assert!(
            !share_active_page(&controller, &sharer),
            "the new blank tab is active"
        );

        assert!(controller.select_tab(first));
        assert!(share_active_page(&controller, &sharer));
        assert_eq!(
            *sharer.shared.borrow(),
            vec![ShareItem {
                url: "https://a.test/x?y=1".to_owned(),
                title: "A page".to_owned(),
            }]
        );
    }
}
