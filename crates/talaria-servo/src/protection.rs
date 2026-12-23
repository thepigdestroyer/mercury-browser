// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The protections model in the engine's hands (protections-ui, R13 W2-2): the per-site table the
//! content blocker consults, the per-tab counters and the weekly tally it fills, the
//! local-network check, and the screen geometry a page reads.
//!
//! One [`ProtectionsHandle`] is shared by the runtime, every tab's content blocker and the
//! desktop's shield panel. All of it lives on the UI thread (the engine's delegates run there),
//! so a `RefCell` is enough and a change made by the panel is seen by the next request.
//!
//! The desktop owns the canonical copies of the settings and the exception list (it also saves
//! them); it pushes them here with [`ProtectionsHandle::set_settings`] and
//! [`ProtectionsHandle::set_exceptions`] whenever they change, and reads back what the engine
//! counted with [`ProtectionsHandle::tab_counters`] and [`ProtectionsHandle::take_tally_deltas`].

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use mercury_protection::{
    AddressSpace, BlockEvent, Category, CompatList, Effective, ExceptionList, Geometry,
    LnaDecision, Point, ProtectionSettings, ResourceKind, Setting, Site, Size, TabCounters, TabKey,
    TabProtection, TallyDelta, WeekView, WeeklyTally, classify_host, lna_decision, round_geometry,
    space_of_url,
};
use talaria_core::TabId;
use url::Url;

use crate::screen::ScreenMetrics;

/// Why the protections blocked a request; the category it is counted under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockReason {
    /// The ad and tracker rules matched (cryptominers are in the same lists).
    Ads,
    /// A public page reached this machine or the local network.
    LocalNetwork,
}

impl BlockReason {
    /// The category the block is counted under.
    pub(crate) fn category(self) -> Category {
        match self {
            BlockReason::Ads => Category::AdsAndTrackers,
            BlockReason::LocalNetwork => Category::LocalNetwork,
        }
    }
}

/// What the protections say about one request, before the ad engine is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Skip the ad engine: protections are off for the site, or the compatibility list allows it.
    Allow,
    /// Run the ad engine (a `$removeparam` rewrite still applies). A blocking match is refused
    /// and counted under ads and trackers only when `may_block` is true; otherwise it is let on.
    Check { may_block: bool },
    /// Refuse it now, counted under this reason.
    Block(BlockReason),
}

/// Reads the clock for the tally. Milliseconds since the Unix epoch.
type Clock = Rc<dyn Fn() -> i64>;

/// The shared protections state.
#[derive(Default)]
struct State {
    settings: RefCell<ProtectionSettings>,
    exceptions: RefCell<ExceptionList>,
    compat: RefCell<CompatList>,
    counters: RefCell<TabProtection>,
    tally: RefCell<WeeklyTally>,
    clock: RefCell<Option<Clock>>,
}

impl State {
    fn now_ms(&self) -> i64 {
        match self.clock.borrow().as_ref() {
            Some(clock) => clock(),
            None => system_now_ms(),
        }
    }
}

/// The address space of the frame that started a request, from the host of its origin when the
/// engine names one. An opaque origin (a sandboxed frame, a `data:` document) has no origin of
/// its own to vouch for, so it gets no more reach than the public internet - being inside a
/// local page must not lend it the local page's reach; the top-level site only says whether
/// anything is known at all. `None` (an engine-internal load with no site) is left unjudged as
/// before.
fn initiator_space(initiator_origin: Option<&str>, site: Option<&Site>) -> Option<AddressSpace> {
    match initiator_origin {
        Some(origin) => {
            let space = Url::parse(origin)
                .ok()
                .and_then(|url| url.host().map(|host| classify_host(&host).space()));
            Some(space.unwrap_or(AddressSpace::Public))
        }
        None => site.map(|_| AddressSpace::Public),
    }
}

/// Milliseconds since the Unix epoch, the clock every model method takes.
fn system_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// The protections state, shared by the runtime, the blocker and the desktop. Cloning is cheap;
/// every clone sees the same state.
#[derive(Clone, Default)]
pub struct ProtectionsHandle {
    state: Rc<State>,
}

impl ProtectionsHandle {
    /// A handle with the default settings and nothing counted.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the global settings (and the custom table). The panel and the settings window
    /// are the source of this value; the blocker sees it at the next request.
    pub fn set_settings(&self, settings: ProtectionSettings) {
        *self.state.settings.borrow_mut() = settings;
    }

