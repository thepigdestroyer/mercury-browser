// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
use talaria_core::{BrowserController, RestoredTab, TabActivation, TabId, tab_initials};

fn restored(url: Option<&str>) -> RestoredTab {
    RestoredTab {
        url: url.map(str::to_owned),
        title: "Page".to_owned(),
        zoom_percent: 100,
        pinned: false,
        last_active: None,
    }
}

fn initial_of(controller: &mut BrowserController, tab_id: TabId) -> Option<String> {
    tab_initials(controller).get(&tab_id).cloned()
}

#[test]
fn only_tabs_with_a_pending_initial_url_are_listed() {
    let mut controller = BrowserController::default();
    assert!(
        tab_initials(&controller).is_empty(),
        "a blank active tab has no address"
    );

    let restored_id = controller
        .open_restored_tab(1, &restored(Some("https://a.test/")))
        .expect("the address resolves");
    let opened_id = controller
        .open_tab_with(Some("https://b.test/"), TabActivation::Background)
        .expect("the address resolves");

    let mut initials = tab_initials(&controller);
    assert_eq!(
        initials.remove(&restored_id).as_deref(),
        Some("https://a.test/")
    );
    assert_eq!(
        initials.remove(&opened_id).as_deref(),
        Some("https://b.test/")
    );
    assert!(initials.is_empty(), "{initials:?}");
}

#[test]
fn a_url_leaves_the_list_when_the_engine_takes_it() {
    let mut controller = BrowserController::default();
    let first_id = controller
        .open_tab_with(Some("https://a.test/one"), TabActivation::Background)
        .unwrap();
    let other_id = controller
        .open_tab_with(Some("https://a.test/two"), TabActivation::Background)
        .unwrap();

    assert_eq!(
        controller.take_initial_url(first_id).as_deref(),
        Some("https://a.test/one")
    );

    let initials = tab_initials(&controller);
    assert!(!initials.contains_key(&first_id));
    assert_eq!(
        initials.get(&other_id).map(String::as_str),
        Some("https://a.test/two")
    );
}

#[test]
fn the_active_tabs_initial_url_is_included_until_it_is_taken() {
    let mut controller = BrowserController::default();
    let active_id = controller.active_tab_id();
    assert!(
        controller
            .set_initial_address(active_id, "https://active.test/")
            .expect("the address resolves")
    );

    assert_eq!(
        initial_of(&mut controller, active_id).as_deref(),
        Some("https://active.test/")
    );
    controller.take_initial_url(active_id);
    assert_eq!(initial_of(&mut controller, active_id), None);
}
