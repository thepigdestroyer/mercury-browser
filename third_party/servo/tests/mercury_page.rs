/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane page-1, T5). The engine tests of the page lane: identity and the
// main-document response, stop, beforeunload, the scripts policy, open hints, wake locks, the
// cache-bypassing reload and non-fetch links. Kept out of Servo's own tests so that a Servo bump
// does not conflict with them. Run by `make engine-tests`, one process per test.

//! Engine tests of the page lane.

mod common;

use std::cell::Cell;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use embedder_traits::WakeLockType;
use servo::{
    JSValue, LoadStatus, MouseButton, OpenDisposition, Preferences, ServoBuilder, UrlRequest,
    WakeLockDelegate, WebView, WebViewBuilder,
};
use url::Url;
use webrender_api::units::DevicePoint;

use crate::common::{
    ServoTest, WebViewDelegateImpl, click_at_point, evaluate_javascript,
    show_webview_and_wait_for_rendering_to_be_ready,
};

// ---------------------------------------------------------------------------------------------
// A loopback server, as in view_source_engine.rs, with a status and a gate for held answers.
// ---------------------------------------------------------------------------------------------

struct Answer {
    status: u16,
    reason: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn html(body: &str) -> Self {
        Self {
            status: 200,
            reason: "OK",
            headers: vec![(
                "Content-Type".to_owned(),
                "text/html; charset=utf-8".to_owned(),
            )],
            body: body.as_bytes().to_vec(),
        }
    }

    fn status(mut self, status: u16, reason: &'static str) -> Self {
        self.status = status;
        self.reason = reason;
        self
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

/// A one-way gate: a request thread waits in `wait` until the test calls `open`.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn wait(&self) {
        let (lock, cvar) = &*self.0;
        let mut open = lock.lock().unwrap_or_else(PoisonError::into_inner);
        while !*open {
            open = cvar.wait(open).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn open(&self) {
        let (lock, cvar) = &*self.0;
        *lock.lock().unwrap_or_else(PoisonError::into_inner) = true;
        cvar.notify_all();
    }
}

#[derive(Clone, Debug)]
struct Seen {
    path: String,
    headers: Vec<(String, String)>,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }
}

struct Server {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    fn start(route: impl Fn(&str) -> Answer + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("an address").port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let route = Arc::new(route);
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let route = Arc::clone(&route);
                let log = Arc::clone(&log);
                std::thread::spawn(move || serve(stream, route.as_ref(), &log));
            }
        });
        Self { port, seen }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn requests(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn asked_for(&self, prefix: &str) -> Vec<Seen> {
        self.requests()
            .into_iter()
            .filter(|seen| seen.path.starts_with(prefix))
            .collect()
    }
}

fn serve(
    mut stream: TcpStream,
    route: &(dyn Fn(&str) -> Answer + Send + Sync),
    log: &Mutex<Vec<Seen>>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut head = Vec::new();
    let mut buffer = [0_u8; 2048];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(count) => head.extend_from_slice(&buffer[..count]),
        }
    }
    let text = String::from_utf8_lossy(&head).into_owned();
    let mut lines = text.split("\r\n");
    let target = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .unwrap_or("/")
        .to_owned();
    let headers = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        })
        .collect();
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Seen {
            path: target.clone(),
            headers,
        });
    let answer = route(&target);
    let mut response = format!("HTTP/1.1 {} {}\r\n", answer.status, answer.reason);
    for (name, value) in &answer.headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        answer.body.len()
    ));
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.write_all(&answer.body);
}

// ---------------------------------------------------------------------------------------------
// One engine and one web view per test.
// ---------------------------------------------------------------------------------------------

struct PageTest {
    servo_test: ServoTest,
    delegate: Rc<WebViewDelegateImpl>,
    webview: WebView,
}

impl PageTest {
    fn new(url: &str) -> Self {
        let test = Self::start(url);
        test.wait_loaded();
        test
    }

