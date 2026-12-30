// SPDX-License-Identifier: MPL-2.0
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use dpi::PhysicalSize;
use euclid::{Point2D, Scale};
use servo::{
    ClipboardAction, Code, CompositionEvent as ServoCompositionEvent,
    CompositionState as ServoCompositionState, DevicePoint, ImeEvent as ServoImeEvent, InputEvent,
    Key, KeyState as ServoKeyState, KeyboardEvent as ServoKeyboardEvent, Location, Modifiers,
    MouseButtonAction as ServoMouseButtonAction, MouseButtonEvent, MouseLeftViewportEvent,
    MouseMoveEvent, NamedKey, Theme, WebViewPoint, WheelDelta, WheelEvent, WheelMode,
};
use talaria_core::{
    BrowserEvent, ClipboardCommand, ColorScheme, CompositionState, ControlAnswer, ControlId,
    EndFindRequest, FindRequest, ImeInput, KeyLocation, KeyState, KeyboardInput, PointerButton,
    PointerButtonAction, TabEvent, TabId, WebView as TalariaWebView,
};
use talaria_core::{PageRequestAnswer, PageRequestId};
// media session
use talaria_core::{MediaSessionAction, VideoAction, VideoFrameSave};
use url::Url;

use crate::clipboard::TabClipboard;
use crate::document_starts::DocumentStarts;
use crate::embedder_controls::EmbedderControls;
use crate::find_in_page;
use crate::frame_ready::FrameReadySignal;
use crate::geolocation::WebViewGeolocation;
use crate::selection;
// media session
use crate::media_session::{
    ActionRoute, agent_key, frame_from_js, frame_script, mute_script, probe_from_js, probe_script,
    route_action, video_action_script,
};
use crate::page_feedback::{DOCUMENT_TITLE_SCRIPT, PageFeedback};
use crate::page_requests::{ClosesOnDrop, EngineRequest, Navigation, ServoPageRequest};
use crate::session_data::{AfterEngineCleanup, HandleThenCleanup};
use crate::{ServoWebViewError, ViewportSize};

pub struct ServoWebView {
    /// Servo's `WebView` holds handles to Servo (its own and its user-content manager's); the
    /// share of the after-engine clean-up beside it is released only after them.
    inner: HandleThenCleanup<servo::WebView, AfterEngineCleanup>,
    frame_ready: FrameReadySignal,
    tab_id: TabId,
    /// Device pixels per logical pixel; pointer positions arrive in logical pixels.
    scale_factor: Cell<f32>,
    // controls
    controls: EmbedderControls,
    // dialogs: closes the delegate's store when the web view goes, which gives every
    // unanswered request the engine's default.
    page_requests: ClosesOnDrop<ServoPageRequest>,
    document_start: Rc<DocumentStarts>,
    // tabs
    page_feedback: Rc<PageFeedback>,
    // clipboard: the user's Cut, Copy and Paste in this tab's page
    clipboard: TabClipboard,
    // geolocation: told when the web view is shown or hidden
    geolocation: Option<Rc<WebViewGeolocation>>,
    // media session, find
    /// Where script results (the media probe, the find script's answers) are reported, as
    /// events of this web view's tab.
    browser_event_sender: Sender<TabEvent>,
    // gestures: the wheel events sent, whose answers the delegate reports
    wheel_ledger: Rc<crate::wheel_ledger::WheelLedger>,
}

/// What a tab's web view shares with its delegate.
pub(crate) struct TabParts {
    pub(crate) frame_ready: FrameReadySignal,
    pub(crate) controls: EmbedderControls,
    pub(crate) page_requests: ClosesOnDrop<ServoPageRequest>,
    pub(crate) document_start: Rc<DocumentStarts>,
    pub(crate) page_feedback: Rc<PageFeedback>,
    pub(crate) clipboard: TabClipboard, // clipboard
    /// The tab's geolocation (also Servo's geolocation delegate); `None` while it is off.
    pub(crate) geolocation: Option<Rc<WebViewGeolocation>>,
    // media session
    pub(crate) browser_event_sender: Sender<TabEvent>,
    // gestures
    pub(crate) wheel_ledger: Rc<crate::wheel_ledger::WheelLedger>,
}

impl ServoWebView {
    pub(crate) fn new(
        inner: HandleThenCleanup<servo::WebView, AfterEngineCleanup>,
        tab_id: TabId,
        scale_factor: f32,
        parts: TabParts,
    ) -> Self {
        let TabParts {
            frame_ready,
            controls,
            page_requests,
            document_start,
            page_feedback,
            clipboard,
            geolocation,
            browser_event_sender,
            wheel_ledger,
        } = parts;
        Self {
            inner,
            frame_ready,
            tab_id,
            scale_factor: Cell::new(scale_factor),
            controls,
            page_requests,
            document_start,
            page_feedback,
            clipboard,
            geolocation,
            browser_event_sender,
            wheel_ledger,
        }
    }

    // media session
    /// What the helper's name is derived from: the current page's origin, or for an opaque
    /// origin this web view and document (see `agent_key`). A script built now can land in the
    /// next document if a navigation commits before Servo runs it; it then installs a second
    /// helper under this key, which the new document never looks up again (its own scripts use
    /// its own key). That helper is inert apart from the one call it was built for, so this is
    /// harmless.
    fn origin(&self) -> String {
        let (serial, generation) = self.document_start.identity();
        agent_key(self.inner.url().as_ref(), serial, generation)
    }

