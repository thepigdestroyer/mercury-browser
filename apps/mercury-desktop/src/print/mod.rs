// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The Print window's controller: turns the print session's effects
//! ([`mercury_print::flow::PrintFlow`]) into calls on three seams; the window, the engine and
//! the printers sit behind them, so the controller's tests use fakes and never open a print
//! panel, a save panel or a printer.
//!
//! - [`PrintHost`]: the tab's engine view: starts, pumps and cancels a full-page capture, and
//!   reports the tab's title, host and view state. Only [`PrintController::pump`] gets one:
//!   every engine step it causes is done there, on the browser's own thread, and the window's
//!   callbacks only change the session's state.
//! - [`FilePicker`]: where "Save as PDF…" and the screenshot write (a save panel in the
//!   product).
//! - [`Printing`]: the printers, the print job (`lp` on Linux, the macOS panel) and the PDF
//!   viewer's hand-off.
//!
//! The pages of a print are cut from the capture's rows by a [`mercury_print::paginator::Paginator`]
//! in [`PageSink`], and kept for the thumbnails and the PDF.

pub(crate) mod capture;
mod defaults;
pub(crate) mod files;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(test)]
mod tests;
mod window;

pub(crate) use window::{
    capture_active, configure, print_pdf_file, pump, request, screenshot, tab_closed, take_requests,
};

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use image::RgbaImage;
use mercury_print::backend::{PrintError, PrintJob, PrinterInfo};
use mercury_print::capture::{CaptureConfig, CaptureOutcome, RowSink, SinkError, ViewState};
use mercury_print::flow::{
    CaptureSummary, Destination, FlowCommand, FlowEffect, FlowState, PrintFlow, Source,
};
use mercury_print::paginator::{PageImage, Paginator};
use mercury_print::pdf::{EncodedPage, PdfMetadata, encode_page, thumbnail, write_pdf};
use mercury_print::ranges::PageSelection;
use mercury_print::setup::{MAX_PAGES, MAX_SCREENSHOT_DEVICE_PX, MAX_SCREENSHOT_PIXELS, PageSetup};
use talaria_core::TabId;

use crate::controls::file_panel::FileChosen;

/// What the controller learns about one tab, to start a print of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PageInfo {
    pub title: String,
    pub host: String,
    pub url: String,
    pub view: ViewState,
}

/// The tab's engine view, as the controller needs it.
pub(crate) trait PrintHost {
    /// Starts a capture of `tab`; false when the tab has no web view (yet).
    fn start_capture(&mut self, tab: TabId, config: CaptureConfig, sink: Box<dyn RowSink>) -> bool;
    /// Advances the running capture; `Some` once it has finished.
    fn pump_capture(&mut self) -> Option<CaptureOutcome>;
    /// Stops the running capture (it restores the view and reports `Cancelled`).
    fn cancel_capture(&mut self);
    /// The tab's title, host and view, or `None` when the tab has no web view.
    fn page_info(&self, tab: TabId) -> Option<PageInfo>;
    /// Whether this host can do anything at all (the placeholder of a callback cannot).
    fn available(&self) -> bool {
        true
    }
}

/// The window a save panel is attached to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelOwner {
    /// The browser window, for a screenshot of its page.
    Browser,
    /// The Print window, for "Save as PDF…".
    PrintWindow,
}

/// Where a saved file goes.
pub(crate) trait FilePicker {
    /// Asks for a path, suggesting `suggested` (a file name) in `dir`. Returns at once; `done`
    /// gets the answer later, `None` if the user cancelled. It must not wait for the user: the
    /// controller is pumped while the browser window draws a frame.
    fn save(&self, owner: PanelOwner, suggested: &str, dir: &Path, done: FileChosen);
    /// Takes the Print window's panel down, because its print is over.
    fn dismiss(&self);
    /// Whether this platform has a save panel at all (the non-macOS stub has none yet).
    fn available(&self) -> bool {
        true
    }
}

/// What became of the system print panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelOutcome {
    Printed,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Cancelled,
}

