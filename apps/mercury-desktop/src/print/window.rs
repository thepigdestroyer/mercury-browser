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

/// The models that do not change during a session.
struct StaticModels {
    paper: ModelRc<slint::SharedString>,
    orientation: ModelRc<slint::SharedString>,
    margins: ModelRc<slint::SharedString>,
}

/// What the window last showed, so that unchanged properties are not set again.
#[derive(Default)]
struct Shown {
    paper_index: Option<i32>,
    orientation_index: Option<i32>,
    margins_index: Option<i32>,
    scale_percent: Option<f32>,
    preparing: Option<bool>,
    truncated: Option<bool>,
    status: Option<String>,
}

/// The keys of the thumbnail model: the page count and the selection. The model is rebuilt
/// only when one of them changes, never on every pump.
#[derive(Default)]
struct CacheKeys {
    page_count: usize,
    selection: Vec<usize>,
}

impl CacheKeys {
    /// True when the per-page thumbnails must be made again (the page count changed).
    fn pages_changed(&mut self, page_count: usize) -> bool {
        let changed = self.page_count != page_count;
        self.page_count = page_count;
        changed
    }

    /// True when the selection changed (the page count is read from `pages_changed`).
    fn selection_changed(&mut self, selection: &[usize]) -> bool {
        let changed = self.selection != selection;
        self.selection = selection.to_vec();
        changed
    }
}

