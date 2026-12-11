/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane scr-1, SCR-1 T7). Engine rows for ED20 (smooth scrolling) and ED21
// (scroll anchoring): a real headless webview, one row per test. Kept out of Servo's own test
// files so that a Servo bump does not conflict with them. Run by `make engine-tests`, one test
// per process (Servo allows one engine per process).

//! Mercury scrolling tests: smooth scrolling (ED20) and scroll anchoring (ED21).

mod common;

use std::rc::Rc;

use servo::{JSValue, Preferences, Scroll, WebView, WebViewBuilder, WebViewPoint, WebViewVector};
use url::Url;
use webrender_api::units::{DevicePoint, DeviceVector2D};

use crate::common::{
    ServoTest, WebViewDelegateImpl, evaluate_javascript,
    show_webview_and_wait_for_rendering_to_be_ready,
};

/// A page tall enough to scroll 500 px in the 500 x 500 test viewport, recording every scroll
/// position and the number of `scrollend` events.
const SMOOTH_PAGE: &str = "<!DOCTYPE html>\
    <style>body { margin: 0 } #tall { height: 5000px; background: green }</style>\
    <div id=tall></div>\
    <script>\
    window.samples = [];\
    window.ends = 0;\
    addEventListener('scroll', () => window.samples.push(scrollY));\
    addEventListener('scrollend', () => window.ends++);\
    </script>";

/// The smooth page with an inner `overflow: auto` scroller of 200 x 200 px.
const INNER_PAGE: &str = "<!DOCTYPE html>\
    <style>body { margin: 0 }\
    #inner { width: 200px; height: 200px; overflow: auto }\
    #inner-content { height: 3000px; background: green }</style>\
    <div id=inner><div id=inner-content></div></div>\
    <div style=\"height: 3000px\"></div>\
    <script>\
    window.samples = [];\
    window.ends = 0;\
    addEventListener('scrollend', () => window.ends++);\
    </script>";

/// A page whose 300 px top spacer can grow: inserting content above the anchor must not move the
/// visible content. The anchor is the first fully visible candidate after scrolling to 300.
const ANCHOR_PAGE: &str = "<!DOCTYPE html>\
    <style>body { margin: 0 }\
    #spacer { height: 300px }\
    #anchor { height: 100px; background: red }\
    #tall { height: 5000px; background: green }</style>\
    <div id=spacer></div>\
    <div id=anchor></div>\
    <div id=tall></div>";

/// The anchor page with an inner `overflow: auto` scroller.
const INNER_ANCHOR_PAGE: &str = "<!DOCTYPE html>\
    <style>body { margin: 0 }\
    #inner { width: 200px; height: 200px; overflow: auto }\
    #inner-spacer { height: 300px }\
    #inner-anchor { height: 100px; background: red }\
    #inner-tall { height: 3000px; background: green }</style>\
    <div id=inner>\
      <div id=inner-spacer></div>\
      <div id=inner-anchor></div>\
      <div id=inner-tall></div>\
    </div>";

struct ScrollingTest {
    servo_test: ServoTest,
    webview: WebView,
    delegate: Rc<WebViewDelegateImpl>,
}

impl ScrollingTest {
    fn new(body: &str) -> Self {
        Self::with_preferences(body, Preferences::default())
    }

    fn with_preferences(body: &str, mut preferences: Preferences) -> Self {
        preferences.network_http_proxy_uri = String::new();
        preferences.network_https_proxy_uri = String::new();
        let servo_test = ServoTest::new_with_builder(|builder| builder.preferences(preferences));
        let delegate = Rc::new(WebViewDelegateImpl::default());
        // `#` (a CSS id selector) starts the fragment of a data URL, so it is escaped, or the
        // page would be cut at the first style rule. `%` first, so the escape is not re-escaped.
        let body = body.replace('%', "%25").replace('#', "%23");
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .delegate(delegate.clone())
            .url(Url::parse(format!("data:text/html,{body}").as_str()).unwrap())
            .build();
        show_webview_and_wait_for_rendering_to_be_ready(&servo_test, &webview, &delegate);
        Self {
            servo_test,
            webview,
            delegate,
        }
    }

    fn eval(&self, script: impl ToString) -> JSValue {
        evaluate_javascript(&self.servo_test, self.webview.clone(), script)
            .expect("JS evaluation should not fail")
    }

    fn eval_string(&self, script: impl ToString) -> String {
        let JSValue::String(value) = self.eval(script) else {
            panic!("Should get a string from JS");
        };
        value
    }

    fn eval_number(&self, script: impl ToString) -> f64 {
        let JSValue::Number(value) = self.eval(script) else {
            panic!("Should get a number from JS");
        };
        value
    }

    /// The recorded `scrollY` samples as numbers.
    fn samples(&self) -> Vec<f64> {
        let JSValue::Array(values) = self.eval("window.samples") else {
            panic!("samples should be an array");
        };
        values
            .into_iter()
            .map(|value| match value {
                JSValue::Number(number) => number,
                _ => panic!("a sample should be a number"),
            })
            .collect()
    }

