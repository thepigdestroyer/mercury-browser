// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! W2-4: the selection through closes, bulk close, close side, duplicates, unload, placement,
//! return to opener and auto-close, on a real `BrowserController`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use talaria_core::{
    BrowserController, BrowserEvent, CloseSide, CloseTabOutcome, NewTabPosition, TabActivation,
    TabId, TabSelection,
};

fn controller_with_tabs(count: usize) -> (BrowserController, Vec<TabId>) {
    let mut controller = BrowserController::default();
    let mut ids = vec![controller.active_tab_id()];
    for _ in 1..count {
        ids.push(
            controller
                .open_tab_with(None, TabActivation::Background)
                .expect("a blank tab opens"),
        );
    }
    (controller, ids)
}

fn order(controller: &BrowserController) -> Vec<TabId> {
    controller.tabs().map(|tab| tab.id()).collect()
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

#[test]
fn selection_follows_the_strip() {
    let (mut controller, ids) = controller_with_tabs(4);
    let strip = order(&controller);
    let mut selection = TabSelection::new();
    selection.click(ids[1], false, false, &strip);
    selection.click(ids[3], true, false, &strip);
    controller.set_selection(selection);
    assert_eq!(controller.selection().ids(), [ids[1], ids[3]]);

    assert_eq!(controller.close_tab(ids[1]), CloseTabOutcome::Closed);
    assert_eq!(controller.selection().ids(), [ids[3]]);

    // A selected tab that moved stays selected, in the new strip order.
    let mut selection = controller.selection().clone();
    selection.click(ids[0], true, false, &order(&controller));
    controller.set_selection(selection);
    assert_eq!(controller.selection().ids(), [ids[0], ids[3]]);
}

#[test]
fn close_tabs_stop_at_the_last_tab() {
    let (mut controller, ids) = controller_with_tabs(3);
    let outcomes = controller.close_tabs(&ids);
    assert_eq!(outcomes.len(), 3);
    assert_eq!(outcomes[0], (ids[0], CloseTabOutcome::Closed));
    assert_eq!(outcomes[1], (ids[1], CloseTabOutcome::Closed));
    assert_eq!(outcomes[2], (ids[2], CloseTabOutcome::LastTab));
    assert_eq!(order(&controller), [ids[2]]);
    assert_eq!(controller.active_tab_id(), ids[2]);
}

#[test]
fn close_side_respects_pinned_and_settles_groups() {
    let (mut controller, ids) = controller_with_tabs(4);
    assert!(controller.set_tab_pinned(ids[0], true));
    // A group of ids[1] and ids[2]; ids[3] ungrouped.
    let group = controller
        .create_group(&[ids[1], ids[2]], None, None, SystemTime::now())
        .expect("a group is made");
    let closed = controller.close_side(ids[2], CloseSide::Left);
    assert_eq!(closed, [ids[1]]);
    // The group still holds ids[2].
    assert_eq!(controller.group_tabs(group), [ids[2]]);
    // The pinned tab never closes from a side command.
    assert!(controller.close_side(ids[2], CloseSide::Left).is_empty());
}

#[test]
fn duplicates_keep_the_first_and_close_the_rest() {
    let (mut controller, ids) = controller_with_tabs(3);
    for (id, url) in [
        (ids[0], "https://a.test/x"),
        (ids[1], "https://b.test/"),
        (ids[2], "https://a.test/x#frag"),
    ] {
        assert!(controller.handle_event(id, BrowserEvent::AddressChanged { url: url.into() }));
    }
    assert_eq!(controller.tab_duplicate_of(ids[2]), Some(ids[0]));
    assert_eq!(controller.tab_duplicate_of(ids[0]), None);
    let closed = controller.close_duplicates();
    assert_eq!(closed, [ids[2]]);
    assert!(controller.close_duplicates().is_empty());
}

#[test]
fn unload_keeps_the_row_and_reloads_on_select() {
    let (mut controller, ids) = controller_with_tabs(2);
    assert!(controller.handle_event(
        ids[1],
        BrowserEvent::AddressChanged {
            url: "https://a.test/".into()
        }
    ));
    assert!(controller.unload_tab(ids[1]));
    assert!(controller.is_tab_unloaded(ids[1]));
    assert!(controller.is_load_deferred(ids[1]));
    // The row still reads the address and title.
    let tab = controller
        .tabs()
        .find(|tab| tab.id() == ids[1])
        .expect("the tab stays");
    assert_eq!(tab.state().url(), "https://a.test/");
    // Selecting it brings the page back.
    assert!(controller.select_tab(ids[1]));
    assert!(!controller.is_tab_unloaded(ids[1]));
    assert_eq!(
        controller.take_initial_url(ids[1]),
        Some("https://a.test/".to_owned())
    );
}

#[test]
fn unload_refuses_pinned_the_only_tab_and_a_busy_tab() {
    let (mut controller, ids) = controller_with_tabs(2);
    assert!(controller.set_tab_pinned(ids[1], true));
    assert!(!controller.unload_tab(ids[1]), "pinned");
    // The active tab unloads by leaving first.
    assert!(controller.unload_tab(ids[0]));
    assert_eq!(controller.active_tab_id(), ids[1]);
    // The only tab left never unloads.
    assert!(!controller.unload_tab(ids[1]), "the only tab");
}

#[test]
fn tab_position_setting_places_new_tabs() {
    let (mut controller, _ids) = controller_with_tabs(3);
    controller.set_new_tab_position(NewTabPosition::Start);
    let start = controller
        .open_tab_with(None, TabActivation::Background)
        .expect("opens");
    assert_eq!(order(&controller)[0], start);

    controller.set_new_tab_position(NewTabPosition::End);
    let end = controller
        .open_tab_with(None, TabActivation::Background)
        .expect("opens");
    assert_eq!(order(&controller).last(), Some(&end));
}

#[test]
fn switch_setting_selects_a_background_tab() {
    let (mut controller, _ids) = controller_with_tabs(1);
    let background = controller
        .open_tab_with(None, TabActivation::Background)
        .expect("opens");
    assert_ne!(controller.active_tab_id(), background);
    controller.set_switch_to_new_tab(true);
    let selected = controller
        .open_tab_with(None, TabActivation::Background)
        .expect("opens");
    assert_eq!(controller.active_tab_id(), selected);
}

#[test]
fn closing_returns_to_the_opener_when_asked() {
    let (mut controller, _ids) = controller_with_tabs(1);
    let opener = controller.active_tab_id();
    let child = controller
        .open_tab_with(None, TabActivation::Foreground)
        .expect("opens");
    assert_eq!(controller.active_tab_id(), child);
    controller.set_return_to_opener(true);
    assert_eq!(controller.close_tab(child), CloseTabOutcome::Closed);
    assert_eq!(controller.active_tab_id(), opener);
}

#[test]
fn auto_close_respects_age_and_exemptions() {
    let after = Duration::from_secs(24 * 60 * 60);
    let now = at(3 * 24 * 60 * 60);
    let (mut controller, ids) = controller_with_tabs(3);
    // ids[0] is the tab active at the start: it got no stamp, so it is not old.
    controller.select_tab(ids[1]);
    controller.stamp_activity(now - after - Duration::from_secs(1));
    controller.select_tab(ids[2]);
    controller.stamp_activity(now);

    // ids[0] was never stamped: kept. ids[1] is old and idle: closed. ids[2] is active: kept.
    let closed = controller.auto_close_idle_tabs(after, now);
    assert_eq!(closed, [ids[1]]);
    assert!(controller.tabs().any(|tab| tab.id() == ids[0]));
    assert!(controller.tabs().any(|tab| tab.id() == ids[2]));
}

#[test]
fn auto_close_keeps_a_pinned_tab() {
    let after = Duration::from_secs(60);
    let now = at(1_000);
    let (mut controller, ids) = controller_with_tabs(2);
    controller.select_tab(ids[1]);
    controller.stamp_activity(at(0));
    controller.select_tab(ids[0]);
    controller.stamp_activity(now);
    assert!(controller.set_tab_pinned(ids[1], true));
    assert!(controller.auto_close_idle_tabs(after, now).is_empty());
}
