// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! ⌥-click on a link downloads it (MA10).
//!
//! The engine has no "download this link" entry point, but its context menu already carries the
//! link under the pointer. So an Alt+left click is sent to the engine as a secondary click
//! (`controls::pointer_button`), and when the context-menu request arrives this decides what to
//! do with it: save the link, or show the menu as usual.

/// What a context-menu request that followed an Alt-click becomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AltClick {
    /// Save this link instead of showing the menu.
    Download(String),
    /// Show the menu as usual.
    Menu,
}

/// Decides from the Alt-click note and the link under the pointer (the request's `link_url`).
pub(crate) fn alt_click(alt_pending: bool, link_url: Option<&str>) -> AltClick {
    match (alt_pending, link_url) {
        (true, Some(link)) if !link.trim().is_empty() => AltClick::Download(link.to_owned()),
        _ => AltClick::Menu,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alt_click_on_a_link_downloads_it() {
        assert_eq!(
            alt_click(true, Some("https://files.example.net/a.zip")),
            AltClick::Download("https://files.example.net/a.zip".into())
        );
    }

    #[test]
    fn anything_else_shows_the_menu() {
        // No Alt held: an ordinary right-click.
        assert_eq!(
            alt_click(false, Some("https://files.example.net/a.zip")),
            AltClick::Menu
        );
        // Alt-click on something that is not a link.
        assert_eq!(alt_click(true, None), AltClick::Menu);
        // An empty link is no link.
        assert_eq!(alt_click(true, Some("  ")), AltClick::Menu);
    }
}