    fn with_builder(url: &str, customize: impl FnOnce(ServoBuilder) -> ServoBuilder) -> Self {
        let test = Self::start_with_builder(url, customize);
        test.wait_loaded();
        test
    }

    /// Starts the engine and the web view without waiting for the page: for a page that is held
    /// open on purpose.
    fn start(url: &str) -> Self {
        Self::start_with_builder(url, |builder| builder)
    }

    fn start_with_builder(url: &str, customize: impl FnOnce(ServoBuilder) -> ServoBuilder) -> Self {
        let servo_test = ServoTest::new_with_builder(customize);
        let delegate = Rc::new(WebViewDelegateImpl::default());
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .delegate(delegate.clone())
            .url(Url::parse(url).expect("a test URL"))
            .build();
        Self {
            servo_test,
            delegate,
            webview,
        }
    }

    /// Paints one frame, so that hit testing sees the page's layout.
    fn paint(&self) {
        show_webview_and_wait_for_rendering_to_be_ready(
            &self.servo_test,
            &self.webview,
            &self.delegate,
        );
    }

    fn wait_loaded(&self) {
        self.servo_test.spin(|| {
            !matches!(
                self.webview.load_status(),
                LoadStatus::Complete | LoadStatus::Stopped
            )
        });
    }

    /// Spins the engine until `condition` holds (or the harness deadline fires).
    fn until(&self, condition: impl Fn() -> bool) {
        self.servo_test.spin(|| !condition());
    }

    fn js(&self, script: &str) -> JSValue {
        evaluate_javascript(&self.servo_test, self.webview.clone(), script)
            .expect("JS evaluation should not fail")
    }

    fn js_string(&self, script: &str) -> String {
        match self.js(script) {
            JSValue::String(value) => value,
            other => panic!("expected a string, got {other:?}"),
        }
    }

    /// Evaluates without waiting for a load: for scripts run while the page is still loading.
    fn js_now(&self, script: &str) {
        let done = Rc::new(Cell::new(false));
        let flag = Rc::clone(&done);
        self.webview
            .evaluate_javascript(script, move |_| flag.set(true));
        self.until(|| done.get());
    }
}

/// A white 200x200 button at the top left, so a synthetic click lands on it.
const CLICKABLE: &str = "<button id=\"click\" style=\"position:fixed;left:0;top:0;width:200px;height:200px\" \
     onclick=\"window.clicked = true\">click</button>";

fn click(test: &PageTest) {
    click_at_point(
        &test.webview,
        DevicePoint::new(50.0, 50.0),
        MouseButton::Primary,
    );
}

// ---------------------------------------------------------------------------------------------
// The tests.
// ---------------------------------------------------------------------------------------------

#[test]
fn main_document_response_404() {
    let server = Server::start(|path| match path {
        "/missing" => Answer::html("<title>not here</title>")
            .status(404, "Not Found")
            .with("Set-Cookie", "a=b")
            .with("X-Secret", "hunter2"),
        _ => Answer::html("<title>ok</title>"),
    });
    let test = PageTest::new(&server.url("/missing"));

    let responses = test.delegate.main_responses.borrow();
    assert_eq!(responses.len(), 1, "{responses:?}");
    let response = &responses[0];
    assert_eq!(response.status, 404);
    assert_eq!(response.status_text, "Not Found");
    assert!(response.content_type.is_some(), "{response:?}");
    assert!(
        response
            .headers
            .iter()
            .all(|(name, _)| name != "set-cookie" && name != "x-secret"),
        "{:?}",
        response.headers
    );
    assert!(!response.url.contains('@'), "{}", response.url);
}

