// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Saving files: links, images and pages the user asks for, pages the engine could not show
//! (offered as downloads), the downloads list, and the question before quitting with downloads
//! running. The transfers are `mercury-downloads`' work; their records live in the profile
//! database through `profile_data`.
//!
//! Everything here runs on the UI thread. `mercury-downloads` reports from its own threads; its
//! events are queued and applied on the UI thread (`drain_events`).
//!
//! Entry points for other code:
//! - `start` once at start-up, after `profile_data::start`;
//! - `save_url` for "Save link as…" and "Save image as…" (the context menu);
//! - `save_page` for "Save page as…" (Cmd+S);
//! - `show_list` for the downloads shortcut;
//! - `note_typed_navigation` for an address typed in the address bar, and `note_typed_url` for a
//!   URL opened for the user while the controller is held (links from other apps);
//! - `take_download_offers` after the engine's events are applied (the engine pump);
//! - `sync_tab` whenever the tabs change (`sync_ui`);
//! - `confirm_quit` before the quit sequence starts shutting down;
//! - `handle_key` for Escape while the list or the question is open;
//! - `shut_down` once the event loop has ended, before `profile_data::shut_down`.

mod drag;
mod engine_access;
mod format;
mod location;
mod model;
mod offers;
// pdf-viewer: the seam (`PdfViewerSink`, `install_viewer`) is public to the crate
pub(crate) mod pdf_handoff;
mod progress;
mod quit;
mod request;
mod stop;
mod view;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mercury_downloads::action::{FileAction, action_for};
use mercury_downloads::safety::{Assessment, Danger, NoLists, SafetyLists, assess};
use mercury_downloads::{DownloadManager, ResumeFrom, remove_partial_file};
use mercury_ui::{DownloadAction, DownloadRow, MainWindow};
use slint::winit_030::winit;
use slint::{ComponentHandle, ModelRc, VecModel};
use talaria_core::{BrowserCommand, BrowserController, DownloadOffer, DownloadSignal, TabId};
use url::Url;

use self::model::{DownloadList, FileFacts, NewItem, RecordOp, file_still_matches};
use self::offers::{BarWatch, Decision, Navigations, OfferFacts, OfferPolicy, Refusal};
pub(crate) use self::request::SaveError;
use self::request::{RequestContext, action_rules, build_request, referrer_for, savable_url};
use self::stop::Inbox;
use self::view::item_view;
use crate::callback_scope::InSlintCallback;

/// How many downloads the popover shows.
const RECENT_ROWS: usize = 6;
/// How many records the full list reads at a time.
const RECORDS_PAGE: u32 = 200;
/// `--download-offer-answer`: how long a bar stays up before the diagnostic answers it.
const DIAGNOSTIC_ANSWER_DELAY: Duration = Duration::from_millis(1500);

thread_local! {
    static DOWNLOADS: RefCell<Option<Rc<Downloads>>> = const { RefCell::new(None) };
    /// The service lists the safety rules consult (the online-services lane installs them).
    static LISTS: RefCell<Rc<dyn SafetyLists>> = RefCell::new(Rc::new(NoLists));
}

/// Installs the service lists the safety rules consult (the online-services lane calls this,
/// with the client it builds).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the online-services lane installs the lists")
)]
pub(crate) fn install_lists(lists: Rc<dyn SafetyLists>) {
    LISTS.with(|current| *current.borrow_mut() = lists);
}

/// The safety rules' answer for one download, with the lists installed in this browser.
fn safety_of(url: &Url, file_name: &str, mime_type: Option<&str>) -> Assessment {
    LISTS.with(|lists| assess(url, file_name, mime_type, &**lists.borrow()))
}

/// The diagnostic answer to a download bar, `--download-offer-answer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OfferAnswer {
    Download,
    Block,
}

/// Start-up settings of the downloads work.
#[derive(Debug, Default)]
pub(crate) struct DownloadOptions {
    /// `--download-dir`: save into this folder in this run.
    pub(crate) folder: Option<PathBuf>,
    /// `--download`: start downloading this address once the browser is up.
    pub(crate) url: Option<String>,
    /// `--download-offer-answer`: answer every download bar this way, after a moment.
    pub(crate) offer_answer: Option<OfferAnswer>,
    /// A `--screenshot` or `--background` run: it never saves into the user's folders.
    pub(crate) automated: bool,
    /// The run's profile folder, if it has one.
    pub(crate) profile_root: Option<PathBuf>,
}

/// A page-started download waiting for the user's answer on its tab's bar.
#[derive(Debug, Clone)]
struct PendingOffer {
    url: Url,
    referrer: Option<Url>,
    text: String,
    detail: String,
    /// The origin of the page that started it, which Block blocks.
    initiator_site: String,
    watch: BarWatch,
    /// The tab was opened by a page only for this file: it closes once the bar is answered.
    close_tab_after: bool,
    /// What the safety rules said about the file.
    assessment: Assessment,
}

impl PendingOffer {
    /// Whether keeping it needs an explicit answer (the bar offers Keep and Discard).
    fn dangerous(&self) -> bool {
        self.assessment.danger.is_some()
    }

    /// What is wrong with the file, for the bar; empty when nothing is.
    fn warning(&self) -> String {
        let mut parts = Vec::new();
        match &self.assessment.danger {
            Some(Danger::Executable) => parts.push(
                "This file can run code. Keep it only if you trust where it came from.".to_owned(),
            ),
            Some(Danger::Listed(reason)) => {
                parts.push(format!("This file may be dangerous: {reason}."));
            }
            None => {}
        }
        if self.assessment.insecure {
            parts.push(
                "It comes from an insecure (http) site, where it could be changed on the way."
                    .to_owned(),
            );
        }
        parts.join(" ")
    }
}

struct Downloads {
    window: slint::Weak<MainWindow>,
    controller: std::rc::Weak<RefCell<BrowserController>>,
    manager: RefCell<Option<DownloadManager>>,
    inbox: Arc<Inbox>,
    list: RefCell<DownloadList>,
    policy: RefCell<OfferPolicy>,
    navigations: RefCell<Navigations>,
    bars: RefCell<HashMap<TabId, PendingOffer>>,
    active_tab: Cell<Option<TabId>>,
    offer_answer: Option<OfferAnswer>,
    popover_open: Cell<bool>,
    panel_open: Cell<bool>,
    /// Something started or ended since the list was last opened.
    attention: Cell<bool>,
    /// How many records were asked of the database, and whether it had more.
    records_asked: Cell<u32>,
    more_records: Cell<bool>,
    /// What to do once the user agrees to quit.
    pending_quit: RefCell<Option<Box<dyn FnOnce()>>>,
    /// pdf-viewer: PDFs go to the viewer, the system's PDF app or the rules above.
    pdf: pdf_handoff::PdfHandoff,
    /// Whether the page has the keyboard (shared with the window's input handling).
    web_view_focused: Rc<Cell<bool>>,
    /// Who had the keyboard when the popover, list or question opened.
    focus_returns_to: Cell<FocusReturn>,
}

/// Where the keyboard goes back when the downloads UI closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusReturn {
    Nowhere,
    Page,
    AddressBar,
}

fn current() -> Option<Rc<Downloads>> {
    DOWNLOADS.with(|current| current.borrow().clone())
}

/// Sets up the downloads list. Call once, after `profile_data::start`.
pub(crate) fn start(
    window: &MainWindow,
    controller: Rc<RefCell<BrowserController>>,
    web_view_focused: Rc<Cell<bool>>,
    options: DownloadOptions,
) {
    location::configure(
        options.folder,
        options.automated,
        options.profile_root.as_deref(),
    );
    // pdf-viewer: where the viewer's private files go; files an earlier run left are swept
    pdf_handoff::configure(options.profile_root.as_deref(), options.automated);
    pdf_handoff::sweep_at_start();
    let downloads = Rc::new(Downloads::new(
        window.as_weak(),
        &controller,
        web_view_focused,
        options.offer_answer,
    ));
    DOWNLOADS.with(|current| *current.borrow_mut() = Some(Rc::clone(&downloads)));
    window.set_downloads_show_label(show_label().into());
    connect_callbacks(window);
    // Queued before the records are read, so the list shows what is left.
    downloads.prune_finished();
    downloads.load_records(RECORDS_PAGE);

    if let Some(address) = options.url {
        start_when_page_settles(controller, address);
    }
}

