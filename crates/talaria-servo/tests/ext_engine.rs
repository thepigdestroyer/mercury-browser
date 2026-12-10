// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! User scripts in a headless Servo (EE20): URL filtering, the three injection points, frames,
//! `about:blank` and the world rule. The harness is `common/mod.rs` (Servo's own test harness,
//! adapted by a11y-1).
//!
//! **Every test here starts a headless Servo**, so every test is `#[ignore]`d and named
//! `headless_servo_<what>`: `SoftwareRenderingContext` is a GL context, and a machine whose GPU
//! cannot be used (or a locked screen) hangs on it. The spec wanted them `#[ignore]`-free with a
//! `make test-ext-engine`; they keep the a11y precedent's `#[ignore]` instead so that `make test`
//! can never hang a train (recorded in the lane report). They compile everywhere and run with
//! `cargo test --release -p talaria-servo --test ext_engine -- --ignored --test-threads=1`
//! (Servo's tests run serially on one thread).

mod common;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::time::{Duration, Instant};

use common::{ServoTest, WebViewDelegateImpl, evaluate_javascript};
use servo::{
    InjectionOptions, Preferences, RunAt, ScriptWorld, UserContentManager, UserScript, WebView,
    WebViewBuilder,
};

/// How long a test waits for a page-side effect before it fails.
const BUDGET: Duration = Duration::from_secs(20);

/// A tiny HTTP server for the fixture pages, on a random port of the loopback address.
struct TestServer {
    port: u16,
}

