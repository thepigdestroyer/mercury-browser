// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Bookmarklets and user buttons (MI23), under the owner decision **O-11**: user buttons are
//! URL-template and menu-command buttons only, never scripts; bookmarklets are bookmarks that
//! run only on an explicit click.
//!
//! O-11 holds here by construction: [`ButtonAction`] has no script variant, so no code path
//! can turn a user button into a script. A `javascript:` bookmark is a bookmarklet instead:
//! [`click_action`] runs it because (and only because) the user clicked it.

use crate::encoding::encode_component;

/// What a bookmark's URL is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// A page the browser can open: `http`, `https`, `file` or `ftp`.
    Page,
    /// A `javascript:` URL: a bookmarklet.
    Bookmarklet,
    /// Anything else (`mailto:`, `data:`, a custom scheme, text).
    Other,
}

/// The scheme of `url`, if it has one before any `/`, `?` or `#`.
fn scheme(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once(':')?;
    if scheme.is_empty() || scheme.contains(['/', '?', '#']) || scheme.contains(char::is_whitespace)
    {
        return None;
    }
    Some(scheme)
}

fn has_scheme(url: &str, name: &str) -> bool {
    scheme(url).is_some_and(|scheme| scheme.eq_ignore_ascii_case(name))
}

/// Classifies a bookmark's URL (MI23).
pub fn link_kind(url: &str) -> LinkKind {
    let url = url.trim_start();
    if has_scheme(url, "javascript") {
        LinkKind::Bookmarklet
    } else if ["http", "https", "file", "ftp"]
        .iter()
        .any(|name| has_scheme(url, name))
    {
        LinkKind::Page
    } else {
        LinkKind::Other
    }
}

/// A bookmarklet's script: everything after `javascript:` (case-insensitive), verbatim -
/// no decoding, the engine gets exactly what the user stored. Leading whitespace before the
/// scheme is ignored; `None` for any other URL.
pub fn bookmarklet_source(url: &str) -> Option<&str> {
    let url = url.trim_start();
    if !has_scheme(url, "javascript") {
        return None;
    }
    url.split_once(':').map(|(_, source)| source)
}

/// What clicking a bar or menu entry does (MI23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickAction {
    /// Open the URL in a tab.
    Open(String),
    /// Run the script in the active page - only ever because the user clicked it.
    RunBookmarklet(String),
    /// Open the folder's menu.
    OpenMenu,
}

/// What a click on an entry does: a folder opens its menu, a bookmarklet runs, anything
/// else opens. A `javascript:` URL never takes the [`ClickAction::Open`] path.
pub fn click_action(url: &str, has_children: bool) -> ClickAction {
    if has_children {
        return ClickAction::OpenMenu;
    }
    match bookmarklet_source(url) {
        Some(source) => ClickAction::RunBookmarklet(source.to_owned()),
        None => ClickAction::Open(url.to_owned()),
    }
}

/// A user button's action (O-11): a URL template or a menu command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ButtonAction {
    /// Open a URL; `%s` becomes the selection or the page URL.
    Url {
        /// The URL, with `%s` where the value goes.
        template: String,
    },
    /// Run a command of the command registry.
    MenuCommand {
        /// The command's name.
        command: String,
    },
}

/// Why a URL cannot be a user button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonRefusal {
    /// The URL is empty.
    Empty,
    /// A script: O-11 allows no script button (as a bookmark it would be a bookmarklet).
    Script,
}

/// The action of a user button for a bookmark URL (MI23): an ordinary URL becomes a
/// template, a `menu:<command>` URL names a registry command, and an empty or `javascript:`
/// URL is refused (O-11).
pub fn button_action(url: &str) -> Result<ButtonAction, ButtonRefusal> {
    let url = url.trim();
    if url.is_empty() {
        return Err(ButtonRefusal::Empty);
    }
    if link_kind(url) == LinkKind::Bookmarklet {
        return Err(ButtonRefusal::Script);
    }
    if has_scheme(url, "menu") {
        let (_, command) = url.split_once(':').unwrap_or((url, ""));
        let command = command.trim();
        if command.is_empty() {
            return Err(ButtonRefusal::Empty);
        }
        return Ok(ButtonAction::MenuCommand {
            command: command.to_owned(),
        });
    }
    Ok(ButtonAction::Url {
        template: url.to_owned(),
    })
}