    /// The global settings as last set.
    pub fn settings(&self) -> ProtectionSettings {
        self.state.settings.borrow().clone()
    }

    /// Replaces the per-site exceptions. The desktop keeps the canonical list and pushes it here
    /// after every change.
    pub fn set_exceptions(&self, exceptions: ExceptionList) {
        *self.state.exceptions.borrow_mut() = exceptions;
    }

    /// The per-site exceptions as last set.
    pub fn exceptions(&self) -> ExceptionList {
        self.state.exceptions.borrow().clone()
    }

    /// Replaces the web-compatibility list.
    pub fn set_compat(&self, compat: CompatList) {
        *self.state.compat.borrow_mut() = compat;
    }

    /// What applies to `site`: the global level (or the site's own), the site's overrides, and
    /// shields down. `None` is a page with no site.
    pub fn effective_for_site(&self, site: Option<&Site>) -> Effective {
        let settings = self.state.settings.borrow();
        let exceptions = self.state.exceptions.borrow();
        settings.resolve(&exceptions, site)
    }

    /// The Fingerprinting setting that applies to `site` (what the geometry rounding uses).
    pub fn fingerprinting_for(&self, site: Option<&Site>) -> Setting {
        self.effective_for_site(site)
            .setting(Category::Fingerprinting)
    }

    /// Counts what was blocked on one tab's page, if it has any.
    pub fn tab_counters(&self, tab: TabId) -> Option<TabCounters> {
        self.state
            .counters
            .borrow()
            .counters(TabKey(tab.value()))
            .cloned()
    }

    /// How many requests were blocked on one tab's page.
    pub fn blocked_on(&self, tab: TabId) -> u64 {
        self.tab_counters(tab).map_or(0, |counters| counters.total)
    }

    /// A new document loaded in the tab's main frame: its counts start again.
    pub fn document_changed(&self, tab: TabId) {
        self.state
            .counters
            .borrow_mut()
            .document_changed(TabKey(tab.value()));
    }

    /// The tab was closed: its counts are dropped.
    pub fn tab_closed(&self, tab: TabId) {
        self.state.counters.borrow_mut().close(TabKey(tab.value()));
    }

    /// The week the panel shows at `now_ms` (seven days ending today).
    pub fn week(&self, now_ms: i64) -> WeekView {
        self.state.tally.borrow().week(now_ms)
    }

    /// Adds what the profile held to the tally: the blocks counted before the profile's copy
    /// arrived are kept, not replaced.
    pub fn merge_tally(&self, tally: WeeklyTally) {
        self.state.tally.borrow_mut().merge(&tally);
    }

    /// Empties the tally, including changes not yet written (the "reset protections" action).
    pub fn clear_tally(&self) {
        self.state.tally.borrow_mut().clear();
    }

    /// Puts tally changes a failed write must not lose back for the next flush.
    pub fn requeue_tally_deltas(&self, deltas: Vec<TallyDelta>) {
        self.state.tally.borrow_mut().requeue(deltas);
    }

    /// The tally changes since the last call, for the store.
    pub fn take_tally_deltas(&self) -> Vec<TallyDelta> {
        self.state.tally.borrow_mut().take_dirty()
    }

    /// Drops every tab's blocked counts (the "reset protections" action).
    pub fn clear_counters(&self) {
        self.state.counters.borrow_mut().clear();
    }

    /// The current time the tally counts by (the system's, or a test's).
    pub fn now_ms(&self) -> i64 {
        self.state.now_ms()
    }

    /// Uses `clock` instead of the system time (tests).
    #[cfg(test)]
    pub(crate) fn set_clock(&self, clock: impl Fn() -> i64 + 'static) {
        *self.state.clock.borrow_mut() = Some(Rc::new(clock));
    }

    /// What to do with one request, before the ad engine is asked. `top_level_site` is the
    /// engine's key of the page the request belongs to (as `WebResourceRequest` carries it);
    /// `initiator_origin` is the ASCII serialisation of the origin of the frame that started the
    /// request (`None` for an opaque origin); `third_party` is the network thread's verdict when
    /// it has one.
    pub(crate) fn decide(
        &self,
        url: &str,
        top_level_site: Option<&str>,
        initiator_origin: Option<&str>,
        third_party: Option<bool>,
        is_for_main_frame: bool,
    ) -> Decision {
        let site = top_level_site.and_then(Site::from_key);
        let effective = self.effective_for_site(site.as_ref());
        if effective.shields_down {
            return Decision::Allow;
        }
        // LNA: a page in a public space reaching this machine or the local network. Only for
        // requests a page starts (a frame or a resource), never for the top-level navigation
        // the user asked for.
        if !is_for_main_frame
            && let Some(reason) =
                self.local_network_block(&effective, url, site.as_ref(), initiator_origin)
        {
            return Decision::Block(reason);
        }
        if self.compat_allows(site.as_ref(), url) {
            return Decision::Allow;
        }
        Decision::Check {
            may_block: effective.blocks_ads_for(third_party.unwrap_or(true)),
        }
    }

