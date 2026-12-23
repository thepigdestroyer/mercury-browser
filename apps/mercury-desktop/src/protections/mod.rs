// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Protections in the browser (protections-ui, R13 W2-2): the shield beside the site-security
//! indicator, its panel, the per-site exceptions, and the Settings Privacy block.
//!
//! The desktop owns the canonical copies of the protection settings (in `settings.json`) and
//! the exception list (in the profile database). This module keeps them for the UI thread,
//! pushes them into the engine's [`ProtectionsHandle`] whenever they change (so the next
//! request is decided by them), saves the exceptions through the profile-data service, and
//! shapes what the shield shows from `mercury_protection::panel_view`.
//!
//! Without a profile directory the exceptions live for the run only. GPC and third-party
//! cookie blocking keep their own `settings.json` switches (the network policy reads them).

pub(crate) mod settings;
pub(crate) mod view;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use mercury_protection::{
    Category, CompatList, ExceptionList, MAX_EXCEPTIONS, Overrides, ProtectionSettings, Setting,
    Site, SiteException, WeekView,
};
use mercury_ui::{MainWindow, ShieldsView};
use slint::{ComponentHandle, Timer, TimerMode};
use talaria_core::{BrowserController, TabId};
use talaria_servo::{NetPolicyControl, ProtectionsHandle};
use url::Url;

use crate::settings::SettingsHandle;

/// How often the week's tally is written to the profile while it has changes.
const TALLY_FLUSH_INTERVAL: Duration = Duration::from_secs(5);

/// What the module knows, once per process (the UI thread only).
#[derive(Default)]
struct State {
    /// The protection settings in force (the settings file's copy).
    settings: ProtectionSettings,
    /// The per-site exceptions: the canonical list, also pushed into the engine.
    exceptions: ExceptionList,
    /// The engine's protections state, once the engine exists.
    protections: Option<ProtectionsHandle>,
    /// The sites third-party cookies are allowed on, as the exceptions last applied them.
    cookie_allowed: BTreeSet<Site>,
    /// What the window last showed, to skip rebuilding an unchanged panel.
    last_view: Option<ViewKey>,
    /// The week's total as of the last sync (the settings window shows it).
    week_total: u64,
    /// The tally flush timer, kept alive while the run lasts.
    timer: Option<Timer>,
    /// The main window and its controller, for changes that must refresh the shield at once
    /// (a reset) instead of at the next UI sync.
    window: Option<slint::Weak<MainWindow>>,
    controller: Option<Rc<RefCell<BrowserController>>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The values a panel rebuild depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ViewKey {
    tab: TabId,
    site: Option<Site>,
    available: bool,
    blocked: u64,
    week: u64,
    shields_down: bool,
    level: i32,
    exception: String,
    has_exception: bool,
}

/// Carries the old privacy switches into the protection block on the first start after this
/// lane. Call once, right after the settings are loaded and before the engine reads them.
pub(crate) fn migrate_legacy(handle: &SettingsHandle) {
    let mut migrated = false;
    handle.update(|settings| migrated = view::migrate_legacy(settings));
    if migrated {
        log::info!("protections: the old privacy switches became the protection settings");
    }
}

/// Installs the protections state in the engine (when it exists), loads the exceptions and the
/// tally from the profile, and applies the per-site cookie exceptions. Call once, after
/// `profile_data::start` and the engine.
pub(crate) fn start(
    window: &MainWindow,
    settings: &SettingsHandle,
    controller: &Rc<RefCell<BrowserController>>,
) {
    let current = settings.settings();
    let mut engine_protections = None;
    crate::engine::with_runtime(|runtime| engine_protections = Some(runtime.protections()));
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.settings = current.protection.clone();
        state.protections = engine_protections;
    });
    push_settings();
    if let Some(handle) = protections() {
        // No compatibility list ships yet; the switch in Settings is ready for one.
        handle.set_compat(CompatList::EMPTY);
    }

    let Some(data) = crate::profile_data::handle() else {
        apply_cookie_exceptions();
        return;
    };
    let window = window.as_weak();
    let controller = Rc::clone(controller);
    data.load_protections(move |result| match result {
        Ok(stored) => {
            STATE.with(|state| {
                let mut state = state.borrow_mut();
                state.exceptions = stored.exceptions;
            });
            if let Some(handle) = protections() {
                // Merge, not replace: blocks counted while the profile read was queued stay.
                handle.merge_tally(stored.tally);
            }
            push_exceptions();
            apply_cookie_exceptions();
            force_sync(&window, &controller);
            crate::settings::protections_changed();
        }
        Err(error) => {
            log::warn!("protections: the saved exceptions could not be read: {error}");
            apply_cookie_exceptions();
        }
    });
}