/// `--download`: starts once the active tab has finished loading (or failed), so that cookies
/// the page set are in the engine; polls every quarter second.
fn start_when_page_settles(controller: Rc<RefCell<BrowserController>>, address: String) {
    let timer = Rc::new(slint::Timer::default());
    let held = Rc::clone(&timer);
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(250),
        move || {
            let _slint = InSlintCallback::enter();
            let settled = matches!(
                controller.borrow().active_state().load_state(),
                talaria_core::LoadState::Loaded | talaria_core::LoadState::Failed { .. }
            );
            if !settled || !crate::engine::with_runtime(|_| ()) {
                return;
            }
            held.stop();
            let tab = controller.borrow().active_tab_id();
            let page = controller.borrow().active_state().url().to_owned();
            if let Err(error) = save_url(Some(tab), &address, Some(&page), None) {
                eprintln!("mercury-browser: cannot download '{address}': {error}");
            }
        },
    );
    // The callback holds the timer (`held`), which keeps it alive after this returns: a
    // one-off cycle of a diagnostic, left in place once stopped.
}

fn show_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Show in Finder"
    } else {
        "Open folder"
    }
}

/// Saves `url` into the download folder: for "Save link as…" (the link's address and the
/// page's address as `referrer`) and "Save image as…" (the image's address). `suggested_name`
/// is a name the page proposed (`<a download="…">`), still sanitised by `mercury-downloads`.
/// `tab` is the tab the request came from, if any.
pub(crate) fn save_url(
    tab: Option<TabId>,
    url: &str,
    referrer: Option<&str>,
    suggested_name: Option<&str>,
) -> Result<(), SaveError> {
    let Some(downloads) = current() else {
        eprintln!("mercury-browser: downloads are not available in this run");
        return Err(SaveError::NotStarted);
    };
    let url = match savable_url(url) {
        Ok(url) => url,
        Err(error) => {
            downloads.note(url, &error.to_string());
            return Err(error);
        }
    };
    let page = referrer.and_then(|referrer| Url::parse(referrer).ok());
    if let Some(tab) = tab {
        log::info!("tab {}: saving a file", tab.value());
    }
    let name = mercury_downloads::file_name_for(None, &url, None, suggested_name);
    let assessment = safety_of(&url, &name, None);
    downloads.start_download(
        url,
        referrer_for(page.as_ref()),
        suggested_name.map(str::to_owned),
        false,
        assessment,
    );
    Ok(())
}

/// "Save page as…": saves the active tab's address as it is served (the HTML only; images,
/// style sheets and scripts are not saved with it).
pub(crate) fn save_page(controller: &RefCell<BrowserController>) {
    let (tab, address) = {
        let controller = controller.borrow();
        (
            controller.active_tab_id(),
            controller.active_state().url().to_owned(),
        )
    };
    if address.is_empty() {
        if let Some(downloads) = current() {
            downloads.note("New tab", "There is no page to save");
        }
        return;
    }
    // A refusal is already shown in the list by `save_url`.
    let _ = save_url(Some(tab), &address, None, None);
}

/// Opens or closes the full list of downloads (the downloads shortcut).
pub(crate) fn show_list() {
    if let Some(downloads) = current() {
        let open = !downloads.panel_open.get();
        downloads.set_panel_open(open);
    }
}

/// The user typed `address` into the active tab's address bar: a download it leads to was
/// asked for. Kept here, not in the shared activation record, so typing grants nothing else.
///
/// The address is resolved by the controller's own search builder, as `queue_navigation`
/// resolves it, so the URL noted here is the one the tab then requests.
///
/// This borrows the controller to resolve the address, and does nothing (apart from a log line)
/// while it is already borrowed. A caller that holds the controller, such as one that has a
/// `&mut BrowserController` in hand, resolves the address itself and calls `note_typed_url`.
pub(crate) fn note_typed_navigation(tab: TabId, address: &str) {
    let Some(downloads) = current() else {
        return;
    };
    let Some(controller) = downloads.controller.upgrade() else {
        return;
    };
    let url = {
        let Ok(controller) = controller.try_borrow() else {
            log::warn!(
                "tab {}: the controller is busy; a typed address was not noted",
                tab.value()
            );
            return;
        };
        let Ok(url) = controller.resolve_address(address) else {
            return;
        };
        url
    };
    downloads.note_typed(tab, url.as_str());
}

/// The user started `url` in `tab` without typing it: a link or file another app handed to
/// Mercury Browser, or an address from a second launch's command line. Like a typed address,
/// a download it leads to was asked for.
///
/// `url` is the address as the tab requests it (`BrowserController::resolve_address`, which
/// `open_tab_with` uses). Unlike `note_typed_navigation` this never touches the controller,
/// so it works while the caller holds it, and it is called after the tab exists and before
/// the engine pump starts its request.
pub(crate) fn note_typed_url(tab: TabId, url: &str) {
    if let Some(downloads) = current() {
        downloads.note_typed(tab, url);
    }
}

/// Test support: sets up the downloads state with no window, watching `controller` as `start`
/// does. The state is dropped with the guard.
#[cfg(test)]
pub(crate) fn start_for_test(controller: &Rc<RefCell<BrowserController>>) -> TestDownloads {
    let downloads = Rc::new(Downloads::new(
        slint::Weak::default(),
        controller,
        Rc::new(Cell::new(false)),
        None,
    ));
    DOWNLOADS.with(|current| *current.borrow_mut() = Some(downloads));
    TestDownloads
}

/// The guard `start_for_test` returns.
#[cfg(test)]
pub(crate) struct TestDownloads;

#[cfg(test)]
impl Drop for TestDownloads {
    fn drop(&mut self) {
        DOWNLOADS.with(|current| current.borrow_mut().take());
    }
}

/// The engine's top-level request hook (`ServoRuntime::set_document_request_listener`):
/// decides, synchronously as each request starts, whether the user started it — the address
/// they typed, or a gesture in the tab, which it consumes. Runs inside the engine's event loop,
/// before a new document starting in the same spin can drop the gesture.
pub(crate) fn document_request_listener() -> talaria_servo::DocumentRequestListener {
    Rc::new(|tab: TabId, url: &Url, redirect: bool| {
        let now = Instant::now();
        let take_gesture = || crate::activation::consume_user_activation(tab, now);
        match current() {
            Some(downloads) => downloads
                .navigations
                .try_borrow_mut()
                .map(|mut navigations| {
                    navigations.user_started_now(tab, url.as_str(), redirect, now, take_gesture)
                })
                .unwrap_or(false),
            None => !redirect && take_gesture(),
        }
    })
}

/// A page opened `tab` because of the user's gesture (tabs lane's pop-up policy): the tab's
/// first request is the user's, so a `target=_blank` download link downloads at once.
pub(crate) fn note_tab_opened_by_gesture(tab: TabId) {
    if let Some(downloads) = current()
        && let Ok(mut navigations) = downloads.navigations.try_borrow_mut()
    {
        navigations.note_opened_by_gesture(tab, Instant::now());
    }
}

