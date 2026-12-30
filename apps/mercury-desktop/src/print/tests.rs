// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The print controller against fakes: no engine, no window, no printer, no panel.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use image::{Rgba, RgbaImage};
use mercury_print::backend::{PrintError, PrintJob, PrinterInfo};
use mercury_print::capture::{CaptureConfig, CaptureOutcome, RowSink, ViewState};
use mercury_print::flow::{Destination, FlowState, Source};
use mercury_print::ranges::PageSelection;
use mercury_print::setup::PageSetup;
use talaria_core::TabId;

use crate::controls::file_panel::FileChosen;
use crate::print::{
    FilePicker, PageInfo, PanelOutcome, PanelOwner, PrintController, PrintHost, Printing,
    assemble_screenshot,
};

const TAB: TabId = TabId::new(7);

fn setup() -> PageSetup {
    PageSetup {
        paper: mercury_print::paper::PaperSize::A4,
        orientation: mercury_print::paper::Orientation::Portrait,
        margins: mercury_print::paper::MarginPreset::Default,
        scale_percent: 100,
    }
}

fn view() -> ViewState {
    ViewState {
        width_px: 1600,
        height_px: 1000,
        device_scale: 2.0,
        zoom_percent: 100,
        scroll_y_css: Some(0.0),
    }
}

fn info() -> PageInfo {
    PageInfo {
        title: "A page: with / odd chars".to_owned(),
        host: "example.com".to_owned(),
        url: "https://example.com/article".to_owned(),
        view: view(),
    }
}

/// The engine: records what it is asked, answers a capture with two white pages.
struct FakeHost {
    info: Option<PageInfo>,
    started: Vec<(TabId, CaptureConfig)>,
    sink: Option<Box<dyn RowSink>>,
    cancelled: u32,
    cancelled_outcome: bool,
    finished: bool,
    /// When false, the capture never finishes (the tab is closed or cancelled first).
    answers_capture: bool,
}

impl FakeHost {
    fn new() -> Self {
        Self {
            info: Some(info()),
            started: Vec::new(),
            sink: None,
            cancelled: 0,
            cancelled_outcome: false,
            finished: false,
            answers_capture: true,
        }
    }
}

impl PrintHost for FakeHost {
    fn start_capture(&mut self, tab: TabId, config: CaptureConfig, sink: Box<dyn RowSink>) -> bool {
        self.started.push((tab, config));
        self.sink = Some(sink);
        self.finished = false;
        true
    }

    fn pump_capture(&mut self) -> Option<CaptureOutcome> {
        if std::mem::take(&mut self.cancelled_outcome) {
            return Some(CaptureOutcome::Cancelled);
        }
        if self.finished || !self.answers_capture {
            return None;
        }
        let mut sink = self.sink.take()?;
        // Two pages of rows, then the end.
        let page_rows = 2 * 1046_u32; // A4 content height at 2x
        for _ in 0..2 {
            let rows = RgbaImage::from_pixel(1436, page_rows, Rgba([250, 250, 250, 255]));
            sink.push_rows(0, &rows).expect("the sink takes rows");
        }
        sink.finish().expect("the sink finishes");
        self.finished = true;
        Some(CaptureOutcome::Done {
            rows: 2 * page_rows,
            truncated: false,
        })
    }

    fn cancel_capture(&mut self) {
        self.cancelled += 1;
        self.sink = None;
        self.cancelled_outcome = true;
    }

    fn page_info(&self, _tab: TabId) -> Option<PageInfo> {
        self.info.clone()
    }
}

/// Saves where it is told to; records what was suggested.
#[derive(Default)]
struct FakePicker {
    suggested: RefCell<Vec<String>>,
    path: Option<PathBuf>,
    /// The panels the test answers itself. Without it every panel answers `path` at once.
    open: Option<OpenPanels>,
    /// The platform has no save panel (the non-macOS stub).
    unsupported: bool,
}

/// The save panels that are open, shared with the test.
#[derive(Clone, Default)]
struct OpenPanels(Rc<RefCell<Vec<(PanelOwner, FileChosen)>>>);

impl OpenPanels {
    fn owners(&self) -> Vec<PanelOwner> {
        self.0.borrow().iter().map(|(owner, _)| *owner).collect()
    }

