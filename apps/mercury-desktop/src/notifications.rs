// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Web Notifications dispatcher for Mercury Browser.
//!
//! Receives sanitised [`PageNotification`] values queued by [`BrowserController`] from
//! `BrowserEvent::NotificationShown`, applies policy checks (private/automated suppression,
//! Do Not Disturb / user toggle, bounded per-origin rate limiting, tag-based replacement and
//! defensive text sanitisation), and forwards approved notifications to a [`NotificationBackend`].
//!
//! Normal interactive runs use [`PlatformBackend`] (macOS `NSUserNotificationCenter` via `objc2`
//! only when running inside an app bundle; Linux `notify-send` with safe fallback). Automated runs,
//! private windows and tests never touch the OS notification centre and use [`MemoryBackend`].

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use talaria_core::{BrowserController, PageNotification, TabId, sanitize_page_text};

/// Maximum characters kept for a notification title.
pub(crate) const MAX_TITLE_CHARS: usize = 256;
/// Maximum characters kept for a notification body.
pub(crate) const MAX_BODY_CHARS: usize = 1024;
/// Maximum characters kept for a notification tag or origin label.
pub(crate) const MAX_TAG_CHARS: usize = 256;

/// Default maximum notifications allowed per origin inside [`DEFAULT_RATE_WINDOW`].
pub(crate) const DEFAULT_MAX_PER_WINDOW: usize = 5;
/// Default sliding window for per-origin notification rate limiting.
pub(crate) const DEFAULT_RATE_WINDOW: Duration = Duration::from_secs(60);

const MAX_TRACKED_ORIGINS: usize = 256;
const MAX_TRACKED_TAGS: usize = 256;

/// Why a notification was not dispatched to the backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SuppressionReason {
    /// Automated runs (`--screenshot`, `--background`, etc.) never emit OS notifications.
    Automated,
    /// Private windows suppress notifications so browsing activity never leaks to the OS log.
    PrivateWindow,
    /// Do Not Disturb is active.
    DoNotDisturb,
    /// The user disabled web notifications globally.
    Disabled,
    /// Neither title nor body remained after sanitisation.
    EmptyContent,
    /// The origin exceeded its per-window notification quota.
    RateLimited,
}

/// What happened when delivering one page notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DeliveryOutcome {
    /// Shown as a new notification with `id`.
    Shown { id: String },
    /// Replaced an earlier notification sharing the same `(origin, tag)` under `id`.
    Replaced { id: String },
    /// Blocked by policy before reaching the backend.
    Suppressed(SuppressionReason),
    /// Approved by policy, but the platform backend could not deliver it (for example an
    /// unbundled macOS binary or missing `notify-send`).
    BackendUnavailable,
}

/// A policy-approved notification ready for a [`NotificationBackend`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DispatchedNotification {
    pub(crate) id: String,
    pub(crate) tab: TabId,
    pub(crate) notification: PageNotification,
    pub(crate) replaces_existing: bool,
}

/// Where approved notifications go.
pub(crate) trait NotificationBackend {
    /// Displays (or replaces, when `notification.replaces_existing` is true) a notification.
    /// Returns `true` if the backend accepted it.
    fn show(&mut self, notification: DispatchedNotification) -> bool;

    /// Dismisses a previously shown notification by identifier, when supported.
    #[allow(dead_code)]
    fn dismiss(&mut self, id: &str) {
        let _ = id;
    }
}

/// In-memory notification sink for tests, automated runs and private windows.
#[derive(Debug, Default)]
pub(crate) struct MemoryBackend {
    entries: Vec<DispatchedNotification>,
    total_dispatched: usize,
}

impl MemoryBackend {
    #[allow(dead_code)]
    pub(crate) fn entries(&self) -> &[DispatchedNotification] {
        &self.entries
    }

    #[allow(dead_code)]
    pub(crate) fn total_dispatched(&self) -> usize {
        self.total_dispatched
    }

    #[allow(dead_code)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[allow(dead_code)]
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.total_dispatched = 0;
    }
}