/// After the engine's events are applied: top-level requests (who started each navigation)
/// and pages the engine could not show, offered as downloads. The tab goes back to the page
/// before (if it is still on the offered page and can), then the file is fetched at once for a
/// navigation the user started, or the tab's bar asks.
pub(crate) fn take_download_offers(controller: &RefCell<BrowserController>) {
    let signals = controller.borrow_mut().take_download_signals();
    if signals.is_empty() {
        return;
    }
    let Some(downloads) = current() else {
        return;
    };
    let now = Instant::now();
    for (tab, signal) in signals {
        match signal {
            DownloadSignal::RequestStarted {
                url,
                redirect,
                from,
                user_started,
            } => {
                let foreground = controller.borrow().active_tab_id() == tab;
                downloads.navigations.borrow_mut().request_started(
                    tab,
                    &url,
                    redirect,
                    from.as_deref(),
                    user_started,
                    foreground,
                );
            }
            DownloadSignal::Offered(offer) => downloads.offered(controller, tab, offer, now),
        }
    }
    downloads.sync();
}

/// The tabs changed: drops the bars of closed tabs and shows the active tab's bar, if any.
pub(crate) fn sync_tab(controller: &BrowserController) {
    let Some(downloads) = current() else {
        return;
    };
    let open: Vec<TabId> = controller.tabs().map(|tab| tab.id()).collect();
    let closed: Vec<TabId> = downloads
        .bars
        .borrow()
        .keys()
        .filter(|tab| !open.contains(tab))
        .copied()
        .collect();
    for tab in closed {
        downloads.bars.borrow_mut().remove(&tab);
        downloads.policy.borrow_mut().forget_tab(tab);
        downloads.navigations.borrow_mut().forget_tab(tab);
        downloads.pdf_tab_closed(tab); // pdf-viewer
    }
    // A bar goes when its tab moves on from the page it went back to.
    downloads.bars.borrow_mut().retain(|tab, bar| {
        controller
            .tabs()
            .find(|candidate| candidate.id() == *tab)
            .is_some_and(|candidate| bar.watch.keep(candidate.state().url()))
    });
    downloads.active_tab.set(Some(controller.active_tab_id()));
    downloads.sync_bar();
}

/// Before quitting: with downloads running, asks "Cancel N downloads and quit?" and runs
/// `quit` only if the user agrees; without, runs `quit` at once. The downloads themselves are
/// stopped by `shut_down`, keeping what can be resumed.
pub(crate) fn confirm_quit(quit: impl FnOnce() + 'static) {
    let Some(downloads) = current() else {
        quit();
        return;
    };
    let active = downloads.list.borrow().active_count();
    let Some(prompt) = quit::quit_prompt(active) else {
        quit();
        return;
    };
    // Without a window there is nobody to ask.
    let Some(window) = downloads.window.upgrade() else {
        quit();
        return;
    };
    *downloads.pending_quit.borrow_mut() = Some(Box::new(quit));
    downloads.take_keyboard();
    {
        window.set_quit_prompt_title(prompt.title.into());
        window.set_quit_prompt_body(prompt.body.into());
        window.set_quit_prompt_confirm_label(prompt.confirm.into());
        window.set_quit_prompt_keep_label(prompt.keep.into());
        window.set_quit_prompt_open(true);
        window.window().request_redraw();
    }
}

/// Escape closes the question (keep downloading), the popover or the list. Return and Tab
/// reach the question's focused button through Slint. Returns whether the key was used.
pub(crate) fn handle_key(event: &winit::event::KeyEvent) -> bool {
    use slint::winit_030::winit::keyboard::{Key, NamedKey};
    if event.state != winit::event::ElementState::Pressed || event.repeat {
        return false;
    }
    if !matches!(event.logical_key, Key::Named(NamedKey::Escape)) {
        return false;
    }
    let Some(downloads) = current() else {
        return false;
    };
    let Some(window) = downloads.window.upgrade() else {
        return false;
    };
    if window.get_quit_prompt_open() {
        downloads.answer_quit(false);
        return true;
    }
    if downloads.popover_open.get() {
        downloads.set_popover_open(false);
        return true;
    }
    if downloads.panel_open.get() {
        downloads.set_panel_open(false);
        return true;
    }
    false
}

/// After the event loop has ended: interrupts the running downloads, keeping the partial files
/// that can be resumed, records how each ended, and stops the transfers, all by `deadline`.
/// Call before `profile_data::shut_down`, so the records are written.
pub(crate) fn shut_down(deadline: Instant) {
    let Some(downloads) = DOWNLOADS.with(|current| current.borrow_mut().take()) else {
        return;
    };
    let manager = downloads.manager.borrow_mut().take();
    let Some(manager) = manager else {
        return;
    };
    let ops = stop::finish_transfers(manager, &downloads.list, &downloads.inbox, deadline);
    send_ops(ops);
    // "When Mercury Browser quits": the finished entries go, but interrupted downloads stay,
    // so they can still be resumed next time.
    if crate::settings::download_settings().keep_finished == mercury_settings::KeepFinished::OnQuit
        && let Some(data) = crate::profile_data::handle()
    {
        data.clear_finished_downloads_before(
            crate::profile_data::now_ms(),
            |result| match result {
                Ok(partials) => discard_partials(partials),
                Err(error) => log::debug!("clearing finished downloads at quit: {error}"),
            },
        );
    }
}

impl Downloads {
    fn new(
        window: slint::Weak<MainWindow>,
        controller: &Rc<RefCell<BrowserController>>,
        web_view_focused: Rc<Cell<bool>>,
        offer_answer: Option<OfferAnswer>,
    ) -> Self {
        Self {
            window,
            controller: Rc::downgrade(controller),
            manager: RefCell::new(None),
            inbox: Arc::new(Inbox::default()),
            list: RefCell::new(DownloadList::default()),
            policy: RefCell::new(OfferPolicy::default()),
            navigations: RefCell::new(Navigations::default()),
            bars: RefCell::new(HashMap::new()),
            active_tab: Cell::new(None),
            offer_answer,
            popover_open: Cell::new(false),
            panel_open: Cell::new(false),
            attention: Cell::new(false),
            records_asked: Cell::new(0),
            more_records: Cell::new(false),
            pending_quit: RefCell::new(None),
            pdf: pdf_handoff::PdfHandoff::new(
                pdf_handoff::configured(),
                Box::new(PdfOpener),
                Box::new(random_pdf_name),
            ),
            web_view_focused,
            focus_returns_to: Cell::new(FocusReturn::Nowhere),
        }
    }

    /// "After a day": removes the finished records that ended over a day ago, with their
    /// partial files. Anything else is left as it is.
    fn prune_finished(&self) {
        const DAY_MS: i64 = 24 * 60 * 60 * 1000;
        if crate::settings::download_settings().keep_finished
            != mercury_settings::KeepFinished::AfterADay
        {
            return;
        }
        let Some(data) = crate::profile_data::handle() else {
            return;
        };
        data.clear_finished_downloads_before(crate::profile_data::now_ms() - DAY_MS, |result| {
            match result {
                Ok(partials) => discard_partials(partials),
                Err(error) => log::debug!("removing old downloads: {error}"),
            }
        });
    }

    /// The user started `url` (already resolved) in `tab`. Touches only the navigation notes, so
    /// it is safe while the caller holds the controller.
    fn note_typed(&self, tab: TabId, url: &str) {
        match self.navigations.try_borrow_mut() {
            Ok(mut navigations) => navigations.note_typed(tab, url, Instant::now()),
            Err(_) => log::warn!(
                "tab {}: the navigation notes are busy; a typed address was not noted",
                tab.value()
            ),
        }
    }

