// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The user's settings: loaded at start, saved off the UI thread, applied to the browser, and
//! edited in the settings window.
//!
//! Other parts of the browser read settings through `SettingsHandle`'s accessors
//! (`startup_behavior`, `block_popups`, `default_search_engine`, `settings`) and never keep a
//! copy, so a change in the window reaches them on their next read.

mod apply;
mod edit;
mod exit;
mod groups_panel; // settings-ui
mod load;
mod saver;
mod site_data_panel; // site-data
mod site_settings_panel; // site-settings
mod window;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mercury_appearance::Metrics;
use mercury_protection::ProtectionSettings; // protections-ui
use mercury_settings::{
    AppearanceSettings, PrivacySettings, Repair, SearchEngine, Settings, SettingsError,
    SettingsStore, StartupBehavior, Theme,
};
use mercury_ui::{ChromeMetrics, ChromePalette, ChromeTheme, Look, MainWindow, apply_look};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, Timer, TimerMode};
use talaria_core::BrowserController;
use talaria_servo::{EngineSwitches, NetPolicySetup, RuntimeOptions};

use crate::cli::LaunchOptions;
use crate::keyboard::color_scheme_from_winit;
use crate::ui_sync::sync_ui;
use saver::{SAVE_QUIET_PERIOD, SaveScheduler, WriteOutcome};

pub(crate) use apply::{new_tab_hint, start_up_addresses};

thread_local! {
    /// Lets the saving thread's reports reach the handle on the UI thread.
    static HANDLE: RefCell<Weak<SettingsHandle>> = const { RefCell::new(Weak::new()) };
}

/// How often the window theme is retried until the native window exists, and for how long.
const WINDOW_THEME_RETRY: Duration = Duration::from_millis(50);
const WINDOW_THEME_ATTEMPTS: u32 = 200;

/// Called after a change; returns false when it no longer wants to be called.
type Listener = dyn Fn() -> bool;

/// The settings of this run. One per process, created in `main` after the profile is locked.
pub(crate) struct SettingsHandle {
    this: Weak<SettingsHandle>,
    settings: RefCell<Settings>,
    store: Option<SettingsStore>,
    scheduler: RefCell<SaveScheduler>,
    worker: RefCell<Option<SaveWorker>>,
    save_timer: Timer,
    /// The one message for the user about the settings file, until dismissed.
    notice: RefCell<Option<String>>,
    /// Why changes are not being saved, shown in the settings window.
    save_problem: RefCell<Option<String>>,
    /// Called after every change; a listener that returns false is dropped.
    listeners: RefCell<Vec<(u64, Rc<Listener>)>>,
    next_listener: Cell<u64>,
    window: window::SettingsWindowSlot,
    /// The theme last given to the native window.
    window_theme: Cell<Option<Theme>>,
    window_theme_timer: Timer,
    /// The system's colour scheme, once the browser window was given one of its own: from then on
    /// it does not follow the system by itself.
    system_scheme: Cell<Option<slint::language::ColorScheme>>,
    /// The engine's switches (content blocking, what to clear at quit); the engine reads them
    /// when it acts, so setting them never waits for it.
    switches: RefCell<Option<EngineSwitches>>,
    /// The browser window: its colour scheme is the system's, for the settings window.
    main_window: RefCell<slint::Weak<MainWindow>>,
    /// The Tab groups section's key panel and the controller it reads (settings-ui).
    groups: groups_panel::GroupsPanel,
    finished: Cell<bool>,
    /// The notes about the look (a palette this version lacks) already logged, so that each text
    /// is logged once per run and not on every settings change.
    look_notes_logged: RefCell<HashSet<String>>,
}

impl SettingsHandle {
    /// Sweeps the profile's stale temporary files and loads the settings, handling every
    /// outcome as the settings crate's contract asks. Call only while holding the profile's
    /// lock; `profile_root` is `None` when the run keeps no profile.
    pub(crate) fn start(profile_root: Option<&Path>) -> Rc<Self> {
        let (store, startup) = load::load(profile_root);
        let worker = store
            .as_ref()
            .filter(|_| startup.may_save)
            .and_then(|store| {
                SaveWorker::spawn(store.clone())
                    .inspect_err(|error| log::warn!("settings will not be saved: {error}"))
                    .ok()
            });
        let may_save = worker.is_some();
        let save_problem = if !startup.may_save {
            startup.notice.clone()
        } else if store.is_some() && !may_save {
            Some("Changes to the settings cannot be saved in this session.".to_owned())
        } else {
            None
        };
        let handle = Rc::new_cyclic(|this| Self {
            this: this.clone(),
            settings: RefCell::new(startup.settings),
            store,
            scheduler: RefCell::new(SaveScheduler::new(SAVE_QUIET_PERIOD, may_save)),
            worker: RefCell::new(worker),
            save_timer: Timer::default(),
            notice: RefCell::new(startup.notice.clone()),
            save_problem: RefCell::new(save_problem),
            listeners: RefCell::default(),
            next_listener: Cell::new(0),
            window: window::SettingsWindowSlot::default(),
            window_theme: Cell::new(None),
            window_theme_timer: Timer::default(),
            system_scheme: Cell::new(None),
            switches: RefCell::new(None),
            main_window: RefCell::default(),
            groups: groups_panel::GroupsPanel::default(),
            finished: Cell::new(false),
            look_notes_logged: RefCell::default(),
        });
        HANDLE.with(|current| *current.borrow_mut() = Rc::downgrade(&handle));
        if startup.save_now {
            handle.mark_changed();
        }
        handle
    }

    /// What the browser shows at start-up. The session work reads this to decide whether to
    /// restore the previous session.
    pub(crate) fn startup_behavior(&self) -> StartupBehavior {
        self.settings.borrow().startup
    }

    /// Whether pages may open pop-up windows. For the tabs work's handling of `window.open`.
    #[allow(dead_code, reason = "read by the tabs work")]
    pub(crate) fn block_popups(&self) -> bool {
        self.settings.borrow().privacy.block_popups
    }

    /// The engine address-bar searches go to (DuckDuckGo when the chosen one no longer exists).
    pub(crate) fn default_search_engine(&self) -> SearchEngine {
        self.settings.borrow().search.default_engine()
    }

    // history lane
    /// The name of the engine a search for `text` goes to: a keyword's engine when `text` starts
    /// with one, as in `apply::search_url_builder`, the default engine otherwise.
    pub(crate) fn search_engine_name(&self, text: &str) -> String {
        let keyword_engine = self
            .settings
            .borrow()
            .search
            .match_keyword(text)
            .map(|(engine, _)| engine);
        keyword_engine
            .unwrap_or_else(|| self.default_search_engine())
            .name
    }

    /// "Clear history on exit", for the quit sequence: run once, before the history database
    /// closes (`post_run`'s `shut_down_profile_data` slot).
    pub(crate) fn clear_history_on_exit_if_asked(&self) {
        let settings = self.settings.borrow();
        if settings.privacy.clear_on_exit.history {
            exit::clear_history_on_exit(&settings);
        }
    }

    /// A copy of every setting.
    pub(crate) fn settings(&self) -> Settings {
        self.settings.borrow().clone()
    }

