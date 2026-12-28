// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The address bar's UI on top of omnibox-core: smart answer rows, scopes, tab-to-search,
//! modifier-Return, paste-and-go, switch-to-tab rows, the search terms kept on a results page,
//! and recent searches. The rules live in [`model`] (pure, table-tested); this file wires them
//! to the window, the controller, the settings and the profile database.
//!
//! The history lane owns the suggestion list and the address field's callbacks (a Slint
//! callback holds one handler), so this module hooks into its session: it supplies the extra
//! rows, runs the choices that are not plain navigations, and handles the keys the field does
//! not. Recording a search takes a private flag: no private window exists yet, so the callers
//! pass `false`; a private window will pass `true` and nothing is stored.

pub(crate) mod model;
mod recent;

use std::cell::RefCell;
use std::rc::Rc;

use mercury_omnibox::Context;
use mercury_store::RecentSearch;
use mercury_ui::MainWindow;
use slint::ComponentHandle;
use slint::winit_030::winit::event::{ElementState, KeyEvent};
use slint::winit_030::winit::keyboard::{Key, ModifiersState, NamedKey};
use talaria_core::{
    BrowserController, EngineEntry, OpenIn, OpenTab, Paste, ReturnResolution, ReturnTarget,
    SearchModes, TabActivation, TabId, Typed, paste_and_go as core_paste_and_go,
};
use url::Url;

use crate::history_ui::suggestions::{Choice, Emphasis, Row, RowKind};
use crate::ui_sync::sync_ui;

/// Connects the omnibox behaviour that is not part of the history lane's field handling: the
/// focus change (recent searches of an empty field) and the delete button of a recent search.
/// Call once, after `history_ui::connect`.
pub(crate) fn connect(window: &MainWindow) {
    let focus_window = window.as_weak();
    window.on_address_focus_changed(move |focused| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(window) = focus_window.upgrade() else {
            return;
        };
        if focused && window.get_address().trim().is_empty() {
            show_recent_searches(&window);
        }
    });
    let delete_window = window.as_weak();
    window.on_suggestion_deleted(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(window) = delete_window.upgrade() else {
            return;
        };
        delete_recent(&window, index);
    });
}

// Settings and data.

/// The address bar's engines, default engine and scope words, from the settings (the built-in
/// defaults before the settings load).
pub(crate) fn modes() -> SearchModes {
    let search = crate::settings::search_settings().unwrap_or_default();
    let engines = search
        .engines()
        .into_iter()
        .map(|engine| EngineEntry {
            id: engine.id,
            name: engine.name,
            keyword: engine.keyword,
            url_template: engine.url_template,
        })
        .collect();
    SearchModes::new(engines, &search.default_engine, model::scope_names())
}

/// What an answer needs from outside: the clock, the machine's zone, and the clock format (no
/// setting for it yet, so `8:00 PM`).
pub(crate) fn context() -> Context {
    Context {
        now_unix_secs: crate::profile_data::now_ms() / 1000,
        local_zone: local_zone(),
        clock24: false,
    }
}

/// The machine's IANA time zone, read from the `/etc/localtime` link (macOS and Linux keep it
/// there); `UTC` when it cannot be read. This reads no environment variable and no clock.
fn local_zone() -> String {
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|path| {
            let path = path.to_string_lossy();
            path.split_once("zoneinfo/")
                .map(|(_, zone)| zone.to_owned())
        })
        .filter(|zone| !zone.is_empty())
        .unwrap_or_else(|| "UTC".to_owned())
}

/// The window's open tabs as the switch-to-tab rows see them (this window's mode only; there
/// is one mode today).
pub(crate) fn open_tabs(controller: &BrowserController) -> Vec<OpenTab> {
    let active = controller.active_tab_id();
    controller
        .tabs()
        .map(|tab| OpenTab {
            id: tab.id(),
            title: tab.state().page_title().to_owned(),
            url: tab.state().url().to_owned(),
            is_active: tab.id() == active,
        })
        .collect()
}

/// The recent searches kept for the row model.
pub(crate) fn cached_recent_searches() -> Vec<RecentSearch> {
    recent::cached()
}