    fn manager(&self) -> Option<std::cell::Ref<'_, DownloadManager>> {
        if self.manager.borrow().is_none() {
            let inbox = Arc::clone(&self.inbox);
            let created = DownloadManager::new(move |event| {
                if inbox.push(event) {
                    // Fails only once the event loop has ended; `shut_down` drains the rest.
                    let _ = slint::invoke_from_event_loop(|| {
                        let _slint = InSlintCallback::enter();
                        drain_events();
                    });
                }
            });
            match created {
                Ok(manager) => *self.manager.borrow_mut() = Some(manager),
                Err(error) => {
                    log::error!("cannot start downloading: {error}");
                    return None;
                }
            }
        }
        std::cell::Ref::filter_map(self.manager.borrow(), Option::as_ref).ok()
    }

    /// Asks the engine for the user agent and the download URL's cookies (waiting while it is
    /// busy), then starts the transfer.
    fn start_download(
        &self,
        url: Url,
        referrer: Option<Url>,
        suggested_name: Option<String>,
        refetched: bool,
        assessment: Assessment,
    ) {
        let name_guess =
            mercury_downloads::file_name_for(None, &url, None, suggested_name.as_deref());
        let fetched = url.clone();
        let failed_name = name_guess.clone();
        engine_access::with_engine(
            url,
            Box::new(move |user_agent, cookies| {
                let Some(downloads) = current() else {
                    return;
                };
                let request = build_request(
                    fetched.clone(),
                    RequestContext {
                        referrer: referrer.clone(),
                        user_agent,
                        cookies,
                        destination_dir: location::download_folder(),
                        suggested_name: suggested_name.clone(),
                        resume: None,
                        max_bytes: None,
                    },
                );
                let Some(transfer) = downloads.manager().map(|manager| manager.start(request))
                else {
                    downloads.note(&name_guess, "Downloads could not be started");
                    return;
                };
                // pdf-viewer: a PDF for the system's PDF app is opened when it has finished
                downloads
                    .pdf
                    .download_started(&fetched, transfer, Instant::now());
                let guid = crate::profile_data::new_guid().unwrap_or_else(fallback_guid);
                downloads.list.borrow_mut().begin(NewItem {
                    guid,
                    url: fetched.to_string(),
                    referrer: referrer.map(String::from),
                    name_guess,
                    transfer,
                    started_at_ms: crate::profile_data::now_ms(),
                    suggested_name,
                    refetched,
                    assessment,
                    open_when_finished: false,
                });
                downloads.attention.set(true);
                downloads.sync();
            }),
            Box::new(move || {
                if let Some(downloads) = current() {
                    downloads.note(
                        &failed_name,
                        "The browser engine was not available; try again",
                    );
                }
            }),
        );
    }

    /// A failure shown as one line of the list, never stored.
    fn note(&self, name: &str, message: &str) {
        let guid = crate::profile_data::new_guid().unwrap_or_else(fallback_guid);
        self.list.borrow_mut().add_note(
            guid,
            String::new(),
            name.to_owned(),
            message.to_owned(),
            crate::profile_data::now_ms(),
        );
        self.attention.set(true);
        self.sync();
    }

    /// One page the engine could not show, in `tab`.
    fn offered(
        &self,
        controller: &RefCell<BrowserController>,
        tab: TabId,
        offer: DownloadOffer,
        now: Instant,
    ) {
        let Ok(url) = Url::parse(&offer.url) else {
            return;
        };
        let navigation = self.navigations.borrow_mut().take(tab, &offer.url);
        // pdf-viewer: a PDF goes to the viewer, the system's PDF app or the rules below
        if self.pdf_offered(controller, tab, &offer, navigation.as_ref(), now) {
            return;
        }
        // No request seen for the page (it should not happen, as every top-level request
        // passes the hook): who started it is unknown, which is never answered with silence.
        let known = navigation.is_some();
        // A gesture counts only in the tab that was in front when the request started.
        let user_started = navigation
            .as_ref()
            .is_some_and(|navigation| navigation.user_started && navigation.foreground);
        let from = navigation
            .and_then(|navigation| navigation.from)
            .and_then(|from| Url::parse(&from).ok());
        let referrer = offer
            .referrer
            .as_deref()
            .and_then(|referrer| Url::parse(referrer).ok());
        let foreground = controller.borrow().active_tab_id() == tab;
        let initiator = offers::initiator(referrer.as_ref(), from.as_ref()).cloned();
        // Block keys on the page that started it; a tab that opened on the file has none, so
        // the file's own origin stands in.
        let initiator_site = offers::site_of(initiator.as_ref().unwrap_or(&url));
        let decision = self.policy.borrow_mut().decide(
            &OfferFacts {
                tab,
                url: &url,
                posted: offer.posted,
                user_started,
                foreground,
                initiator_site: &initiator_site,
            },
            now,
        );
        log::info!(
            "tab {}: a page offered a download: {decision:?}",
            tab.value()
        );
        // A refusal the user never hears of leaves the tab alone; everything else takes the tab
        // back to the page before, if it still shows the offered page. Only a download the page
        // is known to have started can be refused without a word.
        let audible = user_started || !known;
        let silent = offers::is_silent(&decision, user_started, known);
        let went_back = !silent && {
            let mut controller = controller.borrow_mut();
            let on_offer = controller.tabs().any(|candidate| {
                candidate.id() == tab
                    && candidate.state().url() == offer.url
                    && candidate.state().can_go_back()
            });
            if on_offer {
                controller.queue_command_for(tab, BrowserCommand::GoBack);
            }
            on_offer
        };
        // A tab a page opened only for this file (no page before it) is closed once the file is
        // on its way, or once its bar has been answered.
        let only_for_the_file = !went_back
            && controller.borrow().tabs().any(|candidate| {
                candidate.id() == tab
                    && candidate.is_opened_by_page()
                    && !candidate.state().can_go_back()
                    && candidate.state().url() == offer.url
            });
        let name =
            mercury_downloads::file_name_for(None, &url, Some(offer.mime_type.as_str()), None);
        let assessment = safety_of(&url, &name, Some(offer.mime_type.as_str()));
        // downloads-safety: the file-type table can ask about a file the user started, or
        // open it when it has finished.
        let file_action = action_for(
            Some(offer.mime_type.as_str()),
            &action_rules(&crate::settings::download_settings()),
        );
        let decision = match (decision, file_action) {
            (Decision::Download, FileAction::Ask) => Decision::Ask,
            (decision, _) => decision,
        };
        let referrer = referrer_for(referrer.as_ref());
        match decision {
            Decision::Download => {
                self.start_download(url, referrer, None, true, assessment);
                if only_for_the_file {
                    self.close_tab_opened_for_a_file(tab);
                }
            }
            Decision::Ask => {
                let text = match &initiator {
                    Some(page) => {
                        format!("{} wants to download {name}", offers::host_label(page))
                    }
                    None => format!("This tab wants to download {name}"),
                };
                let detail = format!("From {}", offers::host_label(&url));
                let watch = BarWatch::new(&offer.url, went_back);
                self.ask(
                    tab,
                    PendingOffer {
                        url,
                        referrer,
                        text,
                        detail,
                        initiator_site,
                        watch,
                        close_tab_after: only_for_the_file,
                        assessment,
                    },
                );
            }
            Decision::Refuse(Refusal::Posted) => self.note(
                &name,
                "This file came from a form, which Mercury Browser cannot send again; it was \
                 not saved",
            ),
            Decision::Refuse(Refusal::Unsupported(scheme)) => self.note(
                &name,
                &format!("Files from “{scheme}:” addresses cannot be saved yet"),
            ),
            // A download the user started is never dropped without a word.
            Decision::Refuse(Refusal::Blocked) if audible => self.note(
                &name,
                &format!(
                    "Downloads started by {} are blocked for this session",
                    initiator
                        .as_ref()
                        .map_or_else(|| offers::host_label(&url), offers::host_label)
                ),
            ),
            Decision::Refuse(Refusal::RateLimited | Refusal::Background) if audible => {
                self.note(
                    &name,
                    "This download was not started; download it from the page",
                );
            }
            Decision::Refuse(Refusal::Background | Refusal::Blocked | Refusal::RateLimited) => {}
        }
    }

    /// Puts up the tab's bar for a download the user did not start.
    fn ask(&self, tab: TabId, offer: PendingOffer) {
        self.bars.borrow_mut().insert(tab, offer);
        self.sync_bar();
        if let Some(answer) = self.offer_answer {
            slint::Timer::single_shot(DIAGNOSTIC_ANSWER_DELAY, move || {
                let _slint = InSlintCallback::enter();
                if let Some(downloads) = current() {
                    downloads.answer_offer(tab, answer);
                }
            });
        }
    }

    fn answer_offer(&self, tab: TabId, answer: OfferAnswer) {
        let Some(offer) = self.bars.borrow_mut().remove(&tab) else {
            return;
        };
        match answer {
            OfferAnswer::Download => {
                // Answered "Keep": the warning is settled, not raised again.
                let assessment = Assessment {
                    insecure: offer.assessment.insecure,
                    danger: None,
                };
                self.start_download(offer.url, offer.referrer, None, true, assessment);
            }
            // Discard of a dangerous offer says nothing about the site; Block of a plain one
            // does.
            OfferAnswer::Block => {
                if !offer.dangerous() {
                    self.policy.borrow_mut().block(&offer.initiator_site);
                }
            }
        }
        if offer.close_tab_after {
            self.close_tab_opened_for_a_file(tab);
        }
        self.sync_bar();
    }

    /// Closes a tab a page opened only for a file. Never the last tab: that would quit.
    fn close_tab_opened_for_a_file(&self, tab: TabId) {
        let Some(controller) = self.controller.upgrade() else {
            return;
        };
        let Ok(mut borrowed) = controller.try_borrow_mut() else {
            return;
        };
        if borrowed.tabs().len() < 2 {
            return;
        }
        let outcome = borrowed.close_tab(tab);
        drop(borrowed);
        log::info!(
            "tab {}: closed, opened only for a file ({outcome:?})",
            tab.value()
        );
        if let Some(window) = self.window.upgrade() {
            crate::ui_sync::sync_ui(&window, &controller.borrow());
        }
    }

    fn dismiss_offer(&self, tab: TabId) {
        let closes = self
            .bars
            .borrow_mut()
            .remove(&tab)
            .is_some_and(|offer| offer.close_tab_after);
        if closes {
            self.close_tab_opened_for_a_file(tab);
        }
        self.sync_bar();
    }

    fn sync_bar(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let bar = self
            .active_tab
            .get()
            .and_then(|tab| self.bars.borrow().get(&tab).cloned());
        window.set_download_offer_visible(bar.is_some());
        let warning = bar.as_ref().map(PendingOffer::warning).unwrap_or_default();
        let (text, detail) = bar.map(|bar| (bar.text, bar.detail)).unwrap_or_default();
        window.set_download_offer_text(text.into());
        window.set_download_offer_detail(detail.into());
        window.set_download_offer_warning(warning.into());
        window.window().request_redraw();
    }

    fn apply_events(&self) {
        let before = self.list.borrow().active_count();
        // pdf-viewer: the viewer's own fetches never reach the list (was `stop::apply_events`)
        let ops = self.apply_events_but_pdf();
        // A finished file's identity, read right after it was published.
        let finished: Vec<(String, PathBuf)> = ops
            .iter()
            .filter_map(|op| match op {
                RecordOp::Finish {
                    guid,
                    state: mercury_store::DownloadState::Complete,
                    ..
                } => Some(guid.clone()),
                _ => None,
            })
            .filter_map(|guid| {
                let path = self.list.borrow().item(&guid)?.target_path.clone()?;
                Some((guid, path))
            })
            .collect();
        for (guid, path) in finished {
            self.list
                .borrow_mut()
                .record_identity(&guid, file_facts(&path));
        }
        // downloads-safety: the final name, type and URL decide the warning and whether a file
        // the table says to open is opened.
        let rules = action_rules(&crate::settings::download_settings());
        self.list.borrow_mut().assess_pending(
            |item| {
                let url = item
                    .final_url
                    .as_deref()
                    .or(Some(item.url.as_str()))
                    .and_then(|url| Url::parse(url).ok());
                match url {
                    Some(url) => safety_of(&url, &item.file_name, item.mime_type.as_deref()),
                    None => Assessment::default(),
                }
            },
            |item| action_for(item.mime_type.as_deref(), &rules) == FileAction::Open,
        );
        for path in self.list.borrow_mut().take_openable() {
            if !format::is_unsafe_to_open(&path) {
                open_file(&path);
            }
        }
        if self.list.borrow().active_count() < before {
            self.attention.set(true);
        }
        send_ops(ops);
    }

    fn load_records(&self, limit: u32) {
        let Some(data) = crate::profile_data::handle() else {
            return;
        };
        self.records_asked.set(limit);
        data.downloads(limit, move |result| {
            let Some(downloads) = current() else {
                return;
            };
            match result {
                Ok(records) => {
                    downloads
                        .more_records
                        .set(records.len() as u64 >= u64::from(limit));
                    downloads
                        .list
                        .borrow_mut()
                        .merge_records(records, file_facts);
                    downloads.sync();
                }
                Err(error) => log::info!("download records are not available: {error}"),
            }
        });
    }

    fn set_popover_open(&self, open: bool) {
        if open {
            self.refresh_files();
            self.attention.set(false);
            self.take_keyboard();
        }
        self.popover_open.set(open);
        self.sync();
        if !open {
            self.give_keyboard_back();
        }
    }

    fn set_panel_open(&self, open: bool) {
        if open {
            self.popover_open.set(false);
            self.refresh_files();
            self.attention.set(false);
            self.take_keyboard();
        }
        self.panel_open.set(open);
        self.sync();
        if !open {
            self.give_keyboard_back();
        }
    }

    /// The popover, the list or the question opens and takes the keyboard: keys stop going to
    /// the page at once (before Slint has moved the focus), and whoever had it (the page or the
    /// address field) gets it back when the last of them closes.
    fn take_keyboard(&self) {
        let page = self.web_view_focused.replace(false);
        if self.focus_returns_to.get() != FocusReturn::Nowhere {
            return;
        }
        let address_bar = self
            .window
            .upgrade()
            .is_some_and(|window| window.get_text_input_focused());
        self.focus_returns_to.set(if page {
            FocusReturn::Page
        } else if address_bar {
            FocusReturn::AddressBar
        } else {
            FocusReturn::Nowhere
        });
    }

    fn give_keyboard_back(&self) {
        let still_open = self.popover_open.get()
            || self.panel_open.get()
            || self
                .window
                .upgrade()
                .is_some_and(|window| window.get_quit_prompt_open());
        if still_open {
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        match self.focus_returns_to.replace(FocusReturn::Nowhere) {
            FocusReturn::Page => window.invoke_downloads_focus_web_view(),
            FocusReturn::AddressBar => window.invoke_downloads_focus_address_bar(),
            FocusReturn::Nowhere => {}
        }
    }

    fn refresh_files(&self) {
        self.list.borrow_mut().refresh_file_presence(file_facts);
    }

    fn answer_quit(&self, confirmed: bool) {
        if let Some(window) = self.window.upgrade() {
            window.set_quit_prompt_open(false);
            window.window().request_redraw();
        }
        if !confirmed {
            self.give_keyboard_back();
        }
        let quit = self.pending_quit.borrow_mut().take();
        if confirmed && let Some(quit) = quit {
            quit();
        }
    }

    fn act(&self, guid: &str, action: DownloadAction) {
        let item = self.list.borrow().item(guid).cloned();
        let Some(item) = item else {
            return;
        };
        match action {
            DownloadAction::Open | DownloadAction::Show => {
                let Some(path) = item.target_path.clone() else {
                    return;
                };
                // Still the file that was downloaded, reached without a link?
                if !file_still_matches(&item, file_facts(&path)) {
                    self.refresh_files();
                } else if action == DownloadAction::Show {
                    show_file(&path);
                } else if !format::is_unsafe_to_open(&path) {
                    open_file(&path);
                }
            }
            DownloadAction::Cancel => {
                if let Some(transfer) = item.transfer {
                    if let Some(manager) = self.manager.borrow().as_ref() {
                        manager.cancel(transfer);
                    }
                } else {
                    let cancelled = self.list.borrow_mut().cancel_interrupted(guid);
                    if let Some((ops, partial)) = cancelled {
                        send_ops(ops);
                        discard(partial);
                    }
                }
            }
            DownloadAction::Resume => self.resume(&item),
            DownloadAction::Retry => {
                let Some(source) = self.list.borrow().retry_source(guid) else {
                    return;
                };
                let removed = self.list.borrow_mut().remove(guid);
                if let Some((ops, partial)) = removed {
                    send_ops(ops);
                    discard(partial);
                }
                if let Ok(url) = savable_url(&source.url) {
                    let referrer = source.referrer.as_deref().and_then(|r| Url::parse(r).ok());
                    let name = mercury_downloads::file_name_for(
                        None,
                        &url,
                        None,
                        source.suggested_name.as_deref(),
                    );
                    let assessment = safety_of(&url, &name, None);
                    self.start_download(
                        url,
                        referrer,
                        source.suggested_name,
                        source.refetched,
                        assessment,
                    );
                }
            }
            DownloadAction::Remove => {
                let removed = self.list.borrow_mut().remove(guid);
                if let Some((ops, partial)) = removed {
                    send_ops(ops);
                    discard(partial);
                }
            }
            DownloadAction::Keep => {
                self.list.borrow_mut().keep(guid);
            }
            DownloadAction::Discard => {
                let discarded = self.list.borrow_mut().discard(guid);
                if let Some((ops, partial, file)) = discarded {
                    send_ops(ops);
                    discard(partial);
                    // The saved file goes too, but only while it is still the one downloaded.
                    if let Some(path) = file
                        && file_still_matches(&item, file_facts(&path))
                        && let Err(error) = std::fs::remove_file(&path)
                    {
                        log::warn!("could not delete {}: {error}", path.display());
                    }
                }
            }
        }
        self.sync();
    }

    fn resume(&self, item: &model::Item) {
        let (Some(resume), Ok(url)) = (item.resume_from(), savable_url(&item.url)) else {
            return;
        };
        let Some(folder) = resume.target_path.parent().map(Path::to_path_buf) else {
            return;
        };
        let guid = item.guid.clone();
        let referrer = item.referrer.as_deref().and_then(|r| Url::parse(r).ok());
        let fetched = url.clone();
        engine_access::with_engine(
            url,
            Box::new(move |user_agent, cookies| {
                let Some(downloads) = current() else {
                    return;
                };
                let request = build_request(
                    fetched,
                    RequestContext {
                        referrer,
                        user_agent,
                        cookies,
                        destination_dir: folder,
                        suggested_name: None,
                        resume: Some(resume),
                        max_bytes: None,
                    },
                );
                let Some(transfer) = downloads.manager().map(|manager| manager.start(request))
                else {
                    return;
                };
                let ops = downloads.list.borrow_mut().resume(&guid, transfer);
                send_ops(ops.unwrap_or_default());
                downloads.sync();
            }),
            Box::new(|| {}),
        );
    }

    /// A finished download was dragged out of the list: starts the native drag of its file.
    fn drag_out(&self, guid: &str, x: f32, y: f32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let Some(item) = self.list.borrow().item(guid).cloned() else {
            return;
        };
        let facts = item.target_path.as_deref().and_then(file_facts);
        let Some(path) = drag::draggable(&item, facts) else {
            return;
        };
        if let Err(error) = drag::drag_file(&window, &path, x, y) {
            log::warn!("could not drag {} out: {error}", path.display());
        }
    }

    fn clear(&self) {
        let (ops, partials) = self.list.borrow_mut().clear();
        // `RecordOp::Clear` removes the partial files of every interrupted record, loaded or
        // not; these are the loaded ones, removed now in case the database is unavailable.
        send_ops(ops);
        for partial in partials {
            discard(Some(partial));
        }
        self.sync();
    }

    fn sync(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let list = self.list.borrow();
        let rows: Vec<DownloadRow> = list
            .items()
            .iter()
            .map(|item| {
                let mut view = item_view(item);
                view.can_drag =
                    drag::draggable(item, item.target_path.as_deref().and_then(file_facts))
                        .is_some();
                download_row(view)
            })
            .collect();
        let active = list.active_count() > 0;
        window.set_downloads_button_visible(list.has_items_this_run());
        window.set_downloads_active(active);
        window.set_downloads_attention(self.attention.get());
        window.set_downloads_progress(list.overall_progress().unwrap_or(view::INDETERMINATE_BAR));
        window.set_downloads_recent(ModelRc::new(VecModel::from(
            rows.iter().take(RECENT_ROWS).cloned().collect::<Vec<_>>(),
        )));
        window.set_downloads_popover_open(self.popover_open.get());
        window.set_downloads_panel_open(self.panel_open.get());
        window.set_downloads_can_show_more(self.more_records.get());
        window.set_downloads_all(ModelRc::new(VecModel::from(if self.panel_open.get() {
            rows
        } else {
            Vec::new()
        })));
        window.window().request_redraw();
    }
}