    fn run_script(&self, script: String, what: &'static str) {
        let tab_id = self.tab_id;
        self.inner.evaluate_javascript(script, move |result| {
            if let Err(error) = result {
                log::info!("tab {}: {what} script failed: {error:?}", tab_id.value());
            }
        });
    }

    // dialogs: the navigation's document may start without a `Started` Servo reports.
    // tabs: the tab's user activation is forgotten as the navigation is sent.
    fn arm_document_start(&self, navigation: Navigation) {
        self.document_start
            .navigation_sent(navigation, self.inner.load_status());
    }

    /// Starts a title read that was owed while another was in flight. Cheap when none is owed;
    /// call once per engine pump.
    pub fn refresh_page_feedback(&self) {
        self.page_feedback.refresh_title(|callback| {
            self.inner
                .evaluate_javascript(DOCUMENT_TITLE_SCRIPT, callback);
        });
    }

    // find
    fn evaluate_for_find(
        &self,
        script: String,
        answer: impl FnOnce(
            Result<servo::JSValue, servo::JavaScriptEvaluationError>,
        ) -> Option<BrowserEvent>
        + 'static,
    ) {
        let sender = self.browser_event_sender.clone();
        let tab_id = self.tab_id;
        self.inner.evaluate_javascript(script, move |result| {
            if let Some(event) = answer(result) {
                let _send_result = sender.send(TabEvent::new(tab_id, event));
            }
        });
    }

    pub fn resize(&self, size: ViewportSize) {
        self.inner
            .resize(PhysicalSize::new(size.width(), size.height()));
    }

    pub fn set_scale_factor(&self, scale_factor: f32) {
        self.scale_factor.set(scale_factor);
        self.inner.set_hidpi_scale_factor(Scale::new(scale_factor));
    }

    fn web_view_point(&self, x: f32, y: f32) -> WebViewPoint {
        web_view_point(x, y, self.scale_factor.get())
    }

    pub fn paint_if_available(&self) -> bool {
        if !self.frame_ready.take_ready() {
            return false;
        }

        self.inner.paint();
        true
    }

    /// print: a capture paints by itself.
    pub(crate) fn frame_ready_signal(&self) -> FrameReadySignal {
        self.frame_ready.clone()
    }

    /// Paints the shared rendering context now, whether or not a new frame was announced.
    pub fn paint(&self) {
        self.inner.paint();
    }

    /// Forgets a frame announced before now. A hidden web view is told about every frame of the
    /// shared rendering context, including frames drawn while another tab was shown; after
    /// `show()` only a frame announced later contains this web view.
    pub fn discard_ready_frame(&self) {
        let _was_ready = self.frame_ready.take_ready();
    }

    pub fn show(&self) {
        self.inner.show();
        if let Some(geolocation) = &self.geolocation {
            geolocation.set_visible(true); // geolocation
        }
    }

    pub fn hide(&self) {
        self.inner.hide();
        if let Some(geolocation) = &self.geolocation {
            geolocation.set_visible(false); // geolocation
        }
    }

    // a11y-1
    /// Tells the engine to build this page's accessibility tree (`true`) or to stop (`false`),
    /// and returns the tree id of the web view's own tree while it is on. The window must graft
    /// that tree **before** it passes on any update of this web view, or AccessKit panics:
    /// `ServoRuntime::set_accessibility_sink` delivers the updates, and `mercury_a11y::graft`
    /// holds each until its graft is in. `None` when the engine did not turn it on (the
    /// preference is off). Cheap while off: an inactive document records nothing.
    pub fn set_page_accessible(&self, accessible: bool) -> Option<servo::accesskit::TreeId> {
        self.inner.set_accessibility_active(accessible)
    }

    // print
    /// The engine's web view, for the print lane's capture driver (`full_page.rs`).
    pub(crate) fn engine_web_view(&self) -> &servo::WebView {
        &self.inner
    }

    // print
    /// The web view's size in device pixels and the device pixels per logical pixel, for the
    /// print lane's capture (`full_page.rs`).
    pub fn view_metrics(&self) -> (u32, u32, f32) {
        let size = self.inner.size();
        (
            size.width.max(0.0) as u32,
            size.height.max(0.0) as u32,
            self.scale_factor.get(),
        )
    }
}

impl Drop for ServoWebView {
    fn drop(&mut self) {
        log::info!("closing Servo WebView for tab {}", self.tab_id.value());
        // controls: requests of a closed or replaced web view get the engine's default answer.
        let _hidden = self.controls.drop_all();
    }
}

// The WebView adapter below forwards Stop and hard reload to the engine's page hooks.
impl ServoWebView {
    /// Stops loading this page: a pending load is aborted, a loading document stopped.
    pub fn stop_loading(&self) {
        self.inner.stop_loading();
    }

    /// Asks the page whether it may unload, for `reason`. The id answers with a
    /// `PageMsg::UnloadPermission` event, or as allowed after 30 seconds.
    pub fn permit_unload(&self, reason: servo::UnloadReason) -> u64 {
        self.inner.permit_unload(reason)
    }

