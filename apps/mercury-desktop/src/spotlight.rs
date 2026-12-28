// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Spotlight indexing and handoff bridge built over `mercury-spotlight-model`.
//!
//! Mercury indexes bookmarks, history, and open tabs into macOS Spotlight only when the user
//! opts in, and never during automated or private runs. Turning Spotlight off clears every item
//! Mercury indexed.
//!
//! On macOS, `MacSpotlightBackend` loads `CoreSpotlight.framework` lazily via `libc::dlopen` and
//! calls `CSSearchableIndex`, `CSSearchableItem`, and `CSSearchableItemAttributeSet` through
//! `objc2` with no extra Cargo dependencies and no Swift/Objective-C source files. If the
//! framework is unavailable, indexing gracefully no-ops.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use mercury_spotlight_model::{
    Item, Page, ProfileKey, Snapshot, diff, is_indexable, snapshot as model_snapshot,
};
use url::Url;

/// Optional prefix recognised when decoding a direct URL Spotlight identifier.
const DIRECT_URL_PREFIX: &str = "mercury-spotlight:";

/// System index operations used by [`SpotlightIndex`].
pub(crate) trait SpotlightBackend {
    /// Adds or replaces indexed items.
    fn upsert(&mut self, items: &[Item]);

    /// Deletes indexed items by their unique identifiers.
    fn remove_identifiers(&mut self, identifiers: &[String]);

    /// Clears indexed items. When `domain_identifiers` is non-empty, only those per-profile
    /// domains are deleted; otherwise all items of the application are cleared.
    fn clear(&mut self, domain_identifiers: &[String]);
}

/// In-memory Spotlight backend for tests, automated runs, private runs, and non-macOS platforms.
#[derive(Debug, Default)]
pub(crate) struct MemorySpotlightBackend {
    items: BTreeMap<String, Item>,
    upsert_calls: usize,
    remove_calls: usize,
    clear_calls: usize,
}

#[allow(dead_code)]
impl MemorySpotlightBackend {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn items(&self) -> &BTreeMap<String, Item> {
        &self.items
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn upsert_calls(&self) -> usize {
        self.upsert_calls
    }

    #[cfg(test)]
    pub(crate) fn remove_calls(&self) -> usize {
        self.remove_calls
    }

    #[cfg(test)]
    pub(crate) fn clear_calls(&self) -> usize {
        self.clear_calls
    }
}

impl SpotlightBackend for MemorySpotlightBackend {
    fn upsert(&mut self, items: &[Item]) {
        self.upsert_calls += 1;
        for item in items {
            self.items.insert(item.identifier.clone(), item.clone());
        }
    }

    fn remove_identifiers(&mut self, identifiers: &[String]) {
        self.remove_calls += 1;
        for identifier in identifiers {
            self.items.remove(identifier);
        }
    }

    fn clear(&mut self, domain_identifiers: &[String]) {
        self.clear_calls += 1;
        if domain_identifiers.is_empty() {
            self.items.clear();
            return;
        }
        self.items.retain(|_, item| {
            let item_domain = item_domain_identifier(item);
            !domain_identifiers.iter().any(|domain| {
                item_domain == *domain
                    || item_domain
                        .strip_prefix(domain.as_str())
                        .is_some_and(|rest| rest.starts_with('.'))
            })
        });
    }
}

/// macOS CoreSpotlight backend loaded dynamically with `libc::dlopen` and driven through `objc2`.
#[cfg(target_os = "macos")]
pub(crate) struct MacSpotlightBackend;

#[cfg(target_os = "macos")]
impl MacSpotlightBackend {
    pub(crate) fn new() -> Self {
        Self
    }

    fn load_framework() -> bool {
        static LOADED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *LOADED.get_or_init(|| {
            const FRAMEWORK_PATH: &std::ffi::CStr =
                c"/System/Library/Frameworks/CoreSpotlight.framework/CoreSpotlight";
            // SAFETY: `FRAMEWORK_PATH` is a NUL-terminated static C string; the loaded framework
            // remains resident for the lifetime of the process.
            let handle = unsafe { libc::dlopen(FRAMEWORK_PATH.as_ptr(), libc::RTLD_LAZY) };
            !handle.is_null()
        })
    }

