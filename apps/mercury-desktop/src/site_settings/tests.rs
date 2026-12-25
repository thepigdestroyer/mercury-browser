// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The seam between the controller and the site-settings model, without a window or a profile.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mercury_site_settings::{Axis, Lifetime, OriginPattern, Setting, SiteSettings, Value};
use talaria_core::{PagePermission, PermissionDecision, PermissionDecisions};

use super::{SitePermissionDecisions, SiteSettingsHandle, axis_for, permission_for_axis};

/// A handle with an empty model and no profile data service behind it.
fn handle() -> Rc<SiteSettingsHandle> {
    Rc::new_cyclic(|this| SiteSettingsHandle {
        this: this.clone(),
        model: RefCell::new(SiteSettings::new()),
        tabs: RefCell::default(),
        applied_tab: Cell::new(None),
        last_sweep: Cell::new(0),
    })
}

fn decisions(handle: &Rc<SiteSettingsHandle>) -> SitePermissionDecisions {
    handle.decisions()
}

/// Makes `handle` the run's site settings for the thread (the prompt and remember paths read
/// it from there).
fn install(handle: &Rc<SiteSettingsHandle>) {
    super::HANDLE.with(|current| *current.borrow_mut() = Some(Rc::clone(handle)));
}

/// A pending permission request for `url`, through a real controller.
fn pending_permission(
    controller: &mut talaria_core::BrowserController,
    url: &str,
    id: u64,
    permission: PagePermission,
) {
    use std::time::Duration;

    use talaria_core::{BrowserEvent, PageRequest, PageRequestId, PageRequestKind};

    let tab = controller.active_tab_id();
    controller.handle_event(
        tab,
        BrowserEvent::AddressChanged {
            url: url.to_owned(),
        },
    );
    controller.handle_event(
        tab,
        BrowserEvent::PageRequested(PageRequest {
            id: PageRequestId::new(id),
            url: url.to_owned(),
            kind: PageRequestKind::Permission(permission),
            received_at: Duration::ZERO,
        }),
    );
}

fn set(handle: &SiteSettingsHandle, pattern: &str, axis: Axis, value: Value) {
    let pattern = OriginPattern::parse(pattern).expect("a pattern");
    handle.edit(|model| {
        model
            .set(&pattern, axis, value, Lifetime::Permanent, super::now_ms())
            .expect("a valid rule")
    });
}

#[test]
fn an_ask_rule_asks_and_allow_and_block_answer() {
    let handle = handle();
    let decisions = decisions(&handle);
    let origin = "https://example.com";

    assert_eq!(decisions.decision(origin, PagePermission::Camera), None);
    set(
        &handle,
        "site:example.com",
        Axis::Camera,
        Value::Permission(Setting::Allow),
    );
    assert_eq!(
        decisions.decision(origin, PagePermission::Camera),
        Some(PermissionDecision::Allow)
    );
    set(
        &handle,
        "site:example.com",
        Axis::Camera,
        Value::Permission(Setting::Block),
    );
    assert_eq!(
        decisions.decision(origin, PagePermission::Camera),
        Some(PermissionDecision::Block)
    );
}

#[test]
fn remember_writes_a_this_visit_rule_and_forget_removes_it() {
    let handle = handle();
    let mut decisions = decisions(&handle);
    let origin = "https://example.com";

    decisions.remember(
        origin,
        PagePermission::PersistentStorage,
        PermissionDecision::Allow,
    );
    assert_eq!(
        decisions.decision(origin, PagePermission::PersistentStorage),
        Some(PermissionDecision::Allow)
    );
    assert!(
        handle.model.borrow_mut().take_changes().is_empty(),
        "a temporary answer is never written to the profile"
    );

    decisions.forget(origin, PagePermission::PersistentStorage);
    assert_eq!(
        decisions.decision(origin, PagePermission::PersistentStorage),
        None
    );
}

