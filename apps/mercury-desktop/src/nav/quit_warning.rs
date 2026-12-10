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

use mercury_settings::{NavigationSettings, StartupBehavior};
use mercury_ui::MainWindow;
use slint::ComponentHandle;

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

/// Asks (`decide`) and either quits or shows the sheet; a second request while the sheet is
/// up answers it yes.
pub(crate) fn confirm_or_quit(quit: impl FnOnce() + 'static) {
    if PENDING.with(|pending| pending.borrow().is_some()) {
        // The user asked again (⌘Q while the sheet is up): that is a yes.
        let pending = PENDING.with(|pending| pending.borrow_mut().take());
        if let Some(pending) = pending {
            pending();
        }
        return;
    }
    let (tab_count, startup) = TAB_COUNT.with(|count| count.get());
    let settings = SETTINGS.with(|settings| *settings.borrow());
    let downloads_active = DOWNLOADS_ACTIVE.with(Cell::get);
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
    if !confirmed {
        crate::downloads::give_keyboard_back_after_quit_sheet();
    }
    let pending = PENDING.with(|pending| pending.borrow_mut().take());
    if confirmed && let Some(pending) = pending {
        pending();
    }
}

thread_local! {
    static WINDOW: RefCell<Option<slint::Weak<MainWindow>>> = const { RefCell::new(None) };
    /// The tab count and startup behaviour, kept current by `install`'s subscription.
    static TAB_COUNT: Cell<(usize, StartupBehavior)> =
        const { Cell::new((0, StartupBehavior::NewTab)) };
    static SETTINGS: RefCell<NavigationSettings> = const { RefCell::new(NavigationSettings {
        command_click_opens_tab: true,
        new_tab_becomes_active: false,
        warn_before_quitting: true,
    }) };
    static DOWNLOADS_ACTIVE: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn install(cx: &Context<'_>) {
    WINDOW.with(|window| window.borrow_mut().replace(cx.window.as_weak()));
    let update = {
        let controller = std::rc::Rc::downgrade(cx.controller);
        let settings = std::rc::Rc::downgrade(cx.settings);
        move || {
            let (Some(controller), Some(settings)) = (controller.upgrade(), settings.upgrade())
            else {
                return;
            };
            let tab_count = controller.borrow().tabs().len();
            let startup = settings.startup_behavior();
            TAB_COUNT.with(|count| count.set((tab_count, startup)));
            SETTINGS.with(|stored| stored.replace(settings.settings().navigation));
            DOWNLOADS_ACTIVE.with(|active| active.set(crate::downloads::active_count()));
        }
    };
    update();
    cx.settings.subscribe(update.clone());
    cx.window.on_quit_prompt_confirm(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        answer(true);
    });
    cx.window.on_quit_prompt_keep(|| {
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
    fn quit_while_the_sheet_is_shown_confirms() {
        let confirmed = std::rc::Rc::new(Cell::new(0));
        let count = std::rc::Rc::clone(&confirmed);
        PENDING.with(|pending| {
            pending
                .borrow_mut()
                .replace(Box::new(move || count.set(count.get() + 1)))
        });
        // The second request answers the sheet yes, once.
        let count = std::rc::Rc::clone(&confirmed);
        confirm_or_quit(move || count.set(count.get() + 1));
        assert_eq!(confirmed.get(), 1);
        assert!(PENDING.with(|pending| pending.borrow().is_none()));
    }
}