fn drain_events() {
    if let Some(downloads) = current() {
        downloads.apply_events();
        downloads.sync();
    }
}

/// Runs `work` with the downloads state from a Slint callback.
fn with_downloads(work: impl FnOnce(&Downloads)) {
    if let Some(downloads) = current() {
        work(&downloads);
    }
}

fn connect_callbacks(window: &MainWindow) {
    window.on_downloads_toggle_popover(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| downloads.set_popover_open(!downloads.popover_open.get()));
    });
    window.on_downloads_close_popover(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| downloads.set_popover_open(false));
    });
    window.on_downloads_action(|guid, action| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| downloads.act(guid.as_str(), action));
    });
    window.on_downloads_clear_list(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(Downloads::clear);
    });
    window.on_downloads_show_all(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| downloads.set_panel_open(true));
    });
    window.on_downloads_show_more(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| {
            let next = downloads.records_asked.get().saturating_add(RECORDS_PAGE);
            downloads.load_records(next);
        });
    });
    window.on_downloads_close_panel(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| downloads.set_panel_open(false));
    });
    window.on_downloads_drag(|guid, x, y| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| downloads.drag_out(guid.as_str(), x, y));
    });
    window.on_quit_prompt_confirm(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| downloads.answer_quit(true));
    });
    window.on_quit_prompt_keep(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| downloads.answer_quit(false));
    });
    window.on_download_offer_download(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| {
            if let Some(tab) = downloads.active_tab.get() {
                downloads.answer_offer(tab, OfferAnswer::Download);
            }
        });
    });
    window.on_download_offer_block(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| {
            if let Some(tab) = downloads.active_tab.get() {
                downloads.answer_offer(tab, OfferAnswer::Block);
            }
        });
    });
    window.on_download_offer_dismiss(|| {
        let _slint = InSlintCallback::enter();
        with_downloads(|downloads| {
            if let Some(tab) = downloads.active_tab.get() {
                downloads.dismiss_offer(tab);
            }
        });
    });
}

