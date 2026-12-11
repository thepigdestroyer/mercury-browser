// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! W2-4: the selection through closes, bulk close, close side, duplicates, unload, placement,
//! return to opener and auto-close, on a real `BrowserController`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use talaria_core::{
    BrowserController, BrowserEvent, CloseSide, CloseTabOutcome, LoadState, MediaPlaybackState,
    NewTabPosition, RestoredTab, TabActivation, TabAudio, TabId, TabSelection,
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
    // Move the first selected tab to the end: the selection follows the strip.
    assert!(controller.move_tab(ids[0], 2, false));
    assert_eq!(order(&controller), [ids[2], ids[3], ids[0]]);
    assert_eq!(controller.selection().ids(), [ids[3], ids[0]]);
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
fn close_side_on_a_pinned_tab_closes_nothing() {
    let (mut controller, ids) = controller_with_tabs(4);
    assert!(controller.set_tab_pinned(ids[0], true));
    // Loose tabs sit right after the pinned one, on its right.
    assert!(controller.close_side(ids[0], CloseSide::Right).is_empty());
    assert!(controller.close_side(ids[0], CloseSide::Left).is_empty());
    assert_eq!(controller.tabs().len(), 4);
}

#[test]
fn close_side_activates_the_clicked_tab_when_the_active_one_closed() {
    let (mut controller, ids) = controller_with_tabs(3);
    controller
        .create_group(&[ids[1], ids[2]], None, None, SystemTime::now())
        .expect("a group is made");
    assert!(controller.select_tab(ids[1]));
    assert_eq!(controller.close_side(ids[2], CloseSide::Left), [ids[1]]);
    assert_eq!(controller.active_tab_id(), ids[2]);

    // The active tab on the kept side survives the close.
    let (mut controller, ids) = controller_with_tabs(3);
    controller
        .create_group(&[ids[1], ids[2]], None, None, SystemTime::now())
        .expect("a group is made");
    assert!(controller.select_tab(ids[0]));
    assert_eq!(controller.close_side(ids[2], CloseSide::Left), [ids[1]]);
    assert_eq!(controller.active_tab_id(), ids[0]);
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
    let (mut controller, ids) = controller_with_tabs(2);
    let opener = controller.active_tab_id();
    assert_eq!(opener, ids[0]);
    // The child lands at the end (the default "Open new tabs" position), so its left
    // neighbour is ids[1], not the opener: the opener branch and the neighbour fallback pick
    // different tabs and the assertion below tells them apart.
    let child = controller
        .open_tab_with(None, TabActivation::Foreground)
        .expect("opens");
    assert_eq!(order(&controller), [opener, ids[1], child]);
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
    // The sweep stamps every tab activated since the last one, not only the active tab: a tab
    // active only between two sweeps is not missed.
    controller.select_tab(ids[1]);
    controller.stamp_activity(now - after - Duration::from_secs(1));
    controller.select_tab(ids[2]);
    controller.stamp_activity(now);

    // ids[0] and ids[1] are old and idle: closed. ids[2] is active: kept.
    let closed = controller.auto_close_idle_tabs(after, now);
    assert_eq!(closed, [ids[0], ids[1]]);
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

#[test]
fn auto_close_keeps_a_loading_tab() {
    let after = Duration::from_secs(60);
    let now = at(1_000);
    let (mut controller, ids) = controller_with_tabs(2);
    assert!(controller.handle_event(
        ids[0],
        BrowserEvent::LoadStateChanged {
            state: LoadState::Loading
        }
    ));
    controller.stamp_activity(at(0));
    controller.select_tab(ids[1]);
    assert!(controller.auto_close_idle_tabs(after, now).is_empty());
}

#[test]
fn a_restored_tab_ages_from_its_saved_stamp_at_startup() {
    let after = Duration::from_secs(24 * 60 * 60);
    let now = at(10 * 24 * 60 * 60);
    let restored = |last_active| RestoredTab {
        url: None,
        title: "Saved".to_owned(),
        zoom_percent: 100,
        pinned: false,
        last_active,
    };
    let mut controller = BrowserController::default();
    let old = controller
        .open_restored_tab(1, &restored(Some(now - after - Duration::from_secs(1))))
        .expect("opens");
    let recent = controller
        .open_restored_tab(2, &restored(Some(now - Duration::from_secs(60))))
        .expect("opens");
    let unknown = controller
        .open_restored_tab(3, &restored(None))
        .expect("opens");
    // The start-up sweep: the first tab is active (kept), the others are not.
    controller.stamp_activity(now);
    let closed = controller.auto_close_idle_tabs(after, now);
    assert_eq!(closed, [old]);
    assert!(controller.tabs().any(|tab| tab.id() == recent));
    // No stamp at all is kept, never read as "just now".
    assert!(controller.tabs().any(|tab| tab.id() == unknown));
}

#[test]
fn unload_skips_playing_media_and_forgets_it() {
    let (mut controller, ids) = controller_with_tabs(2);
    assert!(controller.handle_event(
        ids[0],
        BrowserEvent::MediaPlaybackChanged {
            state: MediaPlaybackState::Playing
        }
    ));
    // The automatic path (the one sleeping will reuse) skips a tab that plays.
    assert_eq!(controller.unload_tabs(&[ids[0]]), 0);
    assert!(!controller.is_tab_unloaded(ids[0]));
    // The manual path still unloads it, and the page's media state goes with the page.
    assert!(controller.unload_tab(ids[0]));
    let tab = controller
        .tabs()
        .find(|tab| tab.id() == ids[0])
        .expect("the tab stays");
    assert_eq!(tab.state().audio_indicator(), TabAudio::Silent);
}