impl TestServer {
    fn start(pages: &[(&str, &str)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
        let port = listener.local_addr().expect("the address is known").port();
        let pages: HashMap<String, String> = pages
            .iter()
            .map(|(path, body)| ((*path).to_owned(), (*body).to_owned()))
            .collect();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    continue;
                };
                let mut reader = BufReader::new(stream.try_clone().expect("the stream clones"));
                let mut request_line = String::new();
                let _ = reader.read_line(&mut request_line);
                let path = request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_owned();
                let body = pages
                    .get(&path)
                    .cloned()
                    .unwrap_or_else(|| "<!doctype html><title>not found</title>".to_owned());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self { port }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

/// One script for the manager, with the options of a new-style registration.
fn user_script(source: &str, run_at: RunAt) -> UserScript {
    UserScript::new(source.to_owned(), None).with_injection(InjectionOptions {
        matches: vec!["http://127.0.0.1:*/*".to_owned()],
        run_at,
        all_frames: true,
        ..Default::default()
    })
}

struct ExtPage {
    // Dropped first, before the Servo that owns it (fields drop in order).
    webview: WebView,
    _delegate: Rc<WebViewDelegateImpl>,
    _manager: Rc<UserContentManager>,
    servo_test: ServoTest,
}

impl ExtPage {
    fn load(url: &str, scripts: Vec<UserScript>) -> Self {
        let servo_test = ServoTest::new_with_builder(|builder| {
            builder.preferences(Preferences {
                // The pages are on loopback: a proxy would only interfere.
                network_http_proxy_uri: String::new(),
                network_https_proxy_uri: String::new(),
                ..Preferences::default()
            })
        });
        let manager = Rc::new(UserContentManager::new(servo_test.servo()));
        for script in scripts {
            manager.add_script(Rc::new(script));
        }
        let delegate = Rc::new(WebViewDelegateImpl::default());
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .delegate(delegate.clone())
            .user_content_manager(Rc::clone(&manager))
            .url(url.parse().expect("the test URL parses"))
            .build();
        Self {
            webview,
            _delegate: delegate,
            _manager: manager,
            servo_test,
        }
    }

    fn eval(&self, script: &str) -> String {
        match evaluate_javascript(&self.servo_test, self.webview.clone(), script) {
            Ok(servo::JSValue::String(text)) => text,
            other => panic!("expected a string from {script:?}, got {other:?}"),
        }
    }

    /// Evaluate until `done` accepts the value or [`BUDGET`] runs out (iframes load later).
    fn eval_until(&self, script: &str, done: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + BUDGET;
        loop {
            let value = self.eval(script);
            if done(&value) {
                return value;
            }
            assert!(
                Instant::now() < deadline,
                "the page never reached the expected state; last value: {value}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The frame tree of the web view (EE31).
    fn frames(&self) -> Vec<servo::FrameInfo> {
        let frames: Rc<RefCell<Option<Vec<servo::FrameInfo>>>> = Rc::default();
        let callback = Rc::clone(&frames);
        self.webview
            .frames(move |result| *callback.borrow_mut() = Some(result));
        self.servo_test.spin(|| frames.borrow().is_none());
        frames.borrow_mut().take().unwrap_or_default()
    }

    /// The frames, once `done` accepts them (a nested iframe is in the constellation later).
    fn frames_until(&self, done: impl Fn(&[servo::FrameInfo]) -> bool) -> Vec<servo::FrameInfo> {
        let deadline = Instant::now() + BUDGET;
        loop {
            let frames = self.frames();
            if done(&frames) {
                return frames;
            }
            assert!(
                Instant::now() < deadline,
                "the frame tree never reached the expected shape: {frames:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Evaluate in one frame and world (EE31).
    fn eval_in_frame(
        &self,
        target: servo::FrameTarget,
        world: servo::EvalWorld,
        script: &str,
    ) -> Result<servo::JSValue, servo::JavaScriptEvaluationError> {
        let result: Rc<RefCell<Option<Result<servo::JSValue, servo::JavaScriptEvaluationError>>>> =
            Rc::default();
        let callback = Rc::clone(&result);
        self.webview
            .evaluate_javascript_in_frame(target, world, script, move |value| {
                *callback.borrow_mut() = Some(value)
            });
        self.servo_test.spin(|| result.borrow().is_none());
        result
            .borrow_mut()
            .take()
            .unwrap_or(Err(servo::JavaScriptEvaluationError::InternalError))
    }
}

/// The page every injection test uses: it records its own events next to the scripts' ones.
const PAGE: &str = r#"<!doctype html>
<html><head><script>
window.__events = window.__events || [];
window.__events.push("page-head:" + document.readyState);
document.addEventListener("DOMContentLoaded", () => window.__events.push("dcl"));
window.addEventListener("load", () => window.__events.push("load"));
</script></head><body><p>ext engine</p></body></html>"#;

fn event_script(label: &str) -> String {
    format!(
        "window.__events = window.__events || []; window.__events.push(\"ext-{label}:\" + document.readyState);"
    )
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_start_end_and_idle_run_in_order_at_their_points() {
    let server = TestServer::start(&[("/page.html", PAGE)]);
    let page = ExtPage::load(
        &server.url("/page.html"),
        vec![
            user_script(&event_script("start"), RunAt::DocumentStart),
            user_script(&event_script("end"), RunAt::DocumentEnd),
            user_script(&event_script("idle"), RunAt::DocumentIdle),
        ],
    );
    let events = page.eval_until("window.__events.join(',')", |value| value.contains("idle"));
    // Start runs before the page's first script, end before DOMContentLoaded, idle after load.
    assert_eq!(
        events,
        "ext-start:loading,page-head:loading,ext-end:interactive,dcl,load,ext-idle:complete"
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_a_script_for_another_url_never_runs() {
    let server = TestServer::start(&[("/page.html", PAGE)]);
    let mut elsewhere = user_script(&event_script("elsewhere"), RunAt::DocumentStart);
    elsewhere =
        UserScript::new(elsewhere.script().clone(), None).with_injection(InjectionOptions {
            matches: vec!["http://other.example/*".to_owned()],
            run_at: RunAt::DocumentStart,
            ..Default::default()
        });
    let page = ExtPage::load(
        &server.url("/page.html"),
        vec![
            elsewhere,
            user_script(&event_script("here"), RunAt::DocumentStart),
        ],
    );
    let events = page.eval_until("window.__events.join(',')", |value| value.contains("here"));
    assert!(events.contains("ext-here:loading"), "{events}");
    assert!(!events.contains("elsewhere"), "{events}");
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_all_frames_false_skips_an_iframe_and_true_reaches_it() {
    let frame = "<!doctype html><script>parent.__frameRan = (parent.__frameRan || 0) + 1;</script>";
    let page = "<!doctype html><iframe src=\"/frame.html\"></iframe>";
    let server = TestServer::start(&[("/page.html", page), ("/frame.html", frame)]);

    // The script counts its runs in the top window: the top frame itself, and the iframe when
    // it is allowed.
    let counting_script = "parent.__extRuns = (parent.__extRuns || 0) + 1;";
    let options = |all_frames: bool| InjectionOptions {
        matches: vec!["http://127.0.0.1:*/*".to_owned()],
        run_at: RunAt::DocumentStart,
        all_frames,
        ..Default::default()
    };

    let top_only = ExtPage::load(
        &server.url("/page.html"),
        vec![UserScript::new(counting_script.to_owned(), None).with_injection(options(false))],
    );
    // The frame's own script ran, but no user script reached it.
    top_only.eval_until("String(parent.__frameRan)", |value| value == "1");
    assert_eq!(top_only.eval("String(window.__extRuns)"), "1");

    let every_frame = ExtPage::load(
        &server.url("/page.html"),
        vec![UserScript::new(counting_script.to_owned(), None).with_injection(options(true))],
    );
    every_frame.eval_until("String(parent.__frameRan)", |value| value == "1");
    // The script ran in the top frame and in the iframe: two runs, counted in the top window.
    let runs = every_frame.eval_until("String(window.__extRuns)", |value| value == "2");
    assert_eq!(runs, "2");
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_an_initial_about_blank_frame_gets_the_script_with_match_about_blank() {
    let page = "<!doctype html><iframe></iframe>";
    let server = TestServer::start(&[("/page.html", page)]);
    let script = UserScript::new(
        "parent.__blankRan = (parent.__blankRan || 0) + 1;".to_owned(),
        None,
    )
    .with_injection(InjectionOptions {
        matches: vec!["http://127.0.0.1:*/*".to_owned()],
        run_at: RunAt::DocumentStart,
        all_frames: true,
        match_about_blank: true,
        ..Default::default()
    });
    let page = ExtPage::load(&server.url("/page.html"), vec![script]);
    assert_eq!(
        page.eval_until("String(window.__blankRan)", |value| value == "1"),
        "1"
    );
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_an_isolated_script_never_leaks_into_the_page_world() {
    let server = TestServer::start(&[("/page.html", PAGE)]);
    let isolated = UserScript::new("window.__extLeak = 1;".to_owned(), None).with_injection(
        InjectionOptions {
            matches: vec!["http://127.0.0.1:*/*".to_owned()],
            run_at: RunAt::DocumentStart,
            world: ScriptWorld::Isolated,
            ..Default::default()
        },
    );
    let page = ExtPage::load(&server.url("/page.html"), vec![isolated]);
    // The page's own script has run by the time the load is complete, and the page world never
    // saw the isolated script (spec D6: it is skipped until EE21, never run in the page world).
    assert_eq!(page.eval("String(window.__extLeak)"), "undefined");
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_frames_lists_a_nested_iframe_with_the_right_parent() {
    let page = "<!doctype html><iframe src=\"/frame1.html\"></iframe>";
    let frame1 = "<!doctype html><iframe src=\"/frame2.html\"></iframe>";
    let frame2 = "<!doctype html><p>deep</p>";
    let server = TestServer::start(&[
        ("/page.html", page),
        ("/frame1.html", frame1),
        ("/frame2.html", frame2),
    ]);
    let ext_page = ExtPage::load(&server.url("/page.html"), vec![]);
    let frames = ext_page.frames_until(|frames| frames.len() == 3);

    // Top first, depth first, and the parent chain is right.
    assert_eq!(frames[0].frame_id, servo::FrameId(0));
    assert_eq!(frames[0].parent_frame_id, None);
    assert_eq!(frames[1].parent_frame_id, Some(servo::FrameId(0)));
    assert_eq!(frames[2].parent_frame_id, Some(frames[1].frame_id));
    assert_ne!(frames[1].frame_id, frames[2].frame_id);
    assert!(frames[1].url.contains("/frame1.html"), "{}", frames[1].url);
    assert!(frames[2].url.contains("/frame2.html"), "{}", frames[2].url);
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn headless_servo_evaluates_in_one_frame_and_reports_an_unknown_one() {
    let page = "<!doctype html><iframe src=\"/frame.html\"></iframe>";
    let frame = "<!doctype html><p>the frame</p>";
    let server = TestServer::start(&[("/page.html", page), ("/frame.html", frame)]);
    let ext_page = ExtPage::load(&server.url("/page.html"), vec![]);
    let frames = ext_page.frames_until(|frames| frames.len() == 2);

    // The page world of the iframe: its own location, not the top one.
    let value = ext_page
        .eval_in_frame(
            servo::FrameTarget::Frame(frames[1].frame_id),
            servo::EvalWorld::Page,
            "location.href",
        )
        .expect("the evaluation runs");
    let servo::JSValue::String(value) = value else {
        panic!("expected a string, got {value:?}");
    };
    assert!(value.contains("/frame.html"), "{value}");

    // An unknown frame is an error, never a panic.
    let result = ext_page.eval_in_frame(
        servo::FrameTarget::Frame(servo::FrameId(u64::MAX)),
        servo::EvalWorld::Page,
        "1",
    );
    assert!(matches!(
        result,
        Err(servo::JavaScriptEvaluationError::InternalError)
    ));
}
