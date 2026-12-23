// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Link cleaning in a real engine, through Mercury's own runtime: a page's top-level navigation
//! reaches the loopback server without its tracking parameters, while a `POST`, a frame and a
//! typed address are left as they are.
//!
//! Every test is `#[ignore]`d for the same reason as `view_source_engine.rs`: each starts Servo
//! with a software rendering context, which opens a GL context that may hang while the screen is
//! locked. Run each one alone, on an unlocked screen, in the GStreamer environment
//! (`eval "$(scripts/macos/gstreamer.sh env)"`):
//!
//! ```text
//! for t in a_script_navigation_to_a_tracked_url_reaches_the_server_clean \
//!          a_post_form_is_not_rewritten \
//!          an_iframe_navigation_is_not_rewritten \
//!          a_typed_address_is_not_rewritten; do
//!   cargo test --release -p talaria-servo --test url_clean_engine -- --ignored --exact "$t" --nocapture
//! done
//! ```
//!
//! Nothing leaves the machine: the server is a set of threads on `127.0.0.1:0`.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use servo::{RenderingContext, SoftwareRenderingContext};
use talaria_core::{BrowserEvent, LoadState, TabEvent, TabId};
use talaria_servo::{EventLoopWaker, RuntimeOptions, ServoRuntime, ServoWebView};

/// How long any wait may take before the test gives up instead of hanging.
const WAIT: Duration = Duration::from_secs(90);
/// How long to keep running the engine after a page loaded, so that a request that should not
/// happen has time to.
const SETTLE: Duration = Duration::from_millis(2500);

/// One request as the server saw it.
#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
}

/// A loopback server that records each request's method and target.
struct Server {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    /// Serves `route(path, port)` as an HTML page, one thread per connection.
    fn start(route: impl Fn(&str, u16) -> String + Send + Sync + 'static) -> Self {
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
                std::thread::spawn(move || serve(stream, port, route.as_ref(), &log));
            }
        });
        Self { port, seen }
    }

    fn requests(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Requests whose target starts with `prefix`, with their method.
    fn asked_for(&self, prefix: &str) -> Vec<Seen> {
        self.requests()
            .into_iter()
            .filter(|seen| seen.path.starts_with(prefix))
            .collect()
    }
}

fn serve(
    mut stream: TcpStream,
    port: u16,
    route: &(dyn Fn(&str, u16) -> String + Send + Sync),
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
    let mut parts = text.split(' ');
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or("/").to_owned();
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Seen {
            method,
            path: target.clone(),
        });
    let body = route(&target, port);
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

fn page(body: &str) -> String {
    format!("<!doctype html>\n<title>t</title>\n{body}\n")
}

// ---------------------------------------------------------------------------------------------
// Mercury's own runtime, in this process.
// ---------------------------------------------------------------------------------------------

struct Browser {
    // Declared before `runtime`: the web views go before the engine.
    views: Vec<(TabId, ServoWebView)>,
    events: Vec<(TabId, BrowserEvent)>,
    receiver: Receiver<TabEvent>,
    sender: Sender<TabEvent>,
    context: Rc<dyn RenderingContext>,
    next_tab: u64,
    runtime: ServoRuntime,
}

impl Browser {
    fn new() -> Self {
        let context: Rc<dyn RenderingContext> = Rc::new(
            SoftwareRenderingContext::new(PhysicalSize {
                width: 800,
                height: 600,
            })
            .expect("a software rendering context"),
        );
        assert!(context.make_current().is_ok());
        let runtime = ServoRuntime::new(
            EventLoopWaker::new(|| {}),
            RuntimeOptions {
                gpu_canvas: false,
                experimental_web_features: false,
                block_ads_and_trackers: false,
                single_process: true,
                ..RuntimeOptions::default()
            },
        );
        let (sender, receiver) = mpsc::channel();
        Self {
            views: Vec::new(),
            events: Vec::new(),
            receiver,
            sender,
            context,
            next_tab: 1,
            runtime,
        }
    }

    /// Opens a tab on `address`.
    fn open(&mut self, address: &str) -> TabId {
        let tab = TabId::new(self.next_tab);
        self.next_tab += 1;
        let view = self
            .runtime
            .create_web_view(
                Rc::clone(&self.context),
                address,
                1.0,
                tab,
                self.sender.clone(),
            )
            .expect("a web view");
        self.views.push((tab, view));
        tab
    }