    /// Changes the settings, applies them and schedules a save. Values must already have been
    /// checked (the window does so through `edit`); the result is validated once more, so
    /// nothing invalid is ever kept.
    pub(crate) fn update(&self, change: impl FnOnce(&mut Settings)) {
        let changed = {
            let mut settings = self.settings.borrow_mut();
            let mut candidate = settings.clone();
            change(&mut candidate);
            let (candidate, repairs) = candidate.validated();
            if !repairs.is_empty() {
                log::warn!("settings: a change needed repairs: {repairs:?}");
            }
            let changed = candidate != *settings;
            *settings = candidate;
            changed
        };
        if changed {
            self.mark_changed();
            self.notify();
        }
    }

    /// Puts every setting back to its default and applies it like any other change (the window
    /// refreshes, the browser re-reads it and a save is scheduled). Tabs, bookmarks, history,
    /// passwords and the saved sessions are not settings and stay.
    pub(crate) fn reset_to_defaults(&self) {
        self.update(|settings| *settings = Settings::default());
    }

    /// Calls `listener` after every change.
    pub(crate) fn subscribe(&self, listener: impl Fn() + 'static) {
        self.subscribe_while(move || {
            listener();
            true
        });
    }

    /// Calls `listener` after every change until it returns false.
    pub(crate) fn subscribe_while(&self, listener: impl Fn() -> bool + 'static) {
        let id = self.next_listener.get();
        self.next_listener.set(id + 1);
        self.listeners.borrow_mut().push((id, Rc::new(listener)));
    }

    pub(crate) fn notice(&self) -> Option<String> {
        self.notice.borrow().clone()
    }

    pub(crate) fn dismiss_notice(&self) {
        if self.notice.borrow_mut().take().is_some() {
            self.notify();
        }
    }

    /// The system's colour scheme, as the browser window sees it.
    fn system_color_scheme(&self) -> slint::language::ColorScheme {
        self.main_window
            .borrow()
            .upgrade()
            .map_or(slint::language::ColorScheme::Unknown, |window| {
                window.get_system_color_scheme()
            })
    }

    fn save_problem(&self) -> Option<String> {
        self.save_problem.borrow().clone()
    }

    fn notify(&self) {
        window::refresh(self);
        let listeners = self.listeners.borrow().clone();
        let finished = listeners
            .into_iter()
            .filter(|(_, listener)| !listener())
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        if !finished.is_empty() {
            self.listeners
                .borrow_mut()
                .retain(|(id, _)| !finished.contains(id));
        }
    }

    /// Closes the settings window, keeping what was typed in its text fields first. Every way
    /// the window closes goes through here or through its own close request.
    pub(crate) fn close_settings_window(&self) {
        let window = self
            .window
            .window
            .borrow()
            .as_ref()
            .map(ComponentHandle::clone_strong);
        if let Some(window) = &window {
            window::commit_all_texts(self, window);
        }
        self.window.close();
    }

    fn mark_changed(&self) {
        self.scheduler.borrow_mut().changed(Instant::now());
        self.arm_save_timer();
    }

    fn arm_save_timer(&self) {
        let Some(delay) = self.scheduler.borrow().next_check(Instant::now()) else {
            return;
        };
        let this = self.this.clone();
        self.save_timer
            .start(TimerMode::SingleShot, delay, move || {
                let _slint = crate::callback_scope::InSlintCallback::enter();
                if let Some(handle) = this.upgrade() {
                    handle.save_if_due();
                }
            });
    }

    fn save_if_due(&self) {
        if !self.scheduler.borrow_mut().start_write(Instant::now()) {
            self.arm_save_timer();
            return;
        }
        let snapshot = self.settings();
        let sent = self
            .worker
            .borrow()
            .as_ref()
            .is_some_and(|worker| worker.sender.send(snapshot).is_ok());
        if !sent {
            self.scheduler.borrow_mut().finished(WriteOutcome::Failed);
        }
    }

    fn write_finished(&self, outcome: WriteOutcome) {
        self.scheduler.borrow_mut().finished(outcome);
        if outcome == WriteOutcome::Refused {
            let message = "Your settings were replaced by a newer version of Mercury Browser. \
                           Changes made in this session will not be saved."
                .to_owned();
            *self.save_problem.borrow_mut() = Some(message.clone());
            *self.notice.borrow_mut() = Some(message);
            self.notify();
        }
        self.arm_save_timer();
    }

    /// At quit, after the event loop has ended: waits for the write in flight (until
    /// `deadline` at most), writes once more if anything is unsaved, and runs the
    /// clear-history-on-exit hook. Writing here blocks, which is fine: the window is gone.
    /// Only the first call acts.
    pub(crate) fn finish_run(&self, deadline: Instant) {
        if self.finished.replace(true) {
            return;
        }
        self.save_timer.stop();
        self.close_settings_window();
        if let Some(worker) = self.worker.borrow_mut().take() {
            let SaveWorker { sender, thread } = worker;
            drop(sender);
            while !thread.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if thread.is_finished() {
                match thread.join() {
                    // The thread's report of its last write never reached the event loop.
                    Ok(Some(outcome)) if self.scheduler.borrow().is_writing() => {
                        self.scheduler.borrow_mut().finished(outcome);
                    }
                    Ok(_) => {}
                    Err(_) => log::error!("the settings saving thread panicked"),
                }
                if self.scheduler.borrow().needs_final_write()
                    && let Some(store) = &self.store
                {
                    match store.save(&self.settings.borrow()) {
                        Ok(()) => log::info!("settings saved at exit"),
                        Err(error) => log::warn!("could not save the settings at exit: {error}"),
                    }
                }
            } else {
                // Never two writes at once: the last changes are lost rather than racing it.
                log::warn!(
                    "a settings write did not finish in time; the last changes are not saved"
                );
            }
        }
        // history lane: clearing history on exit runs earlier, before the history database
        // closes (`clear_history_on_exit_if_asked`).
    }
}

/// The thread that writes `settings.json`, one write at a time.
struct SaveWorker {
    sender: mpsc::Sender<Settings>,
    /// Returns how the last write ended.
    thread: JoinHandle<Option<WriteOutcome>>,
}

impl SaveWorker {
    fn spawn(store: SettingsStore) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::channel::<Settings>();
        let thread = std::thread::Builder::new()
            .name("settings-saver".to_owned())
            .spawn(move || {
                let mut last = None;
                for settings in receiver {
                    let outcome = match store.save(&settings) {
                        Ok(()) => WriteOutcome::Saved,
                        Err(error @ SettingsError::NewerVersion { .. }) => {
                            log::warn!("settings not saved: {error}");
                            WriteOutcome::Refused
                        }
                        Err(error) => {
                            log::warn!("settings not saved: {error}");
                            WriteOutcome::Failed
                        }
                    };
                    last = Some(outcome);
                    let _queued = slint::invoke_from_event_loop(move || {
                        let _slint = crate::callback_scope::InSlintCallback::enter();
                        if let Some(handle) = HANDLE.with(|current| current.borrow().upgrade()) {
                            handle.write_finished(outcome);
                        }
                    });
                }
                last
            })?;
        Ok(Self { sender, thread })
    }
}

// history lane
/// The name of the engine a search for `text` goes to (see
/// [`SettingsHandle::search_engine_name`]); `None` before the settings are loaded.
pub(crate) fn search_engine_name(text: &str) -> Option<String> {
    HANDLE
        .with(|current| current.borrow().upgrade())
        .map(|handle| handle.search_engine_name(text))
}

