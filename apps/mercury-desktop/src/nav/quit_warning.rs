// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The quit warning (nav-basics, MA53): "Quit with N tabs open?" before a quit the user asked
//! for, when the window holds three or more tabs, "Warn before quitting with several tabs" is
//! on and the startup behaviour does not restore the last session.
//!
//! It shares the downloads prompt's sheet (`quit-prompt-*` in `main-window.slint`): when both
//! apply, one question names the tabs and the downloads. Signals, log-out and every `--exit-by`
//! diagnostic quit without asking (`mark_diagnostic_exit`).

use std::cell::{Cell, RefCell};
use std::rc::Weak;

use mercury_settings::{NavigationSettings, StartupBehavior};
use mercury_ui::MainWindow;
use slint::ComponentHandle;
use talaria_core::BrowserController;

use super::Context;

/// Tabs from which quitting asks.
pub(crate) const WARN_FROM_TABS: usize = 3;

/// The question shown before quitting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Prompt {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) confirm: String,
    pub(crate) keep: String,
}

/// What a quit request does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    QuitNow,
    Ask(Prompt),
}

/// The decision for a quit the user asked for: `tab_count` tabs open in the window,
/// `downloads_active` downloads running, `diagnostic_exit` for the paths that must never ask.
pub(crate) fn decide(
    tab_count: usize,
    settings: &NavigationSettings,
    startup: StartupBehavior,
    downloads_active: usize,
    diagnostic_exit: bool,
) -> Decision {
    if diagnostic_exit {
        return Decision::QuitNow;
    }
    let asks_for_tabs = tab_count >= WARN_FROM_TABS
        && settings.warn_before_quitting
        && startup != StartupBehavior::RestoreSession;
    if !asks_for_tabs && downloads_active == 0 {
        return Decision::QuitNow;
    }
    let downloads = crate::downloads::quit_prompt_for(downloads_active);
    let title = if asks_for_tabs {
        format!("Quit with {tab_count} tabs open?")
    } else {
        downloads
            .as_ref()
            .map(|prompt| prompt.title.clone())
            .unwrap_or_default()
    };
    let mut body = if asks_for_tabs {
        format!("All {tab_count} tabs close. Your session is not restored next time.")
    } else {
        downloads
            .as_ref()
            .map(|prompt| prompt.body.clone())
            .unwrap_or_default()
    };
    if asks_for_tabs && downloads_active == 1 {
        body.push_str(" 1 download in progress will be cancelled.");
    } else if asks_for_tabs && downloads_active > 1 {
        body.push_str(&format!(
            " {downloads_active} downloads in progress will be cancelled."
        ));
    }
    Decision::Ask(Prompt {
        title,
        body,
        confirm: "Quit".to_owned(),
        keep: "Keep browsing".to_owned(),
    })
}