    /// Reloads this page from the network, bypassing the cache.
    pub fn reload_bypassing_cache(&self) {
        self.inner.reload_bypassing_cache();
    }

    /// Evaluates a browser-originated script inside this tab's document (boosts,
    /// extension content scripts, bookmarklets, or reader extraction).
    pub fn evaluate_script(&self, script: &str) {
        self.inner.evaluate_javascript(script.to_owned(), |_| {});
    }

    /// Evaluates a script in this tab and delivers the string result (if any).
    pub fn evaluate_script_string(
        &self,
        script: &str,
        on_done: impl FnOnce(Option<String>) + 'static,
    ) {
        self.inner
            .evaluate_javascript(script.to_owned(), move |result| {
                let text = match result {
                    Ok(servo::JSValue::String(s)) => Some(s),
                    _ => None,
                };
                on_done(text);
            });
    }

    /// Navigates to `url` with page scripts allowed or blocked for the site.
    pub fn navigate_with_scripts(
        &mut self,
        url: &str,
        scripts_allowed: bool,
    ) -> Result<(), ServoWebViewError> {
        let url = Url::parse(url)?;
        self.arm_document_start(Navigation::Load); // dialogs
        self.inner
            .load_with_policy(servo::UrlRequest::new(url), scripts_allowed);
        Ok(())
    }
}

impl TalariaWebView for ServoWebView {
    type Error = ServoWebViewError;

    fn navigate(&mut self, url: &str) -> Result<(), Self::Error> {
        let url = Url::parse(url)?;
        self.arm_document_start(Navigation::Load); // dialogs
        self.inner.load(url);
        Ok(())
    }

    fn go_back(&mut self) -> Result<(), Self::Error> {
        self.arm_document_start(Navigation::Traverse); // dialogs
        let _traversal_id = self.inner.go_back(1);
        Ok(())
    }

    fn go_forward(&mut self) -> Result<(), Self::Error> {
        self.arm_document_start(Navigation::Traverse); // dialogs
        let _traversal_id = self.inner.go_forward(1);
        Ok(())
    }

    fn reload(&mut self) -> Result<(), Self::Error> {
        self.arm_document_start(Navigation::Reload); // dialogs
        self.inner.reload();
        Ok(())
    }

    // nav-basics
    fn traverse_history(&mut self, steps: i32) -> Result<(), Self::Error> {
        if steps == 0 {
            return Ok(());
        }
        self.arm_document_start(Navigation::Traverse); // dialogs
        let _traversal_id = if steps < 0 {
            self.inner.go_back(steps.unsigned_abs() as usize)
        } else {
            self.inner.go_forward(steps as usize)
        };
        Ok(())
    }

    fn stop(&mut self) -> Result<(), Self::Error> {
        self.stop_loading();
        Ok(())
    }

    fn reload_bypassing_cache(&mut self) -> Result<(), Self::Error> {
        self.arm_document_start(Navigation::Reload); // dialogs
        ServoWebView::reload_bypassing_cache(self);
        Ok(())
    }

    fn read_menu_selection(&mut self, request_id: u64) -> Result<(), Self::Error> {
        self.evaluate_for_find(find_in_page::begin_script(), move |result| {
            Some(BrowserEvent::MenuSelectionRead {
                request_id,
                text: find_in_page::selection_read(result).map(|selection| selection.text),
            })
        });
        Ok(())
    }