    /// Wait for one rendering update (a frame), so that `requestAnimationFrame` callbacks and the
    /// scroll steps run. The style toggle makes sure the frame is produced.
    fn wait_for_a_frame(&self) {
        self.delegate.new_frame_ready.set(false);
        self.eval(
            "requestAnimationFrame(() => { \
               document.body.style.outline = document.body.style.outline ? '' : '1px solid red'; \
             });",
        );
        self.servo_test
            .spin(|| !self.delegate.new_frame_ready.get());
    }

    /// Wait for `script` (a boolean JS expression) to become true, one frame at a time.
    fn wait_until(&self, what: &str, script: &str) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            if self.eval(script) == JSValue::Boolean(true) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {what}"
            );
            self.wait_for_a_frame();
        }
    }
}

// ---- ED20: smooth scrolling ----------------------------------------------------------------

#[test]
fn smooth_scroll_animates() {
    let test = ScrollingTest::new(SMOOTH_PAGE);
    test.eval("scrollTo({top: 500, behavior: 'smooth'});");
    test.wait_until("the smooth scroll to reach 500", "scrollY === 500");
    test.wait_for_a_frame();

    let samples = test.samples();
    assert!(
        samples.windows(2).all(|pair| pair[0] <= pair[1]),
        "scrollY must not go backwards: {samples:?}"
    );
    assert!(
        samples.iter().any(|y| *y > 0.0 && *y < 500.0),
        "at least one intermediate position: {samples:?}"
    );
    assert_eq!(samples.last(), Some(&500.0));
}

#[test]
fn smooth_scroll_fires_scrollend_once() {
    let test = ScrollingTest::new(SMOOTH_PAGE);
    test.eval("scrollTo({top: 500, behavior: 'smooth'});");
    test.wait_until("the scrollend of the smooth scroll", "window.ends >= 1");
    test.wait_for_a_frame();
    assert_eq!(test.eval_number("window.ends"), 1.0);
    assert_eq!(test.eval_number("scrollY"), 500.0);
}

#[test]
fn smooth_scroll_clamps() {
    let test = ScrollingTest::new(SMOOTH_PAGE);
    let max = test.eval_number("document.documentElement.scrollHeight - innerHeight");
    assert!(max > 0.0);
    test.eval("scrollTo({top: 1e9, behavior: 'smooth'});");
    test.wait_until(
        "the scrollend of the clamped smooth scroll",
        "window.ends >= 1",
    );
    assert_eq!(test.eval_number("scrollY"), max);
}

#[test]
fn instant_never_animates() {
    let test = ScrollingTest::new(SMOOTH_PAGE);
    test.eval("scrollTo({top: 500, behavior: 'instant'});");
    assert_eq!(test.eval_number("scrollY"), 500.0);
    // The scroll event of the instant scroll may fire, but no sampled position is in between.
    test.wait_for_a_frame();
    test.wait_for_a_frame();
    assert_eq!(test.eval_number("window.ends"), 1.0);
    let samples = test.samples();
    assert!(
        samples.iter().all(|y| *y == 500.0),
        "no intermediate position: {samples:?}"
    );
}

#[test]
fn scroll_behavior_css_animates() {
    // The property is behind Stylo's `layout.css.scroll-behavior.enabled`; the browser turns
    // it on in `talaria-servo/src/engine_prefs.rs`, which the test harness does not apply.
    let mut preferences = Preferences::default();
    preferences.stylo_prefs = "layout.css.scroll-behavior.enabled=true".to_owned();
    let test = ScrollingTest::with_preferences(SMOOTH_PAGE, preferences);
    test.eval("document.documentElement.style.scrollBehavior = 'smooth';");
    // behavior 'auto': the computed scroll-behavior decides.
    test.eval("scrollTo({top: 500});");
    test.wait_until(
        "the scrollend of the CSS-driven smooth scroll",
        "window.ends >= 1",
    );
    assert_eq!(test.eval_number("scrollY"), 500.0);
    let samples = test.samples();
    assert!(
        samples.iter().any(|y| *y > 0.0 && *y < 500.0),
        "at least one intermediate position: {samples:?}"
    );
}

#[test]
fn smooth_scroll_is_interrupted() {
    let test = ScrollingTest::new(SMOOTH_PAGE);
    test.eval("scrollTo({top: 1000, behavior: 'smooth'});");
    test.eval("requestAnimationFrame(() => scrollTo({top: 50, behavior: 'smooth'}));");
    test.wait_until("the scrollend of the retargeted scroll", "window.ends >= 1");
    test.wait_for_a_frame();
    assert_eq!(test.eval_number("scrollY"), 50.0);
    assert_eq!(
        test.eval_number("window.ends"),
        1.0,
        "one scrollend for the interrupted and retargeted scroll"
    );
}