    /// The local-network answer for a request a page starts, if it must be refused. The target
    /// and the initiator are classified by their *names*; a public name that resolves to a
    /// loopback address gets through until the resolver check (R14c).
    fn local_network_block(
        &self,
        effective: &Effective,
        url: &str,
        site: Option<&Site>,
        initiator_origin: Option<&str>,
    ) -> Option<BlockReason> {
        let initiator = initiator_space(initiator_origin, site)?;
        let target_url = Url::parse(url).ok()?;
        let target = space_of_url(&target_url)?;
        let decision = lna_decision(
            initiator,
            target,
            effective.active(Category::LocalNetwork),
            effective.lna,
        );
        match decision {
            LnaDecision::Allow => None,
            // `Ask` has no sheet in this lane; the request is refused as with `Block`.
            LnaDecision::Block | LnaDecision::Ask => {
                log::info!(
                    "blocked a local-network request from {} to {}",
                    initiator_origin
                        .map(str::to_owned)
                        .or_else(|| site.map(ToString::to_string))
                        .unwrap_or_else(|| "(unknown)".to_owned()),
                    target_url.host_str().unwrap_or("(no host)")
                );
                Some(BlockReason::LocalNetwork)
            }
        }
    }

    /// Whether the compatibility list lets this request through (ads and trackers rules only;
    /// the list is empty until one ships).
    fn compat_allows(&self, site: Option<&Site>, url: &str) -> bool {
        let Some(site) = site else {
            return false;
        };
        let Ok(parsed) = Url::parse(url) else {
            return false;
        };
        let Some(host) = parsed.host_str() else {
            return false;
        };
        self.state.compat.borrow().allows(
            &self.state.settings.borrow(),
            site,
            host,
            Category::AdsAndTrackers,
        )
    }

    /// Counts one block: the tab's page counters and the week's tally.
    pub(crate) fn count(
        &self,
        tab: Option<TabId>,
        reason: BlockReason,
        host: &str,
        kind: ResourceKind,
    ) {
        let category = reason.category();
        if let Some(tab) = tab {
            self.state.counters.borrow_mut().record(&BlockEvent {
                tab: TabKey(tab.value()),
                category,
                host: host.to_owned(),
                kind,
            });
        }
        self.state
            .tally
            .borrow_mut()
            .record(self.state.now_ms(), category, 1);
    }
}

/// The screen geometry a page reads, rounded by `setting` (MH49): the screen, the available area
/// and the window at `Off` are the real values.
pub(crate) fn rounded_screen_metrics(metrics: ScreenMetrics, setting: Setting) -> ScreenMetrics {
    let geometry = Geometry {
        screen: Size {
            width: metrics.screen_size.0,
            height: metrics.screen_size.1,
        },
        available_origin: Point {
            x: metrics.available_origin.0,
            y: metrics.available_origin.1,
        },
        available: Size {
            width: metrics.available_size.0,
            height: metrics.available_size.1,
        },
        window_origin: Point {
            x: metrics.window_origin.0,
            y: metrics.window_origin.1,
        },
        window: Size {
            width: metrics.window_size.0,
            height: metrics.window_size.1,
        },
    };
    let rounded = round_geometry(geometry, setting);
    ScreenMetrics {
        screen_size: (rounded.screen.width, rounded.screen.height),
        available_origin: (rounded.available_origin.x, rounded.available_origin.y),
        available_size: (rounded.available.width, rounded.available.height),
        window_origin: (rounded.window_origin.x, rounded.window_origin.y),
        window_size: (rounded.window.width, rounded.window.height),
    }
}

#[cfg(test)]
mod tests {
    use mercury_protection::{LnaPolicy, Overrides, ProtectionLevel, SiteException};

    use super::*;

    const SITE: &str = "example.com";

    fn handle_with(settings: ProtectionSettings) -> ProtectionsHandle {
        let handle = ProtectionsHandle::new();
        handle.set_settings(settings);
        handle
    }