    /// Answers the panel that was opened first.
    fn answer(&self, path: Option<PathBuf>) {
        let (_, done) = self.0.borrow_mut().remove(0);
        done(path);
    }
}

impl FilePicker for FakePicker {
    fn save(&self, owner: PanelOwner, suggested: &str, _dir: &Path, done: FileChosen) {
        self.suggested.borrow_mut().push(suggested.to_owned());
        match &self.open {
            Some(open) => open.0.borrow_mut().push((owner, done)),
            None => done(self.path.clone()),
        }
    }

    fn dismiss(&self) {
        if let Some(open) = &self.open {
            open.0
                .borrow_mut()
                .retain(|(owner, _)| *owner != PanelOwner::PrintWindow);
        }
    }

    fn available(&self) -> bool {
        !self.unsupported
    }
}

/// The printers: records every job and panel, shared with the test.
#[derive(Default)]
struct FakePrinting {
    jobs: Vec<PrintJob>,
    panels: Vec<PrintJob>,
    printers: Vec<PrinterInfo>,
}

#[derive(Clone, Default)]
struct SharedPrinting(Rc<RefCell<FakePrinting>>);

impl Printing for SharedPrinting {
    fn printers(&self) -> Vec<PrinterInfo> {
        self.0.borrow().printers.clone()
    }

    fn print(&self, job: PrintJob) -> Result<(), PrintError> {
        self.0.borrow_mut().jobs.push(job);
        Ok(())
    }

    fn panel(&self, job: PrintJob) -> Result<PanelOutcome, PrintError> {
        self.0.borrow_mut().panels.push(job);
        Ok(PanelOutcome::Cancelled)
    }

    fn print_pdf_original(&self, _path: &Path) -> Result<PanelOutcome, PrintError> {
        Ok(PanelOutcome::Cancelled)
    }
}

fn printer() -> PrinterInfo {
    PrinterInfo {
        id: "Brother_HL".to_owned(),
        name: "Brother HL".to_owned(),
        is_default: true,
        accepting: true,
    }
}

fn temp_dir() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "mercury-print-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

fn new_controller(picker: FakePicker) -> (PrintController, FakeHost, SharedPrinting, PathBuf) {
    let printing = SharedPrinting(Rc::new(RefCell::new(FakePrinting {
        printers: vec![printer()],
        ..FakePrinting::default()
    })));
    let dir = temp_dir();
    let controller = PrintController::new(
        Box::new(picker),
        Box::new(printing.clone()),
        setup(),
        dir.clone(),
        TAB,
    );
    (controller, FakeHost::new(), printing, dir)
}

/// A controller whose capture has finished: two pages are ready.
fn ready_controller(picker: FakePicker) -> (PrintController, FakeHost, SharedPrinting, PathBuf) {
    let (mut controller, mut host, printing, dir) = new_controller(picker);
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host); // starts the capture
    controller.pump(&mut host); // the pages arrive
    assert_eq!(controller.state(), &FlowState::Ready);
    (controller, host, printing, dir)
}

#[test]
fn request_starts_a_capture_with_the_page_width_and_view() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    // The capture is still running: the window is preparing.
    host.answers_capture = false;
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    assert_eq!(host.started.len(), 1);
    let (tab, config) = &host.started[0];
    assert_eq!(*tab, TAB);
    assert_eq!(config.width_css, setup().content_width_css_px());
    assert_eq!(config.device_scale, 2.0);
    assert!(config.fire_print_events);
    assert_eq!(config.restore, view());
    assert_eq!(
        config.max_height_device_px,
        mercury_print::setup::MAX_PAGES as u32 * setup().content_height_css_px() * 2
    );
    assert_eq!(controller.state(), &FlowState::Preparing);
}

#[test]
fn finished_capture_fills_the_pages() {
    let (controller, _host, _printing, _dir) = ready_controller(FakePicker::default());
    assert_eq!(controller.pages().len(), 2);
}