/// Connects the shield's callbacks, the settings changes and the tally flush timer. Call once.
pub(crate) fn connect(
    window: &MainWindow,
    settings: &Rc<SettingsHandle>,
    controller: &Rc<RefCell<BrowserController>>,
) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.window = Some(window.as_weak());
        state.controller = Some(Rc::clone(controller));
    });
    // The settings file is the source of the global level and switches: every change is pushed
    // into the engine before the next request, as the settings lane does for its switches.
    let settings_weak = Rc::downgrade(settings);
    settings.subscribe(move || {
        let Some(settings) = settings_weak.upgrade() else {
            return;
        };
        let current = settings.settings();
        STATE.with(|state| state.borrow_mut().settings = current.protection.clone());
        push_settings();
        apply_cookie_exceptions();
    });

    let requested_window = window.as_weak();
    let requested_controller = Rc::clone(controller);
    window.on_shields_requested(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        force_sync(&requested_window, &requested_controller);
    });

    let toggled_window = window.as_weak();
    let toggled_controller = Rc::clone(controller);
    window.on_shields_toggled(move |on| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(site) = active_site(&toggled_controller.borrow()) else {
            return;
        };
        update_exception(&site, |exception| exception.shields_down = !on);
        changed(&toggled_window, &toggled_controller);
    });

    let level_window = window.as_weak();
    let level_controller = Rc::clone(controller);
    window.on_shields_level_chosen(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(site) = active_site(&level_controller.borrow()) else {
            return;
        };
        let level = view::level_at(index);
        let global = STATE.with(|state| state.borrow().settings.level);
        update_exception(&site, |exception| {
            exception.level = (level != global).then_some(level);
        });
        changed(&level_window, &level_controller);
    });

    let category_window = window.as_weak();
    let category_controller = Rc::clone(controller);
    window.on_shields_category_toggled(move |index, on| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(site) = active_site(&category_controller.borrow()) else {
            return;
        };
        let Some(category) = usize::try_from(index)
            .ok()
            .and_then(|index| Category::ALL.get(index))
            .copied()
        else {
            return;
        };
        // The setting the level (not the site) gives this category.
        let level_setting = STATE.with(|state| {
            let state = state.borrow();
            let level = state
                .exceptions
                .get(&site)
                .and_then(|exception| exception.level)
                .unwrap_or(state.settings.level);
            level.table(&state.settings.custom).get(category)
        });
        update_exception(&site, |exception| {
            exception.overrides.set(
                category,
                if on {
                    // Back on: the level's own setting applies again when it is on.
                    (!level_setting.is_on()).then_some(Setting::Standard)
                } else {
                    // Off: an override, unless the level already says Off.
                    (level_setting != Setting::Off).then_some(Setting::Off)
                },
            );
        });
        changed(&category_window, &category_controller);
    });

    let reset_window = window.as_weak();
    let reset_controller = Rc::clone(controller);
    window.on_shields_site_reset(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(site) = active_site(&reset_controller.borrow()) else {
            return;
        };
        let removed = STATE.with(|state| state.borrow_mut().exceptions.remove(&site).is_some());
        if removed {
            push_exceptions();
        }
        if let Some(data) = crate::profile_data::handle() {
            data.delete_protection_exception(site.as_str().to_owned(), |result| {
                if let Err(error) = result {
                    log::warn!("protections: could not remove the site exception: {error}");
                }
            });
        }
        apply_cookie_exceptions();
        force_sync(&reset_window, &reset_controller);
        crate::settings::protections_changed();
    });

    let settings_controller = Rc::clone(controller);
    window.on_shields_open_settings(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        crate::settings::show_privacy(&settings_controller);
    });

    // The week's tally reaches the profile every few seconds, and at quit.
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, TALLY_FLUSH_INTERVAL, || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        flush_tally();
    });
    STATE.with(|state| state.borrow_mut().timer = Some(timer));

    // Apply the exceptions now; the store's copy may still be loading, and replaces them then.
    apply_cookie_exceptions();
}

/// Writes the week's tally changes to the profile. A failed write puts them back for the next
/// flush instead of losing them.
fn flush_tally() {
    let Some(handle) = protections() else {
        return;
    };
    let deltas = handle.take_tally_deltas();
    if deltas.is_empty() {
        return;
    }
    let Some(data) = crate::profile_data::handle() else {
        log::debug!("protections: no profile, the week's tally is kept in memory only");
        return;
    };
    let retry = deltas.clone();
    data.flush_protection_tally(deltas, move |result| {
        if let Err(error) = result {
            log::warn!(
                "protections: could not save the week's tally, kept for the next flush: {error}"
            );
            handle.requeue_tally_deltas(retry);
        }
    });
}