    fn exception(site: &str, change: impl FnOnce(&mut SiteException)) -> SiteException {
        let mut exception = SiteException {
            site: Site::from_key(site).expect("a site"),
            shields_down: false,
            level: None,
            overrides: Overrides::default(),
            updated_at_ms: 0,
        };
        change(&mut exception);
        exception
    }

    fn push(handle: &ProtectionsHandle, exception: SiteException) {
        let mut list = handle.exceptions();
        list.set(exception).expect("room");
        handle.set_exceptions(list);
    }

    fn decide(handle: &ProtectionsHandle, url: &str, site: &str, third_party: bool) -> Decision {
        handle.decide(url, Some(site), None, Some(third_party), false)
    }

    /// A request a frame at `initiator` started in a page whose top-level site is `site`.
    fn decide_from(
        handle: &ProtectionsHandle,
        url: &str,
        site: &str,
        initiator: &str,
        third_party: bool,
    ) -> Decision {
        handle.decide(url, Some(site), Some(initiator), Some(third_party), false)
    }

    #[test]
    fn standard_blocks_third_party_requests_and_not_first_party_ones() {
        let handle = ProtectionsHandle::new();
        assert_eq!(
            decide(&handle, "https://ads.example/a.js", SITE, true),
            Decision::Check { may_block: true }
        );
        // The engine still runs (a rewrite may apply), but a match is let on.
        assert_eq!(
            decide(&handle, "https://example.com/a.js", SITE, false),
            Decision::Check { may_block: false }
        );
    }

    #[test]
    fn strict_checks_first_party_requests_too() {
        let handle = handle_with(ProtectionSettings {
            level: ProtectionLevel::Strict,
            ..ProtectionSettings::default()
        });
        assert_eq!(
            decide(&handle, "https://example.com/a.js", SITE, false),
            Decision::Check { may_block: true }
        );
    }

    #[test]
    fn shields_down_allows_everything_and_the_ads_category_off_allows_ads() {
        let handle = ProtectionsHandle::new();
        push(&handle, exception(SITE, |e| e.shields_down = true));
        assert_eq!(
            decide(&handle, "https://ads.example/a.js", SITE, true),
            Decision::Allow
        );

        let handle = ProtectionsHandle::new();
        push(
            &handle,
            exception(SITE, |e| {
                e.overrides
                    .set(Category::AdsAndTrackers, Some(Setting::Off));
            }),
        );
        // The engine still runs (a rewrite may apply), but a match is let on.
        assert_eq!(
            decide(&handle, "https://ads.example/a.js", SITE, true),
            Decision::Check { may_block: false }
        );
    }

    #[test]
    fn a_public_page_may_not_reach_this_computer_or_the_local_network() {
        let handle = ProtectionsHandle::new();
        for url in [
            "http://127.0.0.1:8080/x.js",
            "http://192.168.1.2/x.png",
            "http://printer.local/x.css",
            "http://[::1]/x",
        ] {
            assert_eq!(
                decide(&handle, url, SITE, false),
                Decision::Block(BlockReason::LocalNetwork),
                "{url}"
            );
        }
        // A public target is not a local-network request.
        assert_eq!(
            decide(&handle, "https://cdn.example/x.js", SITE, false),
            Decision::Check { may_block: false }
        );
    }

    #[test]
    fn a_local_page_may_reach_itself_and_the_others_may_not_reach_it() {
        let handle = ProtectionsHandle::new();
        assert_eq!(
            decide_from(
                &handle,
                "http://127.0.0.1/x",
                "127.0.0.1",
                "http://127.0.0.1",
                false
            ),
            Decision::Check { may_block: false }
        );
        // This computer may reach the local network (a less private space)...
        assert_eq!(
            decide_from(
                &handle,
                "http://192.168.1.5/x",
                "127.0.0.1",
                "http://127.0.0.1",
                false
            ),
            Decision::Check { may_block: false }
        );
        // ...but the local network may not reach this computer.
        assert_eq!(
            decide_from(
                &handle,
                "http://127.0.0.1/x",
                "192.168.1.5",
                "http://192.168.1.5",
                false
            ),
            Decision::Block(BlockReason::LocalNetwork)
        );
        assert_eq!(
            decide_from(
                &handle,
                "http://192.168.1.5/x",
                "printer.local",
                "http://printer.local",
                false
            ),
            Decision::Check { may_block: false }
        );
    }