#[test]
fn identity_of_an_iframe() {
    let frame_server = Server::start(|_| Answer::html("<title>frame</title>"));
    let frame_port = frame_server.port;
    let top_server = Server::start(move |_| {
        Answer::html(&format!(
            "<title>top</title><iframe src=\"http://127.0.0.1:{frame_port}/\"></iframe>"
        ))
    });
    let test = PageTest::new(&top_server.url("/"));

    let frame_origin = format!("http://127.0.0.1:{frame_port}");
    // The iframe first commits an initial about:blank (inheriting the top origin), then the real
    // document of the second port.
    test.until(|| {
        test.delegate
            .document_identities
            .borrow()
            .iter()
            .any(|identity| !identity.is_top_level && identity.origin == frame_origin)
    });
    let identities = test.delegate.document_identities.borrow();
    let top = identities
        .iter()
        .find(|identity| identity.is_top_level)
        .expect("the top-level identity");
    let frame = identities
        .iter()
        .find(|identity| !identity.is_top_level && identity.origin == frame_origin)
        .expect("the iframe identity");
    let summary: Vec<String> = identities
        .iter()
        .map(|identity| {
            format!(
                "origin={} top={} top_level={}",
                identity.origin, identity.top_level_origin, identity.is_top_level
            )
        })
        .collect();
    assert_eq!(top.top_level_origin, top.origin, "{summary:?}");
    assert_eq!(
        frame.origin,
        format!("http://127.0.0.1:{frame_port}"),
        "{summary:?}"
    );
    assert_eq!(frame.top_level_origin, top.origin, "{summary:?}");
}

#[test]
fn stop_a_pending_navigation() {
    let gate = Gate::default();
    let held = gate.clone();
    let server = Server::start(move |path| {
        if path.starts_with("/slow") {
            held.wait();
        }
        Answer::html("<title>slow</title>")
    });
    let test = PageTest::new("about:blank");
    let before = test.webview.url();

    test.webview.load(Url::parse(&server.url("/slow")).unwrap());
    test.until(|| !server.asked_for("/slow").is_empty());
    test.webview.stop_loading();
    test.until(|| !test.delegate.load_stopped.borrow().is_empty());

    assert_eq!(test.delegate.load_stopped.borrow().as_slice(), [true]);
    assert_eq!(test.webview.url(), before);
    gate.open();
}

#[test]
fn stop_a_loading_page() {
    let gate = Gate::default();
    let held = gate.clone();
    let server = Server::start(move |path| {
        if path.starts_with("/script.js") {
            held.wait();
        }
        match path {
            "/script.js" => Answer {
                status: 200,
                reason: "OK",
                headers: vec![("Content-Type".to_owned(), "text/javascript".to_owned())],
                body: b"window.script_ran = true;".to_vec(),
            },
            _ => Answer::html("<title>loading</title><script src=\"/script.js\"></script>"),
        }
    });
    let test = PageTest::start(&server.url("/"));

    test.until(|| !server.asked_for("/script.js").is_empty());
    assert_ne!(test.webview.load_status(), LoadStatus::Complete);
    test.webview.stop_loading();
    test.until(|| !test.delegate.load_stopped.borrow().is_empty());

    assert_eq!(test.delegate.load_stopped.borrow().as_slice(), [false]);
    gate.open();
}

#[test]
fn beforeunload_needs_activation() {
    let server = Server::start(|_| {
        Answer::html(&format!(
            "{CLICKABLE}<script>\
             window.addEventListener('beforeunload', (event) => {{\
               event.preventDefault(); event.returnValue = 'leave?'; }});\
             </script>"
        ))
    });
    let test = PageTest::new(&server.url("/"));

    // No interaction: the page is asked, but no prompt is shown.
    let first = test.webview.permit_unload(servo::UnloadReason::Quit);
    test.until(|| {
        test.delegate
            .unload_permissions
            .borrow()
            .iter()
            .any(|(id, _)| *id == first)
    });
    assert!(
        test.delegate.unload_requests.borrow().is_empty(),
        "no prompt without activation"
    );
    assert!(
        test.delegate
            .unload_permissions
            .borrow()
            .iter()
            .any(|(id, allowed)| *id == first && *allowed)
    );

    // A click gives sticky activation: the prompt is shown and answered. Input events and
    // JavaScript evaluations reach the script thread on different channels, so the click is
    // retried through the check rather than assumed to be first.
    test.paint();
    click(&test);
    test.until(|| matches!(test.js("window.clicked === true"), JSValue::Boolean(true)));
    let second = test.webview.permit_unload(servo::UnloadReason::Quit);
    test.until(|| !test.delegate.unload_requests.borrow().is_empty());
    test.delegate
        .unload_requests
        .borrow_mut()
        .pop()
        .expect("an unload request")
        .deny();
    test.until(|| {
        test.delegate
            .unload_permissions
            .borrow()
            .iter()
            .any(|(id, _)| *id == second)
    });
    assert!(
        test.delegate
            .unload_permissions
            .borrow()
            .iter()
            .any(|(id, allowed)| *id == second && !*allowed)
    );
}

