// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The browser's copy of the per-site settings model (`mercury-site-settings`), and the
//! `PermissionDecisions` seam that lets the controller ask it instead of the session store.
//!
//! The model lives on the UI thread. Every change that must reach the profile database is
//! journaled by the model and sent to the profile data service in one batch; a batch that
//! could not be written is put back at the head of the journal.
//!
//! The page a decision is about is the tab's page origin. Servo 0.8 does not say which frame
//! asked for a permission, so a frame's request is remembered under the top-level page's
//! origin until the engine reports the frame's own origin (R14c B1).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use mercury_site_settings::{
    Axis, Lifetime, Origin, OriginPattern, Setting, SiteSettings, UnixMillis, Value,
};
use talaria_core::{PagePermission, PermissionDecision, PermissionDecisions};

// site-settings: the engine's protocol-handler requests.
pub(crate) mod protocol_handlers;

thread_local! {
    /// This run's model, for the parts of the window that read it (the settings section, the
    /// protocol-handler prompt).
    static HANDLE: RefCell<Option<Rc<SiteSettingsHandle>>> = const { RefCell::new(None) };
    /// The origin of the active tab's page, as the last engine pump saw it: the site the
    /// settings window and the site-information popover act on.
    static ACTIVE_ORIGIN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The active tab's page origin ("https://example.com"), if it has one.
pub(crate) fn active_origin() -> Option<String> {
    ACTIVE_ORIGIN.with(|origin| origin.borrow().clone())
}

/// This run's site settings, if they have been started.
pub(crate) fn handle() -> Option<Rc<SiteSettingsHandle>> {
    HANDLE.with(|current| current.borrow().clone())
}

/// Starts the model: reads the stored rows on the profile data service and applies them.
/// Call after `profile_data::start`; the controller then takes [`SiteSettingsHandle::decisions`].
/// The lists Mercury kept elsewhere until now (never-save origins, pop-ups, default zoom) are
/// imported once, on the loaded model.
pub(crate) fn start(settings: &mercury_settings::Settings) -> Rc<SiteSettingsHandle> {
    let handle = Rc::new_cyclic(|this| SiteSettingsHandle {
        this: this.clone(),
        model: RefCell::new(SiteSettings::new()),
        tabs: RefCell::new(std::collections::HashMap::new()),
        applied_tab: Cell::new(None),
        last_sweep: Cell::new(0),
    });
    HANDLE.with(|current| *current.borrow_mut() = Some(Rc::clone(&handle)));
    handle.load(LegacyLists {
        never_save: settings.passwords.never_save_origins.clone(),
        block_popups: settings.privacy.block_popups,
        default_zoom_percent: settings.appearance.default_zoom_percent,
    });
    handle
}

/// The lists Mercury kept elsewhere until this lane, imported once into the model.
#[derive(Clone, Debug, Default)]
pub(crate) struct LegacyLists {
    pub(crate) never_save: Vec<String>,
    pub(crate) block_popups: bool,
    pub(crate) default_zoom_percent: u16,
}

/// Milliseconds since the Unix epoch, by the system clock (the model never reads a clock).
pub(crate) fn now_ms() -> UnixMillis {
    crate::profile_data::now_ms()
}

/// One run's site settings.
#[derive(Debug)]
pub(crate) struct SiteSettingsHandle {
    this: Weak<SiteSettingsHandle>,
    model: RefCell<SiteSettings>,
    /// The origin each tab's current document was shown for, so a visit can end when the tab
    /// leaves it (`Lifetime::ThisVisit`).
    tabs: RefCell<std::collections::HashMap<talaria_core::TabId, Origin>>,
    /// The active tab whose site's rules were last applied, so a tab that becomes active
    /// (a restored one, say) gets them even when its site did not change.
    applied_tab: Cell<Option<talaria_core::TabId>>,
    /// When timed rules were last swept, so the check is not run on every pump.
    last_sweep: Cell<UnixMillis>,
}

impl SiteSettingsHandle {
    /// The model, for reading lists and defaults.
    pub(crate) fn settings(&self) -> std::cell::Ref<'_, SiteSettings> {
        self.model.borrow()
    }

    fn load(&self, legacy: LegacyLists) {
        let now = now_ms();
        let Some(data) = crate::profile_data::handle() else {
            self.import_legacy(&legacy);
            return;
        };
        let this = self.this.clone();
        data.load_site_settings(move |result| {
            let Some(handle) = this.upgrade() else {
                return;
            };
            match result {
                Ok(snapshot) => {
                    let (model, report) = SiteSettings::load(snapshot, now);
                    log::info!(
                        "site settings: {} loaded, {} expired, {} ignored",
                        report.loaded,
                        report.expired,
                        report.ignored
                    );
                    // Merge rather than replace: an answer given while the rows were being
                    // read is already journaled and must not be lost from memory.
                    handle.model.borrow_mut().merge_loaded(model);
                    // Rows that ended while the browser was not running are removed from the
                    // file; nothing else was changed by loading.
                    handle.send_changes();
                    handle.import_legacy(&legacy);
                }
                // A failed read changes nothing; the import runs on the next run.
                Err(error) => log::warn!("site settings could not be read: {error}"),
            }
        });
    }

    /// Changes the model and writes the change. Returns whether the model took it.
    pub(crate) fn edit(&self, change: impl FnOnce(&mut SiteSettings)) -> bool {
        {
            let mut model = self.model.borrow_mut();
            change(&mut model);
        }
        self.send_changes();
        true
    }

    /// Drains the model's journal to the profile data service (or puts it back if it cannot be
    /// written). Nothing is kept when the run has no profile.
    fn send_changes(&self) {
        let changes = self.model.borrow_mut().take_changes();
        if changes.is_empty() {
            return;
        }
        let Some(data) = crate::profile_data::handle() else {
            log::debug!("site settings: no profile database in this run; the change is not kept");
            return;
        };
        let this = self.this.clone();
        let to_restore = changes.clone();
        data.apply_site_setting_changes(changes, move |result| {
            if let Err(error) = result {
                log::warn!("site settings could not be saved: {error}");
                if let Some(handle) = this.upgrade() {
                    handle.model.borrow_mut().restore_changes(to_restore);
                }
            }
        });
    }

    /// The origin of `url`, if it has one a rule can be about.
    pub(crate) fn origin_of(&self, url: &str) -> Option<Origin> {
        url::Url::parse(url)
            .ok()
            .and_then(|url| Origin::from_url(&url))
    }

    /// The decisions store the controller asks (`BrowserController::set_permission_decisions`).
    pub(crate) fn decisions(self: &Rc<Self>) -> SitePermissionDecisions {
        SitePermissionDecisions {
            handle: Rc::clone(self),
        }
    }

    /// A document of `tab` started showing `url`: a visit to the origin it left has ended when
    /// no other tab still shows that origin (the lifetime ends with the site's *last* tab).
    /// Returns whether the tab's site changed.
    pub(crate) fn note_shown(&self, tab: talaria_core::TabId, url: &str) -> bool {
        let origin = self.origin_of(url);
        let left = {
            let mut tabs = self.tabs.borrow_mut();
            let left = tabs.get(&tab).cloned();
            match &origin {
                Some(origin) => {
                    tabs.insert(tab, origin.clone());
                }
                // A page without an origin (`about:blank`, a file) leaves the site: its visit
                // ends like any other departure.
                None => {
                    tabs.remove(&tab);
                }
            }
            left
        };
        let Some(left) = left else {
            return origin.is_some();
        };
        if origin.as_ref() == Some(&left) {
            return false;
        }
        self.end_visit_if_last(&left);
        true
    }

    /// Ends the visit to `origin` if no tab shows it any more; the last tab leaving is what
    /// ends a `ThisVisit` lifetime.
    fn end_visit_if_last(&self, origin: &Origin) {
        if self
            .tabs
            .borrow()
            .values()
            .any(|current| current == origin)
        {
            return;
        }
        let ended = self.model.borrow_mut().end_visit(origin);
        if ended > 0 {
            log::debug!("site settings: {ended} temporary rule(s) ended for {origin}");
        }
    }

    /// The value a site's rules give an axis, when a rule decides it (the built-in default is
    /// left to the browser's own settings).
    fn rule_value(&self, url: &str, axis: Axis) -> Option<Value> {
        let origin = self.origin_of(url)?;
        let resolved = self.model.borrow().resolve(Some(&origin), axis, now_ms());
        match resolved.source {
            mercury_site_settings::Source::Rule(_) => Some(resolved.value),
            mercury_site_settings::Source::Builtin => None,
        }
    }

    /// The zoom a site's rule asks for (`Zoom` axis), if it has one.
    pub(crate) fn zoom_for(&self, url: &str) -> Option<u16> {
        match self.rule_value(url, Axis::Zoom)? {
            Value::Zoom(percent) => Some(percent),
            _ => None,
        }
    }

    /// Whether a site's rule says its sound is blocked (`Sound` axis set to Block).
    pub(crate) fn mutes(&self, url: &str) -> bool {
        matches!(
            self.rule_value(url, Axis::Sound),
            Some(Value::Permission(Setting::Block))
        )
    }

    /// The autoplay policy a site's rule gives, if it has one.
    pub(crate) fn autoplay_for(&self, url: &str) -> Option<mercury_site_settings::AutoplayPolicy> {
        match self.rule_value(url, Axis::Autoplay)? {
            Value::Autoplay(policy) => Some(policy),
            _ => None,
        }
    }

    /// Imports the lists Mercury kept elsewhere once (the model's marker keeps it from
    /// running twice).
    pub(crate) fn import_legacy(&self, legacy: &LegacyLists) {
        let sources = mercury_site_settings::LegacySources {
            never_save_password_origins: &legacy.never_save,
            block_popups: legacy.block_popups,
            default_zoom_percent: legacy.default_zoom_percent,
        };
        let mut model = self.model.borrow_mut();
        let report = model.import_legacy(&sources, now_ms());
        if report.already_done {
            return;
        }
        log::info!(
            "site settings imported: {} saved site(s), {} skipped; pop-ups default {}, zoom default {}",
            report.never_save_imported,
            report.never_save_skipped,
            report.popups_default_written,
            report.zoom_default_written
        );
        drop(model);
        self.send_changes();
    }

    /// Applies the active page's zoom, sound and autoplay rules to the browser.
    fn apply_rules_to_active(&self, controller: &mut talaria_core::BrowserController, url: &str) {
        if let Some(zoom) = self.zoom_for(url)
            && controller.active_state().zoom_percent() != zoom
        {
            controller.set_active_zoom_percent(zoom);
        }
        // Block mutes the tab; anything else unmutes it if a rule muted it, so leaving a
        // blocked site does not leave the tab silent.
        let tab = controller.active_tab_id();
        controller.set_site_audio_muted(tab, self.mutes(url));
        if let Some(policy) = self.autoplay_for(url) {
            log::debug!(
                "site settings: autoplay on {url} is {policy:?}; the engine applies it once its \
                 autoplay patch lands"
            );
        }
    }

    /// The tab closed: a visit to its origin has ended, if it was the last tab there.
    pub(crate) fn forget_tab(&self, tab: talaria_core::TabId) {
        let Some(origin) = self.tabs.borrow_mut().remove(&tab) else {
            return;
        };
        self.end_visit_if_last(&origin);
    }

    /// Drops timed rules that have ended, at most once a minute (called on every engine pump).
    pub(crate) fn sweep_if_due(&self) {
        let now = now_ms();
        if now.saturating_sub(self.last_sweep.get()) < mercury_site_settings::HOUR_MS / 60 {
            return;
        }
        self.last_sweep.set(now);
        let removed = self.model.borrow_mut().sweep(now);
        if removed > 0 {
            log::debug!("site settings: {removed} expired rule(s) removed");
            self.send_changes();
        }
    }
}