    fn pointer_moved(&mut self, x: f32, y: f32) -> Result<(), Self::Error> {
        let _event_id = self
            .inner
            .notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(
                self.web_view_point(x, y),
            )));

        Ok(())
    }

    fn pointer_button(
        &mut self,
        action: PointerButtonAction,
        button: PointerButton,
        x: f32,
        y: f32,
    ) -> Result<(), Self::Error> {
        let _event_id =
            self.inner
                .notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(
                    servo_mouse_button_action(action),
                    servo_mouse_button(button),
                    self.web_view_point(x, y),
                )));

        Ok(())
    }

    fn scroll(&mut self, delta_x: f32, delta_y: f32, x: f32, y: f32) -> Result<(), Self::Error> {
        let delta = wheel_delta(delta_x, delta_y, self.scale_factor.get());
        let event_id = self
            .inner
            .notify_input_event(InputEvent::Wheel(WheelEvent::new(
                delta,
                self.web_view_point(x, y),
                Modifiers::empty(),
            )));
        // gestures: the answer says whether the page cancelled the scroll
        self.wheel_ledger.sent(event_id);

        Ok(())
    }

    fn set_focus(&mut self, focused: bool) -> Result<(), Self::Error> {
        self.inner.set_focused(focused);
        Ok(())
    }

    fn keyboard_input(&mut self, event: KeyboardInput) -> Result<(), Self::Error> {
        // clipboard: also notes a Cut, Copy or Paste key as the user's command.
        send_keyboard_input(&self.clipboard, &*self.inner, event);
        Ok(())
    }

    fn ime_input(&mut self, event: ImeInput) -> Result<(), Self::Error> {
        let event = match event {
            ImeInput::Composition { state, data } => {
                ServoImeEvent::Composition(ServoCompositionEvent {
                    state: servo_composition_state(state),
                    data,
                })
            }
            ImeInput::Dismissed => ServoImeEvent::Dismissed,
            // txt-1: marked text with its selection and clauses, final text, and text without a
            // composition (the emoji picker, dictation), each with an optional replacement range.
            ImeInput::SetMarkedText {
                text,
                selected,
                clauses,
                replacement,
            } => crate::text_messages::marked_text_event(text, selected, clauses, replacement),
            ImeInput::Commit(text) => ServoImeEvent::Commit(text),
            ImeInput::InsertText { text, replacement } => {
                crate::text_messages::insert_text_event(text, replacement)
            }
        };
        let _event_id = self.inner.notify_input_event(InputEvent::Ime(event));
        Ok(())
    }

    fn set_page_zoom(&mut self, percent: u16) -> Result<(), Self::Error> {
        self.inner.set_page_zoom(page_zoom_factor(percent));
        Ok(())
    }

    fn pinch_zoom(&mut self, delta: f32, x: f32, y: f32) -> Result<(), Self::Error> {
        let scale_factor = self.scale_factor.get();
        self.inner
            .adjust_pinch_zoom(delta, device_point(x, y, scale_factor));
        Ok(())
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> Result<(), Self::Error> {
        self.inner.notify_theme_change(servo_theme(scheme));
        Ok(())
    }

    fn exit_fullscreen(&mut self) -> Result<(), Self::Error> {
        self.inner.exit_fullscreen();
        Ok(())
    }

    fn pointer_left(&mut self) -> Result<(), Self::Error> {
        let _event_id = self.inner.notify_input_event(InputEvent::MouseLeftViewport(
            MouseLeftViewportEvent::default(),
        ));
        Ok(())
    }

    // controls
    fn answer_control(&mut self, id: ControlId, answer: ControlAnswer) -> Result<(), Self::Error> {
        // clipboard: also notes a context-menu Cut, Copy or Paste as the user's command.
        answer_control_in_tab(&self.clipboard, id, answer, |id, answer| {
            self.controls.answer(id, answer);
        });
        Ok(())
    }

    fn fill_input(&mut self, id: ControlId, text: String) -> Result<(), Self::Error> {
        if let Some(control) = self.controls.take_input_method(id) {
            self.inner.fill_input(control.id(), text);
        }
        Ok(())
    }

    // dialogs
    fn answer_page_request(
        &mut self,
        id: PageRequestId,
        answer: PageRequestAnswer,
    ) -> Result<(), Self::Error> {
        // Taken out first, so answering never runs while the store is borrowed.
        let request = self.page_requests.take(id);
        // Staying on a page that asked before it was left: no new document follows.
        if matches!(request, Some(ServoPageRequest::Unload(_)))
            && answer == PageRequestAnswer::Decline
        {
            self.document_start.navigation_cancelled();
        }
        match request {
            Some(request) => request.respond(answer),
            None => log::debug!(
                "tab {}: page request {} is gone",
                self.tab_id.value(),
                id.value()
            ),
        }
        Ok(())
    }

    // menus
    fn clipboard(&mut self, command: ClipboardCommand) -> Result<(), Self::Error> {
        // clipboard: the Edit menu's command is the user's, and is noted before Servo performs it.
        send_clipboard_command(&self.clipboard, &*self.inner, command);
        Ok(())
    }

    // media session
    fn set_audio_muted(&mut self, muted: bool) -> Result<(), Self::Error> {
        self.run_script(mute_script(muted, &self.origin()), "mute");
        Ok(())
    }

    fn media_session_action(
        &mut self,
        action: MediaSessionAction,
        through_engine: bool,
    ) -> Result<(), Self::Error> {
        match route_action(action, through_engine, &self.origin()) {
            ActionRoute::Engine(action) => self.inner.notify_media_session_action_event(action),
            ActionRoute::Script(script) => self.run_script(script, "media key"),
            ActionRoute::Drop => log::info!(
                "tab {}: {action:?} dropped: Servo's media session may be another tab's",
                self.tab_id.value()
            ),
        }
        Ok(())
    }

    fn probe_media(&mut self) -> Result<(), Self::Error> {
        let tab_id = self.tab_id;
        let sender = self.browser_event_sender.clone();
        self.inner
            .evaluate_javascript(probe_script(&self.origin()), move |result| match result {
                Ok(value) => {
                    if let Some(probe) = probe_from_js(&value) {
                        let _send_result =
                            sender.send(TabEvent::new(tab_id, BrowserEvent::MediaProbed { probe }));
                    }
                }
                Err(error) => {
                    log::debug!("tab {}: media probe failed: {error:?}", tab_id.value());
                }
            });
        Ok(())
    }

    fn video_action(&mut self, action: VideoAction) -> Result<(), Self::Error> {
        self.run_script(video_action_script(action, &self.origin()), "video action");
        Ok(())
    }

    fn save_video_frame(&mut self, path: std::path::PathBuf) -> Result<(), Self::Error> {
        let tab_id = self.tab_id;
        let sender = self.browser_event_sender.clone();
        self.inner
            .evaluate_javascript(frame_script(&self.origin()), move |result| {
                let save = match result {
                    Ok(value) => match frame_from_js(&value) {
                        Ok(url) => match talaria_core::png_from_data_url(&url) {
                            Some(bytes) => match std::fs::write(&path, bytes) {
                                Ok(()) => VideoFrameSave::Saved {
                                    path: path.display().to_string(),
                                },
                                Err(error) => VideoFrameSave::Failed {
                                    problem: format!("the file could not be written: {error}"),
                                },
                            },
                            None => VideoFrameSave::Failed {
                                problem: "the frame was not a PNG image".to_owned(),
                            },
                        },
                        Err(problem) => VideoFrameSave::Failed {
                            problem: problem.to_owned(),
                        },
                    },
                    Err(error) => {
                        log::debug!(
                            "tab {}: video frame script failed: {error:?}",
                            tab_id.value()
                        );
                        VideoFrameSave::Failed {
                            problem: "the page did not answer".to_owned(),
                        }
                    }
                };
                log::info!("tab {}: video frame save: {save:?}", tab_id.value());
                let _send_result = sender.send(TabEvent::new(
                    tab_id,
                    BrowserEvent::VideoFrameSaved { save },
                ));
            });
        Ok(())
    }

    // find
    fn begin_find(&mut self, request_id: u64) -> Result<(), Self::Error> {
        self.evaluate_for_find(find_in_page::begin_script(), move |result| {
            Some(BrowserEvent::FindSelectionRead {
                request_id,
                selection: find_in_page::selection_read(result),
            })
        });
        Ok(())
    }

    fn find(&mut self, request: FindRequest) -> Result<(), Self::Error> {
        let request_id = request.id;
        self.evaluate_for_find(find_in_page::find_script(&request), move |result| {
            Some(BrowserEvent::FindResult {
                request_id,
                outcome: find_in_page::find_outcome(result),
            })
        });
        Ok(())
    }

    fn end_find(&mut self, request: EndFindRequest) -> Result<(), Self::Error> {
        self.evaluate_for_find(find_in_page::end_script(&request), |_result| None);
        Ok(())
    }

    // macos-1: Look Up's selection read; nothing of the page's text is logged.
    fn read_selection(&mut self, request_id: u64) -> Result<(), Self::Error> {
        self.evaluate_for_find(selection::script(), move |result| {
            Some(BrowserEvent::SelectionRead {
                request_id,
                text: selection::selection_read(result),
            })
        });
        Ok(())
    }

    fn read_find_link(&mut self, request_id: u64) -> Result<(), Self::Error> {
        self.evaluate_for_find(find_in_page::link_script(), move |result| {
            Some(BrowserEvent::FindLinkRead {
                request_id,
                link: find_in_page::link_read(result),
            })
        });
        Ok(())
    }

    // passwords: Servo evaluates scripts in the top-level document only, which is the only
    // document the script fills; it checks the origin and the focused field itself.
    fn fill_login(&mut self, fill: talaria_core::LoginFill) -> Result<(), Self::Error> {
        let tab_id = self.tab_id.value();
        let origin = fill.origin().to_owned();
        self.inner
            .evaluate_javascript(fill.script(), move |result| match result {
                Ok(servo::JSValue::String(outcome)) => {
                    log::info!("tab {tab_id}: login fill on {origin}: {outcome}");
                }
                Ok(_) => log::warn!("tab {tab_id}: login fill on {origin}: no status"),
                // Never the error's details: a page's exception message can quote the values.
                Err(error) => log::warn!(
                    "tab {tab_id}: login fill on {origin} failed: {}",
                    match error {
                        servo::JavaScriptEvaluationError::DocumentNotFound => "no document",
                        servo::JavaScriptEvaluationError::CompilationFailure => "compilation",
                        servo::JavaScriptEvaluationError::EvaluationFailure(_) => "exception",
                        servo::JavaScriptEvaluationError::WebViewNotReady => "not ready",
                        _ => "engine error",
                    }
                ),
            });
        Ok(())
    }
}