    fn classes() -> Option<CoreSpotlightClasses> {
        use objc2::runtime::AnyClass;

        if !Self::load_framework() {
            log::debug!("spotlight: CoreSpotlight.framework could not be loaded");
            return None;
        }
        Some(CoreSpotlightClasses {
            index: AnyClass::get(c"CSSearchableIndex")?,
            item: AnyClass::get(c"CSSearchableItem")?,
            attribute_set: AnyClass::get(c"CSSearchableItemAttributeSet")?,
        })
    }

    fn default_index(
        classes: &CoreSpotlightClasses,
    ) -> Option<objc2::rc::Retained<objc2::runtime::AnyObject>> {
        use objc2::msg_send;
        use objc2::runtime::Bool;

        // SAFETY: `+isIndexingAvailable` returns `BOOL`.
        let available: Bool = unsafe { msg_send![classes.index, isIndexingAvailable] };
        if !available.as_bool() {
            log::debug!("spotlight: CoreSpotlight indexing is unavailable on this host");
            return None;
        }
        // SAFETY: `+defaultSearchableIndex` returns the shared `CSSearchableIndex`.
        unsafe { msg_send![classes.index, defaultSearchableIndex] }
    }

    fn build_searchable_item(
        classes: &CoreSpotlightClasses,
        item: &Item,
    ) -> Option<objc2::rc::Retained<objc2::runtime::AnyObject>> {
        use objc2::msg_send;
        use objc2::rc::{Allocated, Retained};
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2_foundation::{NSString, NSURL};

        let url_type_name = NSString::from_str("public.url");
        let attrs: Option<Retained<AnyObject>> = if let Some(uttype_class) =
            AnyClass::get(c"UTType")
        {
            // SAFETY: `+typeWithIdentifier:` returns a `UTType *` or nil.
            let uttype: Option<Retained<AnyObject>> =
                unsafe { msg_send![uttype_class, typeWithIdentifier: &*url_type_name] };
            if let Some(uttype) = uttype {
                // SAFETY: `+alloc` followed by `-initWithContentType:` consumes the allocation.
                let alloc: Allocated<AnyObject> =
                    unsafe { msg_send![classes.attribute_set, alloc] };
                unsafe { msg_send![alloc, initWithContentType: &*uttype] }
            } else {
                // SAFETY: fallback to `-initWithItemContentType:` with `NSString *`.
                let alloc: Allocated<AnyObject> =
                    unsafe { msg_send![classes.attribute_set, alloc] };
                unsafe { msg_send![alloc, initWithItemContentType: &*url_type_name] }
            }
        } else {
            // SAFETY: `+alloc` followed by `-initWithItemContentType:` consumes the allocation.
            let alloc: Allocated<AnyObject> = unsafe { msg_send![classes.attribute_set, alloc] };
            unsafe { msg_send![alloc, initWithItemContentType: &*url_type_name] }
        };
        let attrs = attrs?;

        let title = NSString::from_str(&item.title);
        let description = NSString::from_str(&item.description);
        let url_string = NSString::from_str(&item.url);
        // SAFETY: `title`, `contentDescription`, and `contentURL` are documented properties on
        // `CSSearchableItemAttributeSet`.
        unsafe {
            let _: () = msg_send![&*attrs, setTitle: &*title];
            let _: () = msg_send![&*attrs, setContentDescription: &*description];
            if let Some(ns_url) = NSURL::URLWithString(&url_string) {
                let _: () = msg_send![&*attrs, setContentURL: &*ns_url];
            }
        }

        let unique_id = NSString::from_str(&item.identifier);
        let domain_id = NSString::from_str(&item_domain_identifier(item));
        // SAFETY: `+alloc` followed by `-initWithUniqueIdentifier:domainIdentifier:attributeSet:`
        // consumes the allocation and returns an owned `CSSearchableItem` or nil.
        let alloc: Allocated<AnyObject> = unsafe { msg_send![classes.item, alloc] };
        unsafe {
            msg_send![
                alloc,
                initWithUniqueIdentifier: &*unique_id,
                domainIdentifier: &*domain_id,
                attributeSet: &*attrs
            ]
        }
    }
}

#[cfg(target_os = "macos")]
struct CoreSpotlightClasses {
    index: &'static objc2::runtime::AnyClass,
    item: &'static objc2::runtime::AnyClass,
    attribute_set: &'static objc2::runtime::AnyClass,
}

#[cfg(target_os = "macos")]
impl SpotlightBackend for MacSpotlightBackend {
    fn upsert(&mut self, items: &[Item]) {
        use block2::RcBlock;
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        use objc2_foundation::NSArray;

        if items.is_empty() {
            return;
        }
        let Some(classes) = Self::classes() else {
            return;
        };
        let Some(index) = Self::default_index(&classes) else {
            return;
        };
        let searchable: Vec<_> = items
            .iter()
            .filter_map(|item| Self::build_searchable_item(&classes, item))
            .collect();
        if searchable.is_empty() {
            return;
        }
        let array = NSArray::from_retained_slice(&searchable);
        let completion = RcBlock::new(|error: *mut AnyObject| {
            if !error.is_null() {
                log::warn!("spotlight: CoreSpotlight indexing reported an error");
            }
        });
        // SAFETY: `indexSearchableItems:completionHandler:` takes an `NSArray<CSSearchableItem *>`
        // and a completion block `void (^)(NSError *)`.
        let _: () = unsafe {
            msg_send![
                &*index,
                indexSearchableItems: &*array,
                completionHandler: &*completion
            ]
        };
    }