/// Called on every engine pump: ends the visits of tabs that left their site, applies the
/// active page's rules when it changes, and drops expired ones.
pub(crate) fn upkeep(controller: &mut talaria_core::BrowserController) {
    let active_tab = controller.active_tab_id();
    // A restored tab's page does not exist yet: its initial URL is the only address it has.
    let initials = talaria_core::tab_initials(controller);
    let active_url = initials
        .get(&active_tab)
        .cloned()
        .unwrap_or_else(|| controller.active_state().url().to_owned());
    let origin = url::Url::parse(&active_url)
        .ok()
        .and_then(|url| Origin::from_url(&url))
        .map(|origin| origin.to_string());
    let origin_changed = ACTIVE_ORIGIN.with(|current| {
        let mut current = current.borrow_mut();
        if *current == origin {
            false
        } else {
            *current = origin;
            true
        }
    });
    // The Site settings section shows the active site: refill it when the tab changes.
    if origin_changed {
        crate::settings::active_site_changed();
    }
    let Some(handle) = handle() else {
        return;
    };
    let tabs: Vec<(talaria_core::TabId, String)> = controller
        .tabs()
        .map(|tab| {
            let url = initials
                .get(&tab.id())
                .cloned()
                .unwrap_or_else(|| tab.state().url().to_owned());
            (tab.id(), url)
        })
        .collect();
    let mut active_changed = false;
    for (tab_id, url) in tabs {
        let changed = handle.note_shown(tab_id, &url);
        active_changed |= changed && tab_id == active_tab;
    }
    // A tab that becomes active gets its site's rules even when its site did not change
    // (a restored tab is registered during the first pump, before it is shown).
    let newly_active = handle.applied_tab.get() != Some(active_tab);
    if active_changed || newly_active {
        handle.apply_rules_to_active(controller, &active_url);
        handle.applied_tab.set(Some(active_tab));
    }
    handle.sweep_if_due();
}