#[test]
fn scripts_off_policy() {
    let server = Server::start(|path| match path {
        "/frame" => {
            Answer::html("<body><script>document.body.dataset.js = 'PASS';</script></body>")
        },
        _ => Answer::html(
            "<body><script>document.body.dataset.js = 'PASS';</script>\
             <noscript id=\"nojs\">NOJS</noscript>\
             <iframe src=\"/frame\"></iframe></body>",
        ),
    });
    let test = PageTest::new("about:blank");

    // The about:blank identity of the first page is not the policy load's.
    test.delegate.document_identities.borrow_mut().clear();
    test.webview.load_with_policy(
        UrlRequest::new(Url::parse(&server.url("/")).unwrap()),
        false,
    );
    test.until(|| !test.delegate.document_identities.borrow().is_empty());
    test.wait_loaded();
    assert_eq!(test.js_string("document.body.dataset.js || ''"), "");
    assert_eq!(
        test.js_string("document.getElementById('nojs') ? 'shown' : 'hidden'"),
        "shown"
    );
    assert_eq!(test.js("1 + 1"), JSValue::Number(2.0));
    test.until(|| test.delegate.document_identities.borrow().len() >= 2);
    assert_eq!(
        test.js_string("document.querySelector('iframe').contentDocument.body.dataset.js || ''"),
        ""
    );

    test.delegate.document_identities.borrow_mut().clear();
    test.webview.load_with_policy(
        UrlRequest::new(Url::parse(&server.url("/on")).unwrap()),
        true,
    );
    test.until(|| !test.delegate.document_identities.borrow().is_empty());
    test.wait_loaded();
    assert_eq!(test.js_string("document.body.dataset.js || ''"), "PASS");
}

#[test]
fn window_open_hints() {
    let server = Server::start(|_| Answer::html("<title>opened</title>"));
    let test = PageTest::new(&server.url("/"));

    test.js_now(
        "document.body.insertAdjacentHTML('beforeend', \
         '<div id=click style=\"position:fixed;left:0;top:0;width:200px;height:200px;background:#fff\" \
         onclick=\"window.open(\\'/opened\\')\"></div>');",
    );
    test.paint();
    click(&test);
    test.until(|| !test.delegate.open_hints.borrow().is_empty());
    let hints = test.delegate.open_hints.borrow()[0].clone();
    assert!(hints.user_activation, "{hints:?}");
    assert_eq!(hints.disposition, OpenDisposition::ForegroundTab);
}