    fn remove_identifiers(&mut self, identifiers: &[String]) {
        use block2::RcBlock;
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        use objc2_foundation::{NSArray, NSString};

        if identifiers.is_empty() {
            return;
        }
        let Some(classes) = Self::classes() else {
            return;
        };
        let Some(index) = Self::default_index(&classes) else {
            return;
        };
        let ns_ids: Vec<_> = identifiers
            .iter()
            .map(|id| NSString::from_str(id))
            .collect();
        let array = NSArray::from_retained_slice(&ns_ids);
        let completion = RcBlock::new(|error: *mut AnyObject| {
            if !error.is_null() {
                log::warn!("spotlight: CoreSpotlight identifier removal reported an error");
            }
        });
        // SAFETY: `deleteSearchableItemsWithIdentifiers:completionHandler:` takes
        // `NSArray<NSString *>` and a completion block.
        let _: () = unsafe {
            msg_send![
                &*index,
                deleteSearchableItemsWithIdentifiers: &*array,
                completionHandler: &*completion
            ]
        };
    }

    fn clear(&mut self, domain_identifiers: &[String]) {
        use block2::RcBlock;
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        use objc2_foundation::{NSArray, NSString};

        let Some(classes) = Self::classes() else {
            return;
        };
        let Some(index) = Self::default_index(&classes) else {
            return;
        };
        let completion = RcBlock::new(|error: *mut AnyObject| {
            if !error.is_null() {
                log::warn!("spotlight: CoreSpotlight clear reported an error");
            }
        });
        if domain_identifiers.is_empty() {
            // SAFETY: `deleteAllSearchableItemsWithCompletionHandler:` takes a completion block.
            let _: () = unsafe {
                msg_send![
                    &*index,
                    deleteAllSearchableItemsWithCompletionHandler: &*completion
                ]
            };
        } else {
            let ns_domains: Vec<_> = domain_identifiers
                .iter()
                .map(|domain| NSString::from_str(domain))
                .collect();
            let array = NSArray::from_retained_slice(&ns_domains);
            // SAFETY: `deleteSearchableItemsWithDomainIdentifiers:completionHandler:` takes
            // `NSArray<NSString *>` and a completion block.
            let _: () = unsafe {
                msg_send![
                    &*index,
                    deleteSearchableItemsWithDomainIdentifiers: &*array,
                    completionHandler: &*completion
                ]
            };
        }
    }
}

/// Manages Spotlight delta synchronization, privacy suppression, and identifier-to-URL resolution.
pub(crate) struct SpotlightIndex {
    enabled: bool,
    suppressed: bool,
    last_snapshot: Snapshot,
    indexed_domains: BTreeSet<String>,
    backend: Box<dyn SpotlightBackend>,
}

#[allow(dead_code)]
impl SpotlightIndex {
    /// Creates a new Spotlight coordinator with the given backend.
    pub(crate) fn new(
        enabled: bool,
        automated: bool,
        private: bool,
        backend: Box<dyn SpotlightBackend>,
    ) -> Self {
        Self {
            enabled,
            suppressed: automated || private,
            last_snapshot: Snapshot::default(),
            indexed_domains: BTreeSet::new(),
            backend,
        }
    }