    #[test]
    fn a_public_frame_inside_a_local_page_cannot_reach_the_local_network() {
        let handle = ProtectionsHandle::new();
        // The top-level page is on localhost, but the frame that makes the request is public:
        // the frame's origin is what LNA judges, not the page it is embedded in.
        for target in [
            "http://127.0.0.1:8080/x.js",
            "http://192.168.1.2/x.png",
            "http://printer.local/x.css",
            "http://[::1]/x",
        ] {
            assert_eq!(
                decide_from(&handle, target, "localhost", "https://ads.example", false),
                Decision::Block(BlockReason::LocalNetwork),
                "{target}"
            );
        }
        // A public target from the same frame is not a local-network request.
        assert_eq!(
            decide_from(
                &handle,
                "https://cdn.example/x.js",
                "localhost",
                "https://ads.example",
                false
            ),
            Decision::Check { may_block: false }
        );
    }

    #[test]
    fn a_local_frame_inside_a_public_page_may_reach_this_computer() {
        let handle = ProtectionsHandle::new();
        // The reverse of the old rule: a frame really served by this machine is local content,
        // whatever page embeds it, so it may reach this machine.
        assert_eq!(
            decide_from(
                &handle,
                "http://127.0.0.1/x",
                "example.com",
                "http://127.0.0.1:3000",
                false
            ),
            Decision::Check { may_block: false }
        );
        // Loading that frame from the public page is still refused: the page starts it.
        assert_eq!(
            decide_from(
                &handle,
                "http://127.0.0.1/frame.html",
                "example.com",
                "https://example.com",
                false
            ),
            Decision::Block(BlockReason::LocalNetwork)
        );
    }

    #[test]
    fn an_opaque_initiator_gets_no_local_reach() {
        let handle = ProtectionsHandle::new();
        // A sandboxed frame (an opaque origin) inside a local page: nothing about it vouches
        // for local content, so it is judged as public.
        assert_eq!(
            handle.decide(
                "http://127.0.0.1/x",
                Some("localhost"),
                None,
                Some(false),
                false
            ),
            Decision::Block(BlockReason::LocalNetwork)
        );
        // Nothing known at all is left unjudged, as before.
        assert_eq!(
            handle.decide("http://127.0.0.1/x", None, None, Some(false), false),
            Decision::Check { may_block: false }
        );
    }

    #[test]
    fn the_local_network_grant_allows_the_page() {
        let handle = ProtectionsHandle::new();
        push(
            &handle,
            exception(SITE, |e| {
                e.overrides.set(Category::LocalNetwork, Some(Setting::Off));
            }),
        );
        assert_eq!(
            decide(&handle, "http://127.0.0.1/x.js", SITE, false),
            Decision::Check { may_block: false }
        );
    }

    #[test]
    fn the_main_frame_navigation_is_never_a_local_network_request() {
        let handle = ProtectionsHandle::new();
        assert_eq!(
            handle.decide(
                "http://127.0.0.1:3000/",
                Some(SITE),
                None,
                Some(false),
                true
            ),
            Decision::Check { may_block: false }
        );
    }

    #[test]
    fn a_page_with_no_known_site_is_judged_by_the_global_table_only() {
        let handle = ProtectionsHandle::new();
        assert_eq!(
            handle.decide("https://ads.example/a.js", None, None, Some(true), false),
            Decision::Check { may_block: true }
        );
        // LNA is not judged (no initiator is known).
        assert_eq!(
            handle.decide("http://127.0.0.1/a.js", None, None, Some(false), false),
            Decision::Check { may_block: false }
        );
    }

