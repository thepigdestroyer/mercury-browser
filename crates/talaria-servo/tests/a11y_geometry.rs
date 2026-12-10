// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Node bounds in a headless Servo (A11Y-2, EE10): a `display: contents` node has the union of
//! its children's bounds, a rotated box has its axis-aligned bounding box, and a fixed header does
//! not move when the page scrolls.
//!
//! **Every test here starts a headless Servo, so every test is `#[ignore]`d** and named
//! `headless_servo_<what>`: run them with `make test-a11y-pages`.

mod common;

use accesskit::Role;
use common::a11y_harness::A11yPage;

#[track_caller]
fn assert_close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= 1.0,
        "{what}: {actual} is not {expected} (within 1 px)"
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_display_contents_has_the_union_of_its_children() {
    let page = A11yPage::load_page("geometry-contents.html");

    let a = page.node(page.find(Role::Image, "a"));
    let b = page.node(page.find(Role::Image, "b"));
    let contents = page.node(page.find(Role::Group, "contents"));

    let contents_bounds = contents.raw_bounds().expect("the contents node has bounds");
    let a_bounds = a.raw_bounds().expect("the first child has bounds");
    let b_bounds = b.raw_bounds().expect("the second child has bounds");
    assert_close(contents_bounds.x0, a_bounds.x0.min(b_bounds.x0), "left");
    assert_close(contents_bounds.y0, a_bounds.y0.min(b_bounds.y0), "top");
    assert_close(contents_bounds.x1, a_bounds.x1.max(b_bounds.x1), "right");
    assert_close(contents_bounds.y1, a_bounds.y1.max(b_bounds.y1), "bottom");
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_rotated_box_has_the_aabb() {
    let page = A11yPage::load_page("geometry-transform.html");
    let rotated = page.node(page.find(Role::Group, "rotated"));
    let bounds = rotated.raw_bounds().expect("the rotated node has bounds");
    // 100 x 40 rotated by 90 degrees: the AABB is 40 x 100.
    assert_close(bounds.width(), 40.0, "width");
    assert_close(bounds.height(), 100.0, "height");
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_fixed_header_has_no_scroll_translation() {
    let mut page = A11yPage::load_page("geometry-fixed.html");
    let before = page.node(page.find(Role::Heading, "Fixed header"));
    let before_bounds = before.raw_bounds().expect("the header has bounds");

    page.eval("scrollPage(500)");
    page.settle();

    let after = page.node(page.find(Role::Heading, "Fixed header"));
    let after_bounds = after.raw_bounds().expect("the header has bounds");
    assert_close(
        after_bounds.y0,
        before_bounds.y0,
        "the header's top does not move",
    );
    assert_eq!(
        after.direct_transform(),
        accesskit::Affine::IDENTITY,
        "a fixed header has no scroll translation"
    );
}