#[test]
fn user_scroll_cancels_smooth() {
    let test = ScrollingTest::new(SMOOTH_PAGE);
    test.eval("scrollTo({top: 500, behavior: 'smooth'});");
    test.wait_for_a_frame();
    test.webview.notify_scroll_event(
        Scroll::Delta(WebViewVector::Device(DeviceVector2D::new(0.0, 120.0))),
        WebViewPoint::Device(DevicePoint::zero()),
    );
    test.wait_for_a_frame();
    test.wait_for_a_frame();
    let after_the_user_scroll = test.eval_number("scrollY");
    for _ in 0..5 {
        test.wait_for_a_frame();
    }
    assert_eq!(
        test.eval_number("scrollY"),
        after_the_user_scroll,
        "the animation must not move the page after a user scroll"
    );
    assert!(after_the_user_scroll > 0.0);
    assert!(after_the_user_scroll < 500.0);
}

#[test]
fn removed_element_stops_animation() {
    let test = ScrollingTest::new(INNER_PAGE);
    test.eval("document.getElementById('inner').scrollTo({top: 1000, behavior: 'smooth'});");
    test.eval("document.getElementById('inner').remove();");
    for _ in 0..30 {
        test.wait_for_a_frame();
    }
    // The animation of the removed element is dropped: it never scrolls the viewport, and the
    // engine is still alive.
    assert_eq!(test.eval_number("scrollY"), 0.0);
    assert_eq!(test.eval_string("'alive'"), "alive");
}

#[test]
fn smooth_scrolling_pref_off_is_instant() {
    let mut preferences = Preferences::default();
    preferences.dom_smooth_scrolling_enabled = false;
    let test = ScrollingTest::with_preferences(SMOOTH_PAGE, preferences);
    test.eval("scrollTo({top: 500, behavior: 'smooth'});");
    assert_eq!(test.eval_number("scrollY"), 500.0);
}

// ---- ED21: scroll anchoring ----------------------------------------------------------------

#[test]
fn content_inserted_above_the_viewport_is_anchored() {
    let test = ScrollingTest::new(ANCHOR_PAGE);
    test.eval("scrollTo(0, 300);");
    test.wait_for_a_frame();
    // A script scroll suppresses the next anchoring pass (CSS Scroll Anchoring 1): this reflow
    // consumes the suppression without moving anything.
    test.eval("document.body.appendChild(document.createElement('div'));");
    test.wait_for_a_frame();
    assert_eq!(test.eval_number("scrollY"), 300.0);

    // 500 px inserted above the anchor: the offset grows by 500 so the content stays still.
    test.eval("document.getElementById('spacer').style.height = '800px';");
    test.wait_for_a_frame();
    assert_eq!(test.eval_number("scrollY"), 800.0);
}

#[test]
fn inner_scroller_is_anchored() {
    let test = ScrollingTest::new(INNER_ANCHOR_PAGE);
    test.eval("document.getElementById('inner').scrollTo(0, 300);");
    test.wait_for_a_frame();
    test.eval("document.getElementById('inner').appendChild(document.createElement('div'));");
    test.wait_for_a_frame();
    assert_eq!(
        test.eval_number("document.getElementById('inner').scrollTop"),
        300.0
    );

    test.eval("document.getElementById('inner-spacer').style.height = '800px';");
    test.wait_for_a_frame();
    assert_eq!(
        test.eval_number("document.getElementById('inner').scrollTop"),
        800.0
    );
}

#[test]
fn script_scroll_is_not_re_anchored() {
    let test = ScrollingTest::new(ANCHOR_PAGE);
    test.eval("scrollTo(0, 300);");
    // Same frame: the insertion reflow is the next anchoring pass and is suppressed.
    test.eval("document.getElementById('spacer').style.height = '800px';");
    test.wait_for_a_frame();
    assert_eq!(test.eval_number("scrollY"), 300.0);
}

#[test]
fn removed_anchor_does_not_jump() {
    let test = ScrollingTest::new(ANCHOR_PAGE);
    test.eval("scrollTo(0, 300);");
    test.wait_for_a_frame();
    test.eval("document.body.appendChild(document.createElement('div'));");
    test.wait_for_a_frame();
    // The anchor disappears and content is inserted above, in one reflow: no adjustment.
    test.eval("document.getElementById('anchor').remove();");
    test.eval("document.getElementById('spacer').style.height = '800px';");
    test.wait_for_a_frame();
    assert_eq!(test.eval_number("scrollY"), 300.0);
}

#[test]
fn scroll_anchoring_pref_off_does_not_anchor() {
    let mut preferences = Preferences::default();
    preferences.layout_css_scroll_anchoring_enabled = false;
    let test = ScrollingTest::with_preferences(ANCHOR_PAGE, preferences);
    test.eval("scrollTo(0, 300);");
    test.wait_for_a_frame();
    test.eval("document.body.appendChild(document.createElement('div'));");
    test.wait_for_a_frame();
    test.eval("document.getElementById('spacer').style.height = '800px';");
    test.wait_for_a_frame();
    assert_eq!(test.eval_number("scrollY"), 300.0);
}

// `overflow_anchor_none_excludes` needs `overflow-anchor` in Servo's Stylo (SCR-1 T5, OD-10).