/// The printers and the jobs.
pub(crate) trait Printing {
    fn printers(&self) -> Vec<PrinterInfo>;
    fn print(&self, job: PrintJob) -> Result<(), PrintError>;
    /// Shows the system print panel for `job` (the panel chooses the printer).
    fn panel(&self, job: PrintJob) -> Result<PanelOutcome, PrintError>;
    /// Prints a PDF file as it is, through the system (the PDF viewer's ⌘P): the original
    /// bytes, never rasterised. On macOS the panel is the preview.
    fn print_pdf_original(&self, path: &Path) -> Result<PanelOutcome, PrintError>;
}

/// A page kept after the capture: encoded once when it was cut, with its thumbnail. The decoded
/// page is dropped, so a long document costs compressed pages and small thumbnails, not RGBA.
pub(crate) struct StoredPage {
    pub encoded: EncodedPage,
    pub thumbnail: RgbaImage,
}

/// The pages of one capture, cut as the rows arrive and encoded at once.
///
/// The sink owns the [`Paginator`]; the controller reads the stored pages through the shared
/// list.
pub(crate) struct PageSink {
    paginator: Option<Paginator>,
    pages: Rc<RefCell<Vec<StoredPage>>>,
}

/// Encodes freshly cut pages and keeps them compressed: memory never holds more than the page
/// being cut plus the compressed pages and their thumbnails.
fn store_pages(pages: &Rc<RefCell<Vec<StoredPage>>>, ready: Vec<PageImage>) {
    let mut pages = pages.borrow_mut();
    for page in ready {
        pages.push(StoredPage {
            encoded: encode_page(&page.rgba),
            thumbnail: thumbnail(&page.rgba, 200),
        });
    }
}

impl RowSink for PageSink {
    fn push_rows(&mut self, _start_row: u32, rows: &RgbaImage) -> Result<(), SinkError> {
        let Some(paginator) = self.paginator.as_mut() else {
            return Err(SinkError::TooManyRows { height: 0 });
        };
        paginator.push_rows(rows);
        let ready = paginator.ready_pages();
        store_pages(&self.pages, ready);
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), SinkError> {
        let Some(paginator) = self.paginator.take() else {
            return Ok(());
        };
        let rest = paginator.finish();
        store_pages(&self.pages, rest);
        Ok(())
    }
}

/// The rows of a full-page screenshot, kept until the whole page is known (a PNG needs its
/// height up front, and the height is only known at the end of the capture).
pub(crate) struct ScreenshotSink {
    rows: Rc<RefCell<Vec<(u32, RgbaImage)>>>,
}

impl RowSink for ScreenshotSink {
    fn push_rows(&mut self, start_row: u32, rows: &RgbaImage) -> Result<(), SinkError> {
        self.rows.borrow_mut().push((start_row, rows.clone()));
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), SinkError> {
        Ok(())
    }
}

/// Places screenshot rows by absolute row into one image (white where a row is missing).
pub(crate) fn assemble_screenshot(rows: &[(u32, RgbaImage)], height: u32) -> Option<RgbaImage> {
    let first = rows.first()?;
    let width = first.1.width();
    let mut image = RgbaImage::from_pixel(width, height.max(1), image::Rgba([255, 255, 255, 255]));
    for (start, tile) in rows {
        if tile.width() != width {
            continue;
        }
        for y in 0..tile.height() {
            let target = start + y;
            if target >= image.height() {
                break;
            }
            for x in 0..width {
                image.put_pixel(x, target, *tile.get_pixel(x, y));
            }
        }
    }
    Some(image)
}

/// What the controller must still do with the host, from a step that had none (a window
/// callback): done by the next [`PrintController::pump`].
enum HostWork {
    Start(CaptureConfig),
    Cancel,
}

/// The rows of a screenshot, shared with the sink that writes them.
type ScreenshotRows = Rc<RefCell<Vec<(u32, RgbaImage)>>>;

/// The running capture of the session.
struct CaptureSession {
    pages: Rc<RefCell<Vec<StoredPage>>>,
    screenshot_rows: Option<ScreenshotRows>,
}