/// The engine's protections state, once it exists.
fn protections() -> Option<ProtectionsHandle> {
    STATE.with(|state| state.borrow().protections.clone())
}

/// Pushes the settings in force into the engine.
fn push_settings() {
    let (handle, settings) = STATE.with(|state| {
        let state = state.borrow();
        (state.protections.clone(), state.settings.clone())
    });
    if let Some(handle) = handle {
        handle.set_settings(settings);
    }
}

/// Pushes the exception list in memory into the engine.
fn push_exceptions() {
    let list = STATE.with(|state| state.borrow().exceptions.clone());
    push_exceptions_list(list);
}

/// Pushes `list` into the engine (for callers that already hold it).
fn push_exceptions_list(list: ExceptionList) {
    let handle = STATE.with(|state| state.borrow().protections.clone());
    if let Some(handle) = handle {
        handle.set_exceptions(list);
    }
}

/// Lets (or stops letting) third-party cookies on the sites whose exception turns them off.
fn apply_cookie_exceptions() {
    let (wanted, previous) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let wanted = view::allowed_cookie_sites(&state.settings, &state.exceptions);
        let previous = std::mem::replace(&mut state.cookie_allowed, wanted.clone());
        (wanted, previous)
    });
    let policy = NetPolicyControl::process();
    for site in previous.difference(&wanted) {
        if let Some(url) = view::site_url(site) {
            policy.allow_third_party_cookies_on(&url, false);
        }
    }
    for site in wanted.difference(&previous) {
        if let Some(url) = view::site_url(site) {
            policy.allow_third_party_cookies_on(&url, true);
        }
    }
}

/// Changes one site's exception, keeps the engine and the store in step, and logs what cannot
/// be stored.
fn update_exception(site: &Site, change: impl FnOnce(&mut SiteException)) {
    let (saved, list) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let mut exception = state
            .exceptions
            .get(site)
            .cloned()
            .unwrap_or_else(|| SiteException {
                site: site.clone(),
                shields_down: false,
                level: None,
                overrides: Overrides::default(),
                updated_at_ms: 0,
            });
        change(&mut exception);
        exception.updated_at_ms = crate::profile_data::now_ms();
        match state.exceptions.set(exception.clone()) {
            Ok(()) => (Some(exception), Some(state.exceptions.clone())),
            Err(_) => {
                log::warn!(
                    "protections: no room for another site exception ({MAX_EXCEPTIONS} sites)"
                );
                (None, None)
            }
        }
    });
    if let Some(list) = list {
        push_exceptions_list(list);
    }
    if let Some(exception) = saved
        && let Some(data) = crate::profile_data::handle()
    {
        data.save_protection_exception(exception, |result| {
            if let Err(error) = result {
                log::warn!("protections: could not save the site exception: {error}");
            }
        });
    }
}

/// What an exception change needs after it: the cookie switches, the panel, the settings window.
fn changed(window: &slint::Weak<MainWindow>, controller: &Rc<RefCell<BrowserController>>) {
    apply_cookie_exceptions();
    force_sync(window, controller);
    crate::settings::protections_changed();
}

/// The panel of the active tab, rebuilt whatever the last view was.
fn force_sync(window: &slint::Weak<MainWindow>, controller: &Rc<RefCell<BrowserController>>) {
    STATE.with(|state| state.borrow_mut().last_view = None);
    if let Some(window) = window.upgrade() {
        sync_window(&window, &controller.borrow());
    }
}

/// The site of the active tab, by the engine's own key when it has one.
pub(crate) fn active_site(controller: &BrowserController) -> Option<Site> {
    let url = Url::parse(controller.active_state().url()).ok()?;
    let key = NetPolicyControl::process().site_of(&url);
    key.and_then(|key| Site::from_key(&key))
        .or_else(|| Site::of_url(&url))
}