// omnibox-plus
/// A copy of the address bar's search settings (engines, default engine); `None` before they
/// are loaded, when the built-in defaults apply.
pub(crate) fn search_settings() -> Option<mercury_settings::SearchSettings> {
    HANDLE
        .with(|current| current.borrow().upgrade())
        .map(|handle| handle.settings.borrow().search.clone())
}
// site-data
/// The settings of this run, for code outside this module that has no handle of its own (the
/// Page Info window writes the per-site rule lists). `None` before they are loaded.
pub(crate) fn current_handle() -> Option<Rc<SettingsHandle>> {
    HANDLE.with(|current| current.borrow().upgrade())
}

/// The browser window is closing: close the settings window with it, so that the event loop,
/// which runs while any window is open, ends.
pub(crate) fn main_window_closing() {
    if let Some(handle) = HANDLE.with(|current| current.borrow().upgrade()) {
        handle.close_settings_window();
    }
}

// blocklists
/// The filter-list service reported a new status: show it if the settings window is open.
pub(crate) fn filter_lists_changed() {
    if let Some(handle) = HANDLE.with(|current| current.borrow().upgrade()) {
        window::refresh(&handle);
    }
}

/// The active tab's site changed: the Site settings section shows the active site, so an open
/// settings window is filled again.
pub(crate) fn active_site_changed() {
    if let Some(handle) = HANDLE.with(|current| current.borrow().upgrade()) {
        window::refresh(&handle);
    }
}
// protections-ui
/// The protection settings changed: the settings window shows them again.
pub(crate) fn protections_changed() {
    if let Some(handle) = HANDLE.with(|current| current.borrow().upgrade()) {
        window::refresh(&handle);
    }
}

// protections-ui
/// Opens the settings window on the Privacy and security section (the shield's "Settings…").
pub(crate) fn show_privacy(controller: &Rc<RefCell<BrowserController>>) {
    if let Some(handle) = HANDLE.with(|current| current.borrow().upgrade()) {
        window::show_privacy(&handle, controller);
    }
}

/// The system appearance changed: under "Follow the system" the settings window follows it.
pub(crate) fn system_theme_changed(theme: winit::window::Theme) {
    // After Slint has handled the same event, so that the browser window reports the new scheme.
    Timer::single_shot(Duration::ZERO, move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(handle) = HANDLE.with(|current| current.borrow().upgrade()) {
            let main_window = handle.main_window.borrow().upgrade();
            if let Some(main_window) = main_window {
                handle.system_scheme_reported(&main_window, theme);
            }
            window::refresh(&handle);
            handle.push_dock_icon(false); // themes: "Follow the system" also moves the Dock icon
        }
    });
}

/// Gives a window the chrome theme the settings ask for, now and after every change, until the
/// window is dropped. Each window has its own copy of `ChromePalette`, so every window the
/// browser creates calls this once.
pub(crate) fn apply_chrome_theme<C>(component: &C)
where
    C: ComponentHandle + 'static,
    for<'a> ChromePalette<'a>: slint::Global<'a, C>,
    for<'a> ChromeMetrics<'a>: slint::Global<'a, C>,
{
    let Some(handle) = HANDLE.with(|current| current.borrow().upgrade()) else {
        log::warn!("settings: no settings yet; the window keeps the default theme");
        return;
    };
    handle.push_chrome_theme(component);
    let weak = component.as_weak();
    let settings = Rc::downgrade(&handle);
    handle.subscribe_while(move || {
        let (Some(component), Some(settings)) = (weak.upgrade(), settings.upgrade()) else {
            return false;
        };
        settings.push_chrome_theme(&component);
        true
    });
}

/// The engine's options with the privacy settings it needs before it starts: content blocking
/// and what to clear (also cleared at start, in case the last quit did not get to it), the
/// network policy (third-party cookies, Global Privacy Control), and remote debugging.
pub(crate) fn with_privacy(options: RuntimeOptions, settings: &SettingsHandle) -> RuntimeOptions {
    let current = settings.settings.borrow();
    RuntimeOptions {
        block_ads_and_trackers: current.privacy.block_ads_and_trackers,
        clear_on_exit: apply::exit_clearing(&current.privacy.clear_on_exit),
        // site-data: the sites kept when cookies and site data are cleared at quit
        keep_on_exit: current.privacy.site_data_keep_on_exit.clone(),
        // net: both settings decide the engine's network policy at start (EC5, EC25).
        net_policy: net_policy_setup(&current.privacy, &current.protection),
        // devtools: the remote-debugging server is read at start (the Develop menu says so).
        remote_debugging: current.developer.remote_debugging && !crate::private::is_on(),
        ..options
    }
}

/// Whether remote debugging is on in the settings (the Develop menu shows one of its pair).
pub(crate) fn remote_debugging() -> bool {
    !crate::private::is_on()
        && HANDLE.with(|current| {
            current
                .borrow()
                .upgrade()
                .is_some_and(|handle| handle.settings.borrow().developer.remote_debugging)
        })
}

/// Turns remote debugging on or off (the Develop menu). Turning it on applies at the next
/// start, like Global Privacy Control: the engine reads it when it starts. Turning it off
/// takes effect at once: the running server stops and its clients are disconnected (M3).
pub(crate) fn set_remote_debugging(enable: bool) {
    if enable && crate::private::is_on() {
        return;
    }
    HANDLE.with(|current| {
        if let Some(handle) = current.borrow().upgrade() {
            handle.update(|settings| settings.developer.remote_debugging = enable);
        }
    });
    if !enable {
        crate::devtools::disable();
    }
}

/// What the engine's network policy takes from the privacy settings at start. Global Privacy Control is
/// read here only (the header and `navigator.globalPrivacyControl` come from one value, so a later change
/// of the setting applies at the next start); third-party cookie blocking is also set live, in
/// `apply_everywhere`.
fn net_policy_setup(privacy: &PrivacySettings, protection: &ProtectionSettings) -> NetPolicySetup {
    NetPolicySetup {
        // protections-ui: the Cross-site cookies category is the global control too; the
        // Privacy checkbox alone must not block when the category is off.
        block_third_party_cookies: privacy.block_third_party_cookies
            && protection.cross_site_cookies_active(),
        // protections-ui: the protection block's GPC is the one value both outputs read.
        global_privacy_control: protection.gpc,
        // CHIPS, the sign-in exception list and the 180-day cookie cap are not settings yet: the
        // net-2 defaults stay on (settings-ui owns any toggle).
        ..NetPolicySetup::default()
    }
}

/// The launch options with the settings that apply at start: experimental web features and
/// the GPU canvas. See `apply::launch_options` for how the command line wins.
pub(crate) fn launch_options(options: LaunchOptions, settings: &SettingsHandle) -> LaunchOptions {
    apply::launch_options(options, &settings.settings.borrow().web)
}