/// One print session's controller: the flow, the seams and the captured pages.
pub(crate) struct PrintController {
    flow: PrintFlow,
    picker: Box<dyn FilePicker>,
    printing: Box<dyn Printing>,
    pages: Vec<StoredPage>,
    capture: Option<CaptureSession>,
    /// Requests not yet started: for other tabs (printed when the user switches to them) or
    /// for this one (started by the next pump).
    wanted: VecDeque<(TabId, Source)>,
    /// Host work left by a callback; done by the next pump.
    host_work: VecDeque<HostWork>,
    active_tab: TabId,
    /// The tab the print in progress belongs to (the flow has only its number).
    tab: Option<TabId>,
    /// The page being printed: its title and address go into the PDF's metadata.
    page: Option<PageInfo>,
    /// The last message for the user that is not a flow state (an invalid range, a failed job).
    notice: Option<String>,
    /// A request brought the Print window forward; the window reads it once.
    focus: Cell<bool>,
    /// The last destination chosen in the window.
    destination: Destination,
    /// Where the temporary PDFs of "Print…" are written.
    temp_dir: PathBuf,
    /// The printers, read when the window opens.
    printers: Vec<PrinterInfo>,
    /// The pages text as the user last set it (the flow keeps its own copy).
    selection_text: String,
    /// The answer to the save panel of "Save as PDF…", while that panel is open.
    saving: Option<Receiver<Option<PathBuf>>>,
}

impl PrintController {
    pub(crate) fn new(
        picker: Box<dyn FilePicker>,
        printing: Box<dyn Printing>,
        setup: PageSetup,
        temp_dir: PathBuf,
        active_tab: TabId,
    ) -> Self {
        Self {
            flow: PrintFlow::new(setup),
            picker,
            printing,
            pages: Vec::new(),
            capture: None,
            wanted: VecDeque::new(),
            host_work: VecDeque::new(),
            active_tab,
            tab: None,
            page: None,
            notice: None,
            focus: Cell::new(false),
            destination: Destination::SavePdf,
            temp_dir,
            printers: Vec::new(),
            selection_text: String::new(),
            saving: None,
        }
    }

    /// The tab the user is looking at; a request for another tab waits until it is active.
    pub(crate) fn set_active_tab(&mut self, tab: TabId) {
        self.active_tab = tab;
    }

    /// A print of `tab` was asked for (⌘P, the menu, the context menu or `window.print()`).
    /// The next [`pump`](Self::pump) starts it.
    pub(crate) fn request(&mut self, tab: TabId, source: Source) {
        // Keep only the latest request of a tab.
        self.wanted.retain(|(queued, _)| *queued != tab);
        self.wanted.push_back((tab, source));
    }