fn download_row(view: view::ItemView) -> DownloadRow {
    DownloadRow {
        guid: view.guid.into(),
        name: view.name.into(),
        status: view.status.into(),
        progress: view.progress,
        failed: view.failed,
        warning: view.warning,
        can_drag: view.can_drag,
        can_open: view.actions.open,
        can_show: view.actions.show,
        can_cancel: view.actions.cancel,
        can_resume: view.actions.resume,
        can_retry: view.actions.retry,
        can_remove: view.actions.remove,
        can_keep: view.actions.keep,
        can_discard: view.actions.discard,
    }
}

/// Sends the database writes of a change to the profile-data service. Replies only log.
fn send_ops(ops: Vec<RecordOp>) {
    if ops.is_empty() {
        return;
    }
    let Some(data) = crate::profile_data::handle() else {
        return;
    };
    for op in ops {
        match op {
            RecordOp::Insert(start) => {
                data.insert_download(start, log_failure("recording a download"));
            }
            RecordOp::Progress {
                guid,
                received,
                total,
            } => data.update_download_progress(guid, received, total),
            RecordOp::Validators {
                guid,
                final_url,
                etag,
                last_modified,
            } => data.set_download_validators(
                guid,
                final_url,
                etag,
                last_modified,
                log_failure("recording a download's validators"),
            ),
            RecordOp::TargetPath { guid, path } => data.set_download_target_path(guid, path),
            RecordOp::Finish { guid, state, error } => data.finish_download(
                guid,
                state,
                error,
                log_failure("recording how a download ended"),
            ),
            RecordOp::Resume { guid } => {
                data.resume_download(guid, log_failure("recording a resumed download"));
            }
            RecordOp::Remove { guid } => {
                data.remove_download(guid, log_failure("removing a download record"));
            }
            RecordOp::Clear => data.clear_finished_downloads_and_partials(|result| match result {
                Ok(partials) => discard_partials(partials),
                Err(error) => log::debug!("clearing the download records: {error}"),
            }),
        }
    }
}

