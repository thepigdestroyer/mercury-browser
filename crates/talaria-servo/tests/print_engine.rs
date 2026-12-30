// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The print lane in a real engine, through Mercury's own runtime: `window.print()` reaches the
//! browser's queue, and the full-page capture resizes, captures and restores a real web view.
//!
//! Every test here is `#[ignore]`d (a software rendering context still opens a GL context and may
//! hang while the screen is locked) and runs in its own process, on an unlocked screen, in the
//! GStreamer environment:
//!
//! ```text
//! cargo test --release -p talaria-servo --test print_engine -- --ignored --test-threads=1
//! ```
//!
//! The pages are `tests/pages/print-long.html` (six 1,000 px coloured bands, and a title that
//! reports the print events and the view it saw) and `tests/pages/print-call.html` (the page and a
//! sandboxed iframe both call `window.print()` at load). The harness has no way to click or to run
//! a script in the page (the web view API stays crate-private), so the page acts on load and
//! reports through `document.title`.
//!
//! None of this has ever been run: the results go to `sdd/deferred-hands-on.md`, section H.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use image::RgbaImage;
use mercury_print::capture::{CaptureConfig, CaptureOutcome, RowSink, SinkError, ViewState};
use servo::{RenderingContext, SoftwareRenderingContext};
use talaria_core::{
    BrowserEvent, PointerButton, PointerButtonAction, TabEvent, TabId, WebView as _,
};
use talaria_servo::{
    CaptureStatus, EventLoopWaker, FullPageCapture, RuntimeOptions, ServoRuntime, ServoWebView,
    take_print_requests,
};

/// How long any wait may take before the test gives up instead of hanging.
const WAIT: Duration = Duration::from_secs(90);

const LONG_PAGE: &str = include_str!("../../../tests/pages/print-long.html");
const CALL_PAGE: &str = include_str!("../../../tests/pages/print-call.html");

/// The initial size of the test's rendering context.
const VIEW: (u32, u32) = (800, 600);

/// `html` as a `data:` URL (every byte but the unreserved ones percent-encoded).
fn data_url(html: &str) -> String {
    let mut text = String::from("data:text/html;charset=utf-8,");
    for byte in html.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                text.push(byte as char);
            }
            _ => text.push_str(&format!("%{byte:02X}")),
        }
    }
    text
}

// ---------------------------------------------------------------------------------------------
// Mercury's own runtime, in this process.
// ---------------------------------------------------------------------------------------------

struct Browser {
    // Declared before `runtime`: the web views go before the engine.
    views: RefCell<Vec<(TabId, ServoWebView)>>,
    events: RefCell<Vec<(TabId, BrowserEvent)>>,
    receiver: Receiver<TabEvent>,
    sender: Sender<TabEvent>,
    context: Rc<dyn RenderingContext>,
    next_tab: Cell<u64>,
    runtime: ServoRuntime,
}

impl Browser {
    fn new() -> Self {
        let context: Rc<dyn RenderingContext> = Rc::new(
            SoftwareRenderingContext::new(PhysicalSize {
                width: VIEW.0,
                height: VIEW.1,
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
            views: RefCell::new(Vec::new()),
            events: RefCell::new(Vec::new()),
            receiver,
            sender,
            context,
            next_tab: Cell::new(1),
            runtime,
        }
    }

    fn open(&self, address: &str) -> TabId {
        let tab = TabId::new(self.next_tab.get());
        self.next_tab.set(self.next_tab.get() + 1);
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
        self.views.borrow_mut().push((tab, view));
        tab
    }

    /// One turn of the loop the application runs.
    fn pump(&self) {
        self.runtime.spin_event_loop();
        for (_, view) in self.views.borrow().iter() {
            view.refresh_page_feedback();
            view.paint_if_available();
        }
        while let Ok(event) = self.receiver.try_recv() {
            let tab = event.tab_id();
            self.events.borrow_mut().push((tab, event.into_event()));
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    fn wait(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < WAIT, "timed out waiting for {what}");
            self.pump();
        }
    }

    /// Runs the engine for a while, so that something that should not happen has time to.
    fn settle(&self) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1000) {
            self.pump();
        }
    }

