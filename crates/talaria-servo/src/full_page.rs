// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The full-page capture driver: runs [`mercury_print::capture::CaptureMachine`] against a web
//! view.
//!
//! The machine decides *what* to do next (a script to run, a viewport to set, a settle, a
//! screenshot, a restore); this driver does it with the engine's asynchronous API and feeds the
//! answers back. Every step that waits for the engine has a deadline ([`STEP_TIMEOUT`]): a page
//! that never settles gets `Failed("timeout")` and the machine restores the view.
//!
//! A late answer to a step that was cancelled or timed out is dropped (each step has a token), so
//! it can never be taken for the answer to the restore's own script.
//!
//! The driver is generic over [`EngineApi`] so that the whole sequence is testable without an
//! engine; [`ServoWebView::start_full_page_capture`] builds it on the real web view.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use euclid::Scale;
use image::RgbaImage;
use mercury_print::capture::{
    CaptureAction, CaptureConfig, CaptureError, CaptureEvent, CaptureMachine, CaptureOutcome,
    RowSink,
};
use servo::{JSValue, WebViewRect};

use crate::frame_ready::FrameReadySignal;
use crate::web_view::ServoWebView;

/// How long one step may wait for the engine before the capture gives up.
pub const STEP_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the whole capture may take before it gives up, however many steps it has: a page
/// with many tiles stays bounded even when every step answers.
pub const TOTAL_TIMEOUT: Duration = Duration::from_secs(600);

/// How the capture ended, as the desktop sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureStatus {
    Running,
    Finished(CaptureOutcome),
}

/// The viewport a capture step asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Viewport {
    width_px: u32,
    height_px: u32,
    device_scale: f32,
    zoom_percent: u16,
}

/// What the driver can do to the engine. The real one is [`WebViewApi`]; the tests fake it.
trait EngineApi {
    /// Paints a new frame if there is one. The engine takes its screenshots at the end of a paint,
    /// and the window does not paint while a capture runs.
    fn paint_if_ready(&self);
    fn evaluate(&self, script: String, callback: Box<dyn FnOnce(Result<f64, String>)>);
    fn set_viewport(&self, viewport: Viewport);
    fn settle(&self, callback: Box<dyn FnOnce()>);
    fn screenshot(&self, callback: Box<dyn FnOnce(Result<RgbaImage, String>)>);
}

/// A step the driver is waiting for the engine to answer.
struct InFlight {
    token: u64,
    deadline: Instant,
}

/// The driver of the machine: owns the machine, the sink and the engine API.
struct CaptureDriver<A: EngineApi> {
    api: A,
    machine: CaptureMachine,
    sink: Option<Box<dyn RowSink>>,
    pending: VecDeque<CaptureAction>,
    /// Answers from the engine's callbacks, each tagged with the step it answers.
    queue: Rc<RefCell<VecDeque<(u64, CaptureEvent)>>>,
    in_flight: Option<InFlight>,
    next_token: u64,
    cancel_requested: bool,
    sink_failed: Option<String>,
    outcome: Option<CaptureOutcome>,
    /// When the capture first pumped: the start of its total budget.
    started: Option<Instant>,
    /// The total budget was reported; the restore still runs, but no new step starts.
    budget_expired: bool,
}

impl<A: EngineApi> CaptureDriver<A> {
    fn new(api: A, config: CaptureConfig, sink: Box<dyn RowSink>) -> Self {
        let (machine, first) = CaptureMachine::new(config);
        Self {
            api,
            machine,
            sink: Some(sink),
            pending: first.into(),
            queue: Rc::new(RefCell::new(VecDeque::new())),
            in_flight: None,
            next_token: 0,
            cancel_requested: false,
            sink_failed: None,
            outcome: None,
            started: None,
            budget_expired: false,
        }
    }