#[test]
fn a_visit_ends_when_the_last_tab_leaves_the_site() {
    use talaria_core::TabId;

    let handle = handle();
    let mut decisions = decisions(&handle);
    let first = TabId::new(1);
    let second = TabId::new(2);
    assert!(handle.note_shown(first, "https://example.com/a"));
    assert!(handle.note_shown(second, "https://example.com/b"));
    decisions.remember(
        "https://example.com",
        PagePermission::Camera,
        PermissionDecision::Allow,
    );
    let decision = decisions.decision("https://example.com", PagePermission::Camera);
    assert_eq!(decision, Some(PermissionDecision::Allow));

    // One tab leaves: the other is still visiting the site, so the answer stands.
    assert!(handle.note_shown(first, "https://other.test/"));
    assert_eq!(
        decisions.decision("https://example.com", PagePermission::Camera),
        Some(PermissionDecision::Allow),
        "the second tab still visits example.com"
    );

    // The last tab leaves: the visit is over.
    assert!(handle.note_shown(second, "https://other.test/"));
    assert_eq!(
        decisions.decision("https://example.com", PagePermission::Camera),
        None
    );
}

#[test]
fn a_tab_that_goes_to_a_page_without_an_origin_ends_its_visit() {
    use talaria_core::TabId;

    let handle = handle();
    let mut decisions = decisions(&handle);
    let tab = TabId::new(1);
    handle.note_shown(tab, "https://example.com/");
    decisions.remember(
        "https://example.com",
        PagePermission::Camera,
        PermissionDecision::Allow,
    );

    assert!(handle.note_shown(tab, "about:blank"));

    assert_eq!(
        decisions.decision("https://example.com", PagePermission::Camera),
        None
    );
}

#[test]
fn closing_one_of_two_tabs_keeps_the_visit_and_closing_the_last_ends_it() {
    use talaria_core::TabId;

    let handle = handle();
    let mut decisions = decisions(&handle);
    let first = TabId::new(1);
    let second = TabId::new(2);
    handle.note_shown(first, "https://example.com/");
    handle.note_shown(second, "https://example.com/");
    decisions.remember(
        "https://example.com",
        PagePermission::Camera,
        PermissionDecision::Allow,
    );

    handle.forget_tab(first);
    assert_eq!(
        decisions.decision("https://example.com", PagePermission::Camera),
        Some(PermissionDecision::Allow)
    );

    handle.forget_tab(second);
    assert_eq!(
        decisions.decision("https://example.com", PagePermission::Camera),
        None
    );
}

#[test]
fn forget_removes_the_inherited_rule_the_popover_shows() {
    let handle = handle();
    let mut decisions = decisions(&handle);
    set(
        &handle,
        "site:example.com",
        Axis::Camera,
        Value::Permission(Setting::Allow),
    );
    assert_eq!(
        decisions.decision("https://www.example.com", PagePermission::Camera),
        Some(PermissionDecision::Allow)
    );

    decisions.forget("https://www.example.com", PagePermission::Camera);

    assert_eq!(
        decisions.decision("https://www.example.com", PagePermission::Camera),
        None
    );
    assert!(handle.model.borrow().rules(super::now_ms()).is_empty());
}