#[test]
fn save_as_writes_a_valid_pdf_to_the_chosen_path() {
    let dir = temp_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.pdf");
    let (mut controller, mut host, _printing, _temp) = ready_controller(FakePicker {
        path: Some(path.clone()),
        ..FakePicker::default()
    });
    controller.pump(&mut host);
    controller.primary();
    controller.pump(&mut host); // the panel's answer arrives
    assert_eq!(
        controller.state(),
        &FlowState::Idle,
        "done closes the window"
    );
    let bytes = std::fs::read(&path).expect("the PDF was written");
    assert!(bytes.starts_with(b"%PDF-"));
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    assert!(!PathBuf::from(part).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unwritable_target_shows_an_error_and_keeps_the_window() {
    let (mut controller, mut host, _printing, _dir) = ready_controller(FakePicker {
        path: Some(PathBuf::from("/nonexistent-dir-of-mercury/page.pdf")),
        ..FakePicker::default()
    });
    controller.pump(&mut host);
    controller.primary();
    controller.pump(&mut host);
    assert!(matches!(controller.state(), FlowState::Failed(_)));
}

#[test]
fn save_as_waits_for_the_panel() {
    let dir = temp_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.pdf");
    let open = OpenPanels::default();
    let (mut controller, mut host, _printing, _temp) = ready_controller(FakePicker {
        open: Some(open.clone()),
        ..FakePicker::default()
    });
    controller.primary();
    controller.primary();
    controller.pump(&mut host);
    assert_eq!(open.owners(), [PanelOwner::PrintWindow], "one panel only");
    assert_eq!(controller.state(), &FlowState::Ready);

    open.answer(None);
    controller.pump(&mut host);
    assert_eq!(
        controller.state(),
        &FlowState::Ready,
        "cancelling the panel keeps the window"
    );

    controller.primary();
    open.answer(Some(path.clone()));
    controller.pump(&mut host);
    assert_eq!(controller.state(), &FlowState::Idle);
    assert!(path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_print_that_ends_takes_its_save_panel_down() {
    let open = OpenPanels::default();
    let (mut controller, _host, _printing, _dir) = ready_controller(FakePicker {
        open: Some(open.clone()),
        ..FakePicker::default()
    });
    controller.primary();
    controller.tab_closed(TAB);
    assert_eq!(controller.state(), &FlowState::Idle);
    assert!(open.owners().is_empty());
}

#[test]
fn print_calls_the_backend_with_the_selection_and_copies() {
    let (mut controller, mut host, printing, _dir) = ready_controller(FakePicker::default());
    controller.pump(&mut host);
    controller.pages_text_edited("2".to_owned());
    controller.copies_changed(3);
    controller.destination_changed(Destination::Printer(Some("Brother_HL".to_owned())));
    controller.primary();
    assert_eq!(controller.state(), &FlowState::Idle);
    let printing = printing.0.borrow();
    assert_eq!(printing.jobs.len(), 1);
    let job = &printing.jobs[0];
    assert_eq!(job.copies, 3);
    assert_eq!(job.selection.pages(), &[2]);
    assert_eq!(job.printer.as_deref(), Some("Brother_HL"));
    assert_eq!(job.setup, setup());
    assert_eq!(job.title, "A page: with / odd chars");
    assert!(
        !job.pdf.exists(),
        "the temporary PDF is removed after the job"
    );
}

#[test]
fn the_panel_destination_shows_the_panel() {
    let (mut controller, mut host, printing, _dir) = ready_controller(FakePicker::default());
    controller.pump(&mut host);
    controller.destination_changed(Destination::Printer(None));
    controller.primary();
    assert_eq!(printing.0.borrow().panels.len(), 1);
}

#[test]
fn a_request_for_a_background_tab_waits_until_it_is_shown() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    let other = TabId::new(9);
    controller.request(
        other,
        Source::Page {
            initiated_by_script: true,
        },
    );
    controller.pump(&mut host);
    assert!(host.started.is_empty());
    controller.set_active_tab(other);
    controller.pump(&mut host);
    assert_eq!(host.started.len(), 1);
    assert_eq!(host.started[0].0, other);
}

#[test]
fn closing_the_tab_cancels_the_capture() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    host.answers_capture = false;
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    controller.tab_closed(TAB);
    assert_eq!(controller.state(), &FlowState::Idle);
    controller.pump(&mut host);
    assert_eq!(host.cancelled, 1);
}

#[test]
fn no_web_view_means_no_print() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    host.info = None;
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    assert!(host.started.is_empty());
    assert_eq!(controller.state(), &FlowState::Idle);
}

#[test]
fn a_screenshot_uses_the_tabs_own_width_and_no_print_events() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    controller.request(TAB, Source::Screenshot);
    controller.pump(&mut host);
    assert_eq!(host.started.len(), 1);
    let (_, config) = &host.started[0];
    // 1600 device px at scale 2 is 800 CSS px: the tab's own width.
    assert_eq!(config.width_css, 800);
    assert!(!config.fire_print_events);
    assert_eq!(
        config.max_height_device_px,
        mercury_print::setup::MAX_SCREENSHOT_DEVICE_PX
    );
}