    /// Advances the capture: delivers the engine's answers, runs what the machine asks, and
    /// gives up on a step that took longer than [`STEP_TIMEOUT`].
    fn pump_at(&mut self, now: Instant) -> CaptureStatus {
        if self.outcome.is_none() {
            self.api.paint_if_ready();
        }
        if self.cancel_requested {
            self.cancel_requested = false;
            self.in_flight = None;
            self.pending
                .extend(self.machine.on_event(CaptureEvent::Cancel));
            self.take_rows_to_sink();
        }
        loop {
            if self.outcome.is_some() {
                break;
            }
            // The whole capture has a budget too: a page with many tiles can keep a print
            // alive for a long time even when every step answers. The restore still runs.
            let started = *self.started.get_or_insert(now);
            if !self.budget_expired && now.saturating_duration_since(started) >= TOTAL_TIMEOUT {
                self.budget_expired = true;
                self.in_flight = None;
                self.pending.extend(
                    self.machine
                        .on_event(CaptureEvent::Failed("the capture took too long".to_owned())),
                );
                self.take_rows_to_sink();
            }
            // The next queued answer, if it is the answer to the step in flight. Answers to a
            // cancelled or timed-out step are dropped.
            let mut answer = None;
            while let Some((token, event)) = self.queue.borrow_mut().pop_front() {
                if self.in_flight.as_ref().map(|flight| flight.token) == Some(token) {
                    answer = Some(event);
                    break;
                }
            }
            if let Some(event) = answer {
                self.in_flight = None;
                self.pending.extend(self.machine.on_event(event));
                self.take_rows_to_sink();
                continue;
            }
            if let Some(flight) = &self.in_flight {
                if now < flight.deadline {
                    break;
                }
                self.in_flight = None;
                self.pending.extend(
                    self.machine
                        .on_event(CaptureEvent::Failed("timeout".to_owned())),
                );
                self.take_rows_to_sink();
                continue;
            }
            // Nothing in flight: run the machine's actions until one waits or it finishes.
            self.dispatch(now);
            break;
        }
        match &self.outcome {
            Some(outcome) => CaptureStatus::Finished(outcome.clone()),
            None => CaptureStatus::Running,
        }
    }

    /// Asks the user to stop: the next pump runs the restore.
    fn cancel(&mut self) {
        if self.outcome.is_none() {
            self.cancel_requested = true;
        }
    }

    fn dispatch(&mut self, now: Instant) {
        loop {
            let Some(action) = self.pending.pop_front() else {
                return;
            };
            match action {
                CaptureAction::Evaluate(script) => {
                    let token = self.token();
                    let queue = Rc::clone(&self.queue);
                    self.api.evaluate(
                        script,
                        Box::new(move |result| {
                            queue
                                .borrow_mut()
                                .push_back((token, CaptureEvent::Evaluated(result)));
                        }),
                    );
                    self.wait(token, now);
                    return;
                }
                CaptureAction::SetViewport {
                    width_px,
                    height_px,
                    device_scale,
                    zoom_percent,
                } => self.api.set_viewport(Viewport {
                    width_px,
                    height_px,
                    device_scale,
                    zoom_percent,
                }),
                CaptureAction::Settle => {
                    let token = self.token();
                    let queue = Rc::clone(&self.queue);
                    self.api.settle(Box::new(move || {
                        queue.borrow_mut().push_back((token, CaptureEvent::Settled));
                    }));
                    self.wait(token, now);
                    return;
                }
                CaptureAction::Screenshot => {
                    let token = self.token();
                    let queue = Rc::clone(&self.queue);
                    self.api.screenshot(Box::new(move |result| {
                        let event = match result {
                            Ok(image) => CaptureEvent::Tile(image),
                            Err(message) => CaptureEvent::Failed(message),
                        };
                        queue.borrow_mut().push_back((token, event));
                    }));
                    self.wait(token, now);
                    return;
                }
                CaptureAction::Finished(outcome) => {
                    self.finish(outcome);
                    return;
                }
            }
        }
    }