/// The user zoomed the active page: its site keeps that zoom (MD04).
pub(crate) fn record_active_zoom(controller: &talaria_core::BrowserController) {
    let Some(handle) = handle() else {
        return;
    };
    let state = controller.active_state();
    let Some(origin) = handle.origin_of(state.url()) else {
        return;
    };
    let percent = state.zoom_percent();
    let pattern = OriginPattern::for_origin(&origin);
    handle.edit(|model| {
        if let Err(error) = model.set(
            &pattern,
            Axis::Zoom,
            Value::Zoom(percent),
            Lifetime::Permanent,
            now_ms(),
        ) {
            log::debug!("site settings refused the zoom: {error}");
        }
    });
}

/// A tab closed: its visit to its origin has ended.
pub(crate) fn forget_tab(tab: talaria_core::TabId) {
    if let Some(handle) = handle() {
        handle.forget_tab(tab);
    }
}

/// The controller's decision store, backed by the model. It answers a permission request
/// from the site's rules (the user's default included) and remembers the answers the user
/// asked to keep.
#[derive(Debug, Clone)]
pub(crate) struct SitePermissionDecisions {
    handle: Rc<SiteSettingsHandle>,
}

impl PermissionDecisions for SitePermissionDecisions {
    fn decision(&self, origin: &str, permission: PagePermission) -> Option<PermissionDecision> {
        let axis = axis_for(permission)?;
        let origin = Origin::parse(origin).ok()?;
        match self
            .handle
            .model
            .borrow()
            .permission(Some(&origin), axis, now_ms())
        {
            Setting::Allow => Some(PermissionDecision::Allow),
            Setting::Block => Some(PermissionDecision::Block),
            Setting::Ask => None,
        }
    }