    /// Whether Spotlight indexing is active (enabled and not suppressed by private/automated mode).
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled && !self.suppressed
    }

    /// Turns Spotlight indexing on or off. Turning it off clears indexed items immediately.
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            let domains: Vec<String> = self.indexed_domains.iter().cloned().collect();
            if !self.suppressed {
                self.backend.clear(&domains);
            }
            self.last_snapshot = Snapshot::default();
            self.indexed_domains.clear();
        }
    }

    /// Computes the minimal delta from the previous indexed snapshot and applies it to the backend.
    /// Does nothing when Spotlight is disabled or suppressed (automated/private runs).
    pub(crate) fn sync_snapshot(&mut self, snapshot: &Snapshot) {
        if self.suppressed || !self.enabled {
            return;
        }
        let changes = diff(&self.last_snapshot, snapshot);
        if changes.is_empty() {
            return;
        }
        if !changes.remove.is_empty() {
            self.backend.remove_identifiers(&changes.remove);
        }
        if !changes.upsert.is_empty() {
            self.backend.upsert(&changes.upsert);
        }
        for item in snapshot.items() {
            self.indexed_domains.insert(item_domain_identifier(item));
        }
        self.last_snapshot = snapshot.clone();
    }

    /// Resolves a Spotlight item identifier back to a safe `http(s)` URL.
    pub(crate) fn url_from_identifier(&self, identifier: &str) -> Option<String> {
        let trimmed = identifier.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return None;
        }
        if let Some(item) = self.last_snapshot.find(trimmed) {
            return sanitize_http_url(&item.url);
        }
        let candidate = trimmed.strip_prefix(DIRECT_URL_PREFIX).unwrap_or(trimmed);
        sanitize_http_url(candidate)
    }

    /// The snapshot currently indexed.
    pub(crate) fn last_snapshot(&self) -> &Snapshot {
        &self.last_snapshot
    }
}

impl Default for SpotlightIndex {
    fn default() -> Self {
        Self::new(false, true, false, Box::new(MemorySpotlightBackend::new()))
    }
}

thread_local! {
    static STATE: RefCell<SpotlightIndex> = RefCell::new(SpotlightIndex::default());
}

/// Initializes the thread-local Spotlight bridge.
///
/// Interactive non-private macOS runs use `MacSpotlightBackend`; automated, private, and Linux
/// runs use `MemorySpotlightBackend` and suppress indexing when `automated || private`.
#[allow(dead_code)]
pub(crate) fn install(enabled: bool, automated: bool, private: bool) {
    let backend: Box<dyn SpotlightBackend> = {
        #[cfg(target_os = "macos")]
        if !automated && !private {
            Box::new(MacSpotlightBackend::new())
        } else {
            Box::new(MemorySpotlightBackend::new())
        }
        #[cfg(not(target_os = "macos"))]
        {
            Box::new(MemorySpotlightBackend::new())
        }
    };
    STATE.with(|state| {
        *state.borrow_mut() = SpotlightIndex::new(enabled, automated, private, backend);
    });
}

/// Whether Spotlight indexing is currently active.
#[allow(dead_code)]
pub(crate) fn is_enabled() -> bool {
    STATE.with(|state| state.borrow().is_enabled())
}

/// Enables or disables Spotlight indexing, clearing indexed items when disabled.
#[allow(dead_code)]
pub(crate) fn set_enabled(enabled: bool) {
    STATE.with(|state| state.borrow_mut().set_enabled(enabled));
}

/// Applies a snapshot delta to the Spotlight index (suppressed when disabled, private, or
/// automated).
#[allow(dead_code)]
pub(crate) fn sync_snapshot(snapshot: &Snapshot) {
    STATE.with(|state| state.borrow_mut().sync_snapshot(snapshot));
}