// clipboard
// What the user's Cut, Copy and Paste do in a tab, apart from the engine and the controls the
// tab owns, so that the tests drive the same code the tab runs: Servo performs each of them as a
// request that reads or writes the clipboard (`crate::clipboard`), and the tab's clipboard
// answers it only if it was told the command was the user's first. A command that is not noted
// pastes empty text.

/// Where a tab's input events go: its Servo web view, or a recorder in the tests.
trait InputEventSink {
    fn send(&self, event: InputEvent);
}

impl InputEventSink for servo::WebView {
    fn send(&self, event: InputEvent) {
        let _event_id = self.notify_input_event(event);
    }
}

/// Sends a key press to the page, noting it first when it is the user's Cut, Copy or Paste key.
fn send_keyboard_input(clipboard: &TabClipboard, sink: &impl InputEventSink, event: KeyboardInput) {
    clipboard.key_pressed(&event);
    let keyboard_event = ServoKeyboardEvent::new_without_event(
        servo_key_state(event.state),
        event
            .key
            .parse()
            .unwrap_or(Key::Named(NamedKey::Unidentified)),
        event.code.parse().unwrap_or(Code::Unidentified),
        servo_key_location(event.location),
        servo_modifiers(event.modifiers),
        event.repeat,
        event.is_composing,
    );
    sink.send(InputEvent::Keyboard(keyboard_event));
}

