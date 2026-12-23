// SPDX-License-Identifier: MPL-2.0
use std::path::PathBuf;

use crate::browser::{BrowserCommand, PointerButton, PointerButtonAction};
use crate::{ClipboardCommand, ColorScheme, ControlAnswer, ControlId, ImeInput, KeyboardInput};
use crate::{EndFindRequest, FindRequest, PageRequestAnswer, PageRequestId};
// media session
use crate::{MediaSessionAction, VideoAction};
// passwords
use crate::LoginFill;

pub trait WebView {
    type Error;

    fn navigate(&mut self, url: &str) -> Result<(), Self::Error>;
    fn go_back(&mut self) -> Result<(), Self::Error>;
    fn go_forward(&mut self) -> Result<(), Self::Error>;
    fn reload(&mut self) -> Result<(), Self::Error>;
    fn pointer_moved(&mut self, x: f32, y: f32) -> Result<(), Self::Error>;
    fn pointer_button(
        &mut self,
        action: PointerButtonAction,
        button: PointerButton,
        x: f32,
        y: f32,
    ) -> Result<(), Self::Error>;
    fn scroll(&mut self, delta_x: f32, delta_y: f32, x: f32, y: f32) -> Result<(), Self::Error>;
    fn set_focus(&mut self, focused: bool) -> Result<(), Self::Error>;
    fn keyboard_input(&mut self, event: KeyboardInput) -> Result<(), Self::Error>;
    fn ime_input(&mut self, event: ImeInput) -> Result<(), Self::Error>;
    fn set_page_zoom(&mut self, percent: u16) -> Result<(), Self::Error>;
    fn pinch_zoom(&mut self, delta: f32, x: f32, y: f32) -> Result<(), Self::Error>;
    fn set_color_scheme(&mut self, scheme: ColorScheme) -> Result<(), Self::Error>;
    fn exit_fullscreen(&mut self) -> Result<(), Self::Error>;
    fn pointer_left(&mut self) -> Result<(), Self::Error>;
    // controls
    fn answer_control(&mut self, id: ControlId, answer: ControlAnswer) -> Result<(), Self::Error>;
    // txt-2: fills the pending text input `id` with `text` and closes it.
    fn fill_input(&mut self, id: ControlId, text: String) -> Result<(), Self::Error>;
    // dialogs
    fn answer_page_request(
        &mut self,
        id: PageRequestId,
        answer: PageRequestAnswer,
    ) -> Result<(), Self::Error>;
    // menus
    fn clipboard(&mut self, command: ClipboardCommand) -> Result<(), Self::Error>;
    // media session
    fn set_audio_muted(&mut self, muted: bool) -> Result<(), Self::Error>;
    fn media_session_action(
        &mut self,
        action: MediaSessionAction,
        through_engine: bool,
    ) -> Result<(), Self::Error>;
    fn probe_media(&mut self) -> Result<(), Self::Error>;
    /// Runs an action on the page's video from script.
    fn video_action(&mut self, action: VideoAction) -> Result<(), Self::Error>;
    /// Captures the page's current video frame and writes it as a PNG to `path`; the outcome
    /// arrives as `BrowserEvent::VideoFrameSaved`.
    fn save_video_frame(&mut self, path: PathBuf) -> Result<(), Self::Error>;
    // find
    /// Reads the page's selection; the answer arrives as `BrowserEvent::FindSelectionRead`.
    fn begin_find(&mut self, request_id: u64) -> Result<(), Self::Error>;
    /// Searches the page; the answer arrives as `BrowserEvent::FindResult`.
    fn find(&mut self, request: FindRequest) -> Result<(), Self::Error>;
    fn end_find(&mut self, request: EndFindRequest) -> Result<(), Self::Error>;
    /// Reads the link around the current match; the answer arrives as
    /// `BrowserEvent::FindLinkRead`.
    fn read_find_link(&mut self, request_id: u64) -> Result<(), Self::Error>;
    // passwords
    fn fill_login(&mut self, fill: LoginFill) -> Result<(), Self::Error>;
    // nav-basics
    fn traverse_history(&mut self, steps: i32) -> Result<(), Self::Error>;
    fn stop(&mut self) -> Result<(), Self::Error>;
    fn reload_bypassing_cache(&mut self) -> Result<(), Self::Error>;
    fn read_menu_selection(&mut self, request_id: u64) -> Result<(), Self::Error>;
    // macos-1
    /// Reads the page's selection; the answer arrives as `BrowserEvent::SelectionRead`.
    fn read_selection(&mut self, request_id: u64) -> Result<(), Self::Error>;
}

