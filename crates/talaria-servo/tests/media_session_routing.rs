// SPDX-License-Identifier: MPL-2.0
//! MED-7: a media-session action belongs to the web view it was sent from.
//! Ignored: it starts an engine (a software GL context, no window); run with
//! `--ignored --test-threads=1` and the GStreamer environment.

mod common;

use std::rc::Rc;
use std::time::{Duration, Instant};

use common::{ServoTest, WebViewDelegateImpl, evaluate_javascript};
use servo::{MediaSessionActionType, WebView, WebViewBuilder};
use url::Url;

/// Spin the engine until `condition` holds; false if it does not within a minute.
///
/// `ServoTest::spin` loops forever; a test that waits for a callback a broken engine never makes
/// should fail, not hang the suite.
fn spin_until(servo_test: &ServoTest, condition: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !condition() {
        if Instant::now() >= deadline {
            return false;
        }
        servo_test.servo.spin_event_loop();
        std::thread::sleep(Duration::from_millis(1));
    }
    true
}

struct Page {
    webview: WebView,
    delegate: Rc<WebViewDelegateImpl>,
}

impl Page {
    /// A page that claims a media session and answers `nexttrack` by claiming another one,
    /// so a handled action is visible as a second media-session event.
    fn start(servo_test: &ServoTest, name: &str) -> Self {
        let delegate = Rc::new(WebViewDelegateImpl::default());
        let url = Url::parse(&format!(
            "data:text/html,<script>\
             navigator.mediaSession.metadata = new MediaMetadata({{ title: '{name}' }});\
             navigator.mediaSession.setActionHandler('nexttrack', () => {{\
                 navigator.mediaSession.metadata = new MediaMetadata({{ title: '{name}-handled' }});\
             }});\
             </script>"
        ))
        .expect("the data URL parses");
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .delegate(delegate.clone())
            .url(url)
            .build();
        Self { webview, delegate }
    }

    fn events(&self) -> usize {
        self.delegate.media_session_events.borrow().len()
    }
}

#[test]
#[ignore = "starts an engine: software GL context, no window; one engine per process"]
fn an_action_reaches_the_web_view_it_was_sent_from() {
    let servo_test = ServoTest::new_with_builder(|builder| builder);
    let page_a = Page::start(&servo_test, "a");
    let page_b = Page::start(&servo_test, "b");

    let both_claimed = spin_until(&servo_test, || page_a.events() > 0 && page_b.events() > 0);

    // Make B's session the last one deterministically. Upstream keeps one session for all web
    // views, so A's action would now go to B.
    let b_claimed_again = both_claimed
        && evaluate_javascript(
            &servo_test,
            page_b.webview.clone(),
            "navigator.mediaSession.metadata = new MediaMetadata({ title: 'b-last' })",
        )
        .is_ok()
        && spin_until(&servo_test, || page_b.events() >= 2);

    if b_claimed_again {
        page_a
            .webview
            .notify_media_session_action_event(MediaSessionActionType::NextTrack);
        // On the base, B takes the action and sends a third event; A never sends a second.
        spin_until(&servo_test, || page_a.events() >= 2 || page_b.events() >= 3);
    }

    let a_events = page_a.events();
    let b_events = page_b.events();
    let a_events_seen = format!("{:?}", page_a.delegate.media_session_events.borrow());
    let b_events_seen = format!("{:?}", page_b.delegate.media_session_events.borrow());
    drop(page_a);
    drop(page_b);

    // Servo's shutdown waits for a ShutdownComplete message that does not arrive in this headless
    // harness (the constellation has already exited), so dropping the engine hangs the process
    // after the result is known. The Makefile runs one engine test per process: leak it, and let
    // process exit tear the threads down. Assertions come after, so a failure still prints.
    std::mem::forget(servo_test);

    assert!(both_claimed, "both pages claimed a media session");
    assert!(b_claimed_again, "B claimed its media session a second time");
    assert_eq!(
        a_events, 2,
        "A handled the action it was sent: {a_events_seen}"
    );
    assert_eq!(b_events, 2, "B did not handle A's action: {b_events_seen}");
}