    /// The prompt's "Remember for this site": the answer lasts until the tab leaves the site
    /// (`Lifetime::ThisVisit`), so it is never written to the profile.
    fn remember(&mut self, origin: &str, permission: PagePermission, decision: PermissionDecision) {
        let Some(axis) = axis_for(permission) else {
            return;
        };
        let Ok(origin) = Origin::parse(origin) else {
            log::debug!("site settings: not an origin, not remembered: {origin}");
            return;
        };
        let value = match decision {
            PermissionDecision::Allow => Setting::Allow,
            PermissionDecision::Block => Setting::Block,
        };
        let pattern = OriginPattern::for_origin(&origin);
        self.handle.edit(|model| {
            if let Err(error) = model.set(
                &pattern,
                axis,
                Value::Permission(value),
                Lifetime::ThisVisit,
                now_ms(),
            ) {
                log::debug!("site settings refused a remembered answer: {error}");
            }
        });
    }

    fn forget(&mut self, origin: &str, permission: PagePermission) {
        let Some(axis) = axis_for(permission) else {
            return;
        };
        let Ok(origin) = Origin::parse(origin) else {
            return;
        };
        // The rule that decides the axis may be inherited from a broader pattern
        // (`site:example.com`, `*.example.com`, `*`), as the settings panel knows: remove
        // that rule, not an exact-origin one that does not exist, or the row stays.
        let deciding = self
            .handle
            .model
            .borrow()
            .effective_for_origin(&origin, now_ms())
            .into_iter()
            .find(|rule| rule.axis == axis && rule.qualifier.is_empty())
            .map(|rule| rule.pattern);
        let pattern = deciding.unwrap_or_else(|| OriginPattern::for_origin(&origin));
        self.handle.edit(|model| {
            model.remove(&pattern, axis, "");
        });
    }

    fn decisions_for(&self, origin: &str) -> Vec<(PagePermission, PermissionDecision)> {
        let Ok(origin) = Origin::parse(origin) else {
            return Vec::new();
        };
        let mut decisions = self
            .handle
            .model
            .borrow()
            .effective_for_origin(&origin, now_ms())
            .into_iter()
            .filter_map(|rule| {
                let permission = permission_for_axis(rule.axis)?;
                let decision = match rule.value {
                    Value::Permission(Setting::Allow) => PermissionDecision::Allow,
                    Value::Permission(Setting::Block) => PermissionDecision::Block,
                    _ => return None,
                };
                Some((permission, decision))
            })
            .collect::<Vec<_>>();
        decisions.sort_by_key(|(permission, _)| permission.description());
        decisions
    }
}