/// Resolves a Spotlight item click identifier back to a validated `http` or `https` URL suitable
/// for `openurl`.
#[allow(dead_code)]
pub(crate) fn url_from_spotlight_identifier(identifier: &str) -> Option<String> {
    STATE.with(|state| state.borrow().url_from_identifier(identifier))
}

/// Builds a bounded `mercury_spotlight_model::Snapshot` from bookmarks, history, and open tabs.
///
/// Bookmarks take priority; open tabs and history follow within `MAX_ITEMS` and
/// `MAX_HISTORY_ITEMS`, deduplicated by URL and filtered through `is_indexable`.
#[allow(dead_code)]
pub(crate) fn build_snapshot(
    profile: &ProfileKey,
    bookmarks: &[Page<'_>],
    history: &[Page<'_>],
    open_tabs: &[Page<'_>],
) -> Snapshot {
    let mut non_bookmark_pages = Vec::with_capacity(open_tabs.len() + history.len());
    non_bookmark_pages.extend_from_slice(open_tabs);
    non_bookmark_pages.extend_from_slice(history);
    model_snapshot(profile, bookmarks, &non_bookmark_pages)
}

/// Registers `application:continueUserActivity:restorationHandler:` on winit's macOS application
/// delegate so clicking a Spotlight result opens the page through `openurl`.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
pub(crate) fn install_handoff_delegate() {
    use std::ffi::CStr;
    use std::panic::AssertUnwindSafe;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool, Imp, Sel};
    use objc2::{msg_send, sel};
    use objc2_foundation::NSString;

    use crate::macos_app_delegate::add_delegate_method;

    #[cfg(target_arch = "aarch64")]
    const CONTINUE_ACTIVITY_TYPES: &CStr = c"B@:@@@";
    #[cfg(not(target_arch = "aarch64"))]
    const CONTINUE_ACTIVITY_TYPES: &CStr = c"c@:@@@";

    type ContinueActivityFn = unsafe extern "C-unwind" fn(
        *mut AnyObject,
        Sel,
        *mut AnyObject,
        *mut AnyObject,
        *mut AnyObject,
    ) -> Bool;

    unsafe extern "C-unwind" fn continue_user_activity(
        _this: *mut AnyObject,
        _cmd: Sel,
        _application: *mut AnyObject,
        activity: *mut AnyObject,
        _restoration_handler: *mut AnyObject,
    ) -> Bool {
        let handled = std::panic::catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: AppKit passes the `NSUserActivity` being continued.
            let Some(activity) = (unsafe { activity.as_ref() }) else {
                return false;
            };
            // SAFETY: `activityType` returns an `NSString *`.
            let activity_type: Option<Retained<NSString>> =
                unsafe { msg_send![activity, activityType] };
            let Some(activity_type) = activity_type else {
                return false;
            };
            if activity_type.to_string() != "com.apple.corespotlightitem" {
                return false;
            }
            // SAFETY: `userInfo` returns an `NSDictionary *` or nil.
            let user_info: Option<Retained<AnyObject>> = unsafe { msg_send![activity, userInfo] };
            let Some(user_info) = user_info else {
                return false;
            };
            let key = NSString::from_str("kCSSearchableItemActivityIdentifier");
            // SAFETY: `objectForKey:` returns an `id` (`AnyObject *`) or nil.
            let value: Option<Retained<AnyObject>> =
                unsafe { msg_send![&*user_info, objectForKey: &*key] };
            let Some(identifier) = value
                .as_deref()
                .and_then(AnyObject::downcast_ref::<NSString>)
            else {
                return false;
            };
            let Some(url) = url_from_spotlight_identifier(&identifier.to_string()) else {
                return false;
            };
            crate::openurl::deliver_accepted(vec![url], "Spotlight");
            true
        }))
        .unwrap_or(false);
        Bool::new(handled)
    }

    // SAFETY: `continue_user_activity` matches `CONTINUE_ACTIVITY_TYPES`, reads no delegate
    // instance state, and catches panics before returning to AppKit.
    let imp = unsafe { std::mem::transmute::<ContinueActivityFn, Imp>(continue_user_activity) };
    if let Err(error) = add_delegate_method(
        sel!(application:continueUserActivity:restorationHandler:),
        imp,
        CONTINUE_ACTIVITY_TYPES,
    ) {
        log::warn!(
            "spotlight: could not add application:continueUserActivity:restorationHandler:: {error:?}"
        );
    }
}

