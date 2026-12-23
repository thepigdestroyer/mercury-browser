/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane perm-1, PERM-1 review round 2). Browser-level tests
// for the Permissions Policy wiring: a denied frame must stay denied when it
// navigates itself (hyperlink, window.open, reload), and the CSP form-action
// pre-navigation check must block a form submission. Run by `make engine-tests`.

//! Permissions Policy and CSP navigation checks in a real engine, one process per test.
mod common;

use std::time::{Duration, Instant};

use servo::{JSValue, LoadStatus, WebView, WebViewBuilder};
use url::Url;

use crate::common::{ServoTest, WebViewDelegateImpl, evaluate_javascript};

/// Percent-encode a document for a `data:` URL, so that a nested `data:` URL
/// (which already contains `%`) survives the round trip through an attribute.
///
/// Quotes are encoded too: the URL is embedded in JS and HTML strings.
fn data_url(html: &str) -> String {
    let mut encoded = String::new();
    for byte in html.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' => {
                encoded.push(byte as char)
            },
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    format!("data:text/html,{encoded}")
}

fn open_page(servo_test: &ServoTest, html: &str) -> (WebView, std::rc::Rc<WebViewDelegateImpl>) {
    let delegate = std::rc::Rc::new(WebViewDelegateImpl::default());
    let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
        .delegate(delegate.clone())
        .url(Url::parse(&data_url(html)).expect("data URL"))
        .build();
    let load = webview.clone();
    servo_test.spin(move || {
        !matches!(
            load.load_status(),
            LoadStatus::Complete | LoadStatus::Stopped
        )
    });
    delegate.reset();
    (webview, delegate)
}

/// Poll a JS expression until it is a non-null string, then return it.
fn wait_for_string(servo_test: &ServoTest, webview: &WebView, expression: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match evaluate_javascript(servo_test, webview.clone(), expression) {
            Ok(JSValue::String(value)) => return value,
            _ if Instant::now() > deadline => panic!("timed out waiting for {expression}"),
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// `document.fullscreenEnabled` reported by a frame after it navigates itself.
/// Fullscreen has the `'self'` default allowlist, so a cross-origin frame is
/// denied; the empty policy of a `LoadData` with no policy container would
/// enable it again.
#[test]
fn permissions_policy_denied_frame_keeps_policy_across_navigations() {
    let servo_test = ServoTest::new();

    let target = |id: &str| {
        data_url(&format!(
            "<!DOCTYPE html><script>parent.postMessage({{id: '{id}', value: String(document.fullscreenEnabled)}}, '*')</script>"
        ))
    };
    let link_target = target("link");
    let open_target = target("open");

    let link_frame = data_url(&format!(
        "<!DOCTYPE html><a id='go' href='{link_target}'>go</a>\
         <script>window.onload = () => document.getElementById('go').click()</script>"
    ));
    let open_frame = data_url(&format!(
        "<!DOCTYPE html><script>window.onload = () => window.open('{open_target}', '_self')</script>"
    ));
    let reload_frame = data_url(&format!(
        "<!DOCTYPE html><script>\
           if (location.hash === '#again') {{\
             parent.postMessage({{id: 'reload', value: String(document.fullscreenEnabled)}}, '*');\
           }} else {{\
             location.hash = '#again'; location.reload();\
           }}\
         </script>"
    ));

    let parent = format!(
        "<!DOCTYPE html><body><script>\
           window.__results = {{}};\
           addEventListener('message', (event) => {{\
             if (event.data && event.data.id) window.__results[event.data.id] = event.data.value;\
           }});\
           for (const src of ['{link_frame}', '{open_frame}', '{reload_frame}']) {{\
             const frame = document.createElement('iframe');\
             frame.src = src;\
             document.body.appendChild(frame);\
           }}\
         </script>"
    );

    let (webview, _delegate) = open_page(&servo_test, &parent);

    for id in ["link", "open", "reload"] {
        let value = wait_for_string(
            &servo_test,
            &webview,
            &format!("window.__results['{id}'] ?? null"),
        );
        assert_eq!(
            value, "false",
            "a denied frame regained fullscreen after the {id} navigation"
        );
    }
}

/// A form submission is a navigation request, so CSP `form-action` must block it
/// before it loads. The page without the CSP is the positive control: it must
/// navigate, or a silently broken form would pass as "blocked".
#[test]
fn csp_form_action_blocks_a_form_submission() {
    let servo_test = ServoTest::new();

    let open = |csp: &str| {
        let page = format!(
            "<!DOCTYPE html><head>{csp}</head><body>\
             <form id='f' action='about:blank' method='get'><input name='q' value='1'></form>"
        );
        let url = Url::parse(&data_url(&page)).expect("data URL");
        let delegate = std::rc::Rc::new(WebViewDelegateImpl::default());
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .delegate(delegate)
            .url(url.clone())
            .build();
        let load = webview.clone();
        servo_test.spin(move || {
            !matches!(
                load.load_status(),
                LoadStatus::Complete | LoadStatus::Stopped
            )
        });
        (webview, url)
    };
    let submit = |webview: &WebView| {
        evaluate_javascript(
            &servo_test,
            webview.clone(),
            "document.getElementById('f').submit()",
        )
        .expect("submit");
    };

    // The control: without the CSP, the form navigates away from the page.
    let (control, control_url) = open("");
    submit(&control);
    let start = Instant::now();
    servo_test.spin(|| {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the control form never navigated"
        );
        control.url().as_ref() == Some(&control_url)
    });
    let control_time = start.elapsed();

    // The same form with `form-action 'none'` must not navigate.
    let (blocked, blocked_url) =
        open("<meta http-equiv='Content-Security-Policy' content=\"form-action 'none'\">");
    submit(&blocked);
    let deadline = Instant::now() + control_time + Duration::from_secs(1);
    servo_test.spin(|| {
        assert!(
            blocked.url().as_ref() == Some(&blocked_url),
            "a form submission with form-action 'none' was not blocked: {:?}",
            blocked.url()
        );
        Instant::now() < deadline
    });
}
