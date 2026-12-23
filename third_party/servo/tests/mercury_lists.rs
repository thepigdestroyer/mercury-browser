/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-1b, TXT-1b). The counter pass of `servo-layout` reads
// `<ol start|reversed>` and `<li value>` from the DOM, so a script change of one of them has to
// dirty the node for the list to renumber. These tests change the attributes of a loaded page and
// read where the text after the number is: it moves right when the number gets more digits. Run by
// `make engine-tests`.

//! Mercury list tests: a script change of `start`, `reversed` or `value` renumbers the list.

mod common;

use std::rc::Rc;

use servo::{JSValue, WebView, WebViewBuilder};
use url::Url;

use crate::common::{
    ServoTest, WebViewDelegateImpl, evaluate_javascript,
    show_webview_and_wait_for_rendering_to_be_ready,
};

struct ListTest {
    servo_test: ServoTest,
    webview: WebView,
}

impl ListTest {
    fn new(body: &str) -> Self {
        let servo_test = ServoTest::new();
        let delegate = Rc::new(WebViewDelegateImpl::default());
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .delegate(delegate.clone())
            .url(Url::parse(format!("data:text/html,{body}").as_str()).unwrap())
            .build();
        show_webview_and_wait_for_rendering_to_be_ready(&servo_test, &webview, &delegate);
        Self {
            servo_test,
            webview,
        }
    }

    fn eval(&self, script: impl ToString) -> JSValue {
        evaluate_javascript(&self.servo_test, self.webview.clone(), script)
            .expect("JS evaluation should not fail")
    }

    /// The x of the text after the number of an item: the wider the number, the further right.
    fn text_x(&self, id: &str) -> f64 {
        match self.eval(format!(
            "document.getElementById('{id}').getBoundingClientRect().x"
        )) {
            JSValue::Number(x) => x,
            other => panic!("expected a number, got {other:?}"),
        }
    }
}

/// The page of the tests: the `::before` of every item shows the `list-item` counter, and the span
/// after it is what is measured. `#reference` is a list that starts at 100, to know whether the
/// measurement can tell a wider number.
fn page(ol_attributes: &str, item_attributes: &str, items: usize) -> String {
    let mut body = format!(
        "<!DOCTYPE html>\
         <style>li::before {{ content: counter(list-item); }}</style>\
         <ol id=\"reference\" start=\"100\"><li><span id=\"reference-text\">x</span></li></ol>\
         <ol id=\"list\" {ol_attributes}>\
         <li id=\"item\" {item_attributes}><span id=\"text\">x</span></li>"
    );
    for index in 1..items {
        body.push_str(&format!("<li>item {index}</li>"));
    }
    body.push_str("</ol>");
    body
}

/// The span of `text` is further right in a list that starts at 100 than in one that starts at 1;
/// a page where that is not true cannot tell a renumbering from a stale layout.
fn assert_the_measurement_sees_a_wider_number(test: &ListTest, before: f64) {
    let reference = test.text_x("reference-text");
    assert!(
        reference > before,
        "a list that starts at 100 puts its text further right than one that starts at 1: \
         {before} vs {reference}"
    );
}

#[test]
fn test_a_script_change_of_start_renumbers_the_list() {
    let test = ListTest::new(&page("start=\"1\"", "", 1));
    let before = test.text_x("text");
    assert_the_measurement_sees_a_wider_number(&test, before);
    test.eval("document.getElementById('list').setAttribute('start', '100')");
    let after = test.text_x("text");
    let summary = test.eval(
        "(() => { const r = (id) => { const e = document.getElementById(id); const b = e.getBoundingClientRect(); \
         return id + '=' + b.x.toFixed(1) + ',' + b.width.toFixed(1) + ',' + e.offsetWidth + ',' + e.getClientRects().length; }; \
         return [r('reference-text'), r('text'), r('item'), r('list'), getComputedStyle(document.getElementById('list')).display].join(' '); })()",
    );
    assert!(
        after > before,
        "the item shows the new number after `start` changed: {before} -> {after}; {summary:?}"
    );
}

#[test]
fn test_a_script_change_of_value_and_reversed_renumbers_the_list() {
    // Reversed without a start: the first of three items is 3.
    let test = ListTest::new(&page("reversed", "", 3));
    let before = test.text_x("text");
    assert_the_measurement_sees_a_wider_number(&test, before);
    // Reversed with a start: the first item is 99.
    test.eval("document.getElementById('list').setAttribute('start', '99')");
    let after_start = test.text_x("text");
    assert!(
        after_start > before,
        "the first item counts down from `start`: {before} -> {after_start}"
    );
    // `<li value>` gives this item its own number, and the ones after it count from there.
    test.eval("document.getElementById('item').setAttribute('value', '55555')");
    let after_value = test.text_x("text");
    assert!(
        after_value > after_start,
        "the item shows its `value`: {after_start} -> {after_value}"
    );
}