impl NotificationBackend for MemoryBackend {
    fn show(&mut self, notification: DispatchedNotification) -> bool {
        self.total_dispatched = self.total_dispatched.saturating_add(1);
        if notification.replaces_existing
            && let Some(existing) = self
                .entries
                .iter_mut()
                .find(|entry| entry.id == notification.id)
        {
            *existing = notification;
            return true;
        }
        self.entries.push(notification);
        true
    }

    fn dismiss(&mut self, id: &str) {
        self.entries.retain(|entry| entry.id != id);
    }
}

/// Native OS notification backend (macOS via `objc2`, Linux via `notify-send`, safe no-op
/// fallback elsewhere or when unbundled).
#[derive(Debug, Default)]
pub(crate) struct PlatformBackend;

impl NotificationBackend for PlatformBackend {
    fn show(&mut self, notification: DispatchedNotification) -> bool {
        platform::show(&notification)
    }
}

/// Runtime backend selector stored in the thread-local dispatcher.
enum ActiveBackend {
    Memory(MemoryBackend),
    Platform(PlatformBackend),
}

impl NotificationBackend for ActiveBackend {
    fn show(&mut self, notification: DispatchedNotification) -> bool {
        match self {
            Self::Memory(backend) => backend.show(notification),
            Self::Platform(backend) => backend.show(notification),
        }
    }

    fn dismiss(&mut self, id: &str) {
        match self {
            Self::Memory(backend) => backend.dismiss(id),
            Self::Platform(backend) => backend.dismiss(id),
        }
    }
}

#[derive(Clone, Debug)]
struct ActiveTag {
    id: String,
    last_used: Instant,
}

/// Policy enforcing suppression, Do Not Disturb, per-origin rate limits and tag replacement.
#[derive(Debug)]
pub(crate) struct NotificationPolicy {
    max_per_window: usize,
    window: Duration,
    do_not_disturb: bool,
    enabled: bool,
    next_id: u64,
    per_origin: HashMap<String, VecDeque<Instant>>,
    active_tags: HashMap<(String, String), ActiveTag>,
}

impl Default for NotificationPolicy {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_PER_WINDOW, DEFAULT_RATE_WINDOW)
    }
}