thread_local! {
    /// Set before a diagnostic (`--exit-by`) quit: that one never asks.
    static DIAGNOSTIC_EXIT: Cell<bool> = const { Cell::new(false) };
    /// The quit waiting for the sheet's answer.
    static PENDING: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// The next quit is a diagnostic one (signals, log-out, `--exit-by`): it never asks.
pub(crate) fn mark_diagnostic_exit() {
    DIAGNOSTIC_EXIT.with(|exit| exit.set(true));
}

/// That diagnostic quit did not ask after all: a later user quit asks again.
pub(crate) fn clear_diagnostic_exit() {
    DIAGNOSTIC_EXIT.with(|exit| exit.set(false));
}

#[cfg(test)]
pub(crate) fn diagnostic_exit_pending() -> bool {
    DIAGNOSTIC_EXIT.with(Cell::get)
}

/// Asks (`decide`) and either quits or shows the sheet. A repeat while the sheet is up is
/// ignored: the sheet's answer decides.
pub(crate) fn confirm_or_quit(quit: impl FnOnce() + 'static) {
    if PENDING.with(|pending| pending.borrow().is_some()) {
        // ⌘Q again, the Dock or the close button while the question is up: ignored. A repeat
        // used to be taken as a yes, quitting without the user ever answering.
        return;
    }
    // The counts are read now, not cached at install: tabs and downloads change without any
    // settings change, and a cached copy went stale (no tab warning, downloads uncounted).
    let tab_count = CONTROLLER.with(|controller| {
        controller
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
            .map_or(0, |controller| controller.borrow().tabs().len())
    });
    let downloads_active = crate::downloads::active_count();
    let settings = SETTINGS.with(|settings| *settings.borrow());
    let startup = STARTUP.with(Cell::get);
    let diagnostic_exit = DIAGNOSTIC_EXIT.with(|exit| exit.replace(false));
    match decide(
        tab_count,
        &settings,
        startup,
        downloads_active,
        diagnostic_exit,
    ) {
        Decision::QuitNow => quit(),
        Decision::Ask(prompt) => show(window(), prompt, quit),
    }
}

fn window() -> Option<MainWindow> {
    WINDOW.with(|window| window.borrow().as_ref().and_then(|window| window.upgrade()))
}

fn show(window: Option<MainWindow>, prompt: Prompt, quit: impl FnOnce() + 'static) {
    let Some(window) = window else {
        // Nobody to ask: quit.
        quit();
        return;
    };
    PENDING.with(|pending| pending.borrow_mut().replace(Box::new(quit)));
    crate::downloads::take_keyboard_for_quit_sheet();
    window.set_quit_prompt_title(prompt.title.into());
    window.set_quit_prompt_body(prompt.body.into());
    window.set_quit_prompt_confirm_label(prompt.confirm.into());
    window.set_quit_prompt_keep_label(prompt.keep.into());
    window.set_quit_prompt_open(true);
    window.window().request_redraw();
}

/// The sheet's answer, from the window's callbacks: yes runs the waiting quit, no keeps
/// browsing (the downloads prompt's answer path does the same, `downloads::answer_quit`).
pub(crate) fn answer(confirmed: bool) {
    if let Some(window) = window() {
        window.set_quit_prompt_open(false);
        window.window().request_redraw();
    }
    // The question is over either way, so the keyboard goes back before the quit runs: a quit
    // that cannot end the loop (it only logs the error) must not leave the window without it.
    crate::downloads::give_keyboard_back_after_quit_sheet();
    let pending = PENDING.with(|pending| pending.borrow_mut().take());
    if confirmed && let Some(pending) = pending {
        pending();
    }
}

thread_local! {
    static WINDOW: RefCell<Option<slint::Weak<MainWindow>>> = const { RefCell::new(None) };
    /// The window's controller, for the live tab count at quit time.
    static CONTROLLER: RefCell<Option<Weak<RefCell<BrowserController>>>> =
        const { RefCell::new(None) };
    /// Kept current by `install`'s settings subscription.
    static STARTUP: Cell<StartupBehavior> = const { Cell::new(StartupBehavior::NewTab) };
    static SETTINGS: RefCell<NavigationSettings> = const { RefCell::new(NavigationSettings {
        command_click_opens_tab: true,
        new_tab_becomes_active: false,
        warn_before_quitting: true,
    }) };
}

pub(super) fn install(cx: &Context<'_>) {
    install_window(cx.window);
    CONTROLLER.with(|controller| {
        controller
            .borrow_mut()
            .replace(std::rc::Rc::downgrade(cx.controller))
    });
    let update = {
        let settings = std::rc::Rc::downgrade(cx.settings);
        move || {
            let Some(settings) = settings.upgrade() else {
                return;
            };
            SETTINGS.with(|stored| stored.replace(settings.settings().navigation));
            STARTUP.with(|startup| startup.set(settings.startup_behavior()));
        }
    };
    update();
    cx.settings.subscribe(update);
}

/// Connects the shared sheet's answer callbacks and keeps the window; `install` does the rest.
pub(crate) fn install_window(window: &MainWindow) {
    WINDOW.with(|stored| stored.borrow_mut().replace(window.as_weak()));
    window.on_quit_prompt_confirm(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        answer(true);
    });
    window.on_quit_prompt_keep(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        answer(false);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> NavigationSettings {
        NavigationSettings::default()
    }

    #[test]
    fn two_tabs_quit_at_once_and_three_ask() {
        assert_eq!(
            decide(2, &defaults(), StartupBehavior::NewTab, 0, false),
            Decision::QuitNow
        );
        let Decision::Ask(prompt) = decide(3, &defaults(), StartupBehavior::NewTab, 0, false)
        else {
            panic!("three tabs ask");
        };
        assert_eq!(prompt.title, "Quit with 3 tabs open?");
        assert_eq!(prompt.confirm, "Quit");
        assert_eq!(prompt.keep, "Keep browsing");
    }

    #[test]
    fn the_setting_turns_the_warning_off() {
        let off = NavigationSettings {
            warn_before_quitting: false,
            ..defaults()
        };
        assert_eq!(
            decide(10, &off, StartupBehavior::NewTab, 0, false),
            Decision::QuitNow
        );
    }

    #[test]
    fn restoring_the_session_does_not_warn_about_tabs() {
        assert_eq!(
            decide(10, &defaults(), StartupBehavior::RestoreSession, 0, false),
            Decision::QuitNow
        );
    }

    #[test]
    fn downloads_and_tabs_are_one_prompt() {
        let Decision::Ask(prompt) = decide(3, &defaults(), StartupBehavior::NewTab, 2, false)
        else {
            panic!("asks");
        };
        assert!(prompt.title.contains('3'), "{}", prompt.title);
        assert!(prompt.body.contains("2 downloads"), "{}", prompt.body);
    }

    #[test]
    fn downloads_alone_keep_the_downloads_prompt() {
        let Decision::Ask(prompt) = decide(1, &defaults(), StartupBehavior::NewTab, 2, false)
        else {
            panic!("asks");
        };
        assert_eq!(
            prompt.title,
            crate::downloads::quit_prompt_for(2).unwrap().title
        );
    }

    #[test]
    fn exit_diagnostics_never_ask() {
        assert_eq!(
            decide(10, &defaults(), StartupBehavior::NewTab, 2, true),
            Decision::QuitNow
        );
    }

    #[test]
    fn a_second_quit_request_while_the_sheet_is_shown_is_ignored() {
        let waiting = std::rc::Rc::new(Cell::new(0));
        let count = std::rc::Rc::clone(&waiting);
        PENDING.with(|pending| {
            pending
                .borrow_mut()
                .replace(Box::new(move || count.set(count.get() + 1)))
        });
        // A repeat (⌘Q again) does not answer the question for the user.
        let repeated = std::rc::Rc::new(Cell::new(0));
        let count = std::rc::Rc::clone(&repeated);
        confirm_or_quit(move || count.set(count.get() + 1));
        assert_eq!(repeated.get(), 0, "the repeat runs nothing");
        assert_eq!(waiting.get(), 0, "the waiting quit still waits");
        assert!(PENDING.with(|pending| pending.borrow().is_some()));

        // The sheet's own answer runs the waiting quit, once.
        answer(true);
        assert_eq!(waiting.get(), 1);
        assert!(PENDING.with(|pending| pending.borrow().is_none()));
    }

    #[test]
    fn the_tab_count_is_read_when_quitting_not_cached() {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the window builds");
        install_window(&window);
        let controller = std::rc::Rc::new(RefCell::new(BrowserController::default()));
        CONTROLLER.with(|stored| {
            stored
                .borrow_mut()
                .replace(std::rc::Rc::downgrade(&controller))
        });

        // One tab: no warning, the quit runs.
        let quit = std::rc::Rc::new(Cell::new(0));
        let ran = std::rc::Rc::clone(&quit);
        confirm_or_quit(move || ran.set(ran.get() + 1));
        assert_eq!(quit.get(), 1);
        assert!(!window.get_quit_prompt_open());

        // Two more tabs open later, with no settings change: the warning appears now.
        controller.borrow_mut().open_tab();
        controller.borrow_mut().open_tab();
        let quit = std::rc::Rc::new(Cell::new(0));
        let ran = std::rc::Rc::clone(&quit);
        confirm_or_quit(move || ran.set(ran.get() + 1));
        assert!(window.get_quit_prompt_open(), "three tabs ask");
        assert_eq!(quit.get(), 0, "nothing quits before the answer");
        answer(false);
        assert!(!window.get_quit_prompt_open());
    }

    #[test]
    fn a_diagnostic_mark_does_not_outlive_its_quit() {
        crate::settings::tests::init_slint();
        mark_diagnostic_exit();
        assert!(diagnostic_exit_pending());
        // No tabs or downloads: the request quits at once and takes the mark with it.
        confirm_or_quit(|| {});
        assert!(!diagnostic_exit_pending(), "a later quit asks again");
    }
}