#[test]
#[cfg(target_os = "macos")]
fn stop_capture_forgets_the_inherited_camera_and_microphone_rules() {
    use std::time::Duration;

    use talaria_core::{
        BrowserController, BrowserEvent, PageRequest, PageRequestId, PageRequestKind,
    };

    let handle = handle();
    let mut controller = BrowserController::default();
    controller.set_permission_decisions(Box::new(decisions(&handle)));
    let tab = controller.active_tab_id();
    controller.handle_event(
        tab,
        BrowserEvent::AddressChanged {
            url: "https://example.com/meet".to_owned(),
        },
    );
    for axis in [Axis::Camera, Axis::Microphone] {
        set(
            &handle,
            "site:example.com",
            axis,
            Value::Permission(Setting::Allow),
        );
    }
    // The camera request is answered by the inherited rule, which gives the page access.
    controller.handle_event(
        tab,
        BrowserEvent::PageRequested(PageRequest {
            id: PageRequestId::new(1),
            url: "https://example.com/meet".to_owned(),
            kind: PageRequestKind::Permission(PagePermission::Camera),
            received_at: Duration::ZERO,
        }),
    );

    assert!(controller.stop_capture(tab));

    let decisions = decisions(&handle);
    for permission in [PagePermission::Camera, PagePermission::Microphone] {
        assert_eq!(
            decisions.decision("https://example.com", permission),
            None,
            "{permission:?} is asked again"
        );
    }
    assert!(handle.model.borrow().rules(super::now_ms()).is_empty());
}

#[test]
#[cfg(target_os = "macos")]
fn a_timed_capture_answer_is_stored_for_both_devices_with_the_chosen_expiry() {
    use talaria_core::BrowserController;

    let handle = handle();
    install(&handle);
    let mut controller = BrowserController::default();
    // The engine asks for the microphone first and the camera joins the same prompt.
    for (id, permission) in [(1, PagePermission::Microphone), (2, PagePermission::Camera)] {
        pending_permission(&mut controller, "https://example.com/meet", id, permission);
    }
    let pending = controller
        .pending_page_request(controller.active_tab_id())
        .expect("pending");
    assert_eq!(pending.paired_permission(), Some(PagePermission::Camera));

    assert!(super::remember_permission(&pending, true, 1));

    let now = super::now_ms();
    let model = handle.model.borrow();
    let origin = mercury_site_settings::Origin::parse("https://example.com").expect("origin");
    for axis in [Axis::Camera, Axis::Microphone] {
        let resolved = model.resolve(Some(&origin), axis, now);
        assert_eq!(
            resolved.value,
            Value::Permission(Setting::Allow),
            "{axis:?}"
        );
        let mercury_site_settings::Source::Rule(rule) = resolved.source else {
            panic!("{axis:?} has no rule");
        };
        assert!(
            matches!(rule.lifetime, Lifetime::Until(_)),
            "{axis:?} keeps the chosen expiry, not the visit"
        );
    }
}

#[test]
fn a_cross_origin_iframes_timed_answer_is_not_persisted_for_the_top_level_site() {
    use talaria_core::BrowserController;

    // Servo reports only the top-level URL for a permission request, so a request from a
    // cross-origin iframe is indistinguishable from the page's own. The answer may then not
    // be stored as a rule of the top-level site: it stays for the visit.
    let handle = handle();
    install(&handle);
    let mut controller = BrowserController::default();
    pending_permission(
        &mut controller,
        "https://example.com/embedder",
        1,
        PagePermission::PersistentStorage,
    );
    let pending = controller
        .pending_page_request(controller.active_tab_id())
        .expect("pending");

    assert!(!super::remember_permission(&pending, true, 3));

    assert!(
        handle.model.borrow().rules(super::now_ms()).is_empty(),
        "no rule is stored under the top-level origin"
    );
}

#[test]
#[cfg(target_os = "macos")]
fn a_timed_capture_answer_asks_for_no_visit_rule() {
    use talaria_core::{BrowserController, PageRequestAnswer, PageRequestReply};

    let handle = handle();
    install(&handle);
    let mut controller = BrowserController::default();
    pending_permission(
        &mut controller,
        "https://example.com/meet",
        1,
        PagePermission::Camera,
    );
    let pending = controller
        .pending_page_request(controller.active_tab_id())
        .expect("pending");
    let reply = PageRequestReply::new(PageRequestAnswer::Accept);

    let timed = crate::page_requests::remembered_reply(&pending, reply.clone(), true, 1);

    assert_eq!(
        timed, reply,
        "the stored timed rule is not shadowed by a visit rule"
    );

    let visit = crate::page_requests::remembered_reply(&pending, reply.clone(), true, 0);
    assert_eq!(visit, reply.remembering_for_site());
}