/// The extra rows for `text` (answer, switch to tab, scope list, completions, recent
/// searches), as the history lane's list merges them.
pub(crate) fn extra_rows(text: &str, controller: &BrowserController) -> model::Extra {
    let tabs = open_tabs(controller);
    let recent = cached_recent_searches();
    let context = context();
    let mut extra = model::extra_rows(
        text,
        &model::ExtraInput {
            modes: &modes(),
            tabs: &tabs,
            recent: &recent,
            context: &context,
        },
    );
    if !extra.replace_suggestions
        && crate::search_suggestions::is_enabled()
        && crate::search_suggestions::is_suggestable_query(text)
    {
        let cached = crate::search_suggestions::cached_for(text);
        if cached.is_empty() {
            crate::search_suggestions::request_async(text.to_owned(), |_, _| {});
        } else {
            for term in cached {
                extra.bottom.push(Row {
                    is_search: true,
                    is_bookmark: false,
                    kind: RowKind::RecentSearch,
                    can_delete: false,
                    title: Emphasis::plain(&term),
                    url: Emphasis::plain("DuckDuckGo suggestion"),
                    target: term,
                    typed: false,
                });
            }
        }
    }
    extra
}

// Rows and choices.

/// Runs a chosen row that is not a plain navigation. Returns false for `Navigate`, which the
/// history lane opens.
pub(crate) fn chosen(
    window: &MainWindow,
    controller: &Rc<RefCell<BrowserController>>,
    choice: &Choice,
) -> bool {
    match choice.kind {
        RowKind::Navigate => return false,
        RowKind::Answer => {
            // The answer row copies; it navigates nowhere and is never in history.
            crate::clipboard::address_bar_pasteboard().write_text(&choice.target);
        }
        RowKind::SwitchToTab => {
            let Some(id) = choice.target.parse::<u64>().ok().map(TabId::new) else {
                return true;
            };
            // The borrow ends before the arm: a `borrow()` inside it would panic.
            let switched = controller.borrow_mut().select_tab(id);
            if switched {
                sync_ui(window, &controller.borrow());
                window.window().request_redraw();
            }
        }
        RowKind::RecentSearch => {
            let term = choice.target.clone();
            record_search(&term, None, false);
            match controller.borrow().search_url(&term) {
                Ok(url) => window.invoke_navigate(url.as_str().into()),
                Err(_) => window.invoke_navigate(term.into()),
            }
        }
        RowKind::Completion => {
            let text = choice.target.clone();
            let end = i32::try_from(text.len()).unwrap_or(i32::MAX);
            window.invoke_focus_address_bar();
            window.invoke_complete_address(text.into(), end, end);
        }
        RowKind::Action => run_action(window, controller, &choice.target),
    }
    true
}

/// Runs the action named by an `@actions` row.
fn run_action(window: &MainWindow, controller: &Rc<RefCell<BrowserController>>, id: &str) {
    let Some(action) = model::action(id) else {
        log::debug!("no such browser action: {id}");
        return;
    };
    match action.id {
        "mute" => {
            let tab = controller.borrow().active_tab_id();
            controller.borrow_mut().toggle_audio_muted(tab);
            sync_ui(window, &controller.borrow());
        }
        "search-tabs" => crate::tab_strip::show_tab_search(window),
        "downloads" => crate::downloads::show_list(),
        "clear-data" => crate::history_ui::show_clear_dialog(),
        "settings" => window.invoke_show_settings(),
        other => log::debug!("no such browser action: {other}"),
    }
    window.window().request_redraw();
}

/// Shows the recent searches for the empty field: asks the service, then puts them in the
/// list if the field is still empty when the reply comes.
pub(crate) fn show_recent_searches(window: &MainWindow) {
    let weak = window.as_weak();
    recent::refresh(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        if !window.get_address().trim().is_empty() {
            return;
        }
        let rows = model::recent_rows(&recent::cached(), "");
        crate::history_ui::show_extra_rows(rows);
        window.window().request_redraw();
    });
}

/// The `×` on a recent-search row: drop the row and delete the term from the store.
fn delete_recent(window: &MainWindow, index: i32) {
    let Some(index) = usize::try_from(index).ok() else {
        return;
    };
    let Some(term) = crate::history_ui::remove_row(index) else {
        return;
    };
    recent::forget(&term);
    if let Some(data) = crate::profile_data::handle() {
        data.delete_recent_search(term, |result| match result {
            Ok(true) => {}
            Ok(false) => log::debug!("the recent search was already gone"),
            Err(error) => log::warn!("could not delete a recent search: {error}"),
        });
    }
    window.window().request_redraw();
}

/// Remembers a search the user made. `private` windows must pass true: nothing is stored.
pub(crate) fn record_search(term: &str, engine_id: Option<&str>, private: bool) {
    if private {
        return;
    }
    recent::remember(term);
    if let Some(data) = crate::profile_data::handle() {
        data.record_search(term.to_owned(), engine_id.map(str::to_owned));
    }
}