impl NotificationPolicy {
    pub(crate) fn new(max_per_window: usize, window: Duration) -> Self {
        Self {
            max_per_window,
            window,
            do_not_disturb: false,
            enabled: true,
            next_id: 1,
            per_origin: HashMap::new(),
            active_tags: HashMap::new(),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn set_do_not_disturb(&mut self, enabled: bool) {
        self.do_not_disturb = enabled;
    }

    #[allow(dead_code)]
    pub(crate) const fn is_do_not_disturb(&self) -> bool {
        self.do_not_disturb
    }

    #[allow(dead_code)]
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    #[allow(dead_code)]
    pub(crate) const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Evaluates policy for one notification at monotonic time `now`.
    pub(crate) fn evaluate(
        &mut self,
        tab: TabId,
        raw: &PageNotification,
        automated: bool,
        private: bool,
        now: Instant,
    ) -> Result<DispatchedNotification, SuppressionReason> {
        if automated {
            return Err(SuppressionReason::Automated);
        }
        if private {
            return Err(SuppressionReason::PrivateWindow);
        }
        if !self.enabled {
            return Err(SuppressionReason::Disabled);
        }
        if self.do_not_disturb {
            return Err(SuppressionReason::DoNotDisturb);
        }

        let notification = sanitize(raw);
        if notification.title.trim().is_empty() && notification.body.trim().is_empty() {
            return Err(SuppressionReason::EmptyContent);
        }

        let origin_key = notification.origin.clone();
        self.prune_origin_bucket(&origin_key, now);
        if self.max_per_window == 0
            || self
                .per_origin
                .get(&origin_key)
                .is_some_and(|timestamps| timestamps.len() >= self.max_per_window)
        {
            return Err(SuppressionReason::RateLimited);
        }

        self.record_origin_timestamp(&origin_key, now);
        let (id, replaces_existing) = self.resolve_identifier(&origin_key, &notification.tag, now);

        Ok(DispatchedNotification {
            id,
            tab,
            notification,
            replaces_existing,
        })
    }

    fn prune_origin_bucket(&mut self, origin: &str, now: Instant) {
        let Some(timestamps) = self.per_origin.get_mut(origin) else {
            return;
        };
        while let Some(&oldest) = timestamps.front() {
            if now.saturating_duration_since(oldest) >= self.window {
                timestamps.pop_front();
            } else {
                break;
            }
        }
        if timestamps.is_empty() {
            self.per_origin.remove(origin);
        }
    }

    fn record_origin_timestamp(&mut self, origin: &str, now: Instant) {
        if !self.per_origin.contains_key(origin) && self.per_origin.len() >= MAX_TRACKED_ORIGINS {
            self.per_origin.retain(|_, timestamps| {
                while let Some(&oldest) = timestamps.front() {
                    if now.saturating_duration_since(oldest) >= self.window {
                        timestamps.pop_front();
                    } else {
                        break;
                    }
                }
                !timestamps.is_empty()
            });
            if self.per_origin.len() >= MAX_TRACKED_ORIGINS
                && let Some(oldest_origin) = self
                    .per_origin
                    .iter()
                    .min_by_key(|(_, timestamps)| timestamps.back().copied())
                    .map(|(key, _)| key.clone())
            {
                self.per_origin.remove(&oldest_origin);
            }
        }
        self.per_origin
            .entry(origin.to_owned())
            .or_default()
            .push_back(now);
    }

    fn resolve_identifier(&mut self, origin: &str, tag: &str, now: Instant) -> (String, bool) {
        if tag.is_empty() {
            return (self.allocate_id(), false);
        }
        let key = (origin.to_owned(), tag.to_owned());
        if let Some(existing) = self.active_tags.get_mut(&key) {
            existing.last_used = now;
            return (existing.id.clone(), true);
        }
        if self.active_tags.len() >= MAX_TRACKED_TAGS
            && let Some(oldest_key) = self
                .active_tags
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
        {
            self.active_tags.remove(&oldest_key);
        }
        let id = self.allocate_id();
        self.active_tags.insert(
            key,
            ActiveTag {
                id: id.clone(),
                last_used: now,
            },
        );
        (id, false)
    }

    fn allocate_id(&mut self) -> String {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        format!("mercury-notification-{id}")
    }
}

/// Combines [`NotificationPolicy`] with a [`NotificationBackend`].
pub(crate) struct NotificationDispatcher<B: NotificationBackend> {
    policy: NotificationPolicy,
    backend: B,
}

impl<B: NotificationBackend> NotificationDispatcher<B> {
    pub(crate) fn new(policy: NotificationPolicy, backend: B) -> Self {
        Self { policy, backend }
    }

    #[allow(dead_code)]
    pub(crate) fn policy(&self) -> &NotificationPolicy {
        &self.policy
    }

    #[allow(dead_code)]
    pub(crate) fn policy_mut(&mut self) -> &mut NotificationPolicy {
        &mut self.policy
    }

    #[allow(dead_code)]
    pub(crate) fn backend(&self) -> &B {
        &self.backend
    }

    #[allow(dead_code)]
    pub(crate) fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub(crate) fn deliver(
        &mut self,
        tab: TabId,
        notification: &PageNotification,
        automated: bool,
        private: bool,
    ) -> DeliveryOutcome {
        self.deliver_at(tab, notification, automated, private, Instant::now())
    }

    pub(crate) fn deliver_at(
        &mut self,
        tab: TabId,
        notification: &PageNotification,
        automated: bool,
        private: bool,
        now: Instant,
    ) -> DeliveryOutcome {
        match self
            .policy
            .evaluate(tab, notification, automated, private, now)
        {
            Ok(dispatched) => {
                let id = dispatched.id.clone();
                let replaces = dispatched.replaces_existing;
                if self.backend.show(dispatched) {
                    if replaces {
                        DeliveryOutcome::Replaced { id }
                    } else {
                        DeliveryOutcome::Shown { id }
                    }
                } else {
                    DeliveryOutcome::BackendUnavailable
                }
            }
            Err(reason) => DeliveryOutcome::Suppressed(reason),
        }
    }
}

/// Strips control/direction characters and truncates every field to its character cap.
pub(crate) fn sanitize(notification: &PageNotification) -> PageNotification {
    PageNotification {
        title: sanitize_capped(&notification.title, false, MAX_TITLE_CHARS),
        body: sanitize_capped(&notification.body, true, MAX_BODY_CHARS),
        origin: sanitize_capped(&notification.origin, false, MAX_TAG_CHARS)
            .trim()
            .to_owned(),
        tag: sanitize_capped(&notification.tag, false, MAX_TAG_CHARS),
    }
}

fn sanitize_capped(text: &str, multiline: bool, max_chars: usize) -> String {
    let cleaned = sanitize_page_text(text, multiline, max_chars);
    if cleaned.chars().count() <= max_chars {
        return cleaned;
    }
    if max_chars == 0 {
        return String::new();
    }
    let mut truncated: String = cleaned.chars().take(max_chars - 1).collect();
    truncated.push('…');
    truncated
}

thread_local! {
    /// Launch flags recorded by [`install`]; defaults to automated (`true`, `false`) until
    /// `install` is called so uninitialised runs never touch the OS notification centre.
    static RUN_FLAGS: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((true, false)) };
    /// Process-wide UI-thread notification dispatcher. Defaults to [`MemoryBackend`] until
    /// [`install`] configures an interactive run, so tests and uninitialised runs never touch the
    /// OS notification centre.
    static DISPATCHER: RefCell<NotificationDispatcher<ActiveBackend>> = RefCell::new(
        NotificationDispatcher::new(
            NotificationPolicy::default(),
            ActiveBackend::Memory(MemoryBackend::default()),
        )
    );
}

/// Configures the UI-thread notification dispatcher for this launch. Automated and private runs
/// stay on [`MemoryBackend`]; normal interactive runs install [`PlatformBackend`].
pub(crate) fn install(automated: bool, private: bool) {
    RUN_FLAGS.with(|flags| flags.set((automated, private)));
    let backend = if automated || private {
        ActiveBackend::Memory(MemoryBackend::default())
    } else {
        ActiveBackend::Platform(PlatformBackend)
    };
    DISPATCHER.with(|slot| {
        *slot.borrow_mut() = NotificationDispatcher::new(NotificationPolicy::default(), backend);
    });
}

/// Drains queued notifications from `controller` using the `(automated, private)` flags passed to
/// [`install`]. Intended to be called once per engine pump.
#[allow(dead_code)]
pub(crate) fn pump(controller: &mut BrowserController) -> usize {
    let (automated, private) = RUN_FLAGS.with(std::cell::Cell::get);
    drain_and_deliver(controller, automated, private)
}

/// Enables or disables Do Not Disturb mode for web notifications.
#[allow(dead_code)]
pub(crate) fn set_do_not_disturb(enabled: bool) {
    DISPATCHER.with(|slot| {
        slot.borrow_mut().policy_mut().set_do_not_disturb(enabled);
    });
}

/// Enables or disables web notifications globally.
#[allow(dead_code)]
pub(crate) fn set_enabled(enabled: bool) {
    DISPATCHER.with(|slot| {
        slot.borrow_mut().policy_mut().set_enabled(enabled);
    });
}

/// Evaluates policy and delivers one notification through the installed dispatcher.
pub(crate) fn deliver(
    tab: TabId,
    notification: &PageNotification,
    automated: bool,
    private: bool,
) -> DeliveryOutcome {
    DISPATCHER.with(|slot| {
        slot.borrow_mut()
            .deliver(tab, notification, automated, private)
    })
}

/// Drains all queued web notifications from `controller` and delivers each through [`deliver`].
/// Returns how many notifications were shown or replaced.
pub(crate) fn drain_and_deliver(
    controller: &mut BrowserController,
    automated: bool,
    private: bool,
) -> usize {
    let notifications = controller.take_notifications();
    let mut delivered = 0;
    for (tab, notification) in notifications {
        if matches!(
            deliver(tab, &notification, automated, private),
            DeliveryOutcome::Shown { .. } | DeliveryOutcome::Replaced { .. }
        ) {
            delivered += 1;
        }
    }
    delivered
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{msg_send, sel};
    use objc2_foundation::NSString;

    use super::DispatchedNotification;

    /// Returns whether the process is running inside a macOS `.app` bundle with a non-empty
    /// `CFBundleIdentifier`. Avoids calling OS notification centres from unbundled binaries or
    /// unit tests, where macOS may reject the call or raise an Objective-C exception.
    pub(super) fn has_app_bundle() -> bool {
        let Some(bundle_class) = AnyClass::get(c"NSBundle") else {
            return false;
        };
        // SAFETY: `+mainBundle` takes no arguments and returns the process's main `NSBundle`.
        let bundle: Option<Retained<AnyObject>> = unsafe { msg_send![bundle_class, mainBundle] };
        let Some(bundle) = bundle else {
            return false;
        };
        // SAFETY: `-bundlePath` and `-bundleIdentifier` take no arguments and return optional `NSString`s.
        let bundle_path: Option<Retained<NSString>> = unsafe { msg_send![&*bundle, bundlePath] };
        let in_app_bundle = bundle_path.is_some_and(|path| path.to_string().ends_with(".app"));
        if !in_app_bundle {
            return false;
        }
        let identifier: Option<Retained<NSString>> =
            unsafe { msg_send![&*bundle, bundleIdentifier] };
        identifier.is_some_and(|id| !id.to_string().is_empty())
    }

    pub(super) fn show(notification: &DispatchedNotification) -> bool {
        if !has_app_bundle() {
            log::debug!("notifications: skipping native macOS delivery (no app bundle identifier)");
            return false;
        }
        let Some(center_class) = AnyClass::get(c"NSUserNotificationCenter") else {
            log::debug!("notifications: NSUserNotificationCenter is not available");
            return false;
        };
        let Some(notification_class) = AnyClass::get(c"NSUserNotification") else {
            log::debug!("notifications: NSUserNotification is not available");
            return false;
        };
        // SAFETY: `+defaultUserNotificationCenter` takes no arguments and returns an optional
        // `NSUserNotificationCenter`.
        let center: Option<Retained<AnyObject>> =
            unsafe { msg_send![center_class, defaultUserNotificationCenter] };
        let Some(center) = center else {
            log::debug!("notifications: defaultUserNotificationCenter returned nil");
            return false;
        };
        // SAFETY: `-respondsToSelector:` takes a selector and returns a BOOL.
        let responds: Bool =
            unsafe { msg_send![&*center, respondsToSelector: sel!(deliverNotification:)] };
        if !responds.as_bool() {
            log::debug!("notifications: center does not respond to deliverNotification:");
            return false;
        }
        // SAFETY: `+new` allocates and initialises an `NSUserNotification`.
        let item: Option<Retained<AnyObject>> = unsafe { msg_send![notification_class, new] };
        let Some(item) = item else {
            return false;
        };
        let title = NSString::from_str(&notification.notification.title);
        let id = NSString::from_str(&notification.id);
        // SAFETY: `NSUserNotification` accepts `NSString` for `title`, `subtitle`,
        // `informativeText` and `identifier`, and `deliverNotification:` takes an
        // `NSUserNotification`.
        unsafe {
            let () = msg_send![&*item, setTitle: &*title];
            if !notification.notification.origin.is_empty() {
                let subtitle = NSString::from_str(&notification.notification.origin);
                let () = msg_send![&*item, setSubtitle: &*subtitle];
            }
            if !notification.notification.body.is_empty() {
                let body = NSString::from_str(&notification.notification.body);
                let () = msg_send![&*item, setInformativeText: &*body];
            }
            let () = msg_send![&*item, setIdentifier: &*id];
            let () = msg_send![&*center, deliverNotification: &*item];
        }
        true
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::process::{Command, Stdio};

    use super::DispatchedNotification;

    pub(super) fn show(notification: &DispatchedNotification) -> bool {
        let summary = if notification.notification.origin.is_empty() {
            notification.notification.title.clone()
        } else if notification.notification.title.is_empty() {
            notification.notification.origin.clone()
        } else {
            format!(
                "{} — {}",
                notification.notification.title, notification.notification.origin
            )
        };
        let mut command = Command::new("notify-send");
        command
            .arg("--app-name=Mercury Browser")
            .arg("--")
            .arg(&summary);
        if !notification.notification.body.is_empty() {
            command.arg(&notification.notification.body);
        }
        match command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(_child) => true,
            Err(error) => {
                log::debug!("notifications: notify-send unavailable ({error})");
                false
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::DispatchedNotification;

    pub(super) fn show(notification: &DispatchedNotification) -> bool {
        log::debug!(
            "notifications: no native backend on this platform (tab {}, origin {})",
            notification.tab.value(),
            notification.notification.origin,
        );
        false
    }
}

#[cfg(test)]
mod tests {
    use talaria_core::BrowserEvent;

    use super::*;

    fn sample(origin: &str, title: &str, body: &str, tag: &str) -> PageNotification {
        PageNotification {
            title: title.to_owned(),
            body: body.to_owned(),
            origin: origin.to_owned(),
            tag: tag.to_owned(),
        }
    }

    fn dispatcher() -> NotificationDispatcher<MemoryBackend> {
        NotificationDispatcher::new(NotificationPolicy::default(), MemoryBackend::default())
    }

    #[test]
    fn delivers_normal_notification_to_backend() {
        let mut dispatcher = dispatcher();
        let now = Instant::now();
        let tab = TabId::new(3);
        let note = sample("https://mail.example", "New email", "From Alice", "");

        let outcome = dispatcher.deliver_at(tab, &note, false, false, now);
        assert!(matches!(outcome, DeliveryOutcome::Shown { .. }));
        assert_eq!(dispatcher.backend().len(), 1);
        assert_eq!(dispatcher.backend().entries()[0].tab, tab);
        assert_eq!(dispatcher.backend().entries()[0].notification, note);
        assert!(!dispatcher.backend().entries()[0].replaces_existing);
    }

    #[test]
    fn automated_and_private_runs_suppress_notifications() {
        let mut dispatcher = dispatcher();
        let now = Instant::now();
        let note = sample("https://chat.example", "Ping", "Hello", "");

        assert_eq!(
            dispatcher.deliver_at(TabId::new(1), &note, true, false, now),
            DeliveryOutcome::Suppressed(SuppressionReason::Automated)
        );
        assert_eq!(
            dispatcher.deliver_at(TabId::new(1), &note, false, true, now),
            DeliveryOutcome::Suppressed(SuppressionReason::PrivateWindow)
        );
        assert!(dispatcher.backend().is_empty());
    }

    #[test]
    fn do_not_disturb_and_disabled_toggle_suppress_notifications() {
        let mut dispatcher = dispatcher();
        let now = Instant::now();
        let note = sample("https://chat.example", "Ping", "Hello", "");

        dispatcher.policy_mut().set_do_not_disturb(true);
        assert!(dispatcher.policy().is_do_not_disturb());
        assert_eq!(
            dispatcher.deliver_at(TabId::new(1), &note, false, false, now),
            DeliveryOutcome::Suppressed(SuppressionReason::DoNotDisturb)
        );

        dispatcher.policy_mut().set_do_not_disturb(false);
        dispatcher.policy_mut().set_enabled(false);
        assert!(!dispatcher.policy().is_enabled());
        assert_eq!(
            dispatcher.deliver_at(TabId::new(1), &note, false, false, now),
            DeliveryOutcome::Suppressed(SuppressionReason::Disabled)
        );

        dispatcher.policy_mut().set_enabled(true);
        assert!(matches!(
            dispatcher.deliver_at(TabId::new(1), &note, false, false, now),
            DeliveryOutcome::Shown { .. }
        ));
    }

    #[test]
    fn per_origin_rate_limit_caps_within_window_and_recovers_after_window() {
        let mut dispatcher = NotificationDispatcher::new(
            NotificationPolicy::new(DEFAULT_MAX_PER_WINDOW, DEFAULT_RATE_WINDOW),
            MemoryBackend::default(),
        );
        let start = Instant::now();
        let note_a = sample("https://a.example", "Alert", "Body", "");
        let note_b = sample("https://b.example", "Alert", "Body", "");

        for i in 0..DEFAULT_MAX_PER_WINDOW {
            let outcome = dispatcher.deliver_at(
                TabId::new(1),
                &note_a,
                false,
                false,
                start + Duration::from_secs(i as u64),
            );
            assert!(matches!(outcome, DeliveryOutcome::Shown { .. }), "{i}");
        }
        // Sixth notification from the same origin within 60s is suppressed.
        assert_eq!(
            dispatcher.deliver_at(
                TabId::new(1),
                &note_a,
                false,
                false,
                start + Duration::from_secs(10),
            ),
            DeliveryOutcome::Suppressed(SuppressionReason::RateLimited)
        );
        // Another origin has its own independent quota.
        assert!(matches!(
            dispatcher.deliver_at(
                TabId::new(2),
                &note_b,
                false,
                false,
                start + Duration::from_secs(10),
            ),
            DeliveryOutcome::Shown { .. }
        ));
        // Once the first timestamp ages past the 60s window, origin A can notify again.
        assert!(matches!(
            dispatcher.deliver_at(
                TabId::new(1),
                &note_a,
                false,
                false,
                start + DEFAULT_RATE_WINDOW,
            ),
            DeliveryOutcome::Shown { .. }
        ));
    }

    #[test]
    fn tag_deduplication_replaces_same_origin_tag_and_isolates_other_origins() {
        let mut dispatcher = dispatcher();
        let now = Instant::now();

        let first = sample("https://chat.example", "1 unread", "Hi", "thread-9");
        let second = sample("https://chat.example", "2 unread", "Hi again", "thread-9");
        let other_origin = sample("https://other.example", "Other", "Body", "thread-9");

        let DeliveryOutcome::Shown { id: first_id } =
            dispatcher.deliver_at(TabId::new(1), &first, false, false, now)
        else {
            panic!("expected first notification to show");
        };
        let DeliveryOutcome::Replaced { id: second_id } = dispatcher.deliver_at(
            TabId::new(1),
            &second,
            false,
            false,
            now + Duration::from_secs(1),
        ) else {
            panic!("expected second notification with same tag to replace");
        };
        assert_eq!(first_id, second_id);

        let DeliveryOutcome::Shown { id: other_id } = dispatcher.deliver_at(
            TabId::new(2),
            &other_origin,
            false,
            false,
            now + Duration::from_secs(2),
        ) else {
            panic!("same tag on a different origin must not collide");
        };
        assert_ne!(first_id, other_id);

        // MemoryBackend holds 2 live entries (thread-9 on chat.example was replaced in place).
        assert_eq!(dispatcher.backend().len(), 2);
        assert_eq!(dispatcher.backend().total_dispatched(), 3);
        assert_eq!(
            dispatcher.backend().entries()[0].notification.title,
            "2 unread"
        );
        assert!(dispatcher.backend().entries()[0].replaces_existing);
        assert_eq!(
            dispatcher.backend().entries()[1].notification.origin,
            "https://other.example"
        );
    }

    #[test]
    fn sanitisation_strips_control_and_bidi_chars_and_truncates_safely() {
        let raw = PageNotification {
            title: format!("Hi\u{0000}\u{0007}\u{202E}\r\n{}", "x".repeat(400)),
            body: format!("Row1\r\nRow2\u{001B}[31m{}", "y".repeat(1500)),
            origin: "https://ex.test\u{0007}\n".to_owned(),
            tag: format!("t\u{0000}\r\n{}", "z".repeat(400)),
        };

        let cleaned = sanitize(&raw);
        assert_eq!(cleaned.title.chars().count(), MAX_TITLE_CHARS);
        assert!(cleaned.title.starts_with("Hi x"));
        assert!(cleaned.title.ends_with('…'));
        assert!(!cleaned.title.contains('\0'));
        assert!(!cleaned.title.contains('\u{0007}'));
        assert!(!cleaned.title.contains('\u{202E}'));
        assert!(!cleaned.title.contains('\n'));

        assert_eq!(cleaned.body.chars().count(), MAX_BODY_CHARS);
        assert!(cleaned.body.starts_with("Row1\nRow2[31my"));
        assert!(cleaned.body.ends_with('…'));
        assert!(!cleaned.body.contains('\u{001B}'));

        assert_eq!(cleaned.origin, "https://ex.test");
        assert_eq!(cleaned.tag.chars().count(), MAX_TAG_CHARS);
        assert!(!cleaned.tag.contains('\0'));
        assert!(!cleaned.tag.contains('\n'));
    }

    #[test]
    fn empty_notification_after_sanitisation_is_suppressed() {
        let mut dispatcher = dispatcher();
        let now = Instant::now();
        let empty = sample(
            "https://chat.example",
            "\u{0000}\u{202E}   ",
            "\u{0007}",
            "",
        );

        assert_eq!(
            dispatcher.deliver_at(TabId::new(1), &empty, false, false, now),
            DeliveryOutcome::Suppressed(SuppressionReason::EmptyContent)
        );
        assert!(dispatcher.backend().is_empty());
    }

    #[test]
    fn unavailable_backend_reports_backend_unavailable() {
        struct RefusingBackend;
        impl NotificationBackend for RefusingBackend {
            fn show(&mut self, _notification: DispatchedNotification) -> bool {
                false
            }
        }

        let mut dispatcher =
            NotificationDispatcher::new(NotificationPolicy::default(), RefusingBackend);
        let note = sample("https://chat.example", "Hello", "World", "");
        assert_eq!(
            dispatcher.deliver_at(TabId::new(1), &note, false, false, Instant::now()),
            DeliveryOutcome::BackendUnavailable
        );
    }

    #[test]
    fn drain_and_deliver_forwards_queued_controller_notifications() {
        // Install MemoryBackend via automated=true, then test delivery with automated=false.
        install(true, false);
        let mut controller = BrowserController::default();
        let tab = controller.active_tab_id();
        let note = sample("https://news.example", "Breaking", "Details", "n1");
        controller.handle_event(tab, BrowserEvent::NotificationShown(note));

        assert_eq!(drain_and_deliver(&mut controller, false, false), 1);
        // Drained once: a second drain delivers nothing.
        assert_eq!(drain_and_deliver(&mut controller, false, false), 0);

        // Automated or private flags suppress delivery cleanly.
        controller.handle_event(
            tab,
            BrowserEvent::NotificationShown(sample("https://news.example", "Second", "", "")),
        );
        assert_eq!(drain_and_deliver(&mut controller, true, false), 0);
        controller.handle_event(
            tab,
            BrowserEvent::NotificationShown(sample("https://news.example", "Third", "", "")),
        );
        assert_eq!(drain_and_deliver(&mut controller, false, true), 0);
    }

    #[test]
    fn platform_backend_never_panics_in_unbundled_test_process() {
        let mut backend = PlatformBackend;
        let dispatched = DispatchedNotification {
            id: "test-1".to_owned(),
            tab: TabId::new(1),
            notification: sample("https://example.test", "Test", "Body", ""),
            replaces_existing: false,
        };
        #[cfg(target_os = "macos")]
        {
            assert!(!platform::has_app_bundle());
            assert!(!backend.show(dispatched));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = backend.show(dispatched);
        }
    }
}