#[test]
fn a_sound_block_mutes_the_tab_and_leaving_the_site_unmutes_it() {
    use talaria_core::{BrowserCommand, BrowserController, BrowserEvent};

    let handle = handle();
    install(&handle);
    set(
        &handle,
        "site:example.com",
        Axis::Sound,
        Value::Permission(Setting::Block),
    );
    let mut controller = BrowserController::default();
    let tab = controller.active_tab_id();
    controller.handle_event(
        tab,
        BrowserEvent::AddressChanged {
            url: "https://example.com/".to_owned(),
        },
    );

    super::upkeep(&mut controller);

    assert!(controller.active_state().is_audio_muted());
    assert!(controller.active_state().is_audio_muted_by_site_rule());
    let commands = std::iter::from_fn(|| controller.next_command())
        .map(|command| command.command().clone())
        .collect::<Vec<_>>();
    assert!(commands.contains(&BrowserCommand::SetAudioMuted { muted: true }));

    controller.handle_event(
        tab,
        BrowserEvent::AddressChanged {
            url: "https://other.test/".to_owned(),
        },
    );
    super::upkeep(&mut controller);

    assert!(!controller.active_state().is_audio_muted());
    let commands = std::iter::from_fn(|| controller.next_command())
        .map(|command| command.command().clone())
        .collect::<Vec<_>>();
    assert!(
        commands.contains(&BrowserCommand::SetAudioMuted { muted: false }),
        "the tab is unmuted when the blocked site is left: {commands:?}"
    );
}

#[test]
fn a_restored_tab_gets_its_sites_rules_when_it_becomes_active() {
    use talaria_core::{BrowserController, RestoredTab};

    let handle = handle();
    install(&handle);
    set(&handle, "site:restored.test", Axis::Zoom, Value::Zoom(150));
    let mut controller = BrowserController::default();
    let restored = controller
        .open_restored_tab(
            1,
            &RestoredTab {
                url: Some("https://restored.test/".to_owned()),
                title: "Page".to_owned(),
                zoom_percent: 90,
                pinned: false,
                last_active: None,
            },
        )
        .expect("the address resolves");
    // Registered on this pump while another tab is active.
    super::upkeep(&mut controller);
    assert_eq!(controller.active_state().zoom_percent(), 100);

    assert!(controller.select_tab(restored));
    super::upkeep(&mut controller);

    assert_eq!(
        controller.active_state().zoom_percent(),
        150,
        "becoming active applies the site's zoom, not the snapshot's"
    );
}

#[test]
fn every_promptable_permission_maps_to_an_axis_or_is_listed_as_having_none() {
    let table = [
        (PagePermission::Geolocation, true),
        (PagePermission::Notifications, true),
        (PagePermission::Push, false),
        (PagePermission::Midi, true),
        (PagePermission::Camera, true),
        (PagePermission::Microphone, true),
        (PagePermission::Speaker, false),
        (PagePermission::DeviceInfo, false),
        (PagePermission::BackgroundSync, true),
        (PagePermission::Bluetooth, true),
        (PagePermission::PersistentStorage, true),
        (PagePermission::ScreenWakeLock, true),
        (PagePermission::Gamepad, true),
        (PagePermission::ClipboardRead, true),
    ];
    for (permission, mapped) in table {
        assert_eq!(
            axis_for(permission).is_some(),
            mapped,
            "{permission:?} should {} map to an axis",
            if mapped { "" } else { "not" }
        );
        if let Some(axis) = axis_for(permission) {
            assert_eq!(permission_for_axis(axis), Some(permission), "{axis:?}");
        }
    }
}

