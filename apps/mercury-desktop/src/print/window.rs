// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The Print window, its Slint glue, and the entry points the rest of the desktop calls:
//!
//! - [`request`] (⌘P, File ▸ Print…, the context menu): a print of a tab,
//! - [`screenshot`] (File ▸ Save Full-Page Screenshot…): a PNG of the whole page,
//! - [`take_requests`]: the queue `window.print()` fills, drained once per engine pump,
//! - [`pump`]: drives the session from the engine pump, where the tab's web view is at hand,
//! - [`capture_active`]: true while a capture changes a tab's view (the window must not
//!   present or resize it then).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

#[cfg(not(target_os = "macos"))]
use mercury_print::backend::{PrintError, PrintJob};
use mercury_print::flow::{Destination, FlowState, Source};

use mercury_print::ranges::PageSelection;
use mercury_print::setup::PageSetup;
use mercury_ui::{PrintThumb, PrintWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use talaria_core::TabId;
use talaria_servo::{PrintRequest, ServoWebView};

use crate::print::capture::EnginePrintHost;
use crate::print::defaults::{default_setup, region_from_locale};
use crate::print::files::SystemFilePicker;

use super::{PageInfo, PrintController, Printing};

/// The Print window, once it is open.
#[derive(Default)]
pub(crate) struct PrintWindowUi {
    window: Option<PrintWindow>,
    /// The page count the window's page text was set for, so that it is reset only when the
    /// pages change, never while the user types.
    pages_seen: usize,
    session: Option<u64>,
}

impl PrintWindowUi {
    /// The Slint window, once it is open.
    pub(crate) fn handle(&self) -> &PrintWindow {
        self.window
            .as_ref()
            .expect("the Print window is open while it is read")
    }

    /// Shows the window with the session's state, creating it the first time.
    pub(crate) fn apply(&mut self, controller: &PrintController) {
        if controller.state() == &FlowState::Idle {
            self.close();
            return;
        }
        let pages = controller.pages();
        let printers = controller.printers();
        let window = match &self.window {
            Some(window) => window.clone_strong(),
            None => match PrintWindow::new() {
                Ok(window) => {
                    connect(&window);
                    let _ = window.show();
                    self.window = Some(window.clone_strong());
                    self.pages_seen = 0;
                    window
                }
                Err(error) => {
                    log::error!("could not create the Print window: {error}");
                    return;
                }
            },
        };
        if self.session != controller.tab_number() {
            self.session = controller.tab_number();
            window.set_pages_text("All".into());
            self.pages_seen = 0;
        }
        if self.pages_seen != pages.len() {
            self.pages_seen = pages.len();
        }
        let selection = selected_pages(controller.selection_text(), pages.len());
        let thumbs: Vec<PrintThumb> = pages
            .iter()
            .enumerate()
            .map(|(index, page)| PrintThumb {
                image: image_of(&mercury_print::pdf::thumbnail(&page.rgba, 200)),
                number: index as i32 + 1,
                selected: selection.pages().contains(&(index + 1)),
            })
            .collect();
        window.set_pages(ModelRc::new(VecModel::from(thumbs)));
        window.set_paper_names(names(
            &mercury_print::paper::PaperSize::ALL.map(mercury_print::paper::PaperSize::name),
        ));
        window.set_orientation_names(names(&["Portrait", "Landscape"]));
        window.set_margins_names(names(&["Default margins", "No margins", "Minimum margins"]));
        let setup = controller.setup();
        window.set_paper_index(index_of(&mercury_print::paper::PaperSize::ALL, setup.paper) as i32);
        window.set_orientation_index(match setup.orientation {
            mercury_print::paper::Orientation::Portrait => 0,
            mercury_print::paper::Orientation::Landscape => 1,
        });
        window.set_margins_index(match setup.margins {
            mercury_print::paper::MarginPreset::Default => 0,
            mercury_print::paper::MarginPreset::None => 1,
            mercury_print::paper::MarginPreset::Minimum => 2,
        });
        window.set_scale_percent(f32::from(setup.scale_percent));
        let printer_names: Vec<&str> = printers
            .iter()
            .map(|printer| printer.name.as_str())
            .collect();
        window.set_printers(names(&printer_names));
        let mut destinations = vec!["Save as PDF"];
        if printer_names.is_empty() {
            destinations.push("Print…");
        } else {
            destinations.extend(printer_names.iter().copied());
        }
        window.set_destinations(names(&destinations));
        window.set_preparing(controller.state() == &FlowState::Preparing);
        window.set_truncated(controller.truncated());
        window.set_status(status(controller.state()).into());
    }

    /// Hides and forgets the window; the next print opens a new one.
    pub(crate) fn close(&mut self) {
        if let Some(window) = self.window.take() {
            let _ = window.hide();
        }
        self.pages_seen = 0;
        self.session = None;
    }
}

fn names(values: &[&str]) -> ModelRc<slint::SharedString> {
    ModelRc::new(VecModel::from(
        values
            .iter()
            .map(|value| slint::SharedString::from(*value))
            .collect::<Vec<_>>(),
    ))
}

fn index_of<T: PartialEq>(values: &[T], wanted: T) -> usize {
    values
        .iter()
        .position(|value| *value == wanted)
        .unwrap_or(0)
}

fn image_of(image: &image::RgbaImage) -> slint::Image {
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        image.as_raw(),
        image.width(),
        image.height(),
    );
    slint::Image::from_rgba8(buffer)
}

