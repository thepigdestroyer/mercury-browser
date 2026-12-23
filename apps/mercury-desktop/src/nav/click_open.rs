// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! ⌘-click (Ctrl-click off macOS) and middle-click on a link open it in a tab (nav-basics,
//! MA08), from the shell rather than from Servo (Servo's own disposition work is EB35).
//!
//! The link is the one the pointer is over: the engine's hover text (`BrowserState::status_text`,
//! the hovered link's address, empty when none). The tab opens through the same controller path
//! as the context menu's "Open link in new tab", and the press (and its release) is then not
//! given to the page.
//!
//! `install` only registers the window's pointer hook; the decision itself is the pure
//! `disposition` below, tested without a window or an engine.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mercury_settings::NavigationSettings;
use mercury_ui::MainWindow;
use slint::ComponentHandle;
use talaria_core::{BrowserController, PointerButton, TabActivation};

use super::Context;
use super::modifiers::{self, Keys};

/// The parts of a pointer event that decide what a click on a link does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Click {
    /// ⌘ on macOS (Ctrl elsewhere).
    pub(crate) command_or_control: bool,
    pub(crate) shift: bool,
    pub(crate) middle: bool,
}

impl Click {
    pub(crate) const fn from_keys(keys: Keys, middle: bool) -> Self {
        Self {
            // ⌘ on macOS (a Control-click there is a secondary click, the context menu);
            // Ctrl elsewhere.
            command_or_control: keys.command || (!cfg!(target_os = "macos") && keys.control),
            shift: keys.shift,
            middle,
        }
    }
}

/// What the browser does with a click on a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    /// The page (and the engine) handle it, as any click.
    PassToPage,
    /// A tab in the background.
    OpenInBackground(String),
    /// A tab, selected.
    OpenInFront(String),
}

/// Whether a link may be opened from this page: `http(s)` and the page's own scheme only, the
/// same rule as the context menu's "Open link in new tab" (a web page cannot open `file:`).
fn may_open(url: &str, page_url: &str) -> bool {
    let scheme = |url: &str| {
        url.split_once(':')
            .map(|(scheme, _)| scheme.to_ascii_lowercase())
            .unwrap_or_default()
    };
    match scheme(url.trim_start()).as_str() {
        "http" | "https" => true,
        other => !other.is_empty() && other == scheme(page_url),
    }
}

/// What a click does on a link (the hovered link's address, if any) shown by a page at
/// `page_url`.
pub(crate) fn disposition(
    click: Click,
    link: Option<&str>,
    page_url: &str,
    settings: NavigationSettings,
) -> Disposition {
    let Some(link) = link.filter(|link| !link.is_empty()) else {
        return Disposition::PassToPage;
    };
    if !click.command_or_control && !click.middle {
        return Disposition::PassToPage;
    }
    if click.command_or_control && !settings.command_click_opens_tab {
        return Disposition::PassToPage;
    }
    if !may_open(link, page_url) {
        return Disposition::PassToPage;
    }
    // ⇧ asks for the front; "make new tab active" swaps the two (a middle click counts as a
    // plain one).
    let front = click.shift;
    if front != settings.new_tab_becomes_active {
        Disposition::OpenInFront(link.to_owned())
    } else {
        Disposition::OpenInBackground(link.to_owned())
    }
}

thread_local! {
    /// The button of the press that was taken from the page, so its release is taken too.
    static TAKEN: Cell<Option<bool>> = const { Cell::new(None) };
    /// The navigation settings, kept current by `install`'s subscription.
    static SETTINGS: Cell<Option<NavigationSettings>> = const { Cell::new(None) };
}

/// Handles one pointer button event on the page; true when it must not reach the page (it
/// opened a tab, or is the release of a press that did).
pub(crate) fn pointer_button(
    window: &MainWindow,
    controller: &RefCell<BrowserController>,
    button: PointerButton,
    pressed: bool,
) -> bool {
    let middle = button == PointerButton::Middle;
    if !pressed {
        let taken = TAKEN.with(Cell::take);
        return taken.is_some_and(|taken_middle| taken_middle == middle);
    }
    if !middle && button != PointerButton::Left {
        return false;
    }
    let click = Click::from_keys(modifiers::current(), middle);
    if !click.command_or_control && !click.middle {
        return false;
    }
    let settings = SETTINGS.with(Cell::get).unwrap_or_default();
    let (link, page_url) = {
        let controller = controller.borrow();
        let state = controller.active_state();
        (
            state.status_text().map(str::to_owned),
            state.url().to_owned(),
        )
    };
    let disposition = disposition(click, link.as_deref(), &page_url, settings);
    let (address, activation) = match disposition {
        Disposition::PassToPage => return false,
        Disposition::OpenInBackground(address) => (address, TabActivation::Background),
        Disposition::OpenInFront(address) => (address, TabActivation::Foreground),
    };
    match controller
        .borrow_mut()
        .open_tab_with(Some(&address), activation)
    {
        Ok(_) => {
            TAKEN.with(|taken| taken.set(Some(middle)));
            crate::ui_sync::sync_ui(window, &controller.borrow());
            window.window().request_redraw();
            true
        }
        Err(error) => {
            log::warn!("could not open the link in a new tab: {error}");
            false
        }
    }
}

