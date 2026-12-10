// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The controller's half of the site-data lane: every tab close reports the address it
//! showed (so the browser process can forget a site when its last tab closes), the queue
//! drains once, and the certificate exceptions can be listed and removed.

use talaria_core::{BrowserController, BrowserEvent, CloseTabOutcome, TabId};

fn engine_shows(controller: &mut BrowserController, tab_id: TabId, url: &str) {
    controller.handle_event(tab_id, BrowserEvent::PageLoadStarted);
    controller.handle_event(
        tab_id,
        BrowserEvent::AddressChanged {
            url: url.to_owned(),
        },
    );
}

#[test]
fn closing_a_tab_queues_its_address_and_nothing_else() {
    let mut controller = BrowserController::default();
    let first = controller.active_tab_id();
    let second = controller.open_tab();
    engine_shows(&mut controller, first, "https://a.test/one");
    engine_shows(&mut controller, second, "https://b.test/two");

    let (outcome, url) = controller.close_tab_and_url(second);

    assert_eq!(outcome, CloseTabOutcome::Closed);
    assert_eq!(url.as_deref(), Some("https://b.test/two"));
    assert_eq!(
        controller.take_closed_tab_urls(),
        vec!["https://b.test/two".to_owned()]
    );
}

#[test]
fn the_closed_tab_queue_drains_once_oldest_first() {
    let mut controller = BrowserController::default();
    let first = controller.active_tab_id();
    let second = controller.open_tab();
    let third = controller.open_tab();
    engine_shows(&mut controller, first, "https://a.test/");
    engine_shows(&mut controller, second, "https://b.test/");
    engine_shows(&mut controller, third, "https://c.test/");

    let _ = controller.close_tab(third);
    let _ = controller.close_tab(second);

    assert_eq!(
        controller.take_closed_tab_urls(),
        vec!["https://c.test/".to_owned(), "https://b.test/".to_owned()]
    );
    assert!(controller.take_closed_tab_urls().is_empty());
}

#[test]
fn a_tab_that_is_not_there_queues_nothing() {
    let mut controller = BrowserController::default();
    let (outcome, url) = controller.close_tab_and_url(TabId::new(999));

    assert_eq!(outcome, CloseTabOutcome::NotFound);
    assert_eq!(url, None);
    assert!(controller.take_closed_tab_urls().is_empty());
}

#[test]
fn the_last_tab_is_not_closed_but_its_address_is_queued() {
    let mut controller = BrowserController::default();
    let only = controller.active_tab_id();
    engine_shows(&mut controller, only, "https://a.test/");

    let (outcome, url) = controller.close_tab_and_url(only);

    assert_eq!(outcome, CloseTabOutcome::LastTab);
    assert_eq!(url.as_deref(), Some("https://a.test/"));
    assert_eq!(
        controller.take_closed_tab_urls(),
        vec!["https://a.test/".to_owned()]
    );
    assert_eq!(controller.tabs().count(), 1, "the tab stays open");
}

#[test]
fn a_tab_without_an_address_queues_nothing() {
    let mut controller = BrowserController::default();
    let second = controller.open_tab();

    let (outcome, url) = controller.close_tab_and_url(second);

    assert_eq!(outcome, CloseTabOutcome::Closed);
    assert_eq!(url, None);
    assert!(controller.take_closed_tab_urls().is_empty());
}

#[test]
fn certificate_exceptions_are_listed_sorted_and_removable() {
    let mut controller = BrowserController::default();
    controller.add_certificate_exception("Nas.Local.");
    controller.add_certificate_exception("printer.local");
    controller.add_certificate_exception("192.168.1.20");

    assert_eq!(
        controller.certificate_exceptions(),
        vec![
            "192.168.1.20".to_owned(),
            "nas.local".to_owned(),
            "printer.local".to_owned()
        ]
    );

    assert!(controller.remove_certificate_exception("NAS.LOCAL"));
    assert!(!controller.remove_certificate_exception("nas.local"));
    assert!(!controller.remove_certificate_exception("not a host"));
    assert_eq!(
        controller.certificate_exceptions(),
        vec!["192.168.1.20".to_owned(), "printer.local".to_owned()]
    );
    assert!(!controller.has_certificate_exception("nas.local"));
}

#[test]
fn the_site_data_rules_are_kept_as_pushed() {
    let mut controller = BrowserController::default();
    assert!(controller.site_data_rules().keep_on_exit.is_empty());

    controller.set_site_data_rules(
        vec!["https://keep.test".to_owned()],
        vec!["https://forget.test".to_owned()],
    );

    assert!(controller.site_data_rules().keeps_on_exit("keep.test"));
    assert!(controller.site_data_rules().forgets_on_close("forget.test"));
}
