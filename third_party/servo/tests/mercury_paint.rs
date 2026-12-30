/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file. Engine tests that look at the painted pixels: `mask-image`, and the styles of
// the page on inline SVG. Run by `make engine-tests`, one process per test.

//! Engine tests of what ends up on the screen.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use image::RgbaImage;
use servo::{WebView, WebViewBuilder};
use url::Url;

use crate::common::{
    ServoTest, WebViewDelegateImpl, evaluate_javascript,
    show_webview_and_wait_for_rendering_to_be_ready,
};

const WHITE: [u8; 3] = [255, 255, 255];
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 128, 0];
const BLUE: [u8; 3] = [0, 0, 255];

/// The left half is opaque and the right half is transparent.
const HALF_MASK: &str = "url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' \
     width='40' height='40'%3E%3Crect width='20' height='40'/%3E%3C/svg%3E\")";

struct Page {
    servo_test: ServoTest,
    webview: WebView,
}

impl Page {
    fn open(style: &str, body: &str) -> Self {
        let servo_test = ServoTest::new();
        let delegate = Rc::new(WebViewDelegateImpl::default());
        // `!important`, as the harness changes the background to get a frame.
        let html = format!(
            "<!DOCTYPE html><style>body {{ margin: 0; background: white !important }} \
             div, svg {{ position: absolute; top: 0; width: 40px; height: 40px }} {style}</style>\
             <body>{body}</body>"
        );
        let mut url = Url::parse("data:text/html;charset=utf-8,").unwrap();
        let encoded: String = html.bytes().map(|byte| format!("%{byte:02X}")).collect();
        url.set_path(&format!("text/html;charset=utf-8,{encoded}"));
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .delegate(delegate.clone())
            .url(url)
            .build();
        show_webview_and_wait_for_rendering_to_be_ready(&servo_test, &webview, &delegate);
        Self {
            servo_test,
            webview,
        }
    }

    fn screenshot(&self) -> RgbaImage {
        let result = Rc::new(RefCell::new(None));
        let callback_result = result.clone();
        self.webview.take_screenshot(None, move |image| {
            *callback_result.borrow_mut() = Some(image);
        });
        self.servo_test.spin(|| result.borrow().is_none());
        result
            .take()
            .expect("waited for it")
            .expect("the page can be captured")
    }

    fn run(&self, script: &str) {
        evaluate_javascript(&self.servo_test, self.webview.clone(), script)
            .expect("the script runs");
    }
}

#[track_caller]
fn assert_color(image: &RgbaImage, x: u32, y: u32, expected: [u8; 3]) {
    let [r, g, b, _] = image.get_pixel(x, y).0;
    let close = [r, g, b]
        .iter()
        .zip(expected)
        .all(|(actual, expected)| actual.abs_diff(expected) <= 3);
    assert!(
        close,
        "at {x},{y}: expected {expected:?}, got {:?}",
        [r, g, b]
    );
}

#[test]
fn test_mask_image_hides_what_it_does_not_cover() {
    let page = Page::open(
        &format!("div {{ background: blue; mask-image: {HALF_MASK} }}"),
        "<div></div>",
    );
    let image = page.screenshot();
    assert_color(&image, 10, 20, BLUE);
    assert_color(&image, 30, 20, WHITE);
}

#[test]
fn test_mask_size_position_and_repeat() {
    let page = Page::open(
        &format!(
            "div {{ background: blue; mask: {HALF_MASK} no-repeat }} \
             #small {{ mask-size: 20px 20px; mask-position: right bottom }} \
             #tiled {{ left: 50px; mask-size: 20px 20px; mask-repeat: repeat }}"
        ),
        "<div id=small></div><div id=tiled></div>",
    );
    let image = page.screenshot();
    assert_color(&image, 5, 5, WHITE);
    assert_color(&image, 25, 30, BLUE);
    assert_color(&image, 35, 30, WHITE);

    assert_color(&image, 55, 5, BLUE);
    assert_color(&image, 65, 5, WHITE);
    assert_color(&image, 75, 25, BLUE);
    assert_color(&image, 85, 25, WHITE);
}