/// A reply that only logs a failure. The records are a convenience: a download goes on whether
/// or not its record could be written.
fn log_failure<T>(
    what: &'static str,
) -> impl FnOnce(Result<T, crate::profile_data::ProfileDataError>) + 'static {
    move |result| {
        if let Err(error) = result {
            log::debug!("{what}: {error}");
        }
    }
}

/// Removes the partial files a record operation reported (target path, partial path).
fn discard_partials(partials: Vec<(String, String)>) {
    for (target_path, partial_path) in partials {
        discard(Some(ResumeFrom {
            partial_path: partial_path.into(),
            target_path: target_path.into(),
            etag: None,
            last_modified: None,
        }));
    }
}

/// Removes an abandoned partial file; `mercury-downloads` checks the path.
fn discard(partial: Option<ResumeFrom>) {
    if let Some(partial) = partial
        && let Err(error) = remove_partial_file(&partial)
    {
        log::warn!(
            "could not remove {}: {error}",
            partial.partial_path.display()
        );
    }
}

/// A GUID when the system's random source fails: unique within this profile in practice.
fn fallback_guid() -> String {
    format!(
        "dl-{}-{}",
        crate::profile_data::now_ms(),
        std::process::id()
    )
}

/// What `lstat` says about `path`; a link is reported as not a regular file.
fn file_facts(path: &Path) -> Option<FileFacts> {
    let metadata = path.symlink_metadata().ok()?;
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        (metadata.dev(), metadata.ino())
    };
    #[cfg(not(unix))]
    let id = (0, 0);
    Some(FileFacts {
        regular: metadata.file_type().is_file(),
        len: metadata.len(),
        id,
    })
}

/// Opens a downloaded file with its default application, through the platform's normal open
/// (LaunchServices on macOS, which honours the quarantine attribute).
fn open_file(path: &Path) {
    #[cfg(target_os = "macos")]
    spawn_detached(std::process::Command::new("/usr/bin/open").arg(path));
    #[cfg(not(target_os = "macos"))]
    spawn_detached(std::process::Command::new("xdg-open").arg(path));
}

/// Shows a downloaded file in Finder, or opens its folder elsewhere.
fn show_file(path: &Path) {
    #[cfg(target_os = "macos")]
    spawn_detached(
        std::process::Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path),
    );
    #[cfg(not(target_os = "macos"))]
    if let Some(folder) = path.parent() {
        spawn_detached(std::process::Command::new("xdg-open").arg(folder));
    }
}

fn spawn_detached(command: &mut std::process::Command) {
    match command.spawn() {
        // Reaped on a thread of its own, so no zombie is left.
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(error) => log::warn!("could not open the download: {error}"),
    }
}

// --- pdf-viewer: carrying out the PDF hand-off (`pdf_handoff` decides; this acts) ---

/// Opens a finished download with the system's PDF app, the way "Open" in the list does.
struct PdfOpener;

impl pdf_handoff::Opener for PdfOpener {
    fn open(&self, path: &Path) {
        open_file(path);
    }
}

/// A name for a private PDF file nobody can guess.
fn random_pdf_name() -> String {
    format!(
        "{}.pdf",
        crate::profile_data::new_guid().unwrap_or_else(fallback_guid)
    )
}

impl Downloads {
    /// One PDF the engine could not show. True when the hand-off took it (the viewer, the
    /// viewer's private fetch, a `file:` PDF opened in place); false when the ordinary rules go
    /// on, which is also what every refusal and the `Download` setting come to.
    fn pdf_offered(
        &self,
        controller: &RefCell<BrowserController>,
        tab: TabId,
        offer: &DownloadOffer,
        navigation: Option<&offers::Navigation>,
        now: Instant,
    ) -> bool {
        let facts = navigation.map(|navigation| pdf_handoff::NavigationFacts {
            user_started: navigation.user_started,
            foreground: navigation.foreground,
            from: navigation.from.clone(),
        });
        let foreground = controller.borrow().active_tab_id() == tab;
        let outcome = self.pdf.offered(
            &pdf_handoff::Offered {
                tab,
                offer,
                navigation: facts.as_ref(),
                foreground,
                action: crate::settings::pdf_action(),
            },
            now,
        );
        match outcome {
            pdf_handoff::Outcome::Ordinary => false,
            pdf_handoff::Outcome::Handled(actions) => {
                self.run_pdf_actions(actions, now);
                true
            }
        }
    }

    fn run_pdf_actions(&self, actions: Vec<pdf_handoff::Action>, now: Instant) {
        for action in actions {
            match action {
                pdf_handoff::Action::Fetch { token, url } => self.pdf_fetch(token, url),
                pdf_handoff::Action::Cancel(id) => {
                    if let Some(manager) = self.manager() {
                        manager.cancel(id);
                    }
                }
                pdf_handoff::Action::Note { name, message } => self.note(&name, &message),
                pdf_handoff::Action::Replay(replay) => self.pdf_replay(replay, now),
            }
        }
    }

    /// Asks the engine for the user agent and the PDF's cookies, then starts the private fetch.
    fn pdf_fetch(&self, token: u64, url: Url) {
        engine_access::with_engine(
            url,
            Box::new(move |user_agent, cookies| {
                let Some(downloads) = current() else {
                    return;
                };
                let actions = match downloads.pdf.request_for(token, user_agent, cookies) {
                    pdf_handoff::Prepared::Gone => return,
                    pdf_handoff::Prepared::Failed(actions) => actions,
                    pdf_handoff::Prepared::Go(request) => {
                        match downloads.manager().map(|manager| manager.start(*request)) {
                            Some(id) => downloads.pdf.fetch_started(token, id),
                            None => downloads
                                .pdf
                                .fetch_failed(token, "Downloads could not be started"),
                        }
                    }
                };
                downloads.run_pdf_actions(actions, Instant::now());
            }),
            Box::new(move || {
                if let Some(downloads) = current() {
                    let actions = downloads
                        .pdf
                        .fetch_failed(token, "The browser engine was not available; try again");
                    downloads.run_pdf_actions(actions, Instant::now());
                }
            }),
        );
    }

    /// The hand-off gave a PDF up (an attachment, a body that was no PDF): it goes through the
    /// ordinary rules as the offer it was, with the navigation facts it had.
    fn pdf_replay(&self, replay: pdf_handoff::Replay, now: Instant) {
        let Some(controller) = self.controller.upgrade() else {
            return;
        };
        if controller.try_borrow_mut().is_err() {
            let name = Url::parse(&replay.offer.url)
                .map(|url| {
                    mercury_downloads::file_name_for(
                        None,
                        &url,
                        Some(replay.offer.mime_type.as_str()),
                        None,
                    )
                })
                .unwrap_or_default();
            self.note(&name, "This file was not saved; download it from the page");
            return;
        }
        if let Some(navigation) = &replay.navigation {
            self.navigations.borrow_mut().request_started(
                replay.tab,
                &replay.offer.url,
                false,
                navigation.from.as_deref(),
                navigation.user_started,
                navigation.foreground,
            );
        }
        self.offered(&controller, replay.tab, replay.offer, now);
    }