/// A navigation the user typed (or chose): remembers it when it is a search.
pub(crate) fn note_typed_search(text: &str, private: bool) {
    if private {
        return;
    }
    let modes = modes();
    let (query, engine_id) = match modes.interpret(text) {
        Ok(Typed::Search {
            engine_id, query, ..
        }) => (query, Some(engine_id)),
        Ok(_) => {
            // A chosen search row navigates to its results URL.
            let Ok(url) = Url::parse(text) else {
                return;
            };
            let Some(terms) = modes.search_terms_for_url(&url) else {
                return;
            };
            (terms, None)
        }
        Err(_) => return,
    };
    record_search(&query, engine_id.as_deref(), false);
}

/// The text the address field shows for `url`: the search terms on the default engine's
/// results page, `None` (show the URL) everywhere else.
pub(crate) fn shown_address(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    modes().search_terms_for_url(&url)
}

// Keys.

/// The keys the address bar takes before the shortcut table or the field: Tab completion, and
/// Return with a modifier (plain Return stays with the suggestion list and the field).
pub(crate) fn handle_key(
    window: &MainWindow,
    controller: &Rc<RefCell<BrowserController>>,
    event: &KeyEvent,
    modifiers: ModifiersState,
) -> bool {
    if event.state != ElementState::Pressed || !window.get_address_focused() {
        return false;
    }
    match &event.logical_key {
        Key::Named(NamedKey::Tab) => complete_on_tab(window, modifiers),
        Key::Named(NamedKey::Enter) => return_with_modifier(window, controller, modifiers),
        _ => false,
    }
}

/// Tab turns a keyword or scope word into text: `wikipedia` and `@wik` become `@wikipedia `.
/// Only plain Tab; Ctrl+Tab (next tab) and the rest keep their meaning.
fn complete_on_tab(window: &MainWindow, modifiers: ModifiersState) -> bool {
    if modifiers.shift_key()
        || modifiers.alt_key()
        || modifiers.control_key()
        || modifiers.super_key()
        || window.get_suggestions_open()
    {
        return false;
    }
    let Some(completion) = model::tab_completion(&modes(), window.get_address().as_str()) else {
        return false;
    };
    // Already completed: keep the selection where it is.
    if window.get_address() == completion.text {
        return false;
    }
    let end = i32::try_from(completion.text.len()).unwrap_or(i32::MAX);
    window.invoke_complete_address(completion.text.into(), end, end);
    true
}

/// Return with a modifier opens what the field holds elsewhere (new tab, window, `www.`/`.com`),
/// per the core's Return table. The selected row keeps plain Return.
fn return_with_modifier(
    window: &MainWindow,
    controller: &Rc<RefCell<BrowserController>>,
    modifiers: ModifiersState,
) -> bool {
    let keys = model::return_keys(
        modifiers.shift_key(),
        modifiers.alt_key(),
        modifiers.control_key(),
        modifiers.super_key(),
    );
    if !(keys.shift || keys.alt || keys.ctrl || keys.meta)
        || (window.get_suggestions_open() && window.get_suggestion_selected() >= 0)
    {
        return false;
    }
    let text = window.get_address().to_string();
    if text.trim().is_empty() {
        return false;
    }
    match modes().resolve_return(&text, keys, model::platform()) {
        Ok(resolution) => open_resolution(window, controller, resolution),
        Err(error) => log::debug!("modifier-Return: {error}"),
    }
    true
}

/// Opens a modifier-Return's target where it says. A new window has no API here: a foreground
/// tab stands in for it.
fn open_resolution(
    window: &MainWindow,
    controller: &Rc<RefCell<BrowserController>>,
    resolution: ReturnResolution,
) {
    let address = match &resolution.target {
        ReturnTarget::Address(url) => url.to_string(),
        ReturnTarget::Search { query, .. } => match controller.borrow().search_url(query) {
            Ok(url) => url.to_string(),
            Err(error) => {
                log::debug!("no search URL for {query:?}: {error}");
                return;
            }
        },
        ReturnTarget::EngineHome { url, .. } => url.to_string(),
        // A scope is a mode, not a place: the text stays in the field and the list shows it.
        ReturnTarget::Scope { .. } => return,
    };
    let open_in = match resolution.open_in {
        OpenIn::NewWindow => OpenIn::NewTab { foreground: true },
        open_in => open_in,
    };
    match open_in {
        OpenIn::CurrentTab => window.invoke_navigate(address.into()),
        OpenIn::NewTab { foreground } => {
            if let ReturnTarget::Search { query, .. } = &resolution.target {
                note_typed_search(query, false);
            }
            let activation = if foreground {
                TabActivation::Foreground
            } else {
                TabActivation::Background
            };
            // The borrow ends before the arm: a `borrow()` inside it would panic.
            let opened = controller
                .borrow_mut()
                .open_tab_with(Some(&address), activation);
            match opened {
                Ok(_) => sync_ui(window, &controller.borrow()),
                Err(error) => log::warn!("could not open {address}: {error}"),
            }
        }
        OpenIn::NewWindow => {}
    }
}