#[test]
fn decisions_for_lists_the_effective_rules_of_an_origin() {
    let handle = handle();
    let decisions = decisions(&handle);
    set(
        &handle,
        "site:example.com",
        Axis::Camera,
        Value::Permission(Setting::Allow),
    );
    set(
        &handle,
        "https://www.example.com",
        Axis::Microphone,
        Value::Permission(Setting::Block),
    );
    set(
        &handle,
        "site:other.test",
        Axis::Camera,
        Value::Permission(Setting::Block),
    );

    assert_eq!(
        decisions.decisions_for("https://www.example.com/any/page"),
        vec![
            (PagePermission::Camera, PermissionDecision::Allow),
            (PagePermission::Microphone, PermissionDecision::Block),
        ]
    );
    assert!(decisions.decisions_for("https://third.test").is_empty());
}

#[test]
fn a_page_without_an_origin_is_never_remembered() {
    let handle = handle();
    let mut decisions = decisions(&handle);

    decisions.remember(
        "not an origin",
        PagePermission::Camera,
        PermissionDecision::Allow,
    );

    assert!(handle.model.borrow().rules(super::now_ms()).is_empty());
}

#[test]
fn a_sites_rules_give_the_zoom_sound_and_autoplay_of_a_page() {
    let handle = handle();
    let url = "https://example.com/article";

    // Nothing set: the browser's own settings decide.
    assert_eq!(handle.zoom_for(url), None);
    assert!(!handle.mutes(url));
    assert_eq!(handle.autoplay_for(url), None);

    set(&handle, "site:example.com", Axis::Zoom, Value::Zoom(125));
    set(
        &handle,
        "site:example.com",
        Axis::Sound,
        Value::Permission(Setting::Block),
    );
    set(
        &handle,
        "site:example.com",
        Axis::Autoplay,
        Value::Autoplay(mercury_site_settings::AutoplayPolicy::Block),
    );

    assert_eq!(handle.zoom_for(url), Some(125));
    assert!(handle.mutes(url));
    assert_eq!(
        handle.autoplay_for(url),
        Some(mercury_site_settings::AutoplayPolicy::Block)
    );
    // Another site keeps the browser's settings.
    assert_eq!(handle.zoom_for("https://other.test/"), None);
    assert!(!handle.mutes("https://other.test/"));
}

#[test]
fn the_legacy_lists_are_imported_once() {
    let handle = handle();
    let legacy = super::LegacyLists {
        never_save: vec![
            "https://bank.example".to_owned(),
            "not an origin".to_owned(),
        ],
        block_popups: false,
        default_zoom_percent: 125,
    };

    handle.import_legacy(&legacy);

    let origin = mercury_site_settings::Origin::parse("https://bank.example").expect("an origin");
    let now = super::now_ms();
    let model = handle.model.borrow();
    assert_eq!(
        model.permission(Some(&origin), Axis::SavePasswords, now),
        Setting::Block
    );
    assert_eq!(
        model.default_for(Axis::Popups, now),
        Value::Permission(Setting::Allow)
    );
    assert_eq!(model.default_for(Axis::Zoom, now), Value::Zoom(125));
    assert!(model.legacy_import_done());
    drop(model);

    let rules = handle.model.borrow().rules(now).len();
    handle.import_legacy(&super::LegacyLists {
        never_save: vec!["https://other.example".to_owned()],
        block_popups: true,
        default_zoom_percent: 100,
    });
    let model = handle.model.borrow();
    assert_eq!(
        model.rules(now).len(),
        rules + 1,
        "a never-save origin added later is imported too"
    );
    let other = mercury_site_settings::Origin::parse("https://other.example").expect("an origin");
    assert_eq!(
        model.permission(Some(&other), Axis::SavePasswords, now),
        Setting::Block
    );
    // The defaults are not written again.
    assert_eq!(
        model.default_for(Axis::Popups, now),
        Value::Permission(Setting::Allow)
    );
    assert_eq!(model.default_for(Axis::Zoom, now), Value::Zoom(125));
}