/// Fills the shield and its panel for the active tab, if what they show changed. Called on
/// every UI sync.
pub(crate) fn sync_window(window: &MainWindow, controller: &BrowserController) {
    let tab = controller.active_tab_id();
    let site = active_site(controller);
    let available = site.is_some();
    let (effective, exception, protections) = STATE.with(|state| {
        let state = state.borrow();
        (
            state.settings.resolve(&state.exceptions, site.as_ref()),
            site.as_ref()
                .and_then(|site| state.exceptions.get(site))
                .cloned(),
            state.protections.clone(),
        )
    });
    let (counters, week) = match protections {
        Some(handle) => (handle.tab_counters(tab), handle.week(handle.now_ms())),
        None => (
            None,
            WeekView {
                total: 0,
                by_category: [0; Category::COUNT],
                per_day: [0; 7],
            },
        ),
    };
    let key = ViewKey {
        tab,
        site: site.clone(),
        available,
        blocked: counters.as_ref().map_or(0, |counters| counters.total),
        week: week.total,
        shields_down: effective.shields_down,
        level: view::level_index(effective.level),
        exception: exception
            .as_ref()
            .map(|exception| {
                format!(
                    "{}/{}/{}",
                    exception.shields_down,
                    exception.level.map(|level| level.id()).unwrap_or(""),
                    exception.overrides.to_text()
                )
            })
            .unwrap_or_default(),
        has_exception: exception.is_some(),
    };
    let unchanged = STATE.with(|state| state.borrow().last_view.as_ref() == Some(&key));
    if unchanged {
        return;
    }
    let view: ShieldsView = view::shields_view(
        available,
        site.as_ref(),
        &effective,
        exception.as_ref(),
        counters.as_ref(),
        &week,
    );
    window.set_shields_view(view);
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.last_view = Some(key);
        state.week_total = week.total;
    });
}

/// Removes every exception and the blocked counts (the "Reset all protections…" action): the
/// profile's protection tables, the engine's copies, the shield and the settings window.
fn reset_data() {
    if let Some(data) = crate::profile_data::handle() {
        data.clear_protection_data(|result| {
            if let Err(error) = result {
                log::warn!("protections: could not reset the protection data: {error}");
            }
        });
    } else {
        log::info!("protections: no profile, the in-memory protections are still reset");
    }
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.exceptions = ExceptionList::default();
        state.last_view = None;
        state.week_total = 0;
    });
    push_exceptions();
    apply_cookie_exceptions();
    if let Some(handle) = protections() {
        handle.clear_tally();
        handle.clear_counters();
    }
    // The settings window shows the week line from `week_total`; the panel is rebuilt now, not
    // at the next sync, so the page count goes to zero with it.
    crate::settings::protections_changed();
    sync_active_window();
}

/// Rebuilds the shield of the active tab now, when the window is connected.
fn sync_active_window() {
    let (window, controller) = STATE.with(|state| {
        let state = state.borrow();
        (state.window.clone(), state.controller.clone())
    });
    if let (Some(window), Some(controller)) = (window, controller) {
        force_sync(&window, &controller);
    }
}

/// The week's total, for the settings window.
pub(crate) fn week_total() -> u64 {
    STATE.with(|state| state.borrow().week_total)
}

/// At quit: stops the timer and writes the tally changes still in memory. Call before the
/// profile-data service shuts down.
pub(crate) fn shut_down() {
    // Taking it out of the state drops it, which stops it (as `post_run` stops its timers).
    let _timer = STATE.with(|state| state.borrow_mut().timer.take());
    flush_tally();
}

#[cfg(test)]
mod tests {
    use mercury_protection::ProtectionLevel;

    use super::*;

    #[test]
    fn the_active_site_uses_the_engine_key_when_it_has_one() {
        let mut controller = BrowserController::default();
        controller
            .queue_navigation("https://www.example.com/x")
            .expect("an address");
        assert_eq!(
            active_site(&controller).map(|site| site.as_str().to_owned()),
            Some("example.com".to_owned())
        );

        // A new controller's tab has no address yet.
        assert_eq!(active_site(&BrowserController::default()), None);
    }

    #[test]
    fn an_exception_change_reaches_the_engine_and_the_list() {
        let handle = ProtectionsHandle::new();
        STATE.with(|state| {
            *state.borrow_mut() = State {
                protections: Some(handle.clone()),
                ..State::default()
            };
        });
        let site = Site::from_key("example.com").expect("a site");
        update_exception(&site, |exception| exception.shields_down = true);

        assert!(
            handle
                .exceptions()
                .get(&site)
                .is_some_and(|e| e.shields_down)
        );
        assert!(STATE.with(|state| state.borrow().exceptions.get(&site).is_some()));
        assert!(handle.effective_for_site(Some(&site)).shields_down);

        // The override is kept when the level changes.
        update_exception(&site, |exception| {
            exception
                .overrides
                .set(Category::AdsAndTrackers, Some(Setting::Off));
            exception.level = Some(ProtectionLevel::Strict);
        });
        let exception = handle.exceptions().get(&site).cloned().expect("kept");
        assert_eq!(exception.level, Some(ProtectionLevel::Strict));
        assert_eq!(
            exception.overrides.get(Category::AdsAndTrackers),
            Some(Setting::Off)
        );
    }
}