#[test]
fn a_screenshot_is_written_once_its_panel_is_answered() {
    let dir = temp_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.png");
    let open = OpenPanels::default();
    let (mut controller, mut host, _printing, _temp) = new_controller(FakePicker {
        open: Some(open.clone()),
        ..FakePicker::default()
    });
    controller.request(TAB, Source::Screenshot);
    controller.pump(&mut host); // starts the capture
    controller.pump(&mut host); // the rows arrive
    assert_eq!(open.owners(), [PanelOwner::Browser]);
    assert!(!path.exists());

    open.answer(Some(path.clone()));
    assert!(path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cancelled_capture_writes_nothing() {
    let (mut controller, mut host, printing, _dir) = new_controller(FakePicker::default());
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    controller.cancel();
    controller.pump(&mut host);
    assert_eq!(controller.state(), &FlowState::Idle);
    assert!(printing.0.borrow().jobs.is_empty());
}

#[test]
fn invalid_range_text_keeps_working_and_reports_the_error() {
    let (mut controller, mut host, _printing, _dir) = ready_controller(FakePicker::default());
    controller.pump(&mut host);
    controller.pages_text_edited("3-1".to_owned());
    controller.destination_changed(Destination::Printer(Some("Brother_HL".to_owned())));
    controller.primary();
    assert!(matches!(controller.state(), FlowState::Ready));
}

#[test]
fn the_screenshot_is_assembled_from_its_rows() {
    let rows = vec![
        (0, RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 255]))),
        (2, RgbaImage::from_pixel(2, 2, Rgba([4, 5, 6, 255]))),
    ];
    let image = assemble_screenshot(&rows, 4).expect("an image");
    assert_eq!(image.height(), 4);
    assert_eq!(image.get_pixel(0, 0), &Rgba([1, 2, 3, 255]));
    assert_eq!(image.get_pixel(0, 3), &Rgba([4, 5, 6, 255]));
}

#[test]
fn the_pdf_name_is_safe_and_ends_in_pdf() {
    let name = mercury_print::names::suggested_pdf_name("A page: with / odd chars", "example.com");
    assert!(name.ends_with(".pdf"));
    assert!(!name.contains('/') && !name.contains(':'));
}

#[test]
fn selection_text_is_kept_and_pages_are_toggled() {
    let (mut controller, mut host, _printing, _dir) = ready_controller(FakePicker::default());
    controller.pump(&mut host);
    assert_eq!(controller.selection_text(), "");
    controller.pages_text_edited("1".to_owned());
    assert_eq!(controller.selection_text(), "1");
    controller.page_clicked(2);
    let parsed = PageSelection::parse(controller.selection_text(), 2).expect("a valid range");
    assert_eq!(parsed.pages(), &[1, 2]);
    controller.page_clicked(1);
    let parsed = PageSelection::parse(controller.selection_text(), 2).expect("a valid range");
    assert_eq!(parsed.pages(), &[2]);
}

#[test]
fn a_screenshot_does_not_drop_a_running_capture() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    host.answers_capture = false;
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    assert_eq!(host.started.len(), 1);

    controller.request(TAB, Source::Screenshot);
    controller.pump(&mut host);
    assert_eq!(
        host.started.len(),
        1,
        "the screenshot must not replace the running capture"
    );
    assert!(controller.capture_active());

    // Closing the print cancels and restores the capture; the screenshot then starts from
    // the restored view, not from the capture's paper width, 2x and 100 % zoom.
    controller.cancel();
    controller.pump(&mut host); // the cancel reaches the capture
    controller.pump(&mut host); // the screenshot starts
    assert_eq!(host.started.len(), 2);
    let (_, config) = &host.started[1];
    assert_eq!(config.restore, view());
    assert!(!config.fire_print_events);
}