fn status(state: &FlowState) -> String {
    match state {
        FlowState::Preparing => "Preparing…".to_owned(),
        FlowState::Working => "Working…".to_owned(),
        FlowState::Failed(message) => message.clone(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// The running session: one controller, one capture, in the main thread.
// ---------------------------------------------------------------------------------------------

struct PrintSession {
    controller: PrintController,
    capture: Option<(TabId, talaria_servo::FullPageCapture)>,
    window: PrintWindowUi,
}

thread_local! {
    static PRINT: RefCell<Option<PrintSession>> = const { RefCell::new(None) };
    /// The profile root (the temporary PDFs go under its `print/` folder) and the paper
    /// default of this run; set once at start-up.
    static CONFIG: RefCell<PrintConfig> = const { RefCell::new(PrintConfig {
        profile_root: None,
        setup: None,
    }) };
}

struct PrintConfig {
    profile_root: Option<PathBuf>,
    setup: Option<PageSetup>,
}

/// Called once at start-up: where temporary files go, and the paper default of the locale.
pub(crate) fn configure(profile_root: Option<PathBuf>, locale: &str) {
    CONFIG.with(|config| {
        *config.borrow_mut() = PrintConfig {
            profile_root,
            setup: Some(default_setup(region_from_locale(locale))),
        };
    });
}

fn setup() -> PageSetup {
    CONFIG.with(|config| config.borrow().setup.unwrap_or_else(|| default_setup("")))
}

fn temp_dir() -> PathBuf {
    CONFIG.with(|config| {
        config
            .borrow()
            .profile_root
            .as_ref()
            .map(|root| root.join("print"))
            .unwrap_or_else(|| std::env::temp_dir().join("mercury-print"))
    })
}

/// Runs `action` with the session, creating it on first use; does nothing if the session is
/// busy (a callback that came back into itself).
fn with_session(action: impl FnOnce(&mut PrintSession)) {
    PRINT.with(|slot| {
        let mut slot = match slot.try_borrow_mut() {
            Ok(slot) => slot,
            Err(_) => {
                log::debug!("print: a callback came in while the session was busy");
                return;
            }
        };
        if slot.is_none() {
            *slot = Some(PrintSession {
                controller: PrintController::new(
                    Box::new(SystemFilePicker),
                    crate::print::window::default_printing(),
                    setup(),
                    temp_dir(),
                    TabId::new(0),
                ),
                capture: None,
                window: PrintWindowUi::default(),
            });
        }
        if let Some(session) = slot.as_mut() {
            action(session);
        }
    });
}

/// The printing of this platform: the macOS panel, or CUPS.
fn default_printing() -> Box<dyn Printing> {
    #[cfg(target_os = "macos")]
    {
        Box::new(crate::print::macos::MacPrintPanel)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(CupsPrinting::new())
    }
}

/// Printing through CUPS on the platforms without the macOS panel: `lpstat` lists the
/// printers and `lp` submits the jobs (`mercury_print::cups`).
#[cfg(not(target_os = "macos"))]
struct CupsPrinting {
    backend: mercury_print::cups::CupsBackend<mercury_print::cups::RealRunner>,
}

#[cfg(not(target_os = "macos"))]
impl CupsPrinting {
    fn new() -> Self {
        Self {
            backend: mercury_print::cups::CupsBackend::new(mercury_print::cups::RealRunner),
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl Printing for CupsPrinting {
    fn printers(&self) -> Vec<mercury_print::backend::PrinterInfo> {
        use mercury_print::backend::PrintBackend;
        self.backend.printers().unwrap_or_default()
    }

    fn print(&self, job: mercury_print::backend::PrintJob) -> Result<(), PrintError> {
        use mercury_print::backend::PrintBackend;
        self.backend.submit(&job).map(|_handle| ())
    }

    fn panel(&self, job: mercury_print::backend::PrintJob) -> Result<PanelOutcome, PrintError> {
        use mercury_print::backend::PrintBackend;
        self.backend.submit(&job)?;
        Ok(PanelOutcome::Printed)
    }

    fn print_pdf_original(&self, path: &std::path::Path) -> Result<PanelOutcome, PrintError> {
        let job = PrintJob {
            pdf: path.to_path_buf(),
            title: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            copies: 1,
            selection: PageSelection::all(1),
            setup: setup(),
            printer: None,
        };
        self.panel(job)
    }
}

/// A print of `tab` was asked for by the browser's own UI.
pub(crate) fn request(tab: TabId) {
    with_session(|session| {
        session.controller.request(
            tab,
            Source::Page {
                initiated_by_script: false,
            },
        );
    });
}

/// The full-page screenshot of `tab` was asked for.
pub(crate) fn screenshot(tab: TabId) {
    with_session(|session| session.controller.request(tab, Source::Screenshot));
}

/// Drains the requests `window.print()` and pages made; call once per engine pump.
pub(crate) fn take_requests(controller: &std::rc::Rc<RefCell<talaria_core::BrowserController>>) {
    let requests: Vec<PrintRequest> = talaria_servo::take_print_requests();
    if requests.is_empty() {
        return;
    }
    let active = controller.borrow().active_tab_id();
    with_session(|session| {
        session.controller.set_active_tab(active);
        for request in requests {
            session.controller.request(
                request.tab,
                Source::Page {
                    initiated_by_script: request.initiated_by_script,
                },
            );
        }
    });
}

/// Drives the session; call once per engine pump, with the tabs' web views.
pub(crate) fn pump(
    controller: &std::rc::Rc<RefCell<talaria_core::BrowserController>>,
    web_views: &mut HashMap<TabId, ServoWebView>,
) {
    let active = controller.borrow().active_tab_id();
    PRINT.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return;
        };
        let Some(session) = slot.as_mut() else {
            return;
        };
        session.controller.set_active_tab(active);
        let mut host = EnginePrintHost {
            views: web_views,
            controller,
            capture: &mut session.capture,
        };
        session.controller.pump(&mut host);
        session.window.apply(&session.controller);
    });
}

/// Whether a capture is changing a tab's view right now.
pub(crate) fn capture_active() -> bool {
    PRINT.with(|slot| {
        let Ok(slot) = slot.try_borrow() else {
            return true;
        };
        slot.as_ref()
            .is_some_and(|session| session.capture.is_some() || session.controller.capture_active())
    })
}

/// The tab closed: its print (and any queued request) ends.
pub(crate) fn tab_closed(tab: TabId) {
    with_session(|session| {
        session.controller.tab_closed(tab);
        session.window.apply(&session.controller);
    });
}

/// The PDF viewer's ⌘P: prints an open PDF's original file (the viewer lane calls this).
pub(crate) fn print_pdf_file(path: PathBuf) {
    with_session(|session| {
        if let Err(error) = session.printing().print_pdf_original(&path) {
            log::warn!("print: could not print {}: {error}", path.display());
        }
    });
}

impl PrintSession {
    fn printing(&self) -> &dyn Printing {
        self.controller.printing()
    }
}

/// The window's callbacks: they only change the session's state; the next pump does the work.
fn connect(window: &PrintWindow) {
    window.on_setup_changed(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        with_session(|session| {
            let window = session.window.handle().clone_strong();
            let setup = PageSetup {
                paper: mercury_print::paper::PaperSize::ALL[window.get_paper_index().max(0)
                    as usize
                    % mercury_print::paper::PaperSize::ALL.len()],
                orientation: if window.get_orientation_index() == 1 {
                    mercury_print::paper::Orientation::Landscape
                } else {
                    mercury_print::paper::Orientation::Portrait
                },
                margins: match window.get_margins_index() {
                    1 => mercury_print::paper::MarginPreset::None,
                    2 => mercury_print::paper::MarginPreset::Minimum,
                    _ => mercury_print::paper::MarginPreset::Default,
                },
                scale_percent: window.get_scale_percent().clamp(50.0, 200.0) as u16,
            };
            session.controller.setup_changed(setup);
            session.window.apply(&session.controller);
        });
    });
    window.on_pages_text_edited(move |text| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        with_session(|session| {
            session.controller.pages_text_edited(text.to_string());
            session.window.apply(&session.controller);
        });
    });
    window.on_copies_changed(move |copies| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        with_session(|session| {
            session.controller.copies_changed(copies.max(1) as u32);
            session.window.apply(&session.controller);
        });
    });
    window.on_destination_changed(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        with_session(|session| {
            let printers = session.controller.printers().to_vec();
            let destination = match index {
                0 => Destination::SavePdf,
                1 if printers.is_empty() => Destination::Printer(None),
                n if n as usize <= printers.len() => {
                    Destination::Printer(Some(printers[n as usize - 1].id.clone()))
                }
                _ => Destination::SavePdf,
            };
            session.controller.destination_changed(destination);
            session.window.apply(&session.controller);
        });
    });
    window.on_page_clicked(move |number| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        with_session(|session| {
            session.controller.page_clicked(number.max(1) as usize);
            session.window.apply(&session.controller);
        });
    });
    window.on_primary_clicked(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        with_session(|session| {
            session.controller.primary();
            session.window.apply(&session.controller);
        });
    });
    window.on_cancel_clicked(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        with_session(|session| {
            session.controller.cancel();
            session.window.apply(&session.controller);
        });
    });
    window.window().on_close_requested(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        with_session(|session| {
            session.controller.cancel();
            session.window.apply(&session.controller);
        });
        slint::CloseRequestResponse::KeepWindowShown
    });
}

/// Reads a page's selection text against its page count (for the thumbnails' dimming).
pub(crate) fn selected_pages(text: &str, pages: usize) -> PageSelection {
    PageSelection::parse(text, pages).unwrap_or_else(|_| PageSelection::all(pages))
}

/// A page's info, from the tab's state and its web view.
pub(crate) fn page_info_of(
    controller: &talaria_core::BrowserController,
    tab: TabId,
    web_view: &ServoWebView,
) -> Option<PageInfo> {
    let tab_state = controller
        .tabs()
        .find(|candidate| candidate.id() == tab)
        .map(|candidate| candidate.state())?;
    let url = tab_state.url();
    let host = url
        .parse::<url::Url>()
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default();
    let (width_px, height_px, device_scale) = web_view.view_metrics();
    Some(PageInfo {
        title: tab_state.page_title().to_owned(),
        host,
        url: url.to_owned(),
        view: mercury_print::capture::ViewState {
            width_px,
            height_px,
            device_scale,
            zoom_percent: tab_state.zoom_percent(),
            scroll_y_css: None,
        },
    })
}