/// The axis a permission request is about, if the model has one.
pub(crate) fn axis_for(permission: PagePermission) -> Option<Axis> {
    Some(match permission {
        PagePermission::Geolocation => Axis::Location,
        PagePermission::Notifications => Axis::Notifications,
        PagePermission::Midi => Axis::Midi,
        PagePermission::Camera => Axis::Camera,
        PagePermission::Microphone => Axis::Microphone,
        PagePermission::Bluetooth => Axis::Bluetooth,
        PagePermission::PersistentStorage => Axis::PersistentStorage,
        PagePermission::ScreenWakeLock => Axis::ScreenWakeLock,
        PagePermission::Gamepad => Axis::Gamepad,
        PagePermission::BackgroundSync => Axis::BackgroundSync,
        PagePermission::ClipboardRead => Axis::ClipboardRead,
        // No axis: the model has nothing to decide for these.
        PagePermission::Push | PagePermission::Speaker | PagePermission::DeviceInfo => return None,
    })
}

/// The permission an axis's rule is shown as in the site-information popover, if any.
pub(crate) fn permission_for_axis(axis: Axis) -> Option<PagePermission> {
    Some(match axis {
        Axis::Camera => PagePermission::Camera,
        Axis::Microphone => PagePermission::Microphone,
        Axis::Location => PagePermission::Geolocation,
        Axis::Notifications => PagePermission::Notifications,
        Axis::ClipboardRead => PagePermission::ClipboardRead,
        Axis::Midi => PagePermission::Midi,
        Axis::Bluetooth => PagePermission::Bluetooth,
        Axis::Gamepad => PagePermission::Gamepad,
        Axis::BackgroundSync => PagePermission::BackgroundSync,
        Axis::ScreenWakeLock => PagePermission::ScreenWakeLock,
        Axis::PersistentStorage => PagePermission::PersistentStorage,
        _ => return None,
    })
}

#[cfg(test)]
mod tests;

/// The answer the permission prompt asks to keep for a chosen lifetime: 1 an hour, 2 a day,
/// 3 always. 0 (until the visit ends) goes through the controller's decision store instead
/// (`PermissionDecisions::remember`). Returns whether a lasting rule was stored: a permission
/// whose asking frame the engine cannot name is never stored for the top-level site (the
/// caller keeps it for the visit instead), and a paired camera/microphone request gets the
/// same rule for both kinds.
pub(crate) fn remember_permission(
    pending: &talaria_core::PendingPageRequest,
    accepted: bool,
    lifetime: i32,
) -> bool {
    let Some(handle) = handle() else {
        return false;
    };
    let talaria_core::PageRequestKind::Permission(permission) = pending.kind() else {
        return false;
    };
    let Some(axis) = axis_for(*permission) else {
        return false;
    };
    let Some(origin) = pending
        .origin()
        .key()
        .and_then(|key| Origin::parse(key).ok())
    else {
        return false;
    };
    let now = now_ms();
    let lifetime = match lifetime {
        1 => Lifetime::for_duration(now, mercury_site_settings::HOUR_MS),
        2 => Lifetime::for_duration(now, mercury_site_settings::DAY_MS),
        3 => Lifetime::Permanent,
        _ => return false,
    };
    // Servo 0.8.0 does not say which frame asked. Unless the engine gates the permission to
    // the top-level document (or documents same origin with it), a frame's answer must not
    // become a rule for the whole top-level site (R14c B1).
    if !permission.names_its_asker() {
        log::debug!(
            "site settings: {permission:?} can be asked by a frame the engine does not name; \
             the answer lasts for the visit only"
        );
        return false;
    }
    let mut axes = vec![axis];
    if let Some(paired) = pending.paired_permission().and_then(axis_for) {
        axes.push(paired);
    }
    let value = Value::Permission(if accepted {
        Setting::Allow
    } else {
        Setting::Block
    });
    let pattern = OriginPattern::for_origin(&origin);
    let stored = std::cell::Cell::new(false);
    handle.edit(|model| {
        for axis in axes {
            match model.set(&pattern, axis, value, lifetime, now) {
                Ok(()) => stored.set(true),
                Err(error) => log::debug!("site settings refused a remembered answer: {error}"),
            }
        }
    });
    stored.get()
}