/// Has the page perform the Edit menu's Cut, Copy or Paste, noting it first.
fn send_clipboard_command(
    clipboard: &TabClipboard,
    sink: &impl InputEventSink,
    command: ClipboardCommand,
) {
    clipboard.user_command(command);
    sink.send(InputEvent::EditingAction(servo_clipboard_action(command)));
}

/// Hands the user's answer to a control to `deliver`, noting it first when it is a context-menu
/// Cut, Copy or Paste (or the copying of a link or image address).
fn answer_control_in_tab(
    clipboard: &TabClipboard,
    id: ControlId,
    answer: ControlAnswer,
    deliver: impl FnOnce(ControlId, ControlAnswer),
) {
    if let ControlAnswer::ContextMenu(action) = &answer {
        clipboard.context_menu_chosen(*action);
    }
    deliver(id, answer);
}

/// The same editing Servo performs for Cmd/Ctrl+X, C and V in the page.
fn servo_clipboard_action(command: ClipboardCommand) -> ClipboardAction {
    match command {
        ClipboardCommand::Cut => ClipboardAction::Cut,
        ClipboardCommand::Copy => ClipboardAction::Copy,
        ClipboardCommand::Paste => ClipboardAction::Paste,
    }
}

fn servo_theme(scheme: ColorScheme) -> Theme {
    match scheme {
        ColorScheme::Light => Theme::Light,
        ColorScheme::Dark => Theme::Dark,
    }
}

fn page_zoom_factor(percent: u16) -> f32 {
    f32::from(percent) / 100.0
}

fn servo_key_state(state: KeyState) -> ServoKeyState {
    match state {
        KeyState::Down => ServoKeyState::Down,
        KeyState::Up => ServoKeyState::Up,
    }
}

fn servo_key_location(location: KeyLocation) -> Location {
    match location {
        KeyLocation::Standard => Location::Standard,
        KeyLocation::Left => Location::Left,
        KeyLocation::Right => Location::Right,
        KeyLocation::Numpad => Location::Numpad,
    }
}

fn servo_modifiers(modifiers: talaria_core::KeyboardModifiers) -> Modifiers {
    let mut servo_modifiers = Modifiers::empty();

    if modifiers.alt {
        servo_modifiers.insert(Modifiers::ALT);
    }
    if modifiers.control {
        servo_modifiers.insert(Modifiers::CONTROL);
    }
    if modifiers.meta {
        servo_modifiers.insert(Modifiers::META);
    }
    if modifiers.shift {
        servo_modifiers.insert(Modifiers::SHIFT);
    }

    servo_modifiers
}

fn servo_composition_state(state: CompositionState) -> ServoCompositionState {
    match state {
        CompositionState::Start => ServoCompositionState::Start,
        CompositionState::Update => ServoCompositionState::Update,
        CompositionState::End => ServoCompositionState::End,
    }
}

/// Converts a logical-pixel position to device pixels. Servo multiplies `Page` points by a
/// scale that includes page and pinch zoom, so `Device` points are the ones that stay under
/// the pointer once a page is zoomed.
fn device_point(x: f32, y: f32, scale_factor: f32) -> DevicePoint {
    Point2D::new(x * scale_factor, y * scale_factor)
}

/// Slint reports wheel deltas in logical pixels (trackpad pixel deltas are converted to
/// logical, mouse-wheel lines become 60 logical pixels each); Servo scrolls by the delta as
/// device pixels.
fn wheel_delta(delta_x: f32, delta_y: f32, scale_factor: f32) -> WheelDelta {
    WheelDelta {
        x: f64::from(delta_x * scale_factor),
        y: f64::from(delta_y * scale_factor),
        z: 0.0,
        mode: WheelMode::DeltaPixel,
    }
}

fn web_view_point(x: f32, y: f32, scale_factor: f32) -> WebViewPoint {
    WebViewPoint::Device(device_point(x, y, scale_factor))
}

fn servo_mouse_button_action(action: PointerButtonAction) -> ServoMouseButtonAction {
    match action {
        PointerButtonAction::Down => ServoMouseButtonAction::Down,
        PointerButtonAction::Up => ServoMouseButtonAction::Up,
    }
}