/// Before the start-up tabs are opened: the controller takes the search engine, zoom and
/// colour scheme, and the first tab opens the home page if the setting asks for it.
pub(crate) fn prepare_controller(
    settings: &SettingsHandle,
    controller: &mut BrowserController,
    command_line_urls: &[String],
) {
    let current = settings.settings.borrow();
    apply::apply_to_controller(controller, &current);
    if let Some(address) = apply::start_up_address(&current, command_line_urls) {
        let first_tab_id = controller.active_tab_id();
        if let Err(error) = controller.set_initial_address(first_tab_id, &address) {
            log::warn!("could not open the home page: {error}");
        }
    }
}

/// Applies the settings to the window and the engine now and after every change, and
/// connects the window's settings callbacks (`show-settings`, `go-home`,
/// `dismiss-settings-notice`).
pub(crate) fn connect(
    settings: &Rc<SettingsHandle>,
    window: &MainWindow,
    controller: &Rc<RefCell<BrowserController>>,
) {
    *settings.main_window.borrow_mut() = window.as_weak();
    settings.groups.set_controller(controller); // settings-ui
    apply_chrome_theme(window);
    // Taken once, before the event loop runs; from then on settings reach the engine through
    // the shared switches, never by borrowing it.
    let mut switches = None;
    if !crate::engine::with_runtime(|runtime| switches = Some(runtime.switches())) {
        log::error!("settings: the engine is not running; privacy changes will not reach it");
    }
    *settings.switches.borrow_mut() = switches;

    let apply = {
        let settings = Rc::downgrade(settings);
        let window = window.as_weak();
        let controller = Rc::clone(controller);
        move || {
            let (Some(settings), Some(window)) = (settings.upgrade(), window.upgrade()) else {
                return;
            };
            apply_everywhere(&settings, &window, &controller);
        }
    };
    apply();
    settings.subscribe(apply);

    let show_settings = Rc::downgrade(settings);
    let show_controller = Rc::clone(controller);
    window.on_show_settings(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(settings) = show_settings.upgrade() {
            window::show(&settings, &show_controller);
        }
    });

    let go_home_settings = Rc::downgrade(settings);
    let go_home_window = window.as_weak();
    window.on_go_home(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(settings), Some(window)) = (go_home_settings.upgrade(), go_home_window.upgrade())
        else {
            return;
        };
        let address = apply::home_address(&settings.settings.borrow());
        window.invoke_navigate(address.into());
    });

    let dismiss_settings = Rc::downgrade(settings);
    window.on_dismiss_settings_notice(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(settings) = dismiss_settings.upgrade() {
            settings.dismiss_notice();
        }
    });

    // site-settings: "Settings for this website…" opens the settings window on that section.
    let open_settings = Rc::downgrade(settings);
    let site_controller = Rc::clone(controller);
    window.on_open_site_settings(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(settings) = open_settings.upgrade() {
            window::show(&settings, &site_controller);
            if let Some(window) = settings.window.window.borrow().as_ref() {
                window.set_section(mercury_ui::settings_sections::section::SITE_SETTINGS);
            }
        }
    });
}

fn apply_everywhere(
    settings: &SettingsHandle,
    window: &MainWindow,
    controller: &Rc<RefCell<BrowserController>>,
) {
    let current = settings.settings();
    apply::apply_to_controller(&mut controller.borrow_mut(), &current);

    if let Some(switches) = settings.switches.borrow().as_ref() {
        switches.set_content_blocking(current.privacy.block_ads_and_trackers);
        // net: live; the next request of any tab sees it. protections-ui: the Cross-site
        // cookies category is a global control as well as the per-site one.
        switches.set_block_third_party_cookies(
            current.privacy.block_third_party_cookies
                && current.protection.cross_site_cookies_active(),
        );
        // protections-ui: GPC applies now, not at the next start.
        switches.set_global_privacy_control(current.protection.gpc);
        switches.set_clear_on_exit(apply::exit_clearing(&current.privacy.clear_on_exit));
        // site-data: live; the engine reads it when it clears at quit.
        switches.set_keep_on_exit(current.privacy.site_data_keep_on_exit.clone());
        // url-clean: the three link-cleaning switches, for the engine and for the links other
        // apps hand over (`link_cleaning.rs`)
        let link_cleaning = mercury_url_clean::Options {
            strip_params: current.privacy.strip_tracking_params,
            debounce: current.privacy.debounce_redirects,
            de_amp: current.privacy.de_amp,
        };
        switches.set_link_cleaning(link_cleaning);
        crate::link_cleaning::set_options(link_cleaning);
    }

    window.set_show_home_button(current.appearance.show_home_button);
    window.set_default_zoom_percent(i32::from(current.appearance.default_zoom_percent));
    window.set_search_engine_name(current.search.default_engine().name.into());
    window.set_settings_notice(settings.notice().unwrap_or_default().into());
    settings.apply_window_theme(window, controller, current.appearance.theme);
    sync_ui(window, &controller.borrow());
    window.window().request_redraw();
}

/// The look every window gets: its colours and sizes, and the notes about anything that had to
/// fall back.
///
/// The stored palette choice applies (`appearance.palette_light` for the light scheme and
/// `palette_dark` for the dark one): Signal (the default), Forest, Abyss or Glacier, the four the
/// owner chose on 22 Nov 2026. Anything else stored (an id this version lacks, or one of the
/// palettes that stay in the code but cannot be chosen) shows Signal with one note and is kept in
/// `settings.json`, never rewritten. The sizes are the layout preset (tab row 46, toolbar 52,
/// the SPEC's numbers). A window nobody pushes to still shows Hermes (the built-in tables), which
/// is the baseline of the pixel gate.
///
/// A private window ignores all of it: its look is fixed (`private::look`, O-08), the same in
/// both schemes, and there is nothing to report.
fn shipped_look(appearance: &AppearanceSettings) -> (Look, Vec<Repair>) {
    if crate::private::is_on() {
        return (crate::private::look(), Vec::new());
    }
    let (look, notes) = Look::from_appearance(appearance);
    // layout-switch: the SPEC's row heights (tab row 46, toolbar 52).
    (look.with_metrics(Metrics::LAYOUT), notes)
}

pub(crate) fn chrome_theme(theme: Theme) -> ChromeTheme {
    match theme {
        Theme::System => ChromeTheme::System,
        Theme::Light => ChromeTheme::Light,
        Theme::Dark => ChromeTheme::Dark,
    }
}

impl SettingsHandle {
    /// Gives `component` the chrome theme the settings ask for (`appearance.theme`) and the look
    /// that ships ([`shipped_look`]).
    fn push_chrome_theme<C>(&self, component: &C)
    where
        C: ComponentHandle,
        for<'a> ChromePalette<'a>: slint::Global<'a, C>,
        for<'a> ChromeMetrics<'a>: slint::Global<'a, C>,
    {
        let (theme, (look, notes)) = {
            let settings = self.settings.borrow();
            // The private look is dark in both schemes, so its window is a dark one.
            let theme = if crate::private::is_on() {
                Theme::Dark
            } else {
                settings.appearance.theme
            };
            (chrome_theme(theme), shipped_look(&settings.appearance))
        };
        component.global::<ChromePalette>().set_theme(theme);
        self.push_look(component, &look, notes);
        self.push_dock_icon(false); // themes
    }