    fn token(&mut self) -> u64 {
        let token = self.next_token;
        self.next_token += 1;
        token
    }

    fn wait(&mut self, token: u64, now: Instant) {
        self.in_flight = Some(InFlight {
            token,
            deadline: now + STEP_TIMEOUT,
        });
    }

    /// Hands the rows the machine has produced to the sink. A sink that fails ends the capture.
    fn take_rows_to_sink(&mut self) {
        for tile in self.machine.take_rows() {
            let Some(sink) = self.sink.as_mut() else {
                return;
            };
            if let Err(error) = sink.push_rows(tile.start_row_px, &tile.image) {
                self.sink = None;
                let message = format!("the row sink failed: {error}");
                if !self.machine.is_finished() {
                    self.pending
                        .extend(self.machine.on_event(CaptureEvent::Failed(message.clone())));
                }
                self.sink_failed = Some(message);
                return;
            }
        }
    }

    /// Records the outcome; a finished capture also finishes its sink (a failed one drops it, so
    /// a half-written file is removed).
    fn finish(&mut self, outcome: CaptureOutcome) {
        let sink = self.sink.take();
        let outcome = if let Some(message) = self.sink_failed.take() {
            CaptureOutcome::Failed(CaptureError::Engine(message))
        } else if matches!(outcome, CaptureOutcome::Done { .. }) {
            match sink.map(|sink| sink.finish()) {
                Some(Err(error)) => CaptureOutcome::Failed(CaptureError::Engine(format!(
                    "the row sink failed: {error}"
                ))),
                _ => outcome,
            }
        } else {
            outcome
        };
        self.outcome = Some(outcome);
    }
}

/// The capture of one tab, as the desktop drives it.
pub struct FullPageCapture {
    driver: CaptureDriver<WebViewApi>,
}

impl FullPageCapture {
    /// Advances one step: call it once per engine pump. Does nothing once finished.
    pub fn pump(&mut self) -> CaptureStatus {
        let status = self.driver.pump_at(Instant::now());
        if matches!(status, CaptureStatus::Finished(_)) {
            // The capture painted the last frame, and the window has yet to show it.
            self.driver.api.frame_ready.mark_ready();
        }
        status
    }

    /// Stops the capture: the next pump restores the view and finishes with `Cancelled`.
    pub fn cancel(&mut self) {
        self.driver.cancel();
    }

    /// Whether the capture is still changing the web view's size, scale or zoom (so the window
    /// must not present or resize it).
    pub fn is_capturing_viewport(&self) -> bool {
        self.driver.outcome.is_none()
    }
}

impl ServoWebView {
    /// Starts capturing this web view's whole page: `config` says at what size, and `sink`
    /// receives the rows as they are cut. Drive it with [`FullPageCapture::pump`].
    pub fn start_full_page_capture(
        &self,
        config: CaptureConfig,
        sink: Box<dyn RowSink>,
    ) -> FullPageCapture {
        let api = WebViewApi {
            web_view: self.engine_web_view().clone(),
            frame_ready: self.frame_ready_signal(),
        };
        FullPageCapture {
            driver: CaptureDriver::new(api, config, sink),
        }
    }
}

/// [`EngineApi`] on a real Servo [`servo::WebView`].
struct WebViewApi {
    web_view: servo::WebView,
    frame_ready: FrameReadySignal,
}

impl EngineApi for WebViewApi {
    fn paint_if_ready(&self) {
        if self.frame_ready.take_ready() {
            self.web_view.paint();
        }
    }

    fn evaluate(&self, script: String, callback: Box<dyn FnOnce(Result<f64, String>)>) {
        self.web_view.evaluate_javascript(script, move |result| {
            let answer = match result {
                Ok(value) => jsvalue_number(value),
                Err(error) => Err(format!("the script failed: {error:?}")),
            };
            callback(answer);
        });
    }

