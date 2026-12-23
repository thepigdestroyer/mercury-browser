// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The cost of keeping the accessibility tree current on a 10,000-node page (A11Y-2, EE11). The
//! numbers are printed, not asserted on this Mac (the plan's acceptance is "measured" or "not
//! measured"); the only assertion is that one text change sends a small update (fewer than 50
//! nodes), which is what damage scoping and coalescing buy.
//!
//! **Every test here starts a headless Servo, so every test is `#[ignore]`d** and named
//! `headless_servo_<what>`: run them with `make test-a11y-pages`.

mod common;

use std::time::Instant;

use common::a11y_harness::A11yPage;

/// The largest update one text change may send.
const MAX_TEXT_CHANGE_NODES: usize = 50;

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_perf_10k_prints_counters() {
    let start = Instant::now();
    let mut page = A11yPage::load_page("perf-10k.html");
    let first_tree_ms = start.elapsed().as_millis();
    let first_tree_nodes: usize = page.update_node_counts().iter().sum();
    let first_tree_updates = page.updates_applied();
    println!(
        "perf: first tree: {first_tree_nodes} nodes in {first_tree_updates} updates, {first_tree_ms} ms"
    );

    // One text change: a small, targeted update.
    page.reset_update_node_counts();
    let before = page.updates_applied();
    let start = Instant::now();
    page.eval("changeOneText()");
    page.settle();
    let text_ms = start.elapsed().as_millis();
    let text_updates = page.updates_applied() - before;
    let text_nodes: usize = page.update_node_counts().iter().sum();
    println!("perf: one text change: {text_nodes} nodes in {text_updates} updates, {text_ms} ms");
    assert!(
        page.update_node_counts()
            .iter()
            .all(|count| *count < MAX_TEXT_CHANGE_NODES),
        "one text change sends small updates, not a whole tree: {:?}",
        page.update_node_counts()
    );

    // One relayout: scroll a scroller and change a style that forces layout.
    page.reset_update_node_counts();
    let before = page.updates_applied();
    let start = Instant::now();
    page.eval("document.getElementById('scroller-a').scrollTop = 100");
    page.settle();
    let relayout_ms = start.elapsed().as_millis();
    let relayout_updates = page.updates_applied() - before;
    let relayout_nodes: usize = page.update_node_counts().iter().sum();
    println!(
        "perf: one relayout: {relayout_nodes} nodes in {relayout_updates} updates, {relayout_ms} ms"
    );

    // 60 frames of an animation, coalesced.
    page.reset_update_node_counts();
    let before = page.updates_applied();
    page.eval("startAnimation()");
    let start = Instant::now();
    while start.elapsed().as_millis() < 1000 {
        page.servo_test().servo().spin_event_loop();
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    page.settle();
    let animation_updates = page.updates_applied() - before;
    let animation_nodes: usize = page.update_node_counts().iter().sum();
    println!(
        "perf: 60 animated frames: {animation_nodes} nodes in {animation_updates} updates, {} ms",
        start.elapsed().as_millis()
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_layout_only_damage_is_coalesced() {
    let mut page = A11yPage::load_page("perf-10k.html");
    page.eval("startAnimation()");
    page.reset_update_node_counts();
    let before = page.updates_applied();
    let start = Instant::now();
    while start.elapsed().as_millis() < 1000 {
        page.servo_test().servo().spin_event_loop();
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    page.eval("document.getElementById('animating').style.animation = 'none'");
    page.settle();
    let updates = page.updates_applied() - before;
    println!("perf: coalesced animation updates in 1 s: {updates}");
    assert!(
        updates >= 2,
        "the animation kept producing updates (and the trailing edge sends the last one), got {updates}"
    );
    assert!(
        updates <= 5,
        "60 frames of layout-only damage are coalesced to at most 5 updates in 1 s, got {updates}"
    );
}