    /// `stop::apply_events` for the events that are not the viewer's: the viewer's own are taken
    /// out of the queue first and acted on, so they never reach the list.
    fn apply_events_but_pdf(&self) -> Vec<RecordOp> {
        let events = self.inbox.take();
        if events.is_empty() {
            return Vec::new();
        }
        let controller = self.controller.upgrade();
        // A tab that moved on is not shown the PDF. A controller that is busy answers "yes":
        // the viewer closes a document whose tab shows another address anyway.
        let still_wanted = |tab: TabId, url: &Url| {
            controller
                .as_ref()
                .and_then(|controller| controller.try_borrow().ok())
                .is_none_or(|controller| {
                    controller.tabs().any(|candidate| {
                        candidate.id() == tab && candidate.state().url() == url.as_str()
                    })
                })
        };
        let (rest, actions) = self.pdf.events(events, &still_wanted);
        let now = Instant::now();
        let ops = {
            let mut list = self.list.borrow_mut();
            rest.into_iter()
                .flat_map(|event| list.apply(event, now))
                .collect()
        };
        // After the list: the actions may add notes to it.
        self.run_pdf_actions(actions, now);
        ops
    }

    /// A tab was closed: its private fetch stops and the viewer lets go of its document.
    fn pdf_tab_closed(&self, tab: TabId) {
        let actions = self.pdf.tab_closed(tab);
        self.run_pdf_actions(actions, Instant::now());
    }
}

// --- end pdf-viewer ---

#[cfg(test)]
mod tests {
    // Review round 3.

    #[test]
    fn a_click_whose_document_starts_in_the_same_spin_is_still_the_users() {
        use std::time::Instant;

        use talaria_core::TabId;

        use crate::activation::{forget_tab, note_user_activation};
        use crate::downloads::offers::Navigations;

        let tab = TabId::new(41);
        let url = url::Url::parse("https://files.example.net/a.zip").unwrap();
        let now = Instant::now();
        note_user_activation(tab, now);
        let mut navigations = Navigations::default();
        // Inside one engine spin: the request hook decides (and consumes the click)...
        let listener = super::document_request_listener();
        let user_started = listener(tab, &url, false);
        // ...then the new document starts, which drops the tab's activation (tabs lane).
        forget_tab(tab);
        // Later in the same pump, the queued `DocumentRequestStarted` carries the answer.
        navigations.request_started(tab, url.as_str(), false, None, user_started, true);
        assert!(navigations.take(tab, url.as_str()).unwrap().user_started);
        // A redirect hop never takes a gesture.
        note_user_activation(tab, now);
        assert!(!listener(tab, &url, true));
    }

    #[test]
    fn a_typed_address_makes_its_request_the_users() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use talaria_core::{BrowserController, TabId};

        let controller = Rc::new(RefCell::new(BrowserController::default()));
        let _downloads = super::start_for_test(&controller);
        let tab = TabId::new(51);
        let address = "https://files.example.net/a.zip";
        let url = url::Url::parse(address).unwrap();
        let listener = super::document_request_listener();
        assert!(!listener(tab, &url, false), "nothing was typed yet");

        // The address bar's path (`callbacks.rs`): the address is resolved by the controller.
        super::note_typed_navigation(tab, address);
        let other = url::Url::parse("https://files.example.net/b.zip").unwrap();
        assert!(!listener(tab, &other, false), "another address is not it");
        assert!(listener(tab, &url, false));
        assert!(!listener(tab, &url, false), "a typed address is used once");

        // A caller that holds the controller has resolved the address itself: noted as well.
        let held = controller.borrow_mut();
        super::note_typed_url(tab, url.as_str());
        drop(held);
        assert!(listener(tab, &url, false));
        assert!(!listener(tab, &url, false));

        // `note_typed_navigation` cannot resolve the address while the controller is held, and
        // notes nothing; that is why the caller above uses `note_typed_url`.
        let held = controller.borrow_mut();
        super::note_typed_navigation(tab, address);
        drop(held);
        assert!(
            !listener(tab, &url, false),
            "a busy controller leaves the address unnoted"
        );
    }

    #[test]
    fn return_on_the_quit_question_keeps_downloading_and_never_reaches_the_page() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        use mercury_downloads::DownloadId;
        use mercury_ui::MainWindow;
        use slint::ComponentHandle;
        use slint::platform::software_renderer::{
            MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
        };
        use slint::platform::{Key as SlintKey, Platform, WindowAdapter, WindowEvent};
        use talaria_core::BrowserController;

        use super::{DownloadOptions, confirm_quit, current, start};
        use crate::downloads::model::NewItem;

        struct TestPlatform(Rc<MinimalSoftwareWindow>);
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                Ok(self.0.clone())
            }
        }
        let adapter = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(TestPlatform(adapter.clone())))
            .expect("the platform is set once in this test thread");
        let window = MainWindow::new().expect("the window builds");
        adapter.set_size(slint::PhysicalSize::new(900, 600));
        window.show().expect("the window shows");
        let settle = || {
            for _ in 0..3 {
                slint::platform::update_timers_and_animations();
                adapter.request_redraw();
                let mut buffer = vec![PremultipliedRgbaColor::default(); 900 * 600];
                adapter.draw_if_needed(|renderer| {
                    renderer.render(&mut buffer, 900);
                });
            }
        };

        let controller = Rc::new(RefCell::new(BrowserController::default()));
        // The page had the keyboard.
        let web_view_focused = Rc::new(Cell::new(true));
        start(
            &window,
            Rc::clone(&controller),
            Rc::clone(&web_view_focused),
            DownloadOptions::default(),
        );
        current().unwrap().list.borrow_mut().begin(NewItem {
            guid: "running".into(),
            url: "https://example.com/a.zip".into(),
            referrer: None,
            name_guess: "a.zip".into(),
            transfer: DownloadId(1),
            started_at_ms: 1,
            suggested_name: None,
            refetched: false,
            assessment: mercury_downloads::safety::Assessment::default(),
            open_when_finished: false,
        });
        let quit = Rc::new(Cell::new(false));
        let quitting = Rc::clone(&quit);
        confirm_quit(move || quitting.set(true));
        assert!(window.get_quit_prompt_open());
        // The window's keyboard handler passes a key to the page only while this is set; it is
        // cleared before the question is even drawn.
        assert!(!web_view_focused.get());
        settle();

        // Return, as the window delivers it to Slint once the native handler has passed it on.
        adapter.dispatch_event(WindowEvent::KeyPressed {
            text: SlintKey::Return.into(),
        });
        adapter.dispatch_event(WindowEvent::KeyReleased {
            text: SlintKey::Return.into(),
        });
        settle();

        assert!(
            !window.get_quit_prompt_open(),
            "Return answered the question"
        );
        assert!(!quit.get(), "the answer was \"Keep downloading\"");
        // Nothing was queued for the page (no `KeyboardInput` or any other command).
        assert_eq!(controller.borrow_mut().next_command(), None);
        super::DOWNLOADS.with(|current| current.borrow_mut().take());
    }

    #[test]
    fn the_installed_service_lists_are_consulted() {
        use std::rc::Rc;

        use mercury_downloads::safety::{Danger, ListAnswer, NoLists, SafetyLists};
        use url::Url;

        use super::{install_lists, safety_of};

        struct Blocking;
        impl SafetyLists for Blocking {
            fn check(&self, url: &Url) -> ListAnswer {
                ListAnswer::Blocked(format!("a list knows {}", url.host_str().unwrap_or("")))
            }
        }

        let url = Url::parse("https://bad.example/x.zip").unwrap();
        install_lists(Rc::new(Blocking));
        assert_eq!(
            safety_of(&url, "x.zip", None).danger,
            Some(Danger::Listed("a list knows bad.example".into()))
        );
        // Back to none, for whatever runs next on this thread.
        install_lists(Rc::new(NoLists));
        assert_eq!(safety_of(&url, "x.zip", None).danger, None);
    }
}