    /// One turn of the loop the application runs.
    fn pump(&mut self) {
        self.runtime.spin_event_loop();
        for (_, view) in &self.views {
            view.refresh_page_feedback();
            view.paint_if_available();
        }
        while let Ok(event) = self.receiver.try_recv() {
            let tab = event.tab_id();
            self.events.push((tab, event.into_event()));
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < WAIT, "timed out waiting for {what}");
            self.pump();
        }
    }

    /// Runs the engine for `SETTLE`, so that a request that should not happen can.
    fn settle(&mut self) {
        let start = Instant::now();
        while start.elapsed() < SETTLE {
            self.pump();
        }
    }

    fn loads(&self, tab: TabId) -> usize {
        self.events
            .iter()
            .filter(|(id, event)| {
                *id == tab
                    && matches!(
                        event,
                        BrowserEvent::LoadStateChanged {
                            state: LoadState::Loaded
                        }
                    )
            })
            .count()
    }

    fn wait_loaded(&mut self, tab: TabId, loads: usize, what: &str) {
        self.wait(what, |browser| browser.loads(tab) >= loads);
    }
}

// ---------------------------------------------------------------------------------------------
// The tests.
// ---------------------------------------------------------------------------------------------

#[test]
#[ignore = "needs a real engine: a GL context that may hang while the screen is locked"]
fn a_script_navigation_to_a_tracked_url_reaches_the_server_clean() {
    let server = Server::start(|path, port| match path {
        "/go" => page(&format!(
            "<script>location.href = 'http://127.0.0.1:{port}/landing?utm_source=x&id=7';</script>"
        )),
        _ => page("<p>landing</p>"),
    });
    let mut browser = Browser::new();

    let tab = browser.open(&format!("http://127.0.0.1:{}/go", server.port));
    browser.wait("the cleaned landing page", |_| {
        !server.asked_for("/landing").is_empty()
    });
    browser.settle();

    let landings = server.asked_for("/landing");
    assert_eq!(landings.len(), 1, "{landings:?}");
    assert_eq!(landings[0].path, "/landing?id=7");
    assert!(browser.loads(tab) >= 1);
}

#[test]
#[ignore = "needs a real engine: a GL context that may hang while the screen is locked"]
fn a_post_form_is_not_rewritten() {
    let server = Server::start(|path, port| match path {
        "/form" => page(&format!(
            "<form id=f method=\"post\" action=\"http://127.0.0.1:{port}/submit?utm_source=x&id=7\">\
             <input name=q value=1></form><script>document.getElementById('f').submit();</script>"
        )),
        _ => page("<p>submitted</p>"),
    });
    let mut browser = Browser::new();

    let tab = browser.open(&format!("http://127.0.0.1:{}/form", server.port));
    browser.wait("the form to be sent", |_| {
        !server.asked_for("/submit").is_empty()
    });
    browser.wait_loaded(tab, 1, "the submitted page");

    let submits = server.asked_for("/submit");
    assert_eq!(submits.len(), 1, "{submits:?}");
    assert_eq!(submits[0].method, "POST");
    assert_eq!(submits[0].path, "/submit?utm_source=x&id=7");
}

#[test]
#[ignore = "needs a real engine: a GL context that may hang while the screen is locked"]
fn an_iframe_navigation_is_not_rewritten() {
    let server = Server::start(|path, port| match path {
        "/host" => page(&format!(
            "<iframe id=f src=\"http://127.0.0.1:{port}/frame?utm_source=x&id=7\"></iframe>"
        )),
        _ => page("<p>frame</p>"),
    });
    let mut browser = Browser::new();

    let tab = browser.open(&format!("http://127.0.0.1:{}/host", server.port));
    browser.wait("the frame to load", |_| {
        !server.asked_for("/frame").is_empty()
    });
    browser.wait_loaded(tab, 1, "the host page");
    browser.settle();

    let frames = server.asked_for("/frame");
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert_eq!(frames[0].path, "/frame?utm_source=x&id=7");
}

#[test]
#[ignore = "needs a real engine: a GL context that may hang while the screen is locked"]
fn a_typed_address_is_not_rewritten() {
    let server = Server::start(|_, _| page("<p>typed</p>"));
    let mut browser = Browser::new();

    let tab = browser.open(&format!(
        "http://127.0.0.1:{}/typed?utm_source=x&id=7",
        server.port
    ));
    browser.wait_loaded(tab, 1, "the typed address");
    browser.settle();

    let typed = server.asked_for("/typed");
    assert_eq!(typed.len(), 1, "{typed:?}");
    assert_eq!(typed[0].path, "/typed?utm_source=x&id=7");
}