    fn loads(&self, tab: TabId) -> usize {
        self.events
            .borrow()
            .iter()
            .filter(|(id, event)| {
                *id == tab
                    && matches!(
                        event,
                        BrowserEvent::LoadStateChanged {
                            state: talaria_core::LoadState::Loaded
                        }
                    )
            })
            .count()
    }

    fn wait_loaded(&self, tab: TabId, loads: usize, what: &str) {
        self.wait(what, |browser| browser.loads(tab) >= loads);
    }

    fn title(&self, tab: TabId) -> Option<String> {
        self.events
            .borrow()
            .iter()
            .rev()
            .find_map(|(id, event)| match event {
                BrowserEvent::PageTitleChanged { title: Some(title) } if *id == tab => {
                    Some(title.clone())
                }
                _ => None,
            })
    }

    fn wait_title(&self, tab: TabId, wanted: impl Fn(&str) -> bool, what: &str) -> String {
        self.wait(what, |browser| {
            browser.title(tab).is_some_and(|title| wanted(&title))
        });
        self.title(tab).expect("a title")
    }
}

// ---------------------------------------------------------------------------------------------
// 1. window.print() reaches the browser's queue.
// ---------------------------------------------------------------------------------------------

/// The frame's own coordinate system is CSS pixels at scale 1 here. Not used yet: input does
/// not reach a headless web view in this harness (see `window_print_reaches_the_queue`).
#[expect(dead_code)]
fn click(browser: &Browser, tab: TabId, x: f32, y: f32) {
    let with_view = |action: &dyn Fn(&mut ServoWebView)| {
        let mut views = browser.views.borrow_mut();
        let (_, view) = views
            .iter_mut()
            .find(|(id, _)| *id == tab)
            .expect("the tab");
        action(view);
    };
    // The page takes input only while it is shown and focused, and each step has to reach the
    // engine before the next one is sent.
    with_view(&|view: &mut ServoWebView| {
        view.show();
        view.set_focus(true).expect("focus");
    });
    browser.pump();
    browser.pump();
    with_view(&|view: &mut ServoWebView| {
        view.pointer_moved(x, y).expect("a pointer move");
    });
    browser.pump();
    with_view(&|view: &mut ServoWebView| {
        view.pointer_button(PointerButtonAction::Down, PointerButton::Left, x, y)
            .expect("a press");
    });
    browser.pump();
    with_view(&|view: &mut ServoWebView| {
        view.pointer_button(PointerButtonAction::Up, PointerButton::Left, x, y)
            .expect("a release");
    });
    browser.pump();
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn window_print_reaches_the_queue() {
    take_print_requests();
    let browser = Browser::new();
    let tab = browser.open(&data_url(CALL_PAGE));
    browser.wait_loaded(tab, 1, "the page");
    // The page and the sandboxed iframe both called print() while loading.
    browser.settle();
    let requests = take_print_requests();
    let title = browser.title(tab).unwrap_or_default();
    assert_eq!(
        requests.len(),
        1,
        "only the page's own print() may reach the queue; the sandboxed iframe's is refused: \
         {requests:?} (the page says {title:?})"
    );
    assert_eq!(requests[0].tab, tab);
    assert!(requests[0].initiated_by_script);
    assert!(take_print_requests().is_empty(), "taking empties the queue");
}

// ---------------------------------------------------------------------------------------------
// 2. The full page is captured, and the view is restored.
// ---------------------------------------------------------------------------------------------

/// The rows a capture produced, shared with the test after the capture takes the sink.
#[derive(Default)]
struct TestSink {
    rows: Vec<(u32, RgbaImage)>,
}

impl TestSink {
    fn height(&self) -> u32 {
        self.rows.iter().map(|(_, image)| image.height()).sum()
    }
}

struct SharedSink(Rc<RefCell<TestSink>>);

impl RowSink for SharedSink {
    fn push_rows(&mut self, start_row: u32, rows: &RgbaImage) -> Result<(), SinkError> {
        let mut sink = self.0.borrow_mut();
        let expected = sink.height();
        if start_row != expected {
            return Err(SinkError::OutOfOrder {
                expected,
                got: start_row,
            });
        }
        sink.rows.push((start_row, rows.clone()));
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), SinkError> {
        Ok(())
    }
}

fn capture_config() -> CaptureConfig {
    CaptureConfig {
        width_css: 718,
        device_scale: 2.0,
        restore: ViewState {
            width_px: VIEW.0,
            height_px: VIEW.1,
            device_scale: 1.0,
            zoom_percent: 100,
            scroll_y_css: Some(0.0),
        },
        max_height_device_px: 100_000,
        fire_print_events: true,
    }
}

/// Starts a capture of `tab` and returns it with the sink it writes to.
fn start_capture(browser: &Browser, tab: TabId) -> (FullPageCapture, Rc<RefCell<TestSink>>) {
    let sink = Rc::new(RefCell::new(TestSink::default()));
    let capture = {
        let views = browser.views.borrow();
        let (_, view) = views.iter().find(|(id, _)| *id == tab).expect("the tab");
        view.start_full_page_capture(capture_config(), Box::new(SharedSink(Rc::clone(&sink))))
    };
    (capture, sink)
}

/// Pumps the engine and the capture until it finishes.
fn finish_capture(browser: &Browser, capture: &mut FullPageCapture) -> CaptureOutcome {
    let start = Instant::now();
    loop {
        // Only the capture paints while it runs, as in the app.
        browser.runtime.spin_event_loop();
        match capture.pump() {
            CaptureStatus::Finished(outcome) => return outcome,
            CaptureStatus::Running => {}
        }
        assert!(start.elapsed() < WAIT, "the capture did not finish");
    }
}

fn view_size(browser: &Browser) -> (u32, u32) {
    let size = browser.context.size2d();
    (size.width, size.height)
}

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn a_long_page_is_captured_whole() {
    let browser = Browser::new();
    let tab = browser.open(&data_url(LONG_PAGE));
    browser.wait_loaded(tab, 1, "the page");
    assert_eq!(view_size(&browser), VIEW);

    let (mut capture, sink) = start_capture(&browser, tab);
    assert!(capture.is_capturing_viewport());
    let outcome = finish_capture(&browser, &mut capture);
    assert!(!capture.is_capturing_viewport());
    assert_eq!(
        outcome,
        CaptureOutcome::Done {
            rows: 12_000,
            truncated: false
        }
    );

    // Every row once, at the capture's width, with each band's colour inside it.
    let sink = sink.borrow();
    assert_eq!(sink.rows.len(), 2, "12,000 device px in two tiles of 8,192");
    let bands = [
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [255, 255, 0],
        [255, 0, 255],
        [0, 255, 255],
    ];
    let mut total = 0;
    for (start, image) in &sink.rows {
        assert_eq!(*start, total);
        assert_eq!(image.width(), 1436);
        for (index, band) in bands.iter().enumerate() {
            let row = 2_000 * index as u32 + 500;
            if row >= *start && row < *start + image.height() {
                let pixel = image.get_pixel(0, row - *start);
                assert_eq!(
                    [pixel[0], pixel[1], pixel[2]],
                    *band,
                    "band {index} at row {row}"
                );
            }
        }
        total += image.height();
    }
    assert!((i64::from(total) - 12_000).abs() <= 2, "{total} rows");

    // The view is back as it was, and the page saw beforeprint then afterprint, the last one
    // already at the restored size.
    assert_eq!(view_size(&browser), VIEW);
    let title = browser.wait_title(tab, |title| title.contains("after"), "afterprint");
    assert!(title.contains("log:before,after"), "{title}");
    assert!(title.contains("w=800;"), "the width is restored: {title}");
    assert!(
        title.contains("dpr=1"),
        "the scale and zoom are restored: {title}"
    );
}

// ---------------------------------------------------------------------------------------------
// 3. Cancel restores the view.
// ---------------------------------------------------------------------------------------------

#[test]
#[ignore = "starts a headless Servo: needs a GL context"]
fn cancel_restores_the_view() {
    let browser = Browser::new();
    let tab = browser.open(&data_url(LONG_PAGE));
    browser.wait_loaded(tab, 1, "the page");
    let (mut capture, _sink) = start_capture(&browser, tab);
    // Let the capture resize the view at least once, then cancel.
    for _ in 0..200 {
        browser.pump();
        if view_size(&browser) != VIEW {
            break;
        }
        capture.pump();
    }
    assert_ne!(view_size(&browser), VIEW, "the capture resized the view");
    capture.cancel();
    assert_eq!(
        finish_capture(&browser, &mut capture),
        CaptureOutcome::Cancelled
    );
    assert_eq!(view_size(&browser), VIEW);
}