    /// Carries on with "Save as PDF…" once its save panel has an answer.
    fn save_answered(&mut self, host: &mut dyn PrintHost) {
        let Some(saving) = &self.saving else {
            return;
        };
        let path = match saving.try_recv() {
            Ok(path) => path,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        self.saving = None;
        if let Some(path) = path {
            let _ = self.handle(host, FlowCommand::SaveAs(path));
        }
    }

    /// Advances the session: starts a wanted print, pumps the capture, runs the flow's timers
    /// and carries out its effects. Call once per engine pump.
    pub(crate) fn pump(&mut self, host: &mut dyn PrintHost) {
        self.save_answered(host);
        // The active tab's request goes first, wherever it sits in the queue: a background
        // tab's request must never starve the tab the user is looking at.
        if let Some(index) = self
            .wanted
            .iter()
            .position(|(tab, _)| *tab == self.active_tab)
            && let Some((tab, source)) = self.wanted.remove(index)
            && !self.start_request(host, tab, source)
        {
            self.wanted.push_back((tab, source));
        }
        // The work a callback left behind first: a cancel must reach the capture before it
        // is pumped again.
        while let Some(work) = self.host_work.pop_front() {
            match work {
                HostWork::Start(config) => self.start_capture(host, config),
                HostWork::Cancel => host.cancel_capture(),
            }
        }
        if self.capture.is_some() {
            if let Some(outcome) = host.pump_capture() {
                self.capture_finished(outcome);
            } else {
                let ready = self
                    .capture
                    .as_ref()
                    .map(|capture| capture.pages.borrow().len())
                    .unwrap_or(0);
                if ready > 0 {
                    let _ = self.handle(host, FlowCommand::CaptureProgress { pages_ready: ready });
                }
            }
        }
        let _ = self.handle(host, FlowCommand::RecaptureDue(Instant::now()));
    }

    /// Starts a request, or decides that it must wait. Returns false when it stays queued.
    fn start_request(&mut self, host: &mut dyn PrintHost, tab: TabId, source: Source) -> bool {
        let Some(info) = host.page_info(tab) else {
            log::debug!("print: tab {} has no web view yet", tab.value());
            return true;
        };
        if self.flow.state() != &FlowState::Idle {
            // The session belongs to an earlier request. Only a page request for its own tab
            // is acted on (it brings the window forward); a screenshot, or another tab's
            // request, waits until the session closes. The session's page is never replaced.
            if self.flow.tab() == Some(tab.value()) && matches!(source, Source::Page { .. }) {
                let _ = self.handle(
                    host,
                    FlowCommand::Request {
                        tab: tab.value(),
                        source,
                        view: info.view,
                        now: Instant::now(),
                    },
                );
                return true;
            }
            return false;
        }
        if self.capture.is_some() {
            // A capture is still changing the tab's view: wait for it to restore, so the new
            // capture's restore state is the true original (never paper width, 2x and 100 %).
            return false;
        }
        self.page = Some(info.clone());
        self.tab = Some(tab);
        self.notice = None;
        // A new session starts with every page selected, not the last print's ranges.
        self.selection_text.clear();
        let _ = self.handle(host, FlowCommand::SelectionChanged(String::new()));
        if matches!(source, Source::Screenshot) {
            self.start_screenshot(host, tab, info);
            return true;
        }
        self.printers = self.printing.printers();
        let _ = self.handle(
            host,
            FlowCommand::Request {
                tab: tab.value(),
                source,
                view: info.view,
                now: Instant::now(),
            },
        );
        true
    }

    /// The full-page screenshot of `tab`: no window, a PNG at a path chosen when it is done.
    fn start_screenshot(&mut self, host: &mut dyn PrintHost, tab: TabId, info: PageInfo) {
        let scale = if info.view.device_scale > 0.0 {
            info.view.device_scale
        } else {
            1.0
        };
        // The height cap is the smaller of the screenshot height and the pixel budget, so a
        // very wide tab cannot allocate more than MAX_SCREENSHOT_PIXELS.
        let width_device = info.view.width_px.max(1);
        let pixel_cap = (MAX_SCREENSHOT_PIXELS / u64::from(width_device))
            .min(u64::from(MAX_SCREENSHOT_DEVICE_PX));
        let config = CaptureConfig {
            width_css: ((info.view.width_px as f32 / scale).round() as u32).max(1),
            device_scale: scale,
            restore: info.view,
            max_height_device_px: u32::try_from(pixel_cap)
                .unwrap_or(MAX_SCREENSHOT_DEVICE_PX)
                .max(1),
            fire_print_events: false,
        };
        let rows = Rc::new(RefCell::new(Vec::new()));
        let sink = Box::new(ScreenshotSink {
            rows: Rc::clone(&rows),
        });
        if host.start_capture(tab, config, sink) {
            self.capture = Some(CaptureSession {
                pages: Rc::new(RefCell::new(Vec::new())),
                screenshot_rows: Some(rows),
            });
        }
    }

    fn capture_finished(&mut self, outcome: CaptureOutcome) {
        let Some(capture) = self.capture.take() else {
            return;
        };
        if capture.screenshot_rows.is_some() {
            self.screenshot_finished(&capture, outcome);
            return;
        }
        match outcome {
            CaptureOutcome::Done { truncated, .. } => {
                // Move the stored pages: they are already encoded, and a clone would double
                // the memory of the document.
                self.pages = std::mem::take(&mut *capture.pages.borrow_mut());
                let summary = CaptureSummary {
                    pages: self.pages.len().max(1),
                    truncated,
                };
                let mut host = NoHost;
                let _ = self.handle(&mut host, FlowCommand::CaptureFinished(Ok(summary)));
            }
            CaptureOutcome::Cancelled => {
                // The flow left the capture already (Cancel); nothing to report.
            }
            CaptureOutcome::Failed(error) => {
                let mut host = NoHost;
                let _ = self.handle(
                    &mut host,
                    FlowCommand::CaptureFinished(Err(error.to_string())),
                );
            }
        }
    }

    /// Writes the screenshot as a PNG, at a path the user chooses.
    fn screenshot_finished(&mut self, capture: &CaptureSession, outcome: CaptureOutcome) {
        let (total_rows, truncated) = match outcome {
            CaptureOutcome::Done { rows, truncated } => (rows, truncated),
            CaptureOutcome::Failed(error) => {
                log::warn!("print: the screenshot failed: {error}");
                return;
            }
            CaptureOutcome::Cancelled => return,
        };
        let Some(shared) = capture.screenshot_rows.as_ref() else {
            return;
        };
        let rows = shared.borrow();
        let Some(image) = assemble_screenshot(&rows, total_rows) else {
            return;
        };
        drop(rows);
        let host = self
            .page
            .as_ref()
            .map(|page| page.host.clone())
            .unwrap_or_default();
        let suggested = mercury_print::names::suggested_screenshot_name(
            host.as_str(),
            std::time::SystemTime::now(),
        );
        let dir = files::downloads_dir();
        if !self.picker.available() {
            self.notice = Some("Saving files is not available on this platform yet".to_owned());
            return;
        }
        let write = move |path: Option<PathBuf>| {
            let Some(path) = path else {
                return;
            };
            match files::write_atomically(&path, &encode_png(&image)) {
                Ok(()) => {
                    if truncated {
                        log::info!("print: the screenshot was cut at the height cap");
                    }
                }
                Err(error) => log::warn!("print: could not write the screenshot: {error}"),
            }
        };
        self.picker
            .save(PanelOwner::Browser, &suggested, &dir, Box::new(write));
    }

    /// The window's Cancel button (and Escape).
    pub(crate) fn cancel(&mut self) {
        self.notice = None;
        let mut host = NoHost;
        let _ = self.handle(&mut host, FlowCommand::Cancel(Instant::now()));
    }

    /// The window's primary button: "Save as PDF…" or "Print…".
    pub(crate) fn primary(&mut self) {
        if self.flow.state() != &FlowState::Ready {
            return;
        }
        if self.destination == Destination::SavePdf {
            if self.saving.is_some() {
                return;
            }
            let (title, host_name) = self.page_parts();
            let suggested = mercury_print::names::suggested_pdf_name(&title, &host_name);
            let dir = files::downloads_dir();
            if !self.picker.available() {
                self.notice = Some("Saving files is not available on this platform yet".to_owned());
                return;
            }
            let (answer, saving) = mpsc::channel();
            self.saving = Some(saving);
            let answered = move |path| {
                let _ = answer.send(path);
            };
            self.picker.save(
                PanelOwner::PrintWindow,
                &suggested,
                &dir,
                Box::new(answered),
            );
        } else {
            let mut host = NoHost;
            let _ = self.handle(&mut host, FlowCommand::Print);
        }
    }

    fn page_parts(&self) -> (String, String) {
        self.page
            .as_ref()
            .map(|page| (page.title.clone(), page.host.clone()))
            .unwrap_or_default()
    }

    /// The window's setup controls (paper, orientation, margins, scale).
    pub(crate) fn setup_changed(&mut self, setup: PageSetup) {
        self.notice = None;
        let mut host = NoHost;
        let _ = self.handle(&mut host, FlowCommand::SetupChanged(setup, Instant::now()));
    }

    pub(crate) fn pages_text_edited(&mut self, text: String) {
        self.notice = None;
        self.selection_text = text.clone();
        let mut host = NoHost;
        let _ = self.handle(&mut host, FlowCommand::SelectionChanged(text));
    }

    /// A thumbnail was clicked: that page is added to (or removed from) the pages to print.
    pub(crate) fn page_clicked(&mut self, number: usize) {
        let total = self.pages.len();
        let selection = PageSelection::parse(&self.selection_text, total)
            .unwrap_or_else(|_| PageSelection::all(total));
        let mut pages = selection.pages().to_vec();
        match pages.iter().position(|page| *page == number) {
            Some(index) => {
                pages.remove(index);
            }
            None if number <= total => pages.push(number),
            None => return,
        }
        let text = if pages.is_empty() {
            String::new()
        } else {
            // Parse the list again to get the compact "1-3, 5" form.
            let list = pages
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(",");
            PageSelection::parse(&list, total)
                .map(|selection| selection.to_text())
                .unwrap_or_else(|_| list)
        };
        self.pages_text_edited(text);
    }

    pub(crate) fn copies_changed(&mut self, copies: u32) {
        self.notice = None;
        let mut host = NoHost;
        let _ = self.handle(&mut host, FlowCommand::CopiesChanged(copies));
    }

    pub(crate) fn destination_changed(&mut self, destination: Destination) {
        self.notice = None;
        self.destination = destination.clone();
        let mut host = NoHost;
        let _ = self.handle(&mut host, FlowCommand::DestinationChanged(destination));
    }

    /// The tab closed: cancels its print, silently.
    pub(crate) fn tab_closed(&mut self, tab: TabId) {
        self.wanted.retain(|(queued, _)| *queued != tab);
        if self.tab == Some(tab) {
            let mut host = NoHost;
            let _ = self.handle(&mut host, FlowCommand::TabClosed(tab.value()));
            self.tab = None;
        }
    }

    /// Whether a capture is changing the tab's view right now (the window must not present or
    /// resize it meanwhile).
    pub(crate) fn capture_active(&self) -> bool {
        self.capture.is_some()
    }

    /// The setup shown in the window.
    pub(crate) fn setup(&self) -> PageSetup {
        *self.flow.setup()
    }

    /// The printers the window offers.
    pub(crate) fn printers(&self) -> &[PrinterInfo] {
        &self.printers
    }

    /// Where the session is.
    pub(crate) fn state(&self) -> &FlowState {
        self.flow.state()
    }

    /// The tab of the session, as the flow knows it.
    pub(crate) fn tab_number(&self) -> Option<u64> {
        self.flow.tab()
    }

    /// The pages captured so far, encoded with their thumbnails.
    pub(crate) fn pages(&self) -> &[StoredPage] {
        &self.pages
    }

    /// The last message for the user that is not a flow state, if any.
    pub(crate) fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Whether a request brought the Print window forward; reading it clears it.
    pub(crate) fn take_focus(&self) -> bool {
        self.focus.replace(false)
    }

    /// The pages text as the user last set it.
    pub(crate) fn selection_text(&self) -> &str {
        &self.selection_text
    }

    /// Whether the page was cut at the page cap.
    pub(crate) fn truncated(&self) -> bool {
        self.flow.truncated()
    }

    /// The printing of this platform.
    pub(crate) fn printing(&self) -> &dyn Printing {
        &*self.printing
    }

    /// Runs one command through the flow and carries out its effects; `host` is `NoHost` when
    /// the caller has none (a callback), and engine work is then left for the next pump.
    fn handle(&mut self, host: &mut dyn PrintHost, command: FlowCommand) -> Vec<FlowEffect> {
        let effects = self.flow.handle(command);
        if self.flow.state() != &FlowState::Ready && self.saving.take().is_some() {
            self.picker.dismiss();
        }
        self.perform(host, effects)
    }

    fn perform(&mut self, host: &mut dyn PrintHost, effects: Vec<FlowEffect>) -> Vec<FlowEffect> {
        let mut for_window = Vec::new();
        for effect in effects {
            match effect {
                FlowEffect::StartCapture(config) => {
                    if host.available() {
                        self.start_capture(host, config);
                    } else {
                        self.host_work.push_back(HostWork::Start(config));
                    }
                }
                FlowEffect::CancelCapture => {
                    if host.available() {
                        host.cancel_capture();
                        self.capture = None;
                    } else {
                        self.host_work.push_back(HostWork::Cancel);
                    }
                }
                FlowEffect::WritePdf { path, selection } => {
                    let result = self.write_pdf(&path, &selection);
                    let _ = self.handle(host, FlowCommand::JobFinished(result, Instant::now()));
                }
                FlowEffect::SubmitJob(job) => {
                    let result = self.submit_job(job);
                    let _ = self.handle(host, FlowCommand::JobFinished(result, Instant::now()));
                }
                FlowEffect::ShowPanel(job) => {
                    let result = self.show_panel(job);
                    let _ = self.handle(host, FlowCommand::JobFinished(result, Instant::now()));
                }
                FlowEffect::Notify(message) => self.notice = Some(message),
                FlowEffect::FocusWindow => self.focus.set(true),
                other => for_window.push(other),
            }
        }
        for_window
    }

    fn start_capture(&mut self, host: &mut dyn PrintHost, config: CaptureConfig) {
        let Some(tab) = self.tab else {
            return;
        };
        self.pages.clear();
        let pages = Rc::new(RefCell::new(Vec::new()));
        let page_rows = self.page_rows(&config);
        let paginator = Paginator::new(page_rows, page_rows / 10, MAX_PAGES);
        let sink = Box::new(PageSink {
            paginator: Some(paginator),
            pages: Rc::clone(&pages),
        });
        if host.start_capture(tab, config, sink) {
            self.capture = Some(CaptureSession {
                pages,
                screenshot_rows: None,
            });
        } else {
            let _ = self.handle(
                host,
                FlowCommand::CaptureFinished(Err("the tab has no web view to print".to_owned())),
            );
        }
    }

    /// The page height of the print, in device pixels.
    fn page_rows(&self, config: &CaptureConfig) -> u32 {
        (self.flow.setup().content_height_css_px() as f32 * config.device_scale).round() as u32
    }

    /// Writes the selected pages to `path`: a `.part` file renamed at the end.
    fn write_pdf(&self, path: &Path, selection: &PageSelection) -> Result<(), String> {
        let bytes = self
            .pdf_bytes(selection)
            .map_err(|error| error.to_string())?;
        files::write_atomically(path, &bytes).map_err(|error| error.to_string())
    }

    fn pdf_bytes(
        &self,
        selection: &PageSelection,
    ) -> Result<Vec<u8>, mercury_print::pdf::PdfError> {
        // The pages are already encoded: no page is decoded again for a print or a save.
        let encoded: Vec<&EncodedPage> = selection
            .pages()
            .iter()
            .filter_map(|number| self.pages.get(number - 1))
            .map(|page| &page.encoded)
            .collect();
        write_pdf(&encoded, self.flow.setup(), 2.0, &self.metadata())
    }

    fn metadata(&self) -> PdfMetadata {
        PdfMetadata {
            title: self.page_parts().0,
            author: None,
            url: self
                .page
                .as_ref()
                .map(|page| page.url.clone())
                .unwrap_or_default(),
            created: std::time::SystemTime::now(),
        }
    }

    /// Writes the temporary PDF and hands it to the printer.
    fn submit_job(&mut self, mut job: PrintJob) -> Result<(), String> {
        let pdf = self.temp_pdf(&job.selection)?;
        job.pdf = pdf.clone();
        job.title = self.page_parts().0;
        let result = self.printing.print(job).map_err(|error| error.to_string());
        let _ = std::fs::remove_file(&pdf);
        result
    }

    /// Shows the system print panel for the temporary PDF.
    fn show_panel(&mut self, mut job: PrintJob) -> Result<(), String> {
        let pdf = self.temp_pdf(&job.selection)?;
        job.pdf = pdf.clone();
        job.title = self.page_parts().0;
        let result = self.printing.panel(job);
        let _ = std::fs::remove_file(&pdf);
        match result {
            Ok(PanelOutcome::Printed | PanelOutcome::Cancelled) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// A temporary PDF of the selection, in the private print directory.
    fn temp_pdf(&self, selection: &PageSelection) -> Result<PathBuf, String> {
        let bytes = self
            .pdf_bytes(selection)
            .map_err(|error| error.to_string())?;
        files::write_private(&self.temp_dir, &bytes).map_err(|error| error.to_string())
    }
}

/// The host of a step that has none: every engine call is refused, and the controller leaves
/// the work for the next pump.
struct NoHost;

impl PrintHost for NoHost {
    fn start_capture(
        &mut self,
        _tab: TabId,
        _config: CaptureConfig,
        _sink: Box<dyn RowSink>,
    ) -> bool {
        false
    }

    fn pump_capture(&mut self) -> Option<CaptureOutcome> {
        None
    }

    fn cancel_capture(&mut self) {}

    fn page_info(&self, _tab: TabId) -> Option<PageInfo> {
        None
    }

    fn available(&self) -> bool {
        false
    }
}

/// A PNG of `image`.
pub(crate) fn encode_png(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut bytes);
    if image::ImageEncoder::write_image(
        encoder,
        image.as_raw(),
        image.width(),
        image.height(),
        image::ExtendedColorType::Rgba8,
    )
    .is_err()
    {
        return Vec::new();
    }
    bytes
}