    fn set_viewport(&self, viewport: Viewport) {
        let zoom = f32::from(viewport.zoom_percent) / 100.0;
        self.web_view.set_page_zoom(zoom);
        self.web_view
            .set_hidpi_scale_factor(Scale::new(viewport.device_scale));
        self.web_view
            .resize(PhysicalSize::new(viewport.width_px, viewport.height_px));
    }

    fn settle(&self, callback: Box<dyn FnOnce()>) {
        // A screenshot waits for the page to be ready and for a rendered frame; one pixel is
        // enough to know that the new size has been laid out and painted.
        let rect = WebViewRect::Page(euclid::Box2D::new(
            euclid::Point2D::new(0.0, 0.0),
            euclid::Point2D::new(1.0, 1.0),
        ));
        self.web_view
            .take_screenshot(Some(rect), move |_| callback());
    }
    fn screenshot(&self, callback: Box<dyn FnOnce(Result<RgbaImage, String>)>) {
        self.web_view.take_screenshot(None, move |result| {
            callback(result.map_err(|error| format!("the screenshot failed: {error:?}")));
        });
    }
}

/// A script's answer as a number. The message never repeats the value: a page's value must not
/// reach a log.
fn jsvalue_number(value: JSValue) -> Result<f64, String> {
    match value {
        JSValue::Number(number) => Ok(number),
        _ => Err("the page answered with something that is not a number".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use image::Rgba;
    use mercury_print::capture::{HEIGHT_PROBE, SCROLL_STATE, scroll_script};

    use super::*;

    /// A held engine callback, named by the step it answers (a script, "settle" or "screenshot").
    type HeldAnswer = (String, Box<dyn FnOnce()>);

    /// A page that is `page_css_height` CSS pixels tall, scrolled to 0.
    struct FakeEngine {
        log: Rc<RefCell<Vec<String>>>,
        page_css_height: f64,
        viewport: Cell<(u32, u32)>,
        /// When false, callbacks are kept (by name) in `held` for the test to call.
        answer_at_once: bool,
        held: Rc<RefCell<Vec<HeldAnswer>>>,
    }

    impl FakeEngine {
        fn new(page_css_height: f64) -> Self {
            Self {
                log: Rc::new(RefCell::new(Vec::new())),
                page_css_height,
                viewport: Cell::new((0, 0)),
                answer_at_once: true,
                held: Rc::new(RefCell::new(Vec::new())),
            }
        }

        fn hold_answers(mut self) -> Self {
            self.answer_at_once = false;
            self
        }

        fn answer(&self, script: &str) -> f64 {
            match script {
                SCROLL_STATE => 0.0,
                HEIGHT_PROBE => self.page_css_height,
                _ => {
                    // A scroll request: the page reaches it unless it is past its end.
                    let asked = script
                        .strip_prefix("window.scrollTo(0, ")
                        .and_then(|rest| rest.split(')').next())
                        .and_then(|value| value.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let view_css = f64::from(self.viewport.get().1) / 2.0;
                    asked.min((self.page_css_height - view_css).max(0.0))
                }
            }
        }

        fn later(&self, name: String, answer: Box<dyn FnOnce()>) {
            if self.answer_at_once {
                answer();
            } else {
                self.held.borrow_mut().push((name, answer));
            }
        }
    }

    impl EngineApi for FakeEngine {
        fn paint_if_ready(&self) {}

        fn evaluate(&self, script: String, callback: Box<dyn FnOnce(Result<f64, String>)>) {
            self.log.borrow_mut().push(format!("evaluate({script})"));
            let value = self.answer(&script);
            self.later(script, Box::new(move || callback(Ok(value))));
        }

        fn set_viewport(&self, viewport: Viewport) {
            self.log.borrow_mut().push(format!(
                "set_viewport({}x{}@{} zoom {})",
                viewport.width_px, viewport.height_px, viewport.device_scale, viewport.zoom_percent
            ));
            self.viewport.set((viewport.width_px, viewport.height_px));
        }

        fn settle(&self, callback: Box<dyn FnOnce()>) {
            self.log.borrow_mut().push("settle".to_owned());
            self.later("settle".to_owned(), callback);
        }

        fn screenshot(&self, callback: Box<dyn FnOnce(Result<RgbaImage, String>)>) {
            self.log.borrow_mut().push("screenshot".to_owned());
            let (width, height) = self.viewport.get();
            let image = RgbaImage::from_pixel(width.max(1), height.max(1), Rgba([1, 2, 3, 255]));
            self.later(
                "screenshot".to_owned(),
                Box::new(move || callback(Ok(image))),
            );
        }
    }

    /// Answers like Servo: a script at once, a settle and a screenshot at the end of a paint.
    struct PaintingEngine(FakeEngine);

    impl EngineApi for PaintingEngine {
        fn paint_if_ready(&self) {
            let due = std::mem::take(&mut *self.0.held.borrow_mut());
            for (_, answer) in due {
                answer();
            }
        }

        fn evaluate(&self, script: String, callback: Box<dyn FnOnce(Result<f64, String>)>) {
            callback(Ok(self.0.answer(&script)));
        }

        fn set_viewport(&self, viewport: Viewport) {
            self.0.set_viewport(viewport);
        }

        fn settle(&self, callback: Box<dyn FnOnce()>) {
            self.0.settle(callback);
        }

        fn screenshot(&self, callback: Box<dyn FnOnce(Result<RgbaImage, String>)>) {
            self.0.screenshot(callback);
        }
    }

    /// A sink that keeps nothing.
    struct NullSink;

    impl RowSink for NullSink {
        fn push_rows(
            &mut self,
            _start_row: u32,
            _rows: &RgbaImage,
        ) -> Result<(), mercury_print::capture::SinkError> {
            Ok(())
        }

        fn finish(self: Box<Self>) -> Result<(), mercury_print::capture::SinkError> {
            Ok(())
        }
    }

    /// Answers the held step named `name` (a script, "settle" or "screenshot").
    fn answer_held(held: &Rc<RefCell<Vec<HeldAnswer>>>, name: &str) {
        let answer = {
            let mut held = held.borrow_mut();
            let index = held
                .iter()
                .position(|(held, _)| held == name)
                .unwrap_or_else(|| {
                    panic!(
                        "no held {name:?}; held: {:?}",
                        held.iter().map(|(held, _)| held).collect::<Vec<_>>()
                    )
                });
            held.remove(index).1
        };
        answer();
    }

    fn config() -> CaptureConfig {
        CaptureConfig {
            width_css: 718,
            device_scale: 2.0,
            restore: mercury_print::capture::ViewState {
                width_px: 2560,
                height_px: 1000,
                device_scale: 2.0,
                zoom_percent: 100,
                scroll_y_css: Some(0.0),
            },
            max_height_device_px: 1_000_000,
            fire_print_events: true,
        }
    }

    /// Pumps until the capture finishes, moving the clock 100 ms per pump.
    fn drive<A: EngineApi>(driver: &mut CaptureDriver<A>) -> CaptureOutcome {
        let mut now = Instant::now();
        for _ in 0..2_000 {
            match driver.pump_at(now) {
                CaptureStatus::Finished(outcome) => return outcome,
                CaptureStatus::Running => now += Duration::from_millis(100),
            }
        }
        panic!("the capture did not finish");
    }

    #[test]
    fn the_driver_forwards_actions_in_order() {
        let engine = FakeEngine::new(3000.0);
        let log = Rc::clone(&engine.log);
        let mut driver = CaptureDriver::new(engine, config(), Box::new(NullSink));
        let outcome = drive(&mut driver);
        assert_eq!(
            outcome,
            CaptureOutcome::Done {
                rows: 6000,
                truncated: false
            }
        );
        assert_eq!(
            *log.borrow(),
            vec![
                format!("evaluate({SCROLL_STATE})"),
                "evaluate(window.dispatchEvent(new Event('beforeprint')); 0)".to_owned(),
                "set_viewport(1436x1000@2 zoom 100)".to_owned(),
                "settle".to_owned(),
                format!("evaluate({HEIGHT_PROBE})"),
                "set_viewport(1436x6000@2 zoom 100)".to_owned(),
                format!("evaluate({})", scroll_script(0.0)),
                "settle".to_owned(),
                "screenshot".to_owned(),
                "set_viewport(2560x1000@2 zoom 100)".to_owned(),
                format!("evaluate({})", scroll_script(0.0)),
                "evaluate(window.dispatchEvent(new Event('afterprint')); 0)".to_owned(),
            ]
        );
    }

    #[test]
    fn the_capture_paints_because_the_engine_answers_in_a_paint() {
        let engine = PaintingEngine(FakeEngine::new(3000.0).hold_answers());
        let mut driver = CaptureDriver::new(engine, config(), Box::new(NullSink));
        assert_eq!(
            drive(&mut driver),
            CaptureOutcome::Done {
                rows: 6000,
                truncated: false
            }
        );
    }

    #[test]
    fn a_late_answer_after_cancel_is_ignored() {
        let engine = FakeEngine::new(3000.0).hold_answers();
        let log = Rc::clone(&engine.log);
        let held = Rc::clone(&engine.held);
        let mut driver = CaptureDriver::new(engine, config(), Box::new(NullSink));
        let now = Instant::now();
        assert_eq!(driver.pump_at(now), CaptureStatus::Running);
        // One held answer so far: the scroll state.
        driver.cancel();
        assert_eq!(driver.pump_at(now), CaptureStatus::Running);
        // The restore is now waiting for its scroll answer; the stale answer (the scroll
        // state) must not advance it.
        answer_held(&held, SCROLL_STATE);
        assert_eq!(driver.pump_at(now), CaptureStatus::Running);
        assert!(
            !log.borrow().iter().any(|line| line.contains("afterprint")),
            "the stale answer must not advance the restore: {:?}",
            log.borrow()
        );
        answer_held(&held, &scroll_script(0.0));
        driver.pump_at(now);
        assert_eq!(
            drive_until_finished(&mut driver, now),
            CaptureStatus::Finished(CaptureOutcome::Cancelled)
        );
    }

    /// Pumps at `now` until the capture finishes (answers are all held and called by the test).
    fn drive_until_finished<A: EngineApi>(
        driver: &mut CaptureDriver<A>,
        now: Instant,
    ) -> CaptureStatus {
        for _ in 0..100 {
            match driver.pump_at(now) {
                status @ CaptureStatus::Finished(_) => return status,
                CaptureStatus::Running => {}
            }
        }
        panic!("the capture did not finish");
    }

    #[test]
    fn a_missing_answer_times_out_after_20_seconds() {
        let engine = FakeEngine::new(3000.0).hold_answers();
        let log = Rc::clone(&engine.log);
        let held = Rc::clone(&engine.held);
        let mut driver = CaptureDriver::new(engine, config(), Box::new(NullSink));
        let t0 = Instant::now();
        driver.pump_at(t0); // the scroll state is asked; no answer
        let before = log.borrow().len();
        assert_eq!(
            driver.pump_at(t0 + Duration::from_secs(19)),
            CaptureStatus::Running
        );
        assert_eq!(log.borrow().len(), before, "19 s is not yet a timeout");
        // At 20 s the step fails and the restore starts.
        assert_eq!(
            driver.pump_at(t0 + Duration::from_secs(20)),
            CaptureStatus::Running
        );
        assert!(
            log.borrow()
                .iter()
                .any(|line| line.starts_with("set_viewport(2560x1000")),
            "the restore must run: {:?}",
            log.borrow()
        );
        // The stale answer (the scroll state) is dropped, then the restore's own steps run.
        answer_held(&held, SCROLL_STATE);
        driver.pump_at(t0 + Duration::from_secs(20));
        answer_held(&held, &scroll_script(0.0)); // the restore's scroll
        assert_eq!(
            drive_until_finished(&mut driver, t0 + Duration::from_secs(20)),
            CaptureStatus::Finished(CaptureOutcome::Failed(CaptureError::Engine(
                "timeout".to_owned()
            )))
        );
    }

    #[test]
    fn a_capture_over_the_total_budget_gives_up() {
        // Every step answers at once, but the page is so tall that the capture would take
        // longer than TOTAL_TIMEOUT: the whole capture has a budget too, so it gives up (and
        // still restores) instead of keeping the viewport for as long as the page wants.
        let engine = FakeEngine::new(2_000_000.0);
        let page = CaptureConfig {
            max_height_device_px: u32::MAX,
            ..config()
        };
        let mut driver = CaptureDriver::new(engine, page, Box::new(NullSink));
        let mut now = Instant::now();
        for _ in 0..2_000 {
            now += Duration::from_secs(2);
            if let CaptureStatus::Finished(outcome) = driver.pump_at(now) {
                assert!(
                    matches!(&outcome, CaptureOutcome::Failed(CaptureError::Engine(message)) if message.contains("too long")),
                    "{outcome:?}"
                );
                assert!(
                    driver.machine.is_finished(),
                    "the restore finishes the machine"
                );
                return;
            }
        }
        panic!("the capture never gave up");
    }

    /// A sink that refuses the first rows it is given.
    struct FailingSink;

    impl RowSink for FailingSink {
        fn push_rows(
            &mut self,
            _start_row: u32,
            _rows: &RgbaImage,
        ) -> Result<(), mercury_print::capture::SinkError> {
            Err(mercury_print::capture::SinkError::OutOfOrder {
                expected: 0,
                got: 1,
            })
        }

        fn finish(self: Box<Self>) -> Result<(), mercury_print::capture::SinkError> {
            panic!("a failed capture must not finish its sink");
        }
    }

    #[test]
    fn a_sink_failure_fails_the_capture() {
        let engine = FakeEngine::new(3000.0);
        let mut driver = CaptureDriver::new(engine, config(), Box::new(FailingSink));
        let outcome = drive(&mut driver);
        assert!(
            matches!(&outcome, CaptureOutcome::Failed(CaptureError::Engine(message)) if message.contains("row sink")),
            "{outcome:?}"
        );
    }

    #[test]
    fn a_cancelled_capture_restores_and_drops_its_sink() {
        struct PanickingSink;

        impl RowSink for PanickingSink {
            fn push_rows(
                &mut self,
                _start_row: u32,
                _rows: &RgbaImage,
            ) -> Result<(), mercury_print::capture::SinkError> {
                Ok(())
            }

            fn finish(self: Box<Self>) -> Result<(), mercury_print::capture::SinkError> {
                panic!("a cancelled capture must not finish its sink");
            }
        }

        let engine = FakeEngine::new(3000.0).hold_answers();
        let held = Rc::clone(&engine.held);
        let mut driver = CaptureDriver::new(engine, config(), Box::new(PanickingSink));
        let now = Instant::now();
        driver.pump_at(now);
        driver.cancel();
        driver.pump_at(now);
        answer_held(&held, SCROLL_STATE); // the stale scroll state
        driver.pump_at(now);
        answer_held(&held, &scroll_script(0.0)); // the restore's scroll
        assert_eq!(
            drive_until_finished(&mut driver, now),
            CaptureStatus::Finished(CaptureOutcome::Cancelled)
        );
    }

    #[test]
    fn jsvalue_numbers_become_f64() {
        assert_eq!(jsvalue_number(JSValue::Number(5.0)), Ok(5.0));
        let error = jsvalue_number(JSValue::String("a secret".to_owned())).unwrap_err();
        assert!(!error.contains("secret"), "{error}");
    }
}