    /// Makes the Dock icon the one of the palette and scheme now shown (macOS; `dock_icon.rs`).
    /// With `force` the icon is set again even if it is the one in place: once the event loop runs.
    fn push_dock_icon(&self, force: bool) {
        #[cfg(target_os = "macos")]
        {
            let (theme, (look, _notes)) = {
                let settings = self.settings.borrow();
                (
                    settings.appearance.theme,
                    shipped_look(&settings.appearance),
                )
            };
            let dark = match theme {
                Theme::Light => false,
                Theme::Dark => true,
                // As the chrome does: dark when the system's scheme is not known.
                Theme::System => self.system_color_scheme() != slint::language::ColorScheme::Light,
            };
            crate::dock_icon::follow(&look, dark, force);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = force;
    }

    /// Gives `component` a look: its colours and sizes. The notes (a palette id this version
    /// lacks) are logged once per distinct text per run and not on every settings change.
    fn push_look<C>(&self, component: &C, look: &Look, notes: Vec<Repair>)
    where
        C: ComponentHandle,
        for<'a> ChromePalette<'a>: slint::Global<'a, C>,
        for<'a> ChromeMetrics<'a>: slint::Global<'a, C>,
    {
        apply_look(component, look);
        let mut logged = self.look_notes_logged.borrow_mut();
        for note in notes {
            let text = format!("{}: {}", note.field, note.reason);
            if logged.insert(text.clone()) {
                log::warn!("settings: {text}");
            }
        }
    }

    /// Gives the native window (its title bar) the chosen theme. The native window exists only
    /// once the event loop runs, so this retries until it does. Following the system again,
    /// the system's scheme is read back for pages, since the window reported the forced one.
    fn apply_window_theme(
        &self,
        window: &MainWindow,
        controller: &Rc<RefCell<BrowserController>>,
        theme: Theme,
    ) {
        self.push_color_scheme(window, theme);
        self.apply_window_theme_attempt(window, controller, theme, WINDOW_THEME_ATTEMPTS);
    }

    /// Gives the standard controls in the browser window (text fields, lists, buttons) the light
    /// or dark form that goes with the theme.
    fn push_color_scheme(&self, window: &MainWindow, theme: Theme) {
        use slint::language::ColorScheme;
        let own = if crate::private::is_on() {
            Some(ColorScheme::Dark)
        } else {
            match theme {
                Theme::System => None,
                Theme::Light => Some(ColorScheme::Light),
                Theme::Dark => Some(ColorScheme::Dark),
            }
        };
        if let Some(own) = own {
            if self.system_scheme.get().is_none() {
                self.system_scheme
                    .set(Some(window.get_system_color_scheme()));
            }
            window.invoke_show_color_scheme(own);
        } else if let Some(system) = self.system_scheme.get() {
            window.invoke_show_color_scheme(system);
        }
    }

    /// The system's scheme is `theme`.
    fn system_scheme_reported(&self, window: &MainWindow, theme: winit::window::Theme) {
        use slint::language::ColorScheme;
        if self.system_scheme.get().is_some() {
            self.system_scheme.set(Some(match theme {
                winit::window::Theme::Light => ColorScheme::Light,
                winit::window::Theme::Dark => ColorScheme::Dark,
            }));
            let theme = self.settings.borrow().appearance.theme;
            self.push_color_scheme(window, theme);
        }
    }

    fn apply_window_theme_attempt(
        &self,
        window: &MainWindow,
        controller: &Rc<RefCell<BrowserController>>,
        theme: Theme,
        attempts_left: u32,
    ) {
        if self.window_theme.get() == Some(theme) {
            return;
        }
        let native_theme = match theme {
            Theme::System => None,
            Theme::Light => Some(winit::window::Theme::Light),
            Theme::Dark => Some(winit::window::Theme::Dark),
        };
        let applied = window.window().with_winit_window(|native| {
            // The browser window reports a change of the application's theme unless it has a theme
            // of its own, so it has one whenever the application's changes.
            if native_theme.is_none() {
                set_application_theme(None);
            }
            native.set_theme(native_theme);
            if native_theme.is_some() {
                set_application_theme(native_theme);
            }
            native.theme()
        });
        match applied {
            Some(reported) => {
                self.window_theme.set(Some(theme));
                self.window_theme_timer.stop();
                if theme == Theme::System
                    && let Some(reported) = reported
                {
                    controller
                        .borrow_mut()
                        .set_color_scheme(color_scheme_from_winit(reported));
                    self.system_scheme_reported(window, reported);
                }
                // themes: the event loop runs and the window exists: set the Dock icon again.
                self.push_dock_icon(true);
            }
            None if attempts_left == 0 => {
                log::warn!("settings: the window never appeared; its title bar keeps its theme");
            }
            None => {
                let this = self.this.clone();
                let weak_window = window.as_weak();
                let controller = Rc::clone(controller);
                self.window_theme_timer.start(
                    TimerMode::SingleShot,
                    WINDOW_THEME_RETRY,
                    move || {
                        if let (Some(handle), Some(window)) =
                            (this.upgrade(), weak_window.upgrade())
                        {
                            handle.apply_window_theme_attempt(
                                &window,
                                &controller,
                                theme,
                                attempts_left - 1,
                            );
                        }
                    },
                );
            }
        }
    }
}

/// Gives the title bars of the other windows (Settings, About and so on) the chosen theme.
#[cfg(target_os = "macos")]
fn set_application_theme(theme: Option<winit::window::Theme>) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAppearance, NSApplication};
    use objc2_foundation::NSString;

    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    let appearance = theme.and_then(|theme| {
        NSAppearance::appearanceNamed(&NSString::from_str(match theme {
            winit::window::Theme::Light => "NSAppearanceNameAqua",
            winit::window::Theme::Dark => "NSAppearanceNameDarkAqua",
        }))
    });
    NSApplication::sharedApplication(main_thread).setAppearance(appearance.as_deref());
}

#[cfg(not(target_os = "macos"))]
fn set_application_theme(_theme: Option<winit::window::Theme>) {}

// passwords-ui
/// Whether the settings let the browser offer to save a password for `origin` (serialised, as
/// in the "Never save passwords for" list).
pub(crate) fn password_saving_allowed(origin: &str) -> bool {
    HANDLE
        .with(|current| current.borrow().upgrade())
        .is_none_or(|handle| {
            let settings = handle.settings.borrow();
            settings.passwords.offer_to_save
                && !settings
                    .passwords
                    .never_save_origins
                    .iter()
                    .any(|never| never == origin)
        })
}

// pdf-viewer
/// What a PDF file does (`web.pdf`): the stored choice, or the default before the settings are
/// loaded. Read each time a PDF is offered, so a change in the settings window applies to the
/// next one.
pub(crate) fn pdf_action() -> mercury_settings::PdfAction {
    HANDLE
        .with(|current| current.borrow().upgrade())
        .map_or_else(mercury_settings::PdfAction::default, |handle| {
            handle.settings.borrow().web.pdf
        })
}

