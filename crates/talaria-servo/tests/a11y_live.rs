// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Live regions and `ariaNotify()` in a headless Servo (A11Y-2, EE8): a page that loads speaks
//! nothing; a later change to a live region sets `live` and the spoken text as `value`; a busy
//! region waits; an `ariaNotify()` call is a transient live node that the next update replaces.
//!
//! **Every test here starts a headless Servo, so every test is `#[ignore]`d** and named
//! `headless_servo_<what>`: run them with `make test-a11y-pages`.

mod common;

use accesskit::{Live, Role};
use accesskit_consumer::Node as TreeNode;
use common::a11y_harness::A11yPage;

/// The first visible node with this role whose subtree text is exactly `text`.
fn with_subtree_text<'a>(page: &'a A11yPage, role: Role, text: &str) -> Option<TreeNode<'a>> {
    page.nodes()
        .into_iter()
        .find(|node| node.role() == role && page.text_of(node) == text)
}

/// The first visible node whose `value` is exactly `value`.
fn with_value<'a>(page: &'a A11yPage, value: &str) -> Option<TreeNode<'a>> {
    page.nodes()
        .into_iter()
        .find(|node| node.value().as_deref() == Some(value))
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_load_with_an_alert_sends_no_value() {
    let page = A11yPage::load_page("live-regions.html");

    // The alert is live from the start, but its text is held back: loading a page is silent.
    let alert = page
        .nodes()
        .into_iter()
        .find(|node| node.role() == Role::Alert)
        .expect("the page has an alert region");
    assert_eq!(alert.live(), Live::Assertive);
    assert_eq!(alert.value(), None);

    let status = with_subtree_text(&page, Role::Status, "Loading").expect("the status region");
    assert_eq!(status.live(), Live::Polite);
    assert_eq!(status.value(), None);
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_changing_a_polite_status_sets_the_value_and_live() {
    let mut page = A11yPage::load_page("live-regions.html");
    page.eval("setStatus('Loading done')");
    page.spin_until(|page| {
        with_subtree_text(page, Role::Status, "Loading done")
            .is_some_and(|node| node.value().is_some())
    });

    let status = with_subtree_text(&page, Role::Status, "Loading done").expect("the status region");
    assert_eq!(status.live(), Live::Polite);
    // `status` is atomic: the whole new text is spoken.
    assert_eq!(status.value().as_deref(), Some("Loading done"));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_polite_log_speaks_what_was_added() {
    let mut page = A11yPage::load_page("live-regions.html");
    page.eval("setLog('line one')");
    page.spin_until(|page| {
        with_subtree_text(page, Role::Log, "line one").is_some_and(|node| node.value().is_some())
    });

    let log = with_subtree_text(&page, Role::Log, "line one").expect("the log region");
    assert_eq!(log.live(), Live::Polite);
    // `log` is not atomic: only the added text is spoken.
    assert_eq!(log.value().as_deref(), Some(" one"));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_region_changed_twice_in_place_speaks_both_times() {
    // An in-place text-node update (`nodeValue =`) does not recompute the region's own AccessKit
    // node: the region's text must come from the DOM, not from the last announcement it stored.
    let mut page = A11yPage::load_page("live-regions.html");
    page.eval("setStatusInPlace('First')");
    page.spin_until(|page| {
        with_subtree_text(page, Role::Status, "First")
            .is_some_and(|node| node.value().as_deref() == Some("First"))
    });

    page.eval("setStatusInPlace('Second')");
    page.spin_until(|page| {
        with_subtree_text(page, Role::Status, "Second")
            .is_some_and(|node| node.value().as_deref() == Some("Second"))
    });
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_plain_aria_live_div_is_announced() {
    // Brief §6: a generic container with `aria-live` is given a platform role, or the consumer
    // filter would exclude it and it could never be announced.
    let mut page = A11yPage::load_page("live-regions.html");
    page.eval("makeLive('plain', 'polite')");
    page.settle();
    page.eval("setPlain('Now live')");
    page.spin_until(|page| {
        with_value(page, "Now live")
            .is_some_and(|node| node.role() == Role::Status && node.live() == Live::Polite)
    });
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_busy_region_is_silent() {
    let mut page = A11yPage::load_page("live-regions.html");
    page.eval("setBusyText('Working more')");
    page.settle();
    let busy = with_subtree_text(&page, Role::Status, "Working more").expect("the busy region");
    assert_eq!(busy.value(), None, "a busy region is not announced");

    page.eval("clearBusy()");
    page.spin_until(|page| {
        with_subtree_text(page, Role::Status, "Working more")
            .is_some_and(|node| node.value().is_some())
    });
    let busy = with_subtree_text(&page, Role::Status, "Working more").expect("the busy region");
    assert_eq!(busy.value().as_deref(), Some("Working more"));
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_aria_notify_adds_a_transient_alert_and_removes_it() {
    let mut page = A11yPage::load_page("aria-notify.html");
    page.eval("notifyElement('Saved', 'normal')");
    page.spin_until(|page| with_value(page, "Saved").is_some());
    let first = with_value(&page, "Saved").expect("the announcement");
    assert_eq!(first.role(), Role::Status);
    assert_eq!(first.live(), Live::Polite);
    let first_id = first.locate().0;

    // The next announcement is the next update: the first transient node is gone and the same
    // text is announced again under a fresh id.
    page.eval("notifyElement('Saved', 'normal')");
    page.spin_until(|page| {
        with_value(page, "Saved").is_some_and(|node| node.locate().0 != first_id)
    });
    let second = with_value(&page, "Saved").expect("the second announcement");
    assert_ne!(second.locate().0, first_id);
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_aria_notify_priority_high_is_assertive() {
    let mut page = A11yPage::load_page("aria-notify.html");
    page.eval("notifyElement('Important', 'high')");
    page.spin_until(|page| with_value(page, "Important").is_some());
    let announcement = with_value(&page, "Important").expect("the announcement");
    assert_eq!(announcement.role(), Role::Alert);
    assert_eq!(announcement.live(), Live::Assertive);
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_aria_notify_exists_on_element_and_document() {
    let page = A11yPage::load_page("aria-notify.html");
    assert_eq!(page.eval("hasNotify()"), serde_json::Value::Bool(true));
}