pub(crate) fn install(cx: &Context<'_>) {
    let settings = cx.settings.clone();
    let read = {
        let settings = Rc::downgrade(&settings);
        move || {
            if let Some(settings) = settings.upgrade() {
                let settings = settings.settings();
                SETTINGS.with(|stored| stored.set(Some(settings.navigation)));
                // The "Search …" row of the context menu names the same engine.
                crate::controls::set_search_engine_name(&settings.search.default_engine().name);
            }
        }
    };
    read();
    cx.settings.subscribe(read);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://a.test/here";

    fn defaults() -> NavigationSettings {
        NavigationSettings::default()
    }

    fn command() -> Click {
        Click {
            command_or_control: true,
            shift: false,
            middle: false,
        }
    }

    #[test]
    fn a_command_click_opens_the_link_behind_the_active_tab() {
        assert_eq!(
            disposition(command(), Some("https://a.test/x"), PAGE, defaults()),
            Disposition::OpenInBackground("https://a.test/x".to_owned())
        );
    }

    #[test]
    fn shift_command_click_opens_it_in_front() {
        let click = Click {
            shift: true,
            ..command()
        };
        assert_eq!(
            disposition(click, Some("https://a.test/x"), PAGE, defaults()),
            Disposition::OpenInFront("https://a.test/x".to_owned())
        );
    }

    #[test]
    fn a_plain_click_is_the_pages() {
        let click = Click {
            command_or_control: false,
            shift: true,
            middle: false,
        };
        assert_eq!(
            disposition(click, Some("https://a.test/x"), PAGE, defaults()),
            Disposition::PassToPage
        );
    }

    #[test]
    fn a_middle_click_opens_in_the_background() {
        let click = Click {
            command_or_control: false,
            shift: false,
            middle: true,
        };
        assert_eq!(
            disposition(click, Some("https://a.test/x"), PAGE, defaults()),
            Disposition::OpenInBackground("https://a.test/x".to_owned())
        );
    }

    #[test]
    fn the_settings_can_turn_command_click_off_but_not_middle_click() {
        let off = NavigationSettings {
            command_click_opens_tab: false,
            ..defaults()
        };
        let shift_command = Click {
            shift: true,
            ..command()
        };
        let middle = Click {
            command_or_control: false,
            shift: false,
            middle: true,
        };
        assert_eq!(
            disposition(command(), Some("https://a.test/x"), PAGE, off),
            Disposition::PassToPage
        );
        assert_eq!(
            disposition(shift_command, Some("https://a.test/x"), PAGE, off),
            Disposition::PassToPage
        );
        assert_eq!(
            disposition(middle, Some("https://a.test/x"), PAGE, off),
            Disposition::OpenInBackground("https://a.test/x".to_owned())
        );
    }

    #[test]
    fn make_new_tab_active_swaps_background_and_front() {
        let on = NavigationSettings {
            new_tab_becomes_active: true,
            ..defaults()
        };
        let shift_command = Click {
            shift: true,
            ..command()
        };
        assert_eq!(
            disposition(command(), Some("https://a.test/x"), PAGE, on),
            Disposition::OpenInFront("https://a.test/x".to_owned())
        );
        assert_eq!(
            disposition(shift_command, Some("https://a.test/x"), PAGE, on),
            Disposition::OpenInBackground("https://a.test/x".to_owned())
        );
    }

    #[test]
    fn script_data_blob_and_foreign_file_links_are_left_to_the_page() {
        for link in [
            "javascript:alert(1)",
            "data:text/html,x",
            "blob:https://a.test/0b1c",
            "file:///etc/hosts",
        ] {
            assert_eq!(
                disposition(command(), Some(link), PAGE, defaults()),
                Disposition::PassToPage,
                "{link}"
            );
        }
        assert_eq!(
            disposition(
                command(),
                Some("file:///Users/me/x.html"),
                "file:///Users/me/",
                defaults()
            ),
            Disposition::OpenInBackground("file:///Users/me/x.html".to_owned())
        );
    }

    #[test]
    fn no_link_is_the_pages() {
        assert_eq!(
            disposition(command(), None, PAGE, defaults()),
            Disposition::PassToPage
        );
        assert_eq!(
            disposition(command(), Some(""), PAGE, defaults()),
            Disposition::PassToPage
        );
    }
}