/// Expands a button's URL template: `%s` with `value`, percent-encoded; without `%s` the
/// template is returned as it is and the value is ignored.
pub fn expand_template(template: &str, value: &str) -> String {
    if template.contains("%s") {
        template.replace("%s", &encode_component(value))
    } else {
        template.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_is_a_page_a_bookmarklet_or_other() {
        assert_eq!(link_kind("https://a.test/"), LinkKind::Page);
        assert_eq!(link_kind("HTTP://A.TEST/"), LinkKind::Page);
        assert_eq!(link_kind("file:///tmp/a.html"), LinkKind::Page);
        assert_eq!(link_kind("ftp://a.test/"), LinkKind::Page);
        assert_eq!(link_kind("javascript:alert(1)"), LinkKind::Bookmarklet);
        assert_eq!(link_kind(" JavaScript:alert(1)"), LinkKind::Bookmarklet);
        assert_eq!(link_kind("mailto:a@b.test"), LinkKind::Other);
        assert_eq!(link_kind("data:text/html,hi"), LinkKind::Other);
        assert_eq!(link_kind("not a url"), LinkKind::Other);
        assert_eq!(link_kind("java script:x"), LinkKind::Other);
        assert_eq!(link_kind(""), LinkKind::Other);
    }

    #[test]
    fn the_source_after_javascript_is_kept_verbatim() {
        assert_eq!(bookmarklet_source("javascript:alert(1)"), Some("alert(1)"));
        assert_eq!(
            bookmarklet_source("JavaScript: alert(1)"),
            Some(" alert(1)")
        );
        assert_eq!(
            bookmarklet_source("javascript:void(open('https://a.test/'))"),
            Some("void(open('https://a.test/'))")
        );
        assert_eq!(bookmarklet_source("https://a.test/"), None);
        assert_eq!(bookmarklet_source("mailto:a@b.test"), None);
    }

    #[test]
    fn a_folder_opens_its_menu_and_a_bookmarklet_runs() {
        assert_eq!(
            click_action("https://a.test/", false),
            ClickAction::Open("https://a.test/".to_owned())
        );
        assert_eq!(
            click_action("javascript:alert(1)", false),
            ClickAction::RunBookmarklet("alert(1)".to_owned())
        );
        assert_eq!(click_action("https://a.test/", true), ClickAction::OpenMenu);
        assert_eq!(
            click_action("javascript:alert(1)", true),
            ClickAction::OpenMenu
        );
    }

    #[test]
    fn a_button_is_a_url_or_a_menu_command_and_never_a_script() {
        assert_eq!(
            button_action("https://a.test/?q=%s"),
            Ok(ButtonAction::Url {
                template: "https://a.test/?q=%s".to_owned()
            })
        );
        assert_eq!(
            button_action("menu:zoom-in"),
            Ok(ButtonAction::MenuCommand {
                command: "zoom-in".to_owned()
            })
        );
        assert_eq!(
            button_action(" MENU: zoom-in "),
            Ok(ButtonAction::MenuCommand {
                command: "zoom-in".to_owned()
            })
        );
        assert_eq!(
            button_action("javascript:alert(1)"),
            Err(ButtonRefusal::Script)
        );
        assert_eq!(button_action("  "), Err(ButtonRefusal::Empty));
        assert_eq!(button_action("menu:"), Err(ButtonRefusal::Empty));
    }

    #[test]
    fn a_template_fills_the_value_or_ignores_it() {
        assert_eq!(
            expand_template("https://a.test/?q=%s", "a b"),
            "https://a.test/?q=a%20b"
        );
        assert_eq!(
            expand_template("https://a.test/%s/%s", "x"),
            "https://a.test/x/x"
        );
        assert_eq!(
            expand_template("https://a.test/", "ignored"),
            "https://a.test/"
        );
    }
}