#[test]
fn wake_lock_release() {
    #[derive(Default)]
    struct FakeWakeLock {
        calls: Arc<Mutex<Vec<&'static str>>>,
    }
    impl WakeLockDelegate for FakeWakeLock {
        fn acquire(&self, _type_: WakeLockType) -> Result<(), Box<dyn std::error::Error>> {
            self.calls.lock().unwrap().push("acquire");
            Ok(())
        }
        fn release(&self, _type_: WakeLockType) -> Result<(), Box<dyn std::error::Error>> {
            self.calls.lock().unwrap().push("release");
            Ok(())
        }
    }

    let calls = Arc::new(Mutex::new(Vec::new()));
    let fake = FakeWakeLock {
        calls: Arc::clone(&calls),
    };
    let server = Server::start(|_| Answer::html("<title>locks</title>"));
    let test = PageTest::with_builder(&server.url("/"), move |builder| {
        let mut preferences = Preferences::default();
        preferences.dom_wakelock_enabled = true;
        builder
            .preferences(preferences)
            .wake_lock_delegate(Box::new(fake))
    });
    test.delegate.allow_permissions.set(true);

    test.js_now(
        "navigator.wakeLock.request('screen').then((sentinel) => { window.sentinel = sentinel; });",
    );
    test.until(|| calls.lock().unwrap().contains(&"acquire"));
    test.js_now("window.sentinel.release();");
    test.until(|| calls.lock().unwrap().contains(&"release"));
    assert_eq!(*calls.lock().unwrap(), ["acquire", "release"]);

    // A held lock is released when its page goes away.
    test.js_now(
        "navigator.wakeLock.request('screen').then((sentinel) => { window.sentinel = sentinel; });",
    );
    test.until(|| calls.lock().unwrap().len() == 3);
    test.webview.load(Url::parse(&server.url("/next")).unwrap());
    test.until(|| calls.lock().unwrap().len() == 4);
    assert_eq!(
        *calls.lock().unwrap(),
        ["acquire", "release", "acquire", "release"]
    );
}

#[test]
fn reload_bypass() {
    let server = Server::start(|_| {
        Answer::html("<title>cached</title>").with("Cache-Control", "max-age=3600")
    });
    // Only the page itself: the engine also asks for `/favicon.ico`, whenever it gets to it.
    let page_requests = || {
        let mut requests = server.asked_for("/");
        requests.retain(|seen| seen.path == "/");
        requests
    };
    let test = PageTest::new(&server.url("/"));

    assert_eq!(page_requests().len(), 1);
    test.webview.reload();
    test.until(|| test.webview.load_status() == LoadStatus::Complete);
    assert_eq!(
        page_requests().len(),
        1,
        "a reload is served from the cache"
    );

    test.webview.reload_bypassing_cache();
    test.until(|| page_requests().len() == 2);
    test.until(|| test.webview.load_status() == LoadStatus::Complete);
    let requests = page_requests();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[1]
            .header("cache-control")
            .is_some_and(|value| value.contains("no-cache")),
        "{:?}",
        requests[1]
    );
}

#[test]
fn non_fetch_link_keeps_loading() {
    let gate = Gate::default();
    let held = gate.clone();
    let server = Server::start(move |path| {
        if path.starts_with("/held.png") {
            held.wait();
        }
        match path {
            "/held.png" => Answer {
                status: 200,
                reason: "OK",
                headers: vec![("Content-Type".to_owned(), "image/png".to_owned())],
                // A 1x1 transparent GIF is enough: the image only has to finish loading.
                body: b"GIF89a\x01\x00\x01\x00\x00\x00\x00;".to_vec(),
            },
            _ => Answer::html(&format!(
                "<title>slow</title>\
                 <a id=\"mail\" href=\"mailto:someone@example.com\">mail</a>\
                 <img src=\"/held.png\">"
            )),
        }
    });
    let test = PageTest::start(&server.url("/"));
    test.delegate.deny_navigations.set(true);

    test.until(|| !server.asked_for("/held.png").is_empty());
    assert_ne!(test.webview.load_status(), LoadStatus::Complete);
    test.js_now("document.getElementById('mail').click();");
    test.until(|| !test.delegate.navigations.borrow().is_empty());
    assert!(
        test.delegate.navigations.borrow()[0].starts_with("mailto:"),
        "{:?}",
        test.delegate.navigations.borrow()
    );

    gate.open();
    test.until(|| test.webview.load_status() == LoadStatus::Complete);
}