pub fn dispatch_command<W>(web_view: &mut W, command: BrowserCommand) -> Result<(), W::Error>
where
    W: WebView,
{
    match command {
        BrowserCommand::Navigate { url } => web_view.navigate(url.as_str()),
        BrowserCommand::GoBack => web_view.go_back(),
        BrowserCommand::GoForward => web_view.go_forward(),
        BrowserCommand::Reload => web_view.reload(),
        BrowserCommand::PointerMoved { x, y } => web_view.pointer_moved(x, y),
        BrowserCommand::PointerButton {
            action,
            button,
            x,
            y,
        } => web_view.pointer_button(action, button, x, y),
        BrowserCommand::Scrolled {
            delta_x,
            delta_y,
            x,
            y,
        } => web_view.scroll(delta_x, delta_y, x, y),
        BrowserCommand::FocusChanged { focused } => web_view.set_focus(focused),
        BrowserCommand::KeyboardInput(event) => web_view.keyboard_input(event),
        BrowserCommand::ImeInput(event) => web_view.ime_input(event),
        BrowserCommand::SetPageZoom { percent } => web_view.set_page_zoom(percent),
        BrowserCommand::PinchZoom { delta, x, y } => web_view.pinch_zoom(delta, x, y),
        BrowserCommand::SetColorScheme(scheme) => web_view.set_color_scheme(scheme),
        BrowserCommand::ExitFullscreen => web_view.exit_fullscreen(),
        BrowserCommand::PointerLeft => web_view.pointer_left(),
        BrowserCommand::AnswerControl { id, answer } => web_view.answer_control(id, answer),
        BrowserCommand::AnswerPageRequest { id, answer } => {
            web_view.answer_page_request(id, answer)
        }
        BrowserCommand::Clipboard(command) => web_view.clipboard(command),
        // media session
        BrowserCommand::SetAudioMuted { muted } => web_view.set_audio_muted(muted),
        BrowserCommand::MediaSessionAction {
            action,
            through_engine,
        } => web_view.media_session_action(action, through_engine),
        BrowserCommand::ProbeMedia => web_view.probe_media(),
        BrowserCommand::VideoAction { action } => web_view.video_action(action),
        BrowserCommand::SaveVideoFrame { path } => web_view.save_video_frame(path),
        // find
        BrowserCommand::BeginFind { request_id } => web_view.begin_find(request_id),
        BrowserCommand::Find(request) => web_view.find(request),
        BrowserCommand::EndFind(request) => web_view.end_find(request),
        BrowserCommand::ReadFindLink { request_id } => web_view.read_find_link(request_id),
        // passwords
        BrowserCommand::FillLogin(fill) => web_view.fill_login(fill),
        // nav-basics
        BrowserCommand::TraverseHistory { steps } => web_view.traverse_history(steps),
        BrowserCommand::Stop => web_view.stop(),
        BrowserCommand::ReloadBypassingCache => web_view.reload_bypassing_cache(),
        BrowserCommand::ReadMenuSelection { request_id } => {
            web_view.read_menu_selection(request_id)
        }
        BrowserCommand::ReadSelection { request_id } => web_view.read_selection(request_id),
    }
}