#[test]
fn an_active_tabs_request_goes_before_a_background_one() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    let other = TabId::new(9);
    controller.request(
        other,
        Source::Page {
            initiated_by_script: true,
        },
    );
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    assert_eq!(host.started.len(), 1);
    assert_eq!(
        host.started[0].0, TAB,
        "the background tab must not starve the active one"
    );
}

#[test]
fn a_request_for_another_tab_does_not_move_the_session() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    host.answers_capture = false;
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    let other = TabId::new(9);
    controller.set_active_tab(other);
    controller.request(
        other,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    // The session still belongs to TAB, so closing TAB still ends it.
    controller.tab_closed(TAB);
    assert_eq!(controller.state(), &FlowState::Idle);
}

#[test]
fn captured_pages_are_stored_encoded_with_small_thumbnails() {
    let (controller, _host, _printing, _dir) = ready_controller(FakePicker::default());
    let pages = controller.pages();
    assert_eq!(pages.len(), 2);
    let raw_page = 1436u64 * 2092 * 4; // the fake page: A4 content at 2x
    for page in pages {
        let encoded = match &page.encoded.data {
            mercury_print::pdf::EncodedData::Png(bytes)
            | mercury_print::pdf::EncodedData::Jpeg(bytes) => bytes.len() as u64,
        };
        assert!(
            encoded < raw_page / 2,
            "the page is kept compressed: {encoded} of {raw_page}"
        );
        assert!(page.thumbnail.width() <= 200);
        let thumbnail = u64::from(page.thumbnail.width()) * u64::from(page.thumbnail.height()) * 4;
        assert!(
            thumbnail < raw_page / 4,
            "the thumbnail is small: {thumbnail}"
        );
    }
}

#[test]
fn a_wide_screenshot_is_capped_by_the_pixel_budget() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    host.info = Some(PageInfo {
        view: ViewState {
            width_px: 20_000,
            height_px: 1000,
            device_scale: 1.0,
            zoom_percent: 100,
            scroll_y_css: Some(0.0),
        },
        ..info()
    });
    controller.request(TAB, Source::Screenshot);
    controller.pump(&mut host);
    let (_, config) = &host.started[0];
    assert_eq!(
        config.max_height_device_px, 20_000,
        "400 M pixels over a 20 000 px width, below the height cap"
    );
}

#[test]
fn an_invalid_range_is_shown_to_the_user() {
    let (mut controller, mut host, _printing, _dir) = ready_controller(FakePicker::default());
    controller.pump(&mut host);
    controller.destination_changed(Destination::Printer(Some("Brother_HL".to_owned())));
    controller.pages_text_edited("3-1".to_owned());
    controller.primary();
    assert_eq!(controller.state(), &FlowState::Ready);
    assert_eq!(
        controller.notice(),
        Some("the range 3-1 ends before it starts")
    );
    controller.pages_text_edited("1".to_owned());
    assert_eq!(controller.notice(), None);
}

#[test]
fn a_second_request_brings_the_window_forward() {
    let (mut controller, mut host, _printing, _dir) = new_controller(FakePicker::default());
    host.answers_capture = false;
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    controller.request(
        TAB,
        Source::Page {
            initiated_by_script: false,
        },
    );
    controller.pump(&mut host);
    assert!(controller.take_focus());
    assert!(!controller.take_focus(), "the focus is read once");
}

#[test]
fn saving_without_a_save_panel_says_so() {
    let (mut controller, mut host, _printing, _dir) = ready_controller(FakePicker {
        unsupported: true,
        ..FakePicker::default()
    });
    controller.pump(&mut host);
    controller.primary();
    assert_eq!(controller.state(), &FlowState::Ready);
    assert_eq!(
        controller.notice(),
        Some("Saving files is not available on this platform yet")
    );
}