    #[test]
    fn a_compatibility_rule_allows_its_host() {
        let handle = ProtectionsHandle::new();
        let list = CompatList::from_json(
            r#"{"version": 1, "rules": [
                {"top_site": "example.com", "request_host": "ads.example",
                 "category": "ads_and_trackers", "tier": "baseline"}
            ]}"#,
        )
        .expect("a list");
        handle.set_compat(list);
        assert_eq!(
            decide(&handle, "https://ads.example/a.js", SITE, true),
            Decision::Allow
        );
        assert_eq!(
            decide(&handle, "https://other.example/a.js", SITE, true),
            Decision::Check { may_block: true }
        );
        // The convenience tier is off by default, but this rule is baseline; another site is not covered.
        assert_eq!(
            decide(&handle, "https://ads.example/a.js", "other.com", true),
            Decision::Check { may_block: true }
        );
    }

    #[test]
    fn a_block_is_counted_on_its_tab_and_in_the_week() {
        let handle = ProtectionsHandle::new();
        handle.set_clock(|| 0);
        let tab = TabId::new(7);

        handle.count(
            Some(tab),
            BlockReason::Ads,
            "ads.example",
            ResourceKind::Script,
        );
        handle.count(
            Some(tab),
            BlockReason::LocalNetwork,
            "127.0.0.1",
            ResourceKind::Image,
        );

        let counters = handle.tab_counters(tab).expect("counted");
        assert_eq!(counters.total, 2);
        assert_eq!(counters.by_category[Category::AdsAndTrackers.index()], 1);
        assert_eq!(counters.by_category[Category::LocalNetwork.index()], 1);
        let hosts: Vec<(String, u64)> = counters
            .hosts()
            .map(|h| (h.host.to_owned(), h.count))
            .collect();
        assert_eq!(
            hosts,
            [("ads.example".to_owned(), 1), ("127.0.0.1".to_owned(), 1)]
        );
        let week = handle.week(0);
        assert_eq!(week.total, 2);

        let deltas = handle.take_tally_deltas();
        assert_eq!(deltas.len(), 2);
        assert!(handle.take_tally_deltas().is_empty());
        assert_eq!(handle.blocked_on(tab), 2);

        // A new document starts the counts again; the week keeps them.
        handle.document_changed(tab);
        assert_eq!(handle.blocked_on(tab), 0);
        assert_eq!(handle.week(0).total, 2);

        handle.tab_closed(tab);
        assert!(handle.tab_counters(tab).is_none());
    }

    #[test]
    fn the_tally_keeps_the_day_it_counted() {
        let handle = ProtectionsHandle::new();
        const DAY: i64 = 86_400_000;
        let now = 3 * DAY + 1;
        handle.set_clock(move || now);
        handle.count(None, BlockReason::Ads, "ads.example", ResourceKind::Other);

        let deltas = handle.take_tally_deltas();
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].day, 3);
        assert_eq!(deltas[0].category, Category::AdsAndTrackers);
        assert_eq!(deltas[0].delta, 1);
    }

    #[test]
    fn a_stored_tally_arriving_late_keeps_the_blocks_already_counted() {
        let handle = ProtectionsHandle::new();
        handle.set_clock(|| 0);
        handle.count(None, BlockReason::Ads, "ads.example", ResourceKind::Other);
        handle.merge_tally(WeeklyTally::from_rows([(0, Category::AdsAndTrackers, 4)]));
        assert_eq!(handle.week(0).total, 5);

        // A failed write is kept for the next flush.
        let deltas = handle.take_tally_deltas();
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].delta, 1);
        handle.requeue_tally_deltas(deltas);
        assert_eq!(handle.take_tally_deltas().len(), 1);

        // A reset drops the week and the unflushed changes.
        handle.clear_tally();
        assert_eq!(handle.week(0).total, 0);
        assert!(handle.take_tally_deltas().is_empty());
    }

    fn metrics() -> ScreenMetrics {
        ScreenMetrics {
            screen_size: (3024, 1964),
            available_origin: (0, 74),
            available_size: (3024, 1780),
            window_origin: (100, 200),
            window_size: (2560, 1600),
        }
    }

    #[test]
    fn the_geometry_is_rounded_by_the_setting() {
        let real = metrics();
        assert_eq!(rounded_screen_metrics(real, Setting::Off), real);

        let standard = rounded_screen_metrics(real, Setting::Standard);
        assert_eq!(standard.screen_size, (3000, 1900));
        assert_eq!(standard.available_origin, (0, 0));
        assert_eq!(standard.available_size, (3000, 1900));
        assert_eq!(standard.window_origin, (0, 0));
        assert_eq!(standard.window_size, (2400, 1600));

        let strict = rounded_screen_metrics(real, Setting::Strict);
        assert!(strict.screen_size.0 <= 3024 && strict.screen_size.1 <= 1964);
        assert!(
            mercury_protection::COMMON_SCREEN_SIZES
                .iter()
                .any(|size| (size.width, size.height) == strict.screen_size)
        );
    }

    #[test]
    fn the_lna_policy_ask_still_refuses_without_a_prompt() {
        let handle = handle_with(ProtectionSettings {
            lna: LnaPolicy::Ask,
            ..ProtectionSettings::default()
        });
        assert_eq!(
            decide(&handle, "http://127.0.0.1/x", SITE, false),
            Decision::Block(BlockReason::LocalNetwork)
        );
    }
}