/// The Print window, once it is open.
#[derive(Default)]
pub(crate) struct PrintWindowUi {
    window: Option<PrintWindow>,
    /// The keys the cached thumbnails were made for.
    cache: CacheKeys,
    /// The thumbnails of the cached pages, resized once per page.
    thumbnails: Vec<slint::Image>,
    /// The names of the option models, built once.
    models: Option<StaticModels>,
    /// The printer names the destination model was built for.
    /// The printers in the list of destinations, `None` until the list was filled.
    printers_seen: Option<Vec<String>>,
    session: Option<u64>,
    shown: Shown,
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
                    crate::settings::apply_chrome_theme(&window);
                    let _ = window.show();
                    self.window = Some(window.clone_strong());
                    self.cache = CacheKeys::default();
                    self.thumbnails.clear();
                    self.models = None;
                    self.printers_seen = None;
                    self.shown = Shown::default();
                    window
                }
                Err(error) => {
                    log::error!("could not create the Print window: {error}");
                    return;
                }
            },
        };
        if controller.take_focus() {
            // A second request for the open print brings the window forward.
            let _ = window.show();
        }
        if self.session != controller.tab_number() {
            self.session = controller.tab_number();
            window.set_pages_text("All".into());
            // A new session's pages replace the old ones even when the count is the same.
            self.cache = CacheKeys::default();
            self.thumbnails.clear();
        }
        let pages_changed = self.cache.pages_changed(pages.len());
        if pages_changed {
            self.thumbnails = pages.iter().map(|page| image_of(&page.thumbnail)).collect();
            // The pages text follows the session's model when the page count changes; a text
            // the user is typing is already in the model, so it is never lost.
            let text = controller.selection_text();
            window.set_pages_text(if text.is_empty() { "All" } else { text }.into());
        }
        let selection = selected_pages(controller.selection_text(), pages.len());
        if pages_changed || self.cache.selection_changed(selection.pages()) {
            let thumbs: Vec<PrintThumb> = self
                .thumbnails
                .iter()
                .enumerate()
                .map(|(index, image)| PrintThumb {
                    image: image.clone(),
                    number: index as i32 + 1,
                    selected: selection.pages().contains(&(index + 1)),
                })
                .collect();
            window.set_pages(ModelRc::new(VecModel::from(thumbs)));
        }
        if self.models.is_none() {
            let models = StaticModels {
                paper: names(
                    &mercury_print::paper::PaperSize::ALL
                        .map(mercury_print::paper::PaperSize::name),
                ),
                orientation: names(&["Portrait", "Landscape"]),
                margins: names(&["Default margins", "No margins", "Minimum margins"]),
            };
            window.set_paper_names(models.paper.clone());
            window.set_orientation_names(models.orientation.clone());
            window.set_margins_names(models.margins.clone());
            self.models = Some(models);
        }
        let printer_names: Vec<String> = printers
            .iter()
            .map(|printer| printer.name.clone())
            .collect();
        if self.printers_seen.as_ref() != Some(&printer_names) {
            self.printers_seen = Some(printer_names.clone());
            let mut entries = vec!["Save as PDF".to_owned()];
            if printer_names.is_empty() {
                entries.push("Print…".to_owned());
            } else {
                // The CUPS default is reachable even when it is not a listed printer.
                entries.push("System default".to_owned());
                entries.extend(printer_names.iter().cloned());
            }
            let refs: Vec<&str> = entries.iter().map(String::as_str).collect();
            window.set_destinations(names(&refs));
        }
        let setup = controller.setup();
        let paper_index = index_of(&mercury_print::paper::PaperSize::ALL, setup.paper) as i32;
        if self.shown.paper_index != Some(paper_index) {
            window.set_paper_index(paper_index);
            self.shown.paper_index = Some(paper_index);
        }
        let orientation_index = match setup.orientation {
            mercury_print::paper::Orientation::Portrait => 0,
            mercury_print::paper::Orientation::Landscape => 1,
        };
        if self.shown.orientation_index != Some(orientation_index) {
            window.set_orientation_index(orientation_index);
            self.shown.orientation_index = Some(orientation_index);
        }
        let margins_index = match setup.margins {
            mercury_print::paper::MarginPreset::Default => 0,
            mercury_print::paper::MarginPreset::None => 1,
            mercury_print::paper::MarginPreset::Minimum => 2,
        };
        if self.shown.margins_index != Some(margins_index) {
            window.set_margins_index(margins_index);
            self.shown.margins_index = Some(margins_index);
        }
        let scale_percent = f32::from(setup.scale_percent);
        if self.shown.scale_percent != Some(scale_percent) {
            window.set_scale_percent(scale_percent);
            self.shown.scale_percent = Some(scale_percent);
        }
        let preparing = controller.state() == &FlowState::Preparing;
        if self.shown.preparing != Some(preparing) {
            window.set_preparing(preparing);
            self.shown.preparing = Some(preparing);
        }
        let truncated = controller.truncated();
        if self.shown.truncated != Some(truncated) {
            window.set_truncated(truncated);
            self.shown.truncated = Some(truncated);
        }
        // An invalid range or a failed job has a message of its own; the flow's state is the
        // fallback (an empty line when there is nothing to say).
        let status = controller
            .notice()
            .map(str::to_owned)
            .unwrap_or_else(|| status(controller.state()));
        if self.shown.status.as_deref() != Some(status.as_str()) {
            window.set_status_is_problem(!matches!(status.as_str(), "" | PREPARING | WORKING));
            window.set_status(status.clone().into());
            self.shown.status = Some(status);
        }
    }

    /// Hides and forgets the window; the next print opens a new one.
    pub(crate) fn close(&mut self) {
        if let Some(window) = self.window.take() {
            let _ = window.hide();
        }
        self.cache = CacheKeys::default();
        self.thumbnails.clear();
        self.models = None;
        self.printers_seen = None;
        self.session = None;
        self.shown = Shown::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumbnail_model_is_rebuilt_only_when_its_keys_change() {
        let mut keys = CacheKeys::default();
        // The first pump builds it…
        assert!(keys.pages_changed(3));
        assert!(!keys.pages_changed(3), "the same pages rebuild nothing");
        assert!(keys.selection_changed(&[1, 2]));
        assert!(
            !keys.selection_changed(&[1, 2]),
            "the same selection rebuilds nothing"
        );
        // …and a new page or a new selection does.
        assert!(keys.pages_changed(4));
        assert!(keys.selection_changed(&[2]));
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

const PREPARING: &str = "Preparing…";
const WORKING: &str = "Working…";

fn status(state: &FlowState) -> String {
    match state {
        FlowState::Preparing => PREPARING.to_owned(),
        FlowState::Working => WORKING.to_owned(),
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
                    Box::<SystemFilePicker>::default(),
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
use super::PanelOutcome;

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

/// The Print window's `NSWindow`, once it is open: "Save as PDF…" attaches its panel to it.
#[cfg(target_os = "macos")]
pub(super) fn print_ns_window() -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    PRINT.with(|slot| {
        let slot = slot.try_borrow().ok()?;
        let window = slot.as_ref()?.window.window.as_ref()?;
        crate::controls::file_panel::ns_window(window.window())
    })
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
                // "Print…" without printers, or "System default" with them.
                1 => Destination::Printer(None),
                n if n as usize <= printers.len() + 1 => {
                    Destination::Printer(Some(printers[n as usize - 2].id.clone()))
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