fn servo_mouse_button(button: PointerButton) -> servo::MouseButton {
    match button {
        PointerButton::Left => servo::MouseButton::Primary,
        PointerButton::Middle => servo::MouseButton::Auxiliary,
        PointerButton::Right => servo::MouseButton::Secondary,
        PointerButton::Other => servo::MouseButton::Other(5),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_commands_become_servo_editing_actions() {
        assert_eq!(
            servo_clipboard_action(ClipboardCommand::Cut),
            ClipboardAction::Cut
        );
        assert_eq!(
            servo_clipboard_action(ClipboardCommand::Copy),
            ClipboardAction::Copy
        );
        assert_eq!(
            servo_clipboard_action(ClipboardCommand::Paste),
            ClipboardAction::Paste
        );
    }

    #[test]
    fn logical_coordinates_become_device_coordinates() {
        assert_eq!(
            web_view_point(12.5, 24.0, 2.0),
            WebViewPoint::Device(Point2D::new(25.0, 48.0))
        );
    }

    #[test]
    fn logical_wheel_deltas_become_device_pixel_deltas() {
        assert_eq!(
            wheel_delta(-2.0, 18.0, 2.0),
            WheelDelta {
                x: -4.0,
                y: 36.0,
                z: 0.0,
                mode: WheelMode::DeltaPixel,
            }
        );
    }

    #[test]
    fn zoom_percentages_become_servo_zoom_factors() {
        assert_eq!(page_zoom_factor(100), 1.0);
        assert_eq!(page_zoom_factor(30), 0.3);
        assert_eq!(page_zoom_factor(500), 5.0);
    }

    #[test]
    fn colour_schemes_map_to_servo_themes() {
        assert_eq!(servo_theme(ColorScheme::Light), Theme::Light);
        assert_eq!(servo_theme(ColorScheme::Dark), Theme::Dark);
    }

    #[test]
    fn pointer_button_actions_map_to_servo_actions() {
        assert_eq!(
            servo_mouse_button_action(PointerButtonAction::Down),
            ServoMouseButtonAction::Down
        );
        assert_eq!(
            servo_mouse_button_action(PointerButtonAction::Up),
            ServoMouseButtonAction::Up
        );
    }

    #[test]
    fn pointer_buttons_map_to_servo_buttons() {
        assert_eq!(
            servo_mouse_button(PointerButton::Left),
            servo::MouseButton::Primary
        );
        assert_eq!(
            servo_mouse_button(PointerButton::Middle),
            servo::MouseButton::Auxiliary
        );
        assert_eq!(
            servo_mouse_button(PointerButton::Right),
            servo::MouseButton::Secondary
        );
        assert_eq!(
            servo_mouse_button(PointerButton::Other),
            servo::MouseButton::Other(5)
        );
    }

    #[test]
    fn keyboard_state_location_and_modifiers_map_to_servo() {
        assert_eq!(servo_key_state(KeyState::Down), ServoKeyState::Down);
        assert_eq!(servo_key_state(KeyState::Up), ServoKeyState::Up);
        assert_eq!(servo_key_location(KeyLocation::Numpad), Location::Numpad);

        let modifiers = servo_modifiers(talaria_core::KeyboardModifiers {
            alt: true,
            control: true,
            meta: false,
            shift: true,
        });

        assert!(modifiers.contains(Modifiers::ALT));
        assert!(modifiers.contains(Modifiers::CONTROL));
        assert!(modifiers.contains(Modifiers::SHIFT));
        assert!(!modifiers.contains(Modifiers::META));
    }

    #[test]
    fn composition_states_map_to_servo() {
        assert_eq!(
            servo_composition_state(CompositionState::Start),
            ServoCompositionState::Start
        );
        assert_eq!(
            servo_composition_state(CompositionState::Update),
            ServoCompositionState::Update
        );
        assert_eq!(
            servo_composition_state(CompositionState::End),
            ServoCompositionState::End
        );
    }
    // clipboard: the user's Cut, Copy and Paste in a tab. `send_keyboard_input`,
    // `send_clipboard_command` and `answer_control_in_tab` are what `ServoWebView::keyboard_input`,
    // `::clipboard` and `::answer_control` run, with the engine's side replaced by a recorder and
    // the tab's clipboard built the way the runtime builds it. Without the noting they do, every
    // Paste of the user's would insert empty text.

    use crate::clipboard::test_support::{key_press, page_read, runtime_tab};
    use talaria_core::ContextMenuAction;

    #[derive(Default)]
    struct RecordedEvents(std::cell::RefCell<Vec<InputEvent>>);

    impl InputEventSink for RecordedEvents {
        fn send(&self, event: InputEvent) {
            self.0.borrow_mut().push(event);
        }
    }

    impl RecordedEvents {
        fn editing_actions(&self) -> Vec<ClipboardAction> {
            self.0
                .borrow()
                .iter()
                .filter_map(|event| match event {
                    InputEvent::EditingAction(action) => Some(*action),
                    _other => None,
                })
                .collect()
        }
    }

    #[test]
    fn the_paste_key_reaches_the_page_and_its_read_gets_the_clipboard() {
        let (clipboard, _pasteboard, uses) = runtime_tab("pasted text", false);
        let events = RecordedEvents::default();
        let input = key_press("v", true);

        send_keyboard_input(&clipboard, &events, input.clone());

        // The key goes to Servo as it came...
        let events = events.0.borrow();
        let [InputEvent::Keyboard(forwarded)] = events.as_slice() else {
            panic!("expected one keyboard event, got {events:?}");
        };
        assert_eq!(forwarded.event.state, ServoKeyState::Down);
        assert_eq!(forwarded.event.key, Key::Character("v".to_owned()));
        assert_eq!(forwarded.event.modifiers, servo_modifiers(input.modifiers));
        // ...and Servo's read for the Paste it performs is answered, once, without asking.
        assert_eq!(page_read(&clipboard).as_deref(), Some("pasted text"));
        assert!(uses.borrow().is_empty());
        // A second read is no longer a user Paste; with the async clipboard gate enabled it checks
        // user activation and refuses when none is present.
        assert_eq!(page_read(&clipboard), None);
        assert_eq!(*uses.borrow(), vec![crate::clipboard::ActivationUse::Take]);
    }

    #[test]
    fn typing_reaches_the_page_without_a_clipboard_grant() {
        let (clipboard, pasteboard, _uses) = runtime_tab("kept", false);
        let events = RecordedEvents::default();

        for input in [
            key_press("v", false),
            key_press("c", false),
            key_press("x", false),
            key_press("a", true),
        ] {
            send_keyboard_input(&clipboard, &events, input);
        }

        assert_eq!(events.0.borrow().len(), 4);
        assert_eq!(page_read(&clipboard), None);
        assert!(!clipboard.write_text("typed"));
        assert_eq!(pasteboard.text().as_deref(), Some("kept"));
    }

    #[test]
    fn the_copy_and_cut_keys_reach_the_page_and_its_write_reaches_the_clipboard() {
        for letter in ["c", "x"] {
            let (clipboard, pasteboard, _uses) = runtime_tab("old", false);
            let events = RecordedEvents::default();

            send_keyboard_input(&clipboard, &events, key_press(letter, true));

            assert_eq!(events.0.borrow().len(), 1, "{letter}");
            assert!(clipboard.write_text("the selection"), "{letter}");
            assert_eq!(pasteboard.text().as_deref(), Some("the selection"));
        }
    }

    #[test]
    fn the_edit_menus_paste_reaches_the_page_and_its_read_gets_the_clipboard() {
        let (clipboard, _pasteboard, uses) = runtime_tab("pasted text", false);
        let events = RecordedEvents::default();

        send_clipboard_command(&clipboard, &events, ClipboardCommand::Paste);

        assert_eq!(events.editing_actions(), vec![ClipboardAction::Paste]);
        assert_eq!(page_read(&clipboard).as_deref(), Some("pasted text"));
        assert!(uses.borrow().is_empty());
        assert_eq!(page_read(&clipboard), None);
        assert_eq!(*uses.borrow(), vec![crate::clipboard::ActivationUse::Take]);
    }

    #[test]
    fn the_edit_menus_copy_and_cut_reach_the_page_and_their_write_reaches_the_clipboard() {
        for (command, action) in [
            (ClipboardCommand::Copy, ClipboardAction::Copy),
            (ClipboardCommand::Cut, ClipboardAction::Cut),
        ] {
            let (clipboard, pasteboard, _uses) = runtime_tab("old", false);
            let events = RecordedEvents::default();

            send_clipboard_command(&clipboard, &events, command);

            assert_eq!(events.editing_actions(), vec![action]);
            assert!(clipboard.write_text("the selection"), "{command:?}");
            assert_eq!(pasteboard.text().as_deref(), Some("the selection"));
            assert_eq!(page_read(&clipboard), None, "{command:?}");
        }
    }

    #[test]
    fn the_context_menus_paste_is_delivered_and_its_read_gets_the_clipboard() {
        let (clipboard, _pasteboard, _uses) = runtime_tab("pasted text", false);
        let mut delivered = Vec::new();

        answer_control_in_tab(
            &clipboard,
            ControlId::new(4),
            ControlAnswer::ContextMenu(ContextMenuAction::Paste),
            |id, answer| delivered.push((id, answer)),
        );

        assert_eq!(
            delivered,
            vec![(
                ControlId::new(4),
                ControlAnswer::ContextMenu(ContextMenuAction::Paste)
            )]
        );
        assert_eq!(page_read(&clipboard).as_deref(), Some("pasted text"));
        assert_eq!(page_read(&clipboard), None);
    }

    #[test]
    fn the_context_menus_copies_are_delivered_and_their_write_reaches_the_clipboard() {
        for action in [
            ContextMenuAction::Copy,
            ContextMenuAction::Cut,
            ContextMenuAction::CopyLink,
            ContextMenuAction::CopyImageLink,
        ] {
            let (clipboard, pasteboard, _uses) = runtime_tab("old", false);
            let mut delivered = 0;

            answer_control_in_tab(
                &clipboard,
                ControlId::new(1),
                ControlAnswer::ContextMenu(action),
                |_id, _answer| delivered += 1,
            );

            assert_eq!(delivered, 1, "{action:?}");
            assert!(clipboard.write_text("https://example.test/"), "{action:?}");
            assert_eq!(
                pasteboard.text().as_deref(),
                Some("https://example.test/"),
                "{action:?}"
            );
        }
    }

    #[test]
    fn other_answers_are_delivered_and_are_no_clipboard_command() {
        let (clipboard, pasteboard, _uses) = runtime_tab("kept", false);
        let mut delivered = 0;

        for answer in [
            ControlAnswer::ContextMenu(ContextMenuAction::Reload),
            ControlAnswer::ContextMenu(ContextMenuAction::SelectAll),
            ControlAnswer::Select(vec![0]),
            ControlAnswer::Dismiss,
        ] {
            answer_control_in_tab(&clipboard, ControlId::new(2), answer, |_id, _answer| {
                delivered += 1;
            });
        }

        assert_eq!(delivered, 4);
        assert_eq!(page_read(&clipboard), None);
        assert!(!clipboard.write_text("page"));
        assert_eq!(pasteboard.text().as_deref(), Some("kept"));
    }
}
