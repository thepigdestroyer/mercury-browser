// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Live regions and `ariaNotify()` in a live page (A11Y-2 EE8): a page that loads with an alert
//! says nothing, a change later speaks, a busy region waits, and an `ariaNotify()` announcement is
//! a transient live node that is removed in the next update.
//!
//! **Every test here starts a headless Servo, so every test is `#[ignore]`d** and named
//! `headless_servo_<what>`; they run with `make test-a11y-pages` on a machine that renders.

mod common;

use accesskit::{Live, Role};
use common::a11y_harness::A11yPage;

/// The first visible node with this role and this value.
fn node_with_value<'a>(
    page: &'a A11yPage,
    role: Role,
    value: &str,
) -> Option<accesskit_consumer::Node<'a>> {
    page.nodes()
        .into_iter()
        .find(|node| node.role() == role && node.data().value() == Some(value))
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_load_with_an_alert_sends_no_value() {
    let page = A11yPage::load_page("live-regions.html");
    let alerts: Vec<_> = page
        .nodes()
        .into_iter()
        .filter(|node| node.role() == Role::Alert)
        .collect();
    assert!(!alerts.is_empty(), "the alert region is in the tree");
    for alert in alerts {
        assert_eq!(
            alert.data().value(),
            None,
            "a page that loads with an alert says nothing"
        );
        assert_eq!(alert.data().live(), Some(Live::Assertive));
    }
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_changing_a_polite_status_sets_the_value_and_live() {
    let mut page = A11yPage::load_page("live-regions.html");
    page.eval("setText('status', 'Saved')");
    page.spin_until(|page| node_with_value(page, Role::Status, "Saved").is_some());
    let status = node_with_value(&page, Role::Status, "Saved").expect("the status");
    assert_eq!(status.data().live(), Some(Live::Polite));
    assert_eq!(status.data().label(), Some("Saved"), "Linux reads the name");
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_busy_region_is_silent() {
    let mut page = A11yPage::load_page("live-regions.html");
    page.eval("setText('busy', 'Still loading')");
    // Give the engine several updates to (wrongly) announce it.
    page.settle();
    assert!(
        node_with_value(&page, Role::Status, "Still loading").is_none(),
        "a busy region is not announced"
    );
    page.eval("setBusy('busy', false)");
    page.spin_until(|page| node_with_value(page, Role::Status, "Still loading").is_some());
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_aria_notify_adds_a_transient_alert_and_removes_it() {
    let mut page = A11yPage::load_page("aria-notify.html");
    page.eval("notify('First announcement', false)");
    page.spin_until(|page| node_with_value(page, Role::Status, "First announcement").is_some());
    // The next update removes it.
    page.eval("notify('Second announcement', false)");
    page.spin_until(|page| node_with_value(page, Role::Status, "Second announcement").is_some());
    assert!(
        node_with_value(&page, Role::Status, "First announcement").is_none(),
        "an announcement is removed in the next update"
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_aria_notify_priority_high_is_assertive() {
    let mut page = A11yPage::load_page("aria-notify.html");
    page.eval("notify('Urgent announcement', true)");
    page.spin_until(|page| node_with_value(page, Role::Alert, "Urgent announcement").is_some());
    let node = node_with_value(&page, Role::Alert, "Urgent announcement").expect("the alert");
    assert_eq!(node.data().live(), Some(Live::Assertive));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_aria_notify_exists_on_element_and_document() {
    let page = A11yPage::load_page("aria-notify.html");
    assert_eq!(
        page.eval("typeof Element.prototype.ariaNotify").as_str(),
        Some("function")
    );
    assert_eq!(
        page.eval("typeof Document.prototype.ariaNotify").as_str(),
        Some("function")
    );
    // The document's call queues too (nothing observable in the tree here: no content in logs).
    page.eval("notifyDocument('From the document')");
}
