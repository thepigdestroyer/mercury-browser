// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Services (MM09): "Open in Mercury Browser" and "Search with Mercury Browser" on selected text
//! in other apps. The rules for the text are here; the provider methods are in `services_macos.rs`.
//!
//! The text is untrusted input from another app: it is capped, control characters are removed,
//! and "Open" only ever opens an `http` or `https` URL (user info stripped, so a pasted credential
//! is not sent as a login). "Search" goes through the controller's search builder, so it can never
//! become another scheme.

use talaria_core::{BrowserController, TabId};
use url::Url;

/// `NSMessage` of the two entries of `NSServices` in `Info.plist.in`.
#[cfg(test)]
pub(crate) const OPEN_URL_MESSAGE: &str = "mercuryOpenURLService";
#[cfg(test)]
pub(crate) const SEARCH_MESSAGE: &str = "mercurySearchService";

/// Longest text "Open" reads, in characters: a URL is short; a whole document pasted into the
/// address field is not opened.
const MAX_ADDRESS_CHARS: usize = 2_048;
/// Longest text "Search" reads, in characters.
const MAX_SEARCH_CHARS: usize = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServiceKind {
    OpenUrl,
    Search,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ServiceRequest {
    /// An absolute `http` or `https` URL.
    Open(String),
    Search(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServiceRefusal {
    Empty,
    NotAnAddress,
    TooLong,
}

/// Reads the selection for `kind`: the first line for "Open" (a bare host gets `https://`), the
/// whole text for "Search" (control characters become spaces, whitespace collapsed).
pub(crate) fn parse_service_text(
    kind: ServiceKind,
    text: &str,
) -> Result<ServiceRequest, ServiceRefusal> {
    match kind {
        ServiceKind::OpenUrl => parse_open(text),
        ServiceKind::Search => parse_search(text),
    }
}

fn parse_open(text: &str) -> Result<ServiceRequest, ServiceRefusal> {
    if text.chars().count() > MAX_ADDRESS_CHARS {
        return Err(ServiceRefusal::TooLong);
    }
    // Only the first line: a selection of a paragraph with a link in it opens the link's line.
    let first_line = text.lines().next().unwrap_or_default();
    let candidate = clean(first_line);
    if candidate.is_empty() {
        return Err(ServiceRefusal::Empty);
    }
    let had_scheme = candidate.contains("://");
    let with_scheme = if had_scheme {
        candidate.clone()
    } else {
        format!("https://{candidate}")
    };
    let Ok(parsed) = Url::parse(&with_scheme) else {
        return Err(ServiceRefusal::NotAnAddress);
    };
    // A bare word ("localhost", "hello") gets a scheme but is not an address; a host name
    // without a dot is only opened when it was written with a scheme (http://localhost).
    if !had_scheme && !parsed.host_str().is_some_and(|host| host.contains('.')) {
        return Err(ServiceRefusal::NotAnAddress);
    }
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some_and(|host| !host.is_empty()) => Ok(
            ServiceRequest::Open(talaria_core::strip_user_info(parsed.as_str())),
        ),
        _ => Err(ServiceRefusal::NotAnAddress),
    }
}

fn parse_search(text: &str) -> Result<ServiceRequest, ServiceRefusal> {
    if text.chars().count() > MAX_SEARCH_CHARS {
        return Err(ServiceRefusal::TooLong);
    }
    let cleaned = clean(text);
    if cleaned.is_empty() {
        return Err(ServiceRefusal::Empty);
    }
    Ok(ServiceRequest::Search(cleaned))
}

/// Control characters (NUL, tabs, newlines…) as spaces, whitespace collapsed to single spaces,
/// trimmed.
fn clean(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Opens the request in a new foreground tab.
pub(crate) fn open_service_request(
    controller: &mut BrowserController,
    request: &ServiceRequest,
) -> Option<TabId> {
    match request {
        ServiceRequest::Open(url) => {
            if crate::openurl::open_in_tabs(controller, std::slice::from_ref(url), true) == 0 {
                return None;
            }
            // `open_in_tabs` opens in order and selects the last; one URL: the new tab.
            Some(controller.active_tab_id())
        }
        ServiceRequest::Search(text) => {
            let url = controller.search_url(text).ok()?;
            controller
                .open_tab_with(Some(url.as_str()), talaria_core::TabActivation::Foreground)
                .ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use talaria_core::SearchUrlBuilder;

    use super::*;

    fn open(text: &str) -> Result<ServiceRequest, ServiceRefusal> {
        parse_service_text(ServiceKind::OpenUrl, text)
    }

    fn search(text: &str) -> Result<ServiceRequest, ServiceRefusal> {
        parse_service_text(ServiceKind::Search, text)
    }

    fn opened(text: &str) -> String {
        match open(text) {
            Ok(ServiceRequest::Open(url)) => url,
            other => panic!("{text:?}: {other:?}"),
        }
    }

    #[test]
    fn parse_open() {
        assert_eq!(opened("https://a.test/x"), "https://a.test/x");
        assert_eq!(
            opened("  example.com/path \n second line"),
            "https://example.com/path"
        );
        assert_eq!(opened("http://a.test"), "http://a.test/");
        assert_eq!(opened("https://user:pw@a.test/"), "https://a.test/");

        for text in [
            "javascript:alert(1)",
            "file:///etc/hosts",
            "mercury://settings",
            "data:text/html,x",
            "ftp://a.test",
            "hello world",
            "localhost",
        ] {
            assert_eq!(open(text), Err(ServiceRefusal::NotAnAddress), "{text}");
        }
        assert_eq!(open(""), Err(ServiceRefusal::Empty));
        assert_eq!(open("   \n"), Err(ServiceRefusal::Empty));
        assert_eq!(open(&"a".repeat(2_049)), Err(ServiceRefusal::TooLong));
        assert!(open(&format!("https://a.test/{}", "a".repeat(2_000))).is_ok());
    }

    #[test]
    fn parse_search() {
        assert_eq!(
            search("rust lifetimes"),
            Ok(ServiceRequest::Search("rust lifetimes".to_owned()))
        );
        assert_eq!(
            search("a\u{0}b\tc\n d"),
            Ok(ServiceRequest::Search("a b c d".to_owned()))
        );
        assert_eq!(search(&"a".repeat(1_001)), Err(ServiceRefusal::TooLong));
        assert!(search(&"a".repeat(1_000)).is_ok());
        // Still a search, not an address.
        assert_eq!(
            search("https://a.test"),
            Ok(ServiceRequest::Search("https://a.test".to_owned()))
        );
        assert_eq!(search(""), Err(ServiceRefusal::Empty));
    }

    #[test]
    fn open_service_request_opens_a_foreground_tab() {
        let mut controller = BrowserController::default();
        controller.set_search_url_builder(SearchUrlBuilder::new(|text| {
            Ok(Url::parse(&format!(
                "https://search.test/?q={}",
                text.replace(' ', "+")
            ))
            .expect("a test URL"))
        }));
        let before = controller.tabs().len();

        let tab = open_service_request(
            &mut controller,
            &ServiceRequest::Open("https://a.test/".to_owned()),
        )
        .expect("a tab");
        assert_eq!(controller.tabs().len(), before + 1);
        assert_eq!(controller.active_tab_id(), tab);
        assert_eq!(controller.active_state().url(), "https://a.test/");

        let tab = open_service_request(&mut controller, &ServiceRequest::Search("rust".to_owned()))
            .expect("a tab");
        assert_eq!(controller.active_tab_id(), tab);
        assert_eq!(
            controller.active_state().url(),
            "https://search.test/?q=rust"
        );
    }

    #[test]
    fn a_search_without_an_engine_opens_nothing() {
        let mut controller = BrowserController::default();
        assert_eq!(
            open_service_request(&mut controller, &ServiceRequest::Search("rust".to_owned())),
            None
        );
    }

    #[test]
    fn messages_match_the_plist() {
        let plist = include_str!("../../resources/macos/Info.plist.in");
        assert!(plist.contains(&format!("<string>{OPEN_URL_MESSAGE}</string>")));
        assert!(plist.contains(&format!("<string>{SEARCH_MESSAGE}</string>")));
    }
}