// downloads-safety
/// The download settings (folder, asking, what to keep, per-type actions): the stored ones, or
/// the defaults before the settings are loaded. Read each time a download needs them, so a
/// change in the settings window applies to the next one.
pub(crate) fn download_settings() -> mercury_settings::DownloadSettings {
    HANDLE
        .with(|current| current.borrow().upgrade())
        .map_or_else(mercury_settings::DownloadSettings::default, |handle| {
            handle.settings.borrow().downloads.clone()
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use mercury_settings::Theme;

    use super::*;

    thread_local! {
        static SLINT_READY: Cell<bool> = const { Cell::new(false) };
    }

    /// Slint's testing backend for this test thread: no display, no event loop, mock time.
    pub(crate) fn init_slint() {
        if !SLINT_READY.with(|ready| ready.replace(true)) {
            i_slint_backend_testing::init_no_event_loop();
        }
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    fn saved_theme(directory: &Path) -> String {
        std::fs::read_to_string(directory.join("settings.json")).expect("a settings file")
    }

    #[test]
    fn a_newer_file_starts_no_saving_thread() {
        init_slint();
        let directory = tempfile::tempdir().expect("a directory");
        std::fs::write(
            directory.path().join("settings.json"),
            r#"{"format_version": 99}"#,
        )
        .expect("a file");

        let handle = SettingsHandle::start(Some(directory.path()));

        assert!(handle.worker.borrow().is_none());
        assert!(handle.notice().is_some());
        assert!(handle.save_problem().is_some());
    }

    #[test]
    fn an_unreadable_file_starts_no_saving_thread() {
        init_slint();
        let directory = tempfile::tempdir().expect("a directory");
        std::fs::create_dir(directory.path().join("settings.json")).expect("a directory");

        let handle = SettingsHandle::start(Some(directory.path()));

        assert!(handle.worker.borrow().is_none());
        assert!(handle.notice().is_some());
    }

    #[test]
    fn resetting_puts_every_setting_back_to_its_default_and_saves_it() {
        init_slint();
        let directory = tempfile::tempdir().expect("a directory");
        let handle = SettingsHandle::start(Some(directory.path()));
        handle.update(|settings| {
            settings.appearance.theme = Theme::Light;
            settings.startup = StartupBehavior::RestoreSession;
        });
        assert_ne!(handle.settings(), Settings::default());

        handle.reset_to_defaults();
        handle.finish_run(deadline());

        assert_eq!(handle.settings(), Settings::default());
        let loaded = mercury_settings::SettingsStore::new(directory.path())
            .load()
            .expect("the saved file loads");
        assert_eq!(loaded.value(), &Settings::default());
    }

    #[test]
    fn a_change_inside_the_quiet_period_is_written_at_quit() {
        init_slint();
        let directory = tempfile::tempdir().expect("a directory");
        let handle = SettingsHandle::start(Some(directory.path()));

        handle.update(|settings| settings.appearance.theme = Theme::Light);
        handle.finish_run(deadline());

        assert!(saved_theme(directory.path()).contains(r#""theme": "light""#));
    }

    #[test]
    fn at_quit_the_write_in_flight_is_waited_for_and_its_result_taken() {
        init_slint();
        let directory = tempfile::tempdir().expect("a directory");
        let handle = SettingsHandle::start(Some(directory.path()));
        handle.update(|settings| settings.appearance.theme = Theme::Light);
        // As if the quiet period had passed: the write goes to the saving thread.
        handle
            .scheduler
            .borrow_mut()
            .changed(Instant::now() - SAVE_QUIET_PERIOD);
        handle.save_if_due();
        assert!(handle.scheduler.borrow().is_writing());

        handle.finish_run(deadline());

        // The thread's report never reached an event loop; the join handed it over.
        assert!(!handle.scheduler.borrow().is_writing());
        assert!(!handle.scheduler.borrow().needs_final_write());
        assert!(saved_theme(directory.path()).contains(r#""theme": "light""#));
    }

    #[test]
    fn a_change_made_during_the_last_write_is_written_after_it() {
        init_slint();
        let directory = tempfile::tempdir().expect("a directory");
        let handle = SettingsHandle::start(Some(directory.path()));
        handle.update(|settings| settings.appearance.theme = Theme::Light);
        handle
            .scheduler
            .borrow_mut()
            .changed(Instant::now() - SAVE_QUIET_PERIOD);
        handle.save_if_due();

        handle.update(|settings| settings.appearance.theme = Theme::Dark);
        handle.finish_run(deadline());

        assert!(saved_theme(directory.path()).contains(r#""theme": "dark""#));
    }

    #[test]
    fn finishing_twice_acts_once() {
        init_slint();
        let directory = tempfile::tempdir().expect("a directory");
        let handle = SettingsHandle::start(Some(directory.path()));
        handle.update(|settings| settings.appearance.theme = Theme::Light);
        handle.finish_run(deadline());
        std::fs::remove_file(directory.path().join("settings.json")).expect("the file");

        handle.update(|settings| settings.appearance.theme = Theme::Dark);
        handle.finish_run(deadline());

        assert!(!directory.path().join("settings.json").exists());
    }

    #[test]
    fn any_window_follows_the_chrome_theme_until_it_is_dropped() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let listeners_before = handle.listeners.borrow().len();
        let window = mercury_ui::SettingsWindow::new().expect("a window");

        apply_chrome_theme(&window);
        assert_eq!(
            window.global::<ChromePalette>().get_theme(),
            ChromeTheme::System
        );
        handle.update(|settings| settings.appearance.theme = Theme::Light);
        assert_eq!(
            window.global::<ChromePalette>().get_theme(),
            ChromeTheme::Light
        );

        drop(window);
        handle.update(|settings| settings.appearance.theme = Theme::Dark);

        assert_eq!(handle.listeners.borrow().len(), listeners_before);
    }

    // `window-background` of each palette a user can choose, in each scheme (hex from the palette
    // data and the palettes-2026-11-22 notes, written out here so a change to the data fails).
    const SIGNAL: (slint::Color, slint::Color) = (rgb(0xe4, 0xe4, 0xe8), rgb(0x00, 0x00, 0x00));
    const FOREST: (slint::Color, slint::Color) = (rgb(0xdb, 0xe7, 0xd4), rgb(0x09, 0x13, 0x0c));
    const ABYSS: (slint::Color, slint::Color) = (rgb(0xd3, 0xe6, 0xe8), rgb(0x04, 0x14, 0x1a));
    const GLACIER: (slint::Color, slint::Color) = (rgb(0xd8, 0xe9, 0xf5), rgb(0x0a, 0x1a, 0x28));
    // Hermes: what a window nobody pushes a look to shows (the pixel gate's baseline).
    const HERMES_LIGHT: slint::Color = rgb(0xe9, 0xed, 0xf2);
    const HERMES_DARK: slint::Color = rgb(0x0b, 0x0f, 0x14);
    // private-windows: `window-background` of the fixed private palette, the same in both schemes.
    const PRIVATE: slint::Color = rgb(0x33, 0x13, 0x50);

    const fn rgb(r: u8, g: u8, b: u8) -> slint::Color {
        slint::Color::from_rgb_u8(r, g, b)
    }

    fn background(window: &mercury_ui::SettingsWindow, theme: ChromeTheme) -> slint::Color {
        let palette = window.global::<ChromePalette>();
        palette.set_theme(theme);
        palette.get_window_background()
    }

    #[test]
    fn a_window_shows_signal_by_default() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = mercury_ui::SettingsWindow::new().expect("a window");
        apply_chrome_theme(&window);

        handle.update(|settings| settings.appearance.theme = Theme::Light);
        assert_eq!(
            window.global::<ChromePalette>().get_window_background(),
            SIGNAL.0
        );
        handle.update(|settings| settings.appearance.theme = Theme::Dark);
        assert_eq!(
            window.global::<ChromePalette>().get_window_background(),
            SIGNAL.1
        );
        // layout-switch: the shipped window has the SPEC's sizes, not Roomy's.
        assert_eq!(window.global::<ChromeMetrics>().get_tab_row_height(), 46.0);
        assert_eq!(window.global::<ChromeMetrics>().get_toolbar_height(), 52.0);
        assert_eq!(
            window.global::<ChromeMetrics>().get_toolbar_padding_y(),
            7.0
        );
        assert_eq!(window.global::<ChromeMetrics>().get_address_height(), 38.0);
        assert!(handle.look_notes_logged.borrow().is_empty());
    }

    #[test]
    fn the_standard_controls_of_the_browser_window_follow_the_theme() {
        use slint::language::ColorScheme;
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = MainWindow::new().expect("a window");
        let shown = || window.get_system_color_scheme();
        let choose = |theme| {
            handle.update(|settings| settings.appearance.theme = theme);
            handle.push_color_scheme(&window, theme);
        };
        let system = shown();

        choose(Theme::System);
        assert_eq!(shown(), system, "the window follows the system by itself");
        choose(Theme::Dark);
        assert_eq!(shown(), ColorScheme::Dark);
        choose(Theme::Light);
        assert_eq!(shown(), ColorScheme::Light);
        choose(Theme::System);
        assert_eq!(shown(), system);

        // From now on the window hears of the system's scheme through the browser.
        handle.system_scheme_reported(&window, winit::window::Theme::Dark);
        assert_eq!(shown(), ColorScheme::Dark);
        choose(Theme::Light);
        handle.system_scheme_reported(&window, winit::window::Theme::Dark);
        assert_eq!(shown(), ColorScheme::Light, "the theme has the last word");
        choose(Theme::System);
        assert_eq!(shown(), ColorScheme::Dark);
    }

    // private-windows
    #[test]
    fn a_private_window_shows_the_fixed_private_look_whatever_the_settings_say() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = mercury_ui::SettingsWindow::new().expect("a window");
        crate::private::start(true);
        apply_chrome_theme(&window);

        handle.update(|settings| {
            settings.appearance.palette_light = "forest".to_owned();
            settings.appearance.palette_dark = "abyss".to_owned();
            settings.appearance.theme = Theme::Light;
        });
        assert_eq!(
            window.global::<ChromePalette>().get_window_background(),
            PRIVATE
        );
        assert!(
            window.global::<ChromePalette>().get_dark(),
            "what has a light and a dark form shows the dark one"
        );
        handle.update(|settings| settings.appearance.theme = Theme::Dark);
        assert_eq!(
            window.global::<ChromePalette>().get_window_background(),
            PRIVATE,
            "the private look does not follow the scheme"
        );
        assert!(
            handle.look_notes_logged.borrow().is_empty(),
            "nothing to repair"
        );

        crate::private::start(false);
    }

    #[test]
    fn a_stored_forest_abyss_or_glacier_reaches_the_window_in_each_scheme() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = mercury_ui::SettingsWindow::new().expect("a window");
        apply_chrome_theme(&window);

        for (id, (light, dark)) in [("forest", FOREST), ("abyss", ABYSS), ("glacier", GLACIER)] {
            handle.update(|settings| {
                settings.appearance.palette_light = id.to_owned();
                settings.appearance.palette_dark = id.to_owned();
                settings.appearance.theme = Theme::Light;
            });
            assert_eq!(
                window.global::<ChromePalette>().get_window_background(),
                light,
                "{id} light"
            );
            handle.update(|settings| settings.appearance.theme = Theme::Dark);
            assert_eq!(
                window.global::<ChromePalette>().get_window_background(),
                dark,
                "{id} dark"
            );
        }

        // The two schemes take their palettes independently.
        handle.update(|settings| {
            settings.appearance.palette_light = "glacier".to_owned();
            settings.appearance.palette_dark = "forest".to_owned();
            settings.appearance.theme = Theme::Light;
        });
        assert_eq!(
            window.global::<ChromePalette>().get_window_background(),
            GLACIER.0
        );
        handle.update(|settings| settings.appearance.theme = Theme::Dark);
        assert_eq!(
            window.global::<ChromePalette>().get_window_background(),
            FOREST.1
        );
        assert!(handle.look_notes_logged.borrow().is_empty());
    }

    #[test]
    fn an_unknown_or_unavailable_palette_shows_signal_with_one_note_and_is_kept() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = mercury_ui::SettingsWindow::new().expect("a window");
        apply_chrome_theme(&window);

        handle.update(|settings| {
            settings.appearance.theme = Theme::Light;
            settings.appearance.palette_light = "no-such-palette".to_owned();
        });
        assert_eq!(
            window.global::<ChromePalette>().get_window_background(),
            SIGNAL.0
        );
        // Pushed again and again (every settings change does), it is noted once.
        for _ in 0..3 {
            handle.update(|settings| settings.appearance.default_zoom_percent += 10);
            handle.update(|settings| settings.appearance.default_zoom_percent -= 10);
        }
        assert_eq!(handle.look_notes_logged.borrow().len(), 1);
        assert!(
            handle
                .look_notes_logged
                .borrow()
                .iter()
                .next()
                .is_some_and(|note| note.contains("no-such-palette")),
        );
        assert_eq!(
            handle.settings().appearance.palette_light,
            "no-such-palette",
            "the stored value is never rewritten"
        );

        // The palettes that stay in the code but are not offered (hermes, graphite, midnight)
        // cannot be switched on by editing the file.
        for id in ["hermes", "graphite", "midnight"] {
            handle.update(|settings| settings.appearance.palette_light = id.to_owned());
            assert_eq!(
                window.global::<ChromePalette>().get_window_background(),
                SIGNAL.0,
                "{id}"
            );
        }
    }

    #[test]
    fn a_profile_that_still_holds_the_old_default_shows_signal_without_a_note() {
        init_slint();
        let handle = SettingsHandle::start(None);
        let window = mercury_ui::SettingsWindow::new().expect("a window");
        apply_chrome_theme(&window);

        // `mercury-b2` was the default, so every profile that has saved its settings holds it.
        handle.update(|settings| {
            settings.appearance.palette_light = "mercury-b2".to_owned();
            settings.appearance.palette_dark = "mercury-b2".to_owned();
            settings.appearance.theme = Theme::Light;
        });
        assert_eq!(
            window.global::<ChromePalette>().get_window_background(),
            SIGNAL.0
        );
        handle.update(|settings| settings.appearance.theme = Theme::Dark);
        assert_eq!(
            window.global::<ChromePalette>().get_window_background(),
            SIGNAL.1
        );
        assert!(
            handle.look_notes_logged.borrow().is_empty(),
            "no warning at launch for the retired default"
        );
        assert_eq!(handle.settings().appearance.palette_light, "mercury-b2");
    }

    #[test]
    fn the_palette_picker_reaches_the_browser_and_saves() {
        use mercury_ui::AppearanceUi;
        use mercury_ui::settings_sections::section;
        use slint::{ComponentHandle, Model, SharedString};

        init_slint();
        let directory = tempfile::tempdir().expect("a directory");
        let handle = SettingsHandle::start(Some(directory.path()));
        let window = window::tests::open_for_test(&handle);

        // The picker is filled from the stored settings.
        window.set_section(section::APPEARANCE);
        window::refresh(&handle);
        let ui = window.global::<AppearanceUi>();
        assert!(ui.get_palettes().row_count() > 1);
        assert_eq!(ui.get_palette_index(), 0, "Signal is chosen by default");

        // Pressing Forest's card goes through the window's callback and the panel model to
        // `SettingsHandle::update`: both stored ids become Forest.
        let forest = mercury_appearance::palettes::selectable()
            .position(|palette| palette.id == "forest")
            .expect("Forest is selectable");
        ui.invoke_chosen(SharedString::from("palette"), forest as i32);

        let settings = handle.settings();
        assert_eq!(settings.appearance.palette_light, "forest");
        assert_eq!(settings.appearance.palette_dark, "forest");
        // The change is waiting for the quiet period.
        assert!(
            handle
                .scheduler
                .borrow()
                .next_check(Instant::now())
                .is_some()
        );

        // A hand-edited pair (light and dark differ) shows no card chosen and names both.
        handle.update(|settings| settings.appearance.palette_dark = "glacier".to_owned());
        let ui = window.global::<AppearanceUi>();
        assert_eq!(ui.get_palette_index(), -1);
        assert!(
            ui.get_palette_note().contains("Forest"),
            "{}",
            ui.get_palette_note()
        );
        assert!(
            ui.get_palette_note().contains("Glacier"),
            "{}",
            ui.get_palette_note()
        );
        // The pair is kept until a card is chosen: nothing rewrites it.
        let before = handle.settings();
        assert_eq!(before.appearance.palette_light, "forest");
        assert_eq!(before.appearance.palette_dark, "glacier");
        // An index outside the list changes nothing.
        ui.invoke_chosen(SharedString::from("palette"), 99);
        assert_eq!(handle.settings(), before);

        // At quit the pending change is written, and it is the last one made.
        handle.finish_run(deadline());
        let saved = saved_theme(directory.path());
        assert!(saved.contains(r#""palette_light": "forest""#), "{saved}");
        assert!(saved.contains(r#""palette_dark": "glacier""#), "{saved}");
    }

    #[test]
    fn a_window_nobody_pushes_a_look_to_still_shows_hermes() {
        init_slint();
        let window = mercury_ui::SettingsWindow::new().expect("a window");
        assert_eq!(background(&window, ChromeTheme::Light), HERMES_LIGHT);
        assert_eq!(background(&window, ChromeTheme::Dark), HERMES_DARK);
    }

    #[test]
    fn a_look_that_is_pushed_reaches_the_window_and_its_notes_are_logged_once() {
        use mercury_settings::AppearanceSettings;

        init_slint();
        let handle = SettingsHandle::start(None);
        let window = mercury_ui::SettingsWindow::new().expect("a window");
        let default = AppearanceSettings::default();

        // The look the settings name (Signal by default) goes through the same push.
        let (look, notes) = Look::from_appearance(&default);
        assert!(notes.is_empty());
        handle.push_look(&window, &look, notes);
        assert_eq!(background(&window, ChromeTheme::Light), SIGNAL.0);
        assert_eq!(background(&window, ChromeTheme::Dark), SIGNAL.1);

        // A palette this version lacks gives the default look and one note, however often it is pushed.
        let unknown = AppearanceSettings {
            palette_light: "no-such-palette".to_owned(),
            ..default
        };
        for _ in 0..3 {
            let (look, notes) = Look::from_appearance(&unknown);
            assert_eq!(notes.len(), 1);
            handle.push_look(&window, &look, notes);
        }
        assert_eq!(handle.look_notes_logged.borrow().len(), 1);

        // And the Hermes look comes back through the same door.
        handle.push_look(&window, &Look::hermes_roomy(), Vec::new());
        assert_eq!(background(&window, ChromeTheme::Light), HERMES_LIGHT);
    }

    // net: the privacy settings reach the engine's network policy.

    #[test]
    fn the_network_policy_takes_both_privacy_settings() {
        let mut privacy = PrivacySettings::default();
        let mut protection = ProtectionSettings::default();
        assert_eq!(
            net_policy_setup(&privacy, &protection),
            NetPolicySetup::default()
        );
        assert_eq!(
            net_policy_setup(&privacy, &protection),
            NetPolicySetup {
                block_third_party_cookies: true,
                global_privacy_control: true,
                chips: true,
                signin_exceptions: true,
                cookie_lifetime_cap_days: Some(180),
            }
        );

        privacy.block_third_party_cookies = false;
        assert_eq!(
            net_policy_setup(&privacy, &protection),
            NetPolicySetup {
                block_third_party_cookies: false,
                global_privacy_control: true,
                ..NetPolicySetup::default()
            }
        );

        privacy.block_third_party_cookies = true;
        protection.gpc = false;
        assert_eq!(
            net_policy_setup(&privacy, &protection),
            NetPolicySetup {
                block_third_party_cookies: true,
                global_privacy_control: false,
                ..NetPolicySetup::default()
            }
        );
    }

    #[test]
    fn the_cross_site_cookies_category_is_a_global_control() {
        use mercury_protection::{Categories, Category, ProtectionLevel, Setting};

        let privacy = PrivacySettings::default();
        let mut protection = ProtectionSettings {
            level: ProtectionLevel::Custom,
            custom: Categories::all(Setting::Standard)
                .with(Category::CrossSiteCookies, Setting::Off),
            ..ProtectionSettings::default()
        };
        assert!(
            !net_policy_setup(&privacy, &protection).block_third_party_cookies,
            "the category off stops the blocking even with the checkbox on"
        );
        // The checkbox still decides when the category is on.
        protection.custom = Categories::all(Setting::Standard);
        assert!(net_policy_setup(&privacy, &protection).block_third_party_cookies);
        let mut privacy = privacy;
        privacy.block_third_party_cookies = false;
        assert!(!net_policy_setup(&privacy, &protection).block_third_party_cookies);
    }

    #[test]
    fn a_private_window_does_not_inherit_the_remote_debugging_server() {
        init_slint();
        let handle = SettingsHandle::start(None);
        handle.update(|settings| settings.developer.remote_debugging = true);
        crate::private::start(true);
        let private = with_privacy(RuntimeOptions::default(), &handle);
        crate::private::start(false);
        assert!(!private.remote_debugging);
        assert!(with_privacy(RuntimeOptions::default(), &handle).remote_debugging);
    }

    #[test]
    fn the_engine_options_carry_the_network_policy_from_the_settings() {
        init_slint();
        // A fresh profile: the owner's defaults, and the other options are left as they were.
        let handle = SettingsHandle::start(None);
        let options = with_privacy(RuntimeOptions::default(), &handle);
        assert_eq!(options.net_policy, NetPolicySetup::default());
        assert!(options.block_ads_and_trackers);

        handle.update(|settings| {
            settings.privacy.block_third_party_cookies = false;
            settings.protection.gpc = false;
        });
        let options = with_privacy(RuntimeOptions::default(), &handle);
        assert_eq!(
            options.net_policy,
            NetPolicySetup {
                block_third_party_cookies: false,
                global_privacy_control: false,
                ..NetPolicySetup::default()
            }
        );
    }
}