// Paste and go.

/// "Paste and Go": opens the clipboard's address (one tab, several in the background), or
/// searches its text. Reads the same clipboard pages get: never the user's in an automated run.
pub(crate) fn paste_and_go(window: &MainWindow, controller: &RefCell<BrowserController>) {
    let Some(text) = crate::clipboard::address_bar_pasteboard().read_text() else {
        return;
    };
    match core_paste_and_go(&text) {
        Paste::Nothing => {}
        Paste::Go(url) => window.invoke_navigate(url.as_str().into()),
        Paste::Search(text) => window.invoke_navigate(text.into()),
        Paste::GoMany(urls) => {
            for url in urls {
                if let Err(error) = controller
                    .borrow_mut()
                    .open_tab_with(Some(url.as_str()), TabActivation::Background)
                {
                    log::warn!("could not open {url}: {error}");
                }
            }
            sync_ui(window, &controller.borrow());
            window.window().request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::winit_030::winit::keyboard::ModifiersState;
    use talaria_core::SearchUrlBuilder;

    fn window() -> MainWindow {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        window
            .show()
            .expect("the testing platform shows any window");
        window.invoke_focus_address_bar();
        window
    }

    fn controller() -> Rc<RefCell<BrowserController>> {
        let mut controller = BrowserController::default();
        controller.set_search_url_builder(SearchUrlBuilder::new(|text| {
            Url::parse(&format!("https://duckduckgo.com/?q={text}"))
                .map_err(|error| error.to_string())
        }));
        Rc::new(RefCell::new(controller))
    }

    #[test]
    fn tab_completes_a_keyword_in_the_field() {
        let window = window();
        window.set_address("wikipedia".into());

        assert!(complete_on_tab(&window, ModifiersState::empty()));
        assert_eq!(window.get_address(), "@wikipedia ");

        // Already complete: nothing more to add.
        assert!(!complete_on_tab(&window, ModifiersState::empty()));

        window.set_address("@ta".into());
        assert!(complete_on_tab(&window, ModifiersState::empty()));
        assert_eq!(window.get_address(), "@tabs ");

        // Ctrl+Tab is the next-tab shortcut, not a completion.
        window.set_address("@wik".into());
        assert!(!complete_on_tab(&window, ModifiersState::CONTROL));
        assert_eq!(window.get_address(), "@wik");
    }

    #[test]
    fn modifier_return_opens_where_the_table_says() {
        let window = window();
        let controller = controller();
        let opened = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&opened);
        window.on_navigate(move |address| {
            let _slint = crate::callback_scope::InSlintCallback::enter();
            log.borrow_mut().push(address.to_string());
        });

        // Cmd+Return: a background tab, the field's text searched by the default engine.
        let new_tab_modifier = if cfg!(target_os = "macos") {
            ModifiersState::SUPER
        } else {
            ModifiersState::ALT
        };
        window.set_address("rust book".into());
        let tabs = controller.borrow().tabs().count();
        assert!(return_with_modifier(&window, &controller, new_tab_modifier));
        assert_eq!(controller.borrow().tabs().count(), tabs + 1);
        assert!(opened.borrow().is_empty());

        // Ctrl+Return on macOS: www. and .com for a bare word, opened here.
        window.set_address("mercury".into());
        assert!(return_with_modifier(
            &window,
            &controller,
            ModifiersState::CONTROL
        ));
        assert_eq!(*opened.borrow(), ["https://www.mercury.com/"]);

        // Shift+Return on a bare engine keyword: the engine's home page, here.
        window.set_address("@wikipedia".into());
        assert!(return_with_modifier(
            &window,
            &controller,
            ModifiersState::SHIFT
        ));
        assert_eq!(
            *opened.borrow(),
            ["https://www.mercury.com/", "https://en.wikipedia.org/"]
        );
    }

    #[test]
    fn plain_return_and_a_selected_row_keep_the_history_lane() {
        let window = window();
        let controller = controller();
        window.set_address("rust".into());
        assert!(!return_with_modifier(
            &window,
            &controller,
            ModifiersState::empty()
        ));

        window.set_suggestions_open(true);
        window.set_suggestion_selected(0);
        assert!(!return_with_modifier(
            &window,
            &controller,
            ModifiersState::SUPER
        ));
    }

    #[test]
    fn a_results_page_shows_its_terms() {
        assert_eq!(
            shown_address("https://duckduckgo.com/?q=rust+book").as_deref(),
            Some("rust book")
        );
        assert_eq!(shown_address("https://example.com/?q=rust"), None);
    }
}
