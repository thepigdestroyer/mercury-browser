// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Workspace identity, icon names, name cleaning and home URLs.

use mercury_settings::MAX_URL_BYTES;
use mercury_workspaces::{
    MAX_WORKSPACE_ID, MAX_WORKSPACE_NAME_BYTES, WorkspaceError, WorkspaceIcon, WorkspaceId,
    clean_home_url, clean_workspace_name,
};

#[test]
fn workspace_ids_are_positive_and_bounded() {
    for value in [1, 7, MAX_WORKSPACE_ID] {
        assert_eq!(WorkspaceId::new(value).map(WorkspaceId::value), Some(value));
    }
    assert_eq!(WorkspaceId::new(0), None);
    assert_eq!(WorkspaceId::new(MAX_WORKSPACE_ID + 1), None);
    assert_eq!(WorkspaceId::new(u64::MAX), None);
}

#[test]
fn every_icon_name_is_unique_and_reads_back() {
    assert_eq!(WorkspaceIcon::ALL.len(), 12);
    let mut names: Vec<&str> = WorkspaceIcon::ALL.iter().map(|icon| icon.name()).collect();
    for icon in WorkspaceIcon::ALL {
        assert_eq!(WorkspaceIcon::from_name(icon.name()), Some(icon));
        assert!(
            names.iter().filter(|name| **name == icon.name()).count() == 1,
            "{} repeats",
            icon.name()
        );
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), WorkspaceIcon::ALL.len());
    assert_eq!(WorkspaceIcon::default(), WorkspaceIcon::Circle);
    assert_eq!(WorkspaceIcon::default().name(), "circle");
}

#[test]
fn an_unknown_or_capitalised_icon_name_is_none() {
    for name in [
        "", "Circle", "CIRCLE", "circle ", " circle", "diamond", "briefcas",
    ] {
        assert_eq!(WorkspaceIcon::from_name(name), None, "{name:?}");
    }
}

#[test]
fn names_lose_controls_and_outer_space_and_are_cut_at_64_bytes() {
    let cleaned = |raw: &str| clean_workspace_name(raw);

    assert_eq!(cleaned("  Work \t ").as_deref(), Some("Work"));
    assert_eq!(cleaned("Wo\trk\u{7}\n").as_deref(), Some("Work"));
    assert_eq!(cleaned("\n  x").as_deref(), Some("x"));
    assert_eq!(cleaned("My  space").as_deref(), Some("My  space"));
    assert_eq!(
        cleaned("Bücher \u{1f4da}").as_deref(),
        Some("Bücher \u{1f4da}")
    );
    assert_eq!(
        cleaned(&"a".repeat(70)),
        Some("a".repeat(MAX_WORKSPACE_NAME_BYTES))
    );
    // 40 two-byte characters: 32 fit.
    assert_eq!(cleaned(&"é".repeat(40)), Some("é".repeat(32)));
    // 63 bytes, then a two-byte character that would end at byte 65.
    assert_eq!(
        cleaned(&format!("{}éz", "a".repeat(63))),
        Some("a".repeat(63))
    );
}

#[test]
fn an_empty_name_is_none() {
    for raw in ["", " ", "\u{7}", " \t\n\u{0} "] {
        assert_eq!(clean_workspace_name(raw), None, "{raw:?}");
    }
}

#[test]
fn home_urls_keep_only_http_https_and_file() {
    assert_eq!(
        clean_home_url("https://example.com/x").as_deref(),
        Ok("https://example.com/x")
    );
    assert_eq!(
        clean_home_url("HTTPS://EXAMPLE.COM/x").as_deref(),
        Ok("https://example.com/x")
    );
    assert_eq!(
        clean_home_url("file:///tmp/a.html").as_deref(),
        Ok("file:///tmp/a.html")
    );
    assert_eq!(
        clean_home_url("http://example.com").as_deref(),
        Ok("http://example.com/")
    );

    assert_eq!(clean_home_url(""), Err(WorkspaceError::EmptyUrl));
    for bad in [
        "javascript:alert(1)",
        "data:text/html,x",
        "blob:https://a.example/1",
        "mailto:a@b.example",
        "about:blank",
        "https://",
        "not a url",
        "ftp://example.com/",
    ] {
        assert_eq!(clean_home_url(bad), Err(WorkspaceError::BadUrl), "{bad:?}");
    }

    let long = format!("https://example.com/{}", "a".repeat(MAX_URL_BYTES));
    assert_eq!(clean_home_url(&long), Err(WorkspaceError::UrlTooLong));
}

#[test]
fn a_url_with_a_user_name_and_password_loses_them() {
    assert_eq!(
        clean_home_url("https://user:pass@example.com/").as_deref(),
        Ok("https://example.com/")
    );
    assert_eq!(
        clean_home_url("https://user@example.com/").as_deref(),
        Ok("https://example.com/")
    );
    // A file URL cannot carry credentials: it is refused rather than silently changed.
    assert_eq!(
        clean_home_url("file://user@host/tmp/a.html"),
        Err(WorkspaceError::BadUrl)
    );
}