#[test]
fn test_mask_gradient_fades_out() {
    let page = Page::open(
        "div { background: blue; mask-image: linear-gradient(to right, black, transparent) }",
        "<div></div>",
    );
    let image = page.screenshot();
    let red = |x| image.get_pixel(x, 20).0[0];
    assert!(red(1) < 30, "opaque at the start: {}", red(1));
    assert!(red(38) > 225, "transparent at the end: {}", red(38));
    assert!((red(20) as i32 - 128).abs() < 20, "half way: {}", red(20));
}

#[test]
fn test_mask_that_does_not_load_hides_the_element() {
    let page = Page::open(
        "div { background: blue; mask-image: url('data:image/png,broken') }",
        "<div></div>",
    );
    assert_color(&page.screenshot(), 20, 20, WHITE);
}

#[test]
fn test_inline_svg_uses_the_styles_of_the_page() {
    let page = Page::open(
        "#fill { fill: green } #color { left: 50px; color: red } \
         #child { left: 100px } #child rect { fill: blue }",
        "<svg id=fill><rect width=40 height=40 /></svg>\
         <svg id=color><rect width=40 height=40 fill=currentColor /></svg>\
         <svg id=child><rect width=40 height=40 fill=red /></svg>",
    );
    let image = page.screenshot();
    assert_color(&image, 20, 20, GREEN);
    assert_color(&image, 70, 20, RED);
    assert_color(&image, 120, 20, BLUE);
}

#[test]
fn test_inline_svg_is_painted_again_when_its_style_changes() {
    let page = Page::open(
        "svg { color: red } .on svg { color: green } \
         #child { left: 50px } .on #child rect { fill: blue }",
        "<svg><rect width=40 height=40 fill=currentColor /></svg>\
         <svg id=child><rect width=40 height=40 fill=red /></svg>",
    );
    let image = page.screenshot();
    assert_color(&image, 20, 20, RED);
    assert_color(&image, 70, 20, RED);

    page.run("document.body.className = 'on'");
    let image = page.screenshot();
    assert_color(&image, 20, 20, GREEN);
    assert_color(&image, 70, 20, BLUE);
}

#[test]
fn test_inline_svg_styles_reach_nested_shapes() {
    let page = Page::open(
        "#group g { fill: green } #hidden { left: 50px } .off { display: none } \
         #nested { left: 100px } #nested path { fill: blue }",
        "<svg id=group><g><rect width=40 height=40 /></g></svg>\
         <svg id=hidden><rect width=40 height=40 fill=green />\
         <g class=off><rect width=40 height=40 fill=red /></g></svg>\
         <svg id=nested><g fill=red><g><path d='M0 0h40v40H0z' /></g></g></svg>",
    );
    let image = page.screenshot();
    assert_color(&image, 20, 20, GREEN);
    assert_color(&image, 70, 20, GREEN);
    assert_color(&image, 120, 20, BLUE);
}

#[test]
fn test_svg_sprite_takes_the_color_of_where_it_is_used() {
    let page = Page::open(
        "#sprite { display: none } #one { color: green } #two { left: 50px; color: blue }",
        "<svg id=sprite><symbol id=icon><rect width=40 height=40 fill=currentColor /></symbol></svg>\
         <svg id=one><use href='#icon' /></svg><svg id=two><use href='#icon' /></svg>",
    );
    let image = page.screenshot();
    assert_color(&image, 20, 20, GREEN);
    assert_color(&image, 70, 20, BLUE);
}

#[test]
fn test_table_cell_stays_centred_when_a_script_replaces_its_content() {
    let page = Page::open(
        "table { border-collapse: collapse } tr { height: 60px } td { padding: 0; width: 40px } \
         td div { position: static; height: 20px }",
        "<table><tr><td id=cell><div style='background: red'></div></td></tr></table>",
    );
    let image = page.screenshot();
    assert_color(&image, 20, 10, WHITE);
    assert_color(&image, 20, 30, RED);
    assert_color(&image, 20, 50, WHITE);

    page.run(
        "document.getElementById('cell').innerHTML = \"<div style='background: blue'></div>\"",
    );
    let image = page.screenshot();
    assert_color(&image, 20, 10, WHITE);
    assert_color(&image, 20, 30, BLUE);
    assert_color(&image, 20, 50, WHITE);
}