/// Spotlight Handoff is macOS-only; on other platforms this is a no-op.
#[cfg(not(target_os = "macos"))]
#[allow(dead_code)]
pub(crate) fn install_handoff_delegate() {}

/// Derives the per-profile CoreSpotlight domain identifier (`bookmarks.<key>` or `history.<key>`)
/// from an item's `<profile_key>.<stable_id>` identifier.
fn item_domain_identifier(item: &Item) -> String {
    match item.identifier.split_once('.') {
        Some((profile_key, _)) if !profile_key.is_empty() => {
            format!("{}.{profile_key}", item.domain.identifier())
        }
        _ => item.domain.identifier().to_owned(),
    }
}

/// Accepts only safe `http` / `https` URLs with a host and no embedded credentials.
fn sanitize_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !is_indexable(trimmed) {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if parsed.host_str().is_none() || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    Some(parsed.into())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use mercury_spotlight_model::profile_key;

    use super::*;

    /// Shared handle around `MemorySpotlightBackend` so tests can inspect backend mutations.
    #[derive(Clone, Default)]
    struct SharedMemoryBackend(Rc<RefCell<MemorySpotlightBackend>>);

    impl SpotlightBackend for SharedMemoryBackend {
        fn upsert(&mut self, items: &[Item]) {
            self.0.borrow_mut().upsert(items);
        }

        fn remove_identifiers(&mut self, identifiers: &[String]) {
            self.0.borrow_mut().remove_identifiers(identifiers);
        }

        fn clear(&mut self, domain_identifiers: &[String]) {
            self.0.borrow_mut().clear(domain_identifiers);
        }
    }

    fn test_profile() -> ProfileKey {
        profile_key("/tmp/mercury-spotlight-desktop-test")
    }

    #[test]
    fn snapshot_indexing_applies_minimal_deltas_and_resolves_identifiers() {
        let backend = SharedMemoryBackend::default();
        let mut index = SpotlightIndex::new(true, false, false, Box::new(backend.clone()));
        assert!(index.is_enabled());

        let profile = test_profile();
        let first = build_snapshot(
            &profile,
            &[Page::with_title("https://docs.example/rust", "Rust Docs")],
            &[Page::with_title("https://news.example/", "News")],
            &[
                Page::with_title("https://tab.example/open", "Open Tab"),
                Page::with_title("mercury://settings", "Settings"),
            ],
        );
        index.sync_snapshot(&first);

        assert_eq!(backend.0.borrow().len(), 3);
        assert_eq!(backend.0.borrow().upsert_calls(), 1);
        assert_eq!(backend.0.borrow().remove_calls(), 0);

        // Syncing the identical snapshot again performs no backend writes.
        index.sync_snapshot(&first);
        assert_eq!(backend.0.borrow().upsert_calls(), 1);

        // Every indexed identifier resolves back to its safe https URL.
        let bookmark_id = &first.items()[0].identifier;
        assert_eq!(
            index.url_from_identifier(bookmark_id),
            Some("https://docs.example/rust".to_owned())
        );

        // Updating removes deleted items and upserts changed/new ones.
        let second = build_snapshot(
            &profile,
            &[Page::with_title(
                "https://docs.example/rust",
                "Rust Docs v2",
            )],
            &[],
            &[],
        );
        index.sync_snapshot(&second);
        assert_eq!(backend.0.borrow().len(), 1);
        assert_eq!(backend.0.borrow().remove_calls(), 1);
        assert_eq!(backend.0.borrow().upsert_calls(), 2);
        assert_eq!(
            backend
                .0
                .borrow()
                .items()
                .get(bookmark_id)
                .map(|item| item.title.as_str()),
            Some("Rust Docs v2")
        );
    }

    #[test]
    fn disabling_spotlight_clears_indexed_items_and_stops_syncing() {
        let backend = SharedMemoryBackend::default();
        let mut index = SpotlightIndex::new(true, false, false, Box::new(backend.clone()));
        let profile = test_profile();
        let snap = build_snapshot(
            &profile,
            &[Page::with_title("https://example.com/a", "A")],
            &[Page::with_title("https://example.com/b", "B")],
            &[],
        );
        index.sync_snapshot(&snap);
        assert_eq!(backend.0.borrow().len(), 2);

        index.set_enabled(false);
        assert!(!index.is_enabled());
        assert!(backend.0.borrow().is_empty());
        assert_eq!(backend.0.borrow().clear_calls(), 1);
        assert!(index.last_snapshot().is_empty());

        // Subsequent syncs while disabled do not write anything.
        index.sync_snapshot(&snap);
        assert!(backend.0.borrow().is_empty());
        assert_eq!(index.url_from_identifier(&snap.items()[0].identifier), None);
    }

    #[test]
    fn automated_and_private_runs_suppress_all_indexing() {
        let profile = test_profile();
        let snap = build_snapshot(
            &profile,
            &[Page::with_title("https://example.com/private", "Private")],
            &[],
            &[],
        );

        for (automated, private) in [(true, false), (false, true), (true, true)] {
            let backend = SharedMemoryBackend::default();
            let mut index =
                SpotlightIndex::new(true, automated, private, Box::new(backend.clone()));
            assert!(!index.is_enabled());
            index.sync_snapshot(&snap);
            assert!(backend.0.borrow().is_empty());
            assert_eq!(backend.0.borrow().upsert_calls(), 0);

            // Even toggling enabled stays suppressed in automated/private runs.
            index.set_enabled(true);
            assert!(!index.is_enabled());
            index.sync_snapshot(&snap);
            assert!(backend.0.borrow().is_empty());
        }
    }

    #[test]
    fn identifier_decoding_accepts_http_and_https_and_rejects_unsafe_schemes() {
        install(true, true, false);

        assert_eq!(
            url_from_spotlight_identifier("https://example.com/page?q=1"),
            Some("https://example.com/page?q=1".to_owned())
        );
        assert_eq!(
            url_from_spotlight_identifier("http://localhost:8080/test"),
            Some("http://localhost:8080/test".to_owned())
        );
        assert_eq!(
            url_from_spotlight_identifier("mercury-spotlight:https://example.org/docs"),
            Some("https://example.org/docs".to_owned())
        );

        for rejected in [
            "",
            "   ",
            "unknown-opaque-id",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<h1>hi</h1>",
            "blob:https://example.com/1234",
            "about:blank",
            "mercury://settings",
            "ftp://example.com/file.txt",
            "mailto:user@example.com",
            "https://user:secret@example.com/",
            "mercury-spotlight:javascript:alert(1)",
            "mercury-spotlight:file:///etc/hosts",
            "https://example.com/bad\nline",
        ] {
            assert_eq!(
                url_from_spotlight_identifier(rejected),
                None,
                "must reject {rejected:?}"
            );
        }
    }

    #[test]
    fn thread_local_state_functions_round_trip() {
        // Automated run uses MemorySpotlightBackend and suppresses indexing.
        install(true, true, false);
        assert!(!is_enabled());
        let profile = test_profile();
        let snap = build_snapshot(
            &profile,
            &[Page::with_title("https://example.com/x", "X")],
            &[],
            &[],
        );
        sync_snapshot(&snap);
        assert_eq!(
            url_from_spotlight_identifier(&snap.items()[0].identifier),
            None
        );

        // Install a non-suppressed in-memory index directly into STATE for round-trip testing
        // without touching the real macOS Spotlight daemon.
        let backend = SharedMemoryBackend::default();
        STATE.with(|slot| {
            *slot.borrow_mut() = SpotlightIndex::new(true, false, false, Box::new(backend.clone()));
        });
        assert!(is_enabled());
        sync_snapshot(&snap);
        assert_eq!(backend.0.borrow().len(), 1);
        assert_eq!(
            url_from_spotlight_identifier(&snap.items()[0].identifier),
            Some("https://example.com/x".to_owned())
        );
        set_enabled(false);
        assert!(!is_enabled());
        assert!(backend.0.borrow().is_empty());
    }
}
