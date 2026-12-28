// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The clipboard pages reach through Servo (clipboard lane).
//!
//! Every web view gets Mercury's `ClipboardDelegate` (the tab's `BrowserDelegate`), so Servo's
//! default one, which reads and writes the system clipboard for any page, is never used. User
//! Cut, Copy and Paste (`ClipboardSource::UserAction`, `ClipboardSource::ContextMenu`) go through
//! the tab's `ClipboardGate` user-action window and never raise an async permission prompt.
//! Script requests (`ClipboardSource::AsyncApi`, `ClipboardSource::ExecCommand`) check
//! `talaria_core::async_write_access` / `async_read_access` against the engine's
//! `ClipboardOrigin` and the browser's activation tracker; script reads also check the
//! sensitive-pasteboard guard (refusing immediately while a copied password is active) before
//! asking `PagePermission::ClipboardRead`.
//!
//! The clipboard itself is the `Pasteboard` the browser installs with `ServoRuntime::set_pasteboard`,
//! a `MemoryPasteboard` until then. The tab must still be told about every user Cut, Copy and Paste
//! before Servo performs it (`TabClipboard::key_pressed`, `context_menu_chosen` and
//! `user_command`, called from `web_view.rs`).

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use servo::{
    ClipboardItem, ClipboardOrigin, ClipboardReadRequest as ServoClipboardReadRequest,
    ClipboardRefusal, ClipboardSource, StringRequest,
};
use talaria_core::{
    AsyncAccess, ClipboardCommand, ClipboardGate, ClipboardReadDecision, ClipboardRequestOrigin,
    ContextMenuAction, KeyboardInput, MemoryPasteboard, Pasteboard, PasteboardImage,
    PasteboardItem, RefusalReason, TabId, async_read_access, async_write_access,
    clipboard_shortcut, context_menu_clipboard_command,
};

use crate::page_request_clock;

/// Whether Cut, Copy and Paste are the Command key's (macOS) or the Control key's; Servo maps the
/// same keys the same way.
pub(crate) const COMMAND_KEY_IS_META: bool = cfg!(target_os = "macos");

/// What a user activation check is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationUse {
    /// A write: the tab's activation is looked at and kept.
    Peek,
    /// A read that will ask the user: the tab's activation is used up.
    Take,
}

/// Whether a tab has a recent user activation; see `ServoRuntime::set_user_activation_check`.
pub type UserActivationCheck = Rc<dyn Fn(TabId, ActivationUse) -> bool>;

/// Tells whether a sensitive secret (such as a password copied from the password manager) is
/// currently active on the clipboard. While `true`, script clipboard reads (`AsyncApi`) are
/// refused immediately without leaking the copied secret; user Paste (`UserAction`) is unaffected.
/// Comparable by pointer identity so [`crate::RuntimeOptions`] stays `PartialEq + Eq`.
#[derive(Clone)]
pub struct SensitivePasteboardGuard(pub Arc<AtomicBool>);

impl SensitivePasteboardGuard {
    pub fn new(active: Arc<AtomicBool>) -> Self {
        Self(active)
    }

    pub fn is_active(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl fmt::Debug for SensitivePasteboardGuard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("SensitivePasteboardGuard")
            .field(&self.is_active())
            .finish()
    }
}

impl PartialEq for SensitivePasteboardGuard {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SensitivePasteboardGuard {}

/// The clipboard, activation check and sensitive-pasteboard guard, shared by every tab of a runtime.
pub(crate) struct ClipboardAccess {
    pasteboard: RefCell<Rc<dyn Pasteboard>>,
    user_activation: RefCell<Option<UserActivationCheck>>,
    sensitive_pasteboard_active: RefCell<Option<Arc<AtomicBool>>>,
}

impl Default for ClipboardAccess {
    fn default() -> Self {
        Self::with_sensitive_guard(None)
    }
}

impl ClipboardAccess {
    pub(crate) fn with_sensitive_guard(guard: Option<SensitivePasteboardGuard>) -> Self {
        Self {
            pasteboard: RefCell::new(Rc::new(MemoryPasteboard::default())),
            user_activation: RefCell::default(),
            sensitive_pasteboard_active: RefCell::new(guard.map(|guard| guard.0)),
        }
    }

    pub(crate) fn set_pasteboard(&self, pasteboard: Rc<dyn Pasteboard>) {
        self.pasteboard.replace(pasteboard);
    }

    pub(crate) fn set_user_activation_check(&self, check: UserActivationCheck) {
        self.user_activation.replace(Some(check));
    }

    pub(crate) fn set_sensitive_pasteboard_active(&self, active: Arc<AtomicBool>) {
        self.sensitive_pasteboard_active.replace(Some(active));
    }

    fn pasteboard(&self) -> Rc<dyn Pasteboard> {
        Rc::clone(&self.pasteboard.borrow())
    }

    /// Without a check installed no tab has an activation.
    fn has_user_activation(&self, tab_id: TabId, activation_use: ActivationUse) -> bool {
        let check = self.user_activation.borrow().clone();
        check.is_some_and(|check| check(tab_id, activation_use))
    }

    fn is_sensitive_pasteboard_active(&self) -> bool {
        self.sensitive_pasteboard_active
            .borrow()
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }
}

fn request_origin(origin: &ClipboardOrigin) -> ClipboardRequestOrigin {
    ClipboardRequestOrigin {
        same_origin_with_top: origin.same_origin_with_top,
        is_top_level: origin.is_top_level,
        had_transient_activation: origin.had_transient_activation,
    }
}

fn clipboard_refusal(reason: RefusalReason) -> ClipboardRefusal {
    match reason {
        RefusalReason::CrossOrigin => ClipboardRefusal::CrossOrigin,
        RefusalReason::NoActivation => ClipboardRefusal::NoActivation,
        RefusalReason::ReadsOff => ClipboardRefusal::NotAllowed,
    }
}

/// One tab's clipboard; shared by its delegate (the page's requests) and its `ServoWebView`
/// (the user's commands).
#[derive(Clone)]
pub(crate) struct TabClipboard {
    tab_id: TabId,
    gate: Rc<RefCell<ClipboardGate>>,
    access: Rc<ClipboardAccess>,
}

/// What became of a page's legacy text-only read (`ClipboardDelegate::get_text`).
pub(crate) enum ClipboardRead<R: StringAnswer = StringRequest> {
    /// The clipboard's text, for the page now.
    Text(String),
    /// The user must be asked first.
    AskPermission(ClipboardReadRequest<R>),
    Refused,
}

/// What became of a rich clipboard read (`ClipboardDelegate::get_items`).
pub(crate) enum ClipboardItemsRead<R: ItemsAnswer = ServoClipboardReadRequest> {
    /// Answered at once (a user Paste); carries the number of items returned.
    Items(usize),
    /// A same-origin script asked after a user activation: ask the user first.
    AskPermission(ClipboardItemsReadRequest<R>),
    /// Refused at once.
    Refused(ClipboardRefusal),
}

impl TabClipboard {
    pub(crate) fn new(tab_id: TabId, access: Rc<ClipboardAccess>) -> Self {
        Self::with_gate(tab_id, access, ClipboardGate::default())
    }

    fn with_gate(tab_id: TabId, access: Rc<ClipboardAccess>, gate: ClipboardGate) -> Self {
        Self {
            tab_id,
            gate: Rc::new(RefCell::new(gate)),
            access,
        }
    }

    /// The user chose Cut, Copy or Paste for this tab's page.
    pub(crate) fn user_command(&self, command: ClipboardCommand) {
        self.gate
            .borrow_mut()
            .user_command(command, page_request_clock());
    }

    /// A key press the user made in this tab's page: if it is Cut, Copy or Paste, Servo performs
    /// the edit itself, and the edit's clipboard request that follows is the user's.
    pub(crate) fn key_pressed(&self, input: &KeyboardInput) {
        if let Some(command) = clipboard_shortcut(input, COMMAND_KEY_IS_META) {
            self.user_command(command);
        }
    }

    /// The user chose `action` in the page's context menu: its Cut, Copy and Paste, and copying a
    /// link or image address, are the user's own clipboard commands.
    pub(crate) fn context_menu_chosen(&self, action: ContextMenuAction) {
        if let Some(command) = context_menu_clipboard_command(action) {
            self.user_command(command);
        }
    }

    pub(crate) fn document_started(&self) {
        self.gate.borrow_mut().document_started();
    }

    fn may_write(&self) -> bool {
        let has_activation = self
            .access
            .has_user_activation(self.tab_id, ActivationUse::Peek);
        self.gate
            .borrow()
            .may_write(page_request_clock(), has_activation)
    }

    /// The page writes `text`; returns whether it reached the clipboard.
    pub(crate) fn write_text(&self, text: &str) -> bool {
        let allowed = self.may_write();
        if allowed {
            self.access.pasteboard().write_text(text);
        }
        allowed
    }

    /// The page or user writes typed items (and an optional image) at once, gated by `source` and
    /// `origin`. Text-only pasteboards keep the `text/plain` item only (`Pasteboard::write_items`).
    pub(crate) fn write_items(
        &self,
        source: ClipboardSource,
        origin: &ClipboardOrigin,
        items: &[PasteboardItem],
        image: Option<&PasteboardImage>,
    ) -> Result<(), ClipboardRefusal> {
        match source {
            ClipboardSource::UserAction | ClipboardSource::ContextMenu => {
                if self.gate.borrow().may_user_write(page_request_clock()) {
                    self.access.pasteboard().write_items(items, image);
                    Ok(())
                } else {
                    Err(ClipboardRefusal::NotAllowed)
                }
            }
            ClipboardSource::AsyncApi | ClipboardSource::ExecCommand => {
                let request_origin = request_origin(origin);
                let has_activation = self
                    .access
                    .has_user_activation(self.tab_id, ActivationUse::Peek);
                match async_write_access(&request_origin, has_activation) {
                    AsyncAccess::Allow => {
                        self.access.pasteboard().write_items(items, image);
                        Ok(())
                    }
                    AsyncAccess::Refuse(reason) => Err(clipboard_refusal(reason)),
                    AsyncAccess::AskPermission => Err(ClipboardRefusal::NotAllowed),
                }
            }
        }
    }

    /// The page or the user reads the wanted types, gated by `source`, `origin`, user activation
    /// and the sensitive-pasteboard guard.
    pub(crate) fn read_items<R: ItemsAnswer>(
        &self,
        source: ClipboardSource,
        origin: &ClipboardOrigin,
        mimes: Vec<String>,
        request: R,
    ) -> ClipboardItemsRead<R> {
        match source {
            ClipboardSource::UserAction | ClipboardSource::ContextMenu => {
                if self.gate.borrow_mut().take_user_paste(page_request_clock()) {
                    let items = self.access.pasteboard().read_items(&mimes);
                    let count = items.len();
                    request.items(items);
                    ClipboardItemsRead::Items(count)
                } else {
                    request.refuse(ClipboardRefusal::NotAllowed);
                    ClipboardItemsRead::Refused(ClipboardRefusal::NotAllowed)
                }
            }
            ClipboardSource::AsyncApi | ClipboardSource::ExecCommand => {
                if self.access.is_sensitive_pasteboard_active() {
                    request.refuse(ClipboardRefusal::NotAllowed);
                    return ClipboardItemsRead::Refused(ClipboardRefusal::NotAllowed);
                }
                let request_origin = request_origin(origin);
                let frame_gate_on = talaria_core::CLIPBOARD_READ_FRAME_GATE
                    && self.gate.borrow().script_reads_enabled();
                // Check frame gate, origin and engine activation before consuming browser activation.
                if let AsyncAccess::Refuse(reason) =
                    async_read_access(&request_origin, true, frame_gate_on)
                {
                    let refusal = clipboard_refusal(reason);
                    request.refuse(refusal);
                    return ClipboardItemsRead::Refused(refusal);
                }
                let has_activation = self
                    .access
                    .has_user_activation(self.tab_id, ActivationUse::Take);
                match async_read_access(&request_origin, has_activation, frame_gate_on) {
                    AsyncAccess::AskPermission => {
                        ClipboardItemsRead::AskPermission(ClipboardItemsReadRequest {
                            request: Box::new(request),
                            mimes,
                            access: Rc::clone(&self.access),
                        })
                    }
                    AsyncAccess::Allow => {
                        let items = self.access.pasteboard().read_items(&mimes);
                        let count = items.len();
                        request.items(items);
                        ClipboardItemsRead::Items(count)
                    }
                    AsyncAccess::Refuse(reason) => {
                        let refusal = clipboard_refusal(reason);
                        request.refuse(refusal);
                        ClipboardItemsRead::Refused(refusal)
                    }
                }
            }
        }
    }

    /// The page clears the clipboard; returns whether it was cleared.
    pub(crate) fn clear(&self) -> bool {
        let allowed = self.may_write();
        if allowed {
            self.access.pasteboard().clear();
        }
        allowed
    }

    /// The page reads (legacy text-only delegate path); `request` is answered at once unless the
    /// user is to be asked.
    pub(crate) fn read<R: StringAnswer>(&self, request: R) -> ClipboardRead<R> {
        if self.gate.borrow_mut().take_user_paste(page_request_clock()) {
            let text = self.access.pasteboard().read_text().unwrap_or_default();
            request.succeed(text.clone());
            return ClipboardRead::Text(text);
        }
        if self.access.is_sensitive_pasteboard_active() {
            request.fail();
            return ClipboardRead::Refused;
        }
        let decision = self.gate.borrow_mut().read(page_request_clock(), || {
            self.access
                .has_user_activation(self.tab_id, ActivationUse::Take)
        });
        match decision {
            ClipboardReadDecision::Read => {
                let text = self.access.pasteboard().read_text().unwrap_or_default();
                request.succeed(text.clone());
                ClipboardRead::Text(text)
            }
            ClipboardReadDecision::AskPermission => {
                ClipboardRead::AskPermission(ClipboardReadRequest {
                    request,
                    access: Rc::clone(&self.access),
                })
            }
            ClipboardReadDecision::Refuse => {
                request.fail();
                ClipboardRead::Refused
            }
        }
    }
}

/// Servo's answer object for a text-only read; a trait so the logic is tested without Servo.
pub(crate) trait StringAnswer {
    fn succeed(self, text: String);
    /// The page gets no text (Servo 0.8.0 resolves `readText()` with "" then).
    fn fail(self);
}

impl StringAnswer for StringRequest {
    fn succeed(self, text: String) {
        self.success(text);
    }

    fn fail(self) {
        self.failure("The clipboard is not available to this page.".to_owned());
    }
}

/// Servo's answer object for a rich clipboard read; a trait so the logic is tested without Servo.
pub(crate) trait ItemsAnswer {
    fn items(self, items: Vec<PasteboardItem>);
    fn refuse(self, refusal: ClipboardRefusal);
}

impl ItemsAnswer for ServoClipboardReadRequest {
    fn items(self, items: Vec<PasteboardItem>) {
        let items = items
            .into_iter()
            .map(|item| ClipboardItem {
                mime: item.mime,
                bytes: item.bytes,
            })
            .collect();
        self.items(items);
    }

    fn refuse(self, refusal: ClipboardRefusal) {
        self.refuse(refusal);
    }
}

/// A page's legacy text-only read that waits for the user's permission. Dropped unanswered, the
/// page gets no text (Servo's `StringRequest` fails itself when dropped).
pub(crate) struct ClipboardReadRequest<R: StringAnswer = StringRequest> {
    request: R,
    access: Rc<ClipboardAccess>,
}

impl<R: StringAnswer> ClipboardReadRequest<R> {
    /// Gives the page what is on the clipboard now, unless a sensitive secret became active.
    pub(crate) fn allow(self) {
        if self.access.is_sensitive_pasteboard_active() {
            self.request.fail();
            return;
        }
        let text = self.access.pasteboard().read_text().unwrap_or_default();
        self.request.succeed(text);
    }

    pub(crate) fn deny(self) {
        self.request.fail();
    }
}

/// A page's rich clipboard read (`navigator.clipboard.read()` / `readText()`) waiting for the
/// user's permission. Dropped unanswered, Servo's `ClipboardReadRequest` refuses itself.
pub(crate) struct ClipboardItemsReadRequest<R: ItemsAnswer = ServoClipboardReadRequest> {
    request: Box<R>,
    mimes: Vec<String>,
    access: Rc<ClipboardAccess>,
}

impl<R: ItemsAnswer> ClipboardItemsReadRequest<R> {
    /// Gives the page what is on the clipboard now, unless a sensitive secret became active.
    pub(crate) fn allow(self) {
        if self.access.is_sensitive_pasteboard_active() {
            (*self.request).refuse(ClipboardRefusal::NotAllowed);
            return;
        }
        let items = self.access.pasteboard().read_items(&self.mimes);
        (*self.request).items(items);
    }

    pub(crate) fn deny(self) {
        (*self.request).refuse(ClipboardRefusal::NotAllowed);
    }
}

/// Any clipboard read waiting for the user's `PagePermission::ClipboardRead` answer: either
/// Servo's legacy `StringRequest` or its rich `ClipboardReadRequest`.
pub(crate) enum PendingClipboardRead {
    Text(ClipboardReadRequest),
    Items(ClipboardItemsReadRequest),
}

impl PendingClipboardRead {
    pub(crate) fn allow(self) {
        match self {
            Self::Text(request) => request.allow(),
            Self::Items(request) => request.allow(),
        }
    }

    pub(crate) fn deny(self) {
        match self {
            Self::Text(request) => request.deny(),
            Self::Items(request) => request.deny(),
        }
    }
}

/// Fakes for the tests of this module and of `web_view`, which drives a tab's clipboard the way
/// the engine does.
#[cfg(test)]
pub(crate) mod test_support {
    use std::cell::RefCell;
    use std::rc::Rc;

    use talaria_core::{
        KeyLocation, KeyState, KeyboardInput, KeyboardModifiers, MemoryPasteboard, Pasteboard,
        TabId,
    };

    use super::{ActivationUse, COMMAND_KEY_IS_META, ClipboardAccess, StringAnswer, TabClipboard};

    /// What the page was told for each read: `Some(text)`, or `None` for a refusal.
    pub(crate) type Answers = Rc<RefCell<Vec<Option<String>>>>;

    /// Servo's answer object for a read, recording what the page was told.
    pub(crate) struct FakeAnswer(pub(crate) Answers);

    impl StringAnswer for FakeAnswer {
        fn succeed(self, text: String) {
            self.0.borrow_mut().push(Some(text));
        }

        fn fail(self) {
            self.0.borrow_mut().push(None);
        }
    }

    /// What the page was told for each rich read: `Ok(items)` or `Err(refusal)`.
    pub(crate) type ItemsAnswers =
        Rc<RefCell<Vec<Result<Vec<talaria_core::PasteboardItem>, servo::ClipboardRefusal>>>>;

    /// Servo's answer object for a rich read, recording what the page was told.
    pub(crate) struct FakeItemsAnswer(pub(crate) ItemsAnswers);

    impl super::ItemsAnswer for FakeItemsAnswer {
        fn items(self, items: Vec<talaria_core::PasteboardItem>) {
            self.0.borrow_mut().push(Ok(items));
        }

        fn refuse(self, refusal: servo::ClipboardRefusal) {
            self.0.borrow_mut().push(Err(refusal));
        }
    }

    /// The activation uses a tab's clipboard asked about, in order.
    pub(crate) type ActivationLog = Rc<RefCell<Vec<ActivationUse>>>;

    /// A tab built the way the runtime builds every tab (`TabClipboard::new`, so with the gate a
    /// tab really starts with), over a clipboard in memory holding `text`. `activation` is what
    /// the tab's user activation check says; the uses it was asked about are logged.
    pub(crate) fn runtime_tab(
        text: &str,
        activation: bool,
    ) -> (TabClipboard, Rc<MemoryPasteboard>, ActivationLog) {
        let pasteboard = Rc::new(MemoryPasteboard::with_text(text));
        let access = Rc::new(ClipboardAccess::default());
        access.set_pasteboard(Rc::clone(&pasteboard) as Rc<dyn Pasteboard>);
        let uses = ActivationLog::default();
        let logged = Rc::clone(&uses);
        access.set_user_activation_check(Rc::new(move |_tab_id, activation_use| {
            logged.borrow_mut().push(activation_use);
            activation
        }));
        (TabClipboard::new(TabId::new(9), access), pasteboard, uses)
    }

    /// A key press down; with the platform's command key (Command on macOS, Control elsewhere)
    /// held when `with_command_key`.
    pub(crate) fn key_press(key: &str, with_command_key: bool) -> KeyboardInput {
        KeyboardInput {
            state: KeyState::Down,
            key: key.to_owned(),
            code: String::new(),
            location: KeyLocation::Standard,
            modifiers: KeyboardModifiers {
                alt: false,
                control: with_command_key && !COMMAND_KEY_IS_META,
                meta: with_command_key && COMMAND_KEY_IS_META,
                shift: false,
            },
            repeat: false,
            is_composing: false,
        }
    }

    /// What the page is told when it reads now: the text, or `None` when the read is refused.
    pub(crate) fn page_read(clipboard: &TabClipboard) -> Option<String> {
        let answers = Answers::default();
        let _read = clipboard.read(FakeAnswer(Rc::clone(&answers)));
        let told = answers.borrow().clone();
        assert_eq!(told.len(), 1, "a read is answered at once, once");
        told.into_iter().next().flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::test_support::{
        Answers, FakeAnswer, FakeItemsAnswer, ItemsAnswers, key_press, page_read, runtime_tab,
    };
    use super::*;

    fn same_origin(had_transient_activation: bool) -> ClipboardOrigin {
        ClipboardOrigin {
            origin: "https://example.test".to_owned(),
            top_level_origin: Some("https://example.test".to_owned()),
            is_top_level: true,
            same_origin_with_top: true,
            had_transient_activation,
        }
    }

    fn cross_origin(had_transient_activation: bool) -> ClipboardOrigin {
        ClipboardOrigin {
            origin: "https://advert.example".to_owned(),
            top_level_origin: Some("https://example.test".to_owned()),
            is_top_level: false,
            same_origin_with_top: false,
            had_transient_activation,
        }
    }

    fn tab_with_sensitive(
        pasteboard: &Rc<MemoryPasteboard>,
        activation: bool,
        sensitive: Arc<AtomicBool>,
    ) -> (TabClipboard, Rc<RefCell<Vec<ActivationUse>>>) {
        let access = Rc::new(ClipboardAccess::with_sensitive_guard(Some(
            SensitivePasteboardGuard::new(sensitive),
        )));
        access.set_pasteboard(Rc::clone(pasteboard) as Rc<dyn Pasteboard>);
        let uses = Rc::new(RefCell::new(Vec::new()));
        let logged = Rc::clone(&uses);
        access.set_user_activation_check(Rc::new(move |tab_id, activation_use| {
            assert_eq!(tab_id, TabId::new(7));
            logged.borrow_mut().push(activation_use);
            activation
        }));
        (TabClipboard::new(TabId::new(7), access), uses)
    }

    /// A tab whose activation is `activation`, with the activation uses logged; its gate offers
    /// script reads, as once `CLIPBOARD_READ_FRAME_GATE` is on.
    fn tab(
        pasteboard: &Rc<MemoryPasteboard>,
        activation: bool,
    ) -> (TabClipboard, Rc<RefCell<Vec<ActivationUse>>>) {
        let access = Rc::new(ClipboardAccess::default());
        access.set_pasteboard(Rc::clone(pasteboard) as Rc<dyn Pasteboard>);
        let uses = Rc::new(RefCell::new(Vec::new()));
        let logged = Rc::clone(&uses);
        access.set_user_activation_check(Rc::new(move |tab_id, activation_use| {
            assert_eq!(tab_id, TabId::new(7));
            logged.borrow_mut().push(activation_use);
            activation
        }));
        let gate = ClipboardGate::new(true);
        (TabClipboard::with_gate(TabId::new(7), access, gate), uses)
    }

    #[test]
    fn the_default_clipboard_is_in_memory_and_no_tab_has_an_activation() {
        let access = Rc::new(ClipboardAccess::default());
        let clipboard = TabClipboard::new(TabId::new(1), Rc::clone(&access));
        assert!(!clipboard.write_text("from the page"));
        assert_eq!(access.pasteboard().read_text(), None);

        clipboard.user_command(ClipboardCommand::Copy);
        assert!(clipboard.write_text("copied"));
        assert_eq!(access.pasteboard().read_text().as_deref(), Some("copied"));
    }

    #[test]
    fn a_tabs_script_read_is_refused_while_the_frame_gate_is_off() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("secret"));
        let access = Rc::new(ClipboardAccess::default());
        access.set_pasteboard(Rc::clone(&pasteboard) as Rc<dyn Pasteboard>);
        let uses = Rc::new(RefCell::new(Vec::new()));
        let logged = Rc::clone(&uses);
        access.set_user_activation_check(Rc::new(move |_tab_id, activation_use| {
            logged.borrow_mut().push(activation_use);
            true
        }));
        let clipboard = TabClipboard::with_gate(TabId::new(3), access, ClipboardGate::new(false));
        let answers = Answers::default();
        assert!(matches!(
            clipboard.read(FakeAnswer(Rc::clone(&answers))),
            ClipboardRead::Refused
        ));
        assert_eq!(*answers.borrow(), vec![None]);
        // The click is not used up by the refused read; a write in the same gesture still goes
        // through (and only looks at it).
        assert!(uses.borrow().is_empty());
        assert!(clipboard.write_text("copy button"));
        assert_eq!(*uses.borrow(), vec![ActivationUse::Peek]);
        // The user's own Paste reads.
        clipboard.user_command(ClipboardCommand::Paste);
        let answers = Answers::default();
        assert!(matches!(
            clipboard.read(FakeAnswer(Rc::clone(&answers))),
            ClipboardRead::Text(text) if text == "copy button"
        ));
    }

    #[test]
    fn a_write_without_a_gesture_leaves_the_clipboard_alone() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("the user's"));
        let (clipboard, uses) = tab(&pasteboard, false);
        assert!(!clipboard.write_text("page"));
        assert!(!clipboard.clear());
        assert_eq!(pasteboard.text().as_deref(), Some("the user's"));
        assert_eq!(
            *uses.borrow(),
            vec![ActivationUse::Peek, ActivationUse::Peek]
        );
    }

    #[test]
    fn a_write_after_a_click_reaches_the_clipboard_and_keeps_the_activation() {
        let pasteboard = Rc::new(MemoryPasteboard::default());
        let (clipboard, uses) = tab(&pasteboard, true);
        assert!(clipboard.write_text("copy button"));
        assert_eq!(pasteboard.text().as_deref(), Some("copy button"));
        assert_eq!(*uses.borrow(), vec![ActivationUse::Peek]);
    }

    #[test]
    fn the_users_paste_reads_without_asking_or_using_the_activation() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("pasted"));
        let (clipboard, uses) = tab(&pasteboard, true);
        let answers = Answers::default();
        clipboard.user_command(ClipboardCommand::Paste);
        assert!(matches!(
            clipboard.read(FakeAnswer(Rc::clone(&answers))),
            ClipboardRead::Text(text) if text == "pasted"
        ));
        assert_eq!(*answers.borrow(), vec![Some("pasted".to_owned())]);
        assert!(uses.borrow().is_empty());
    }

    #[test]
    fn a_script_read_after_a_click_waits_for_the_user() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("secret"));
        let (clipboard, uses) = tab(&pasteboard, true);
        let answers = Answers::default();
        let ClipboardRead::AskPermission(request) = clipboard.read(FakeAnswer(Rc::clone(&answers)))
        else {
            panic!("expected a permission request");
        };
        assert!(answers.borrow().is_empty());
        assert_eq!(*uses.borrow(), vec![ActivationUse::Take]);

        // The clipboard is read when the user allows it, not when the page asked.
        pasteboard.write_text("newer");
        request.allow();
        assert_eq!(*answers.borrow(), vec![Some("newer".to_owned())]);
    }

    #[test]
    fn a_denied_script_read_gets_no_text() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("secret"));
        let (clipboard, _uses) = tab(&pasteboard, true);
        let answers = Answers::default();
        let ClipboardRead::AskPermission(request) = clipboard.read(FakeAnswer(Rc::clone(&answers)))
        else {
            panic!("expected a permission request");
        };
        request.deny();
        assert_eq!(*answers.borrow(), vec![None]);
    }

    #[test]
    fn a_script_read_without_a_gesture_is_refused_at_once() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("secret"));
        let (clipboard, _uses) = tab(&pasteboard, false);
        let answers = Answers::default();
        assert!(matches!(
            clipboard.read(FakeAnswer(Rc::clone(&answers))),
            ClipboardRead::Refused
        ));
        assert_eq!(*answers.borrow(), vec![None]);
    }

    #[test]
    fn a_new_document_does_not_inherit_the_users_paste() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("secret"));
        let (clipboard, _uses) = tab(&pasteboard, false);
        clipboard.user_command(ClipboardCommand::Paste);
        clipboard.document_started();
        let answers = Answers::default();
        assert!(matches!(
            clipboard.read(FakeAnswer(Rc::clone(&answers))),
            ClipboardRead::Refused
        ));
    }
    /// Pins what tabs start with (`TabClipboard::new`): with `CLIPBOARD_READ_FRAME_GATE` on, a
    /// script read after a click asks `PagePermission::ClipboardRead`, while the sensitive-
    /// pasteboard guard refuses it immediately whenever a copied password is active.
    #[test]
    fn a_tab_as_the_runtime_builds_it_asks_for_a_script_read_after_a_click_unless_sensitive() {
        let (clipboard, _pasteboard, uses) = runtime_tab("copied text", true);
        let answers = Answers::default();
        let ClipboardRead::AskPermission(request) = clipboard.read(FakeAnswer(Rc::clone(&answers)))
        else {
            panic!("expected a permission prompt once CLIPBOARD_READ_FRAME_GATE is on");
        };
        assert_eq!(*uses.borrow(), vec![ActivationUse::Take]);
        request.deny();
        assert_eq!(*answers.borrow(), vec![None]);

        // Without activation, a script read is refused at once without asking.
        let (clipboard, _pasteboard, _uses) = runtime_tab("copied text", false);
        assert_eq!(page_read(&clipboard), None);
    }

    #[test]
    fn a_tab_as_the_runtime_builds_it_still_pastes_for_the_user_once() {
        let (clipboard, _pasteboard, uses) = runtime_tab("pasted text", true);
        clipboard.user_command(ClipboardCommand::Paste);
        assert_eq!(page_read(&clipboard).as_deref(), Some("pasted text"));
        assert!(uses.borrow().is_empty());

        // The paste is used up: a subsequent UserAction read is refused without prompting or
        // touching page activation.
        let answers = ItemsAnswers::default();
        assert!(matches!(
            clipboard.read_items(
                ClipboardSource::UserAction,
                &same_origin(true),
                vec!["text/plain".to_owned()],
                FakeItemsAnswer(Rc::clone(&answers)),
            ),
            ClipboardItemsRead::Refused(ClipboardRefusal::NotAllowed)
        ));
        assert_eq!(*answers.borrow(), vec![Err(ClipboardRefusal::NotAllowed)]);
        assert!(uses.borrow().is_empty());
    }

    #[test]
    fn without_a_noted_command_the_users_paste_would_insert_nothing() {
        // Why `key_pressed`, `context_menu_chosen` and the Edit menu's `user_command` must be
        // called for every command the user gives: Servo's Paste asks like any read.
        let (clipboard, _pasteboard, _uses) = runtime_tab("pasted text", false);
        assert_eq!(page_read(&clipboard), None);
    }

    #[test]
    fn the_command_key_with_v_is_the_users_paste() {
        let (clipboard, _pasteboard, _uses) = runtime_tab("pasted text", false);
        clipboard.key_pressed(&key_press("v", true));
        assert_eq!(page_read(&clipboard).as_deref(), Some("pasted text"));
        assert_eq!(page_read(&clipboard), None);
    }

    #[test]
    fn the_command_key_with_c_or_x_lets_the_page_write_what_the_user_copied() {
        for letter in ["c", "x"] {
            let (clipboard, pasteboard, _uses) = runtime_tab("old", false);
            assert!(!clipboard.write_text("before the key"), "{letter}");
            clipboard.key_pressed(&key_press(letter, true));
            // A copy the page handles itself clears, then writes.
            assert!(clipboard.clear(), "{letter}");
            assert!(clipboard.write_text("the selection"), "{letter}");
            assert_eq!(pasteboard.text().as_deref(), Some("the selection"));
            // A key press alone is not a paste.
            assert_eq!(page_read(&clipboard), None, "{letter}");
        }
    }

    #[test]
    fn plain_typing_is_not_a_clipboard_command() {
        let (clipboard, pasteboard, _uses) = runtime_tab("kept", false);
        for letter in ["v", "c", "x", "a"] {
            clipboard.key_pressed(&key_press(letter, false));
        }
        clipboard.key_pressed(&key_press("a", true));
        assert_eq!(page_read(&clipboard), None);
        assert!(!clipboard.write_text("typed"));
        assert_eq!(pasteboard.text().as_deref(), Some("kept"));
    }

    #[test]
    fn the_context_menus_paste_is_the_users_paste() {
        let (clipboard, _pasteboard, _uses) = runtime_tab("pasted text", false);
        clipboard.context_menu_chosen(ContextMenuAction::Paste);
        assert_eq!(page_read(&clipboard).as_deref(), Some("pasted text"));
        assert_eq!(page_read(&clipboard), None);
    }

    #[test]
    fn the_context_menus_copies_let_servo_write_the_clipboard() {
        for action in [
            ContextMenuAction::Copy,
            ContextMenuAction::Cut,
            ContextMenuAction::CopyLink,
            ContextMenuAction::CopyImageLink,
        ] {
            let (clipboard, pasteboard, _uses) = runtime_tab("old", false);
            clipboard.context_menu_chosen(action);
            assert!(clipboard.write_text("https://example.test/"), "{action:?}");
            assert_eq!(
                pasteboard.text().as_deref(),
                Some("https://example.test/"),
                "{action:?}"
            );
        }
    }

    #[test]
    fn the_other_context_menu_items_are_not_clipboard_commands() {
        let (clipboard, pasteboard, _uses) = runtime_tab("kept", false);
        for action in [
            ContextMenuAction::GoBack,
            ContextMenuAction::GoForward,
            ContextMenuAction::Reload,
            ContextMenuAction::OpenLinkInNewView,
            ContextMenuAction::OpenImageInNewView,
            ContextMenuAction::SelectAll,
        ] {
            clipboard.context_menu_chosen(action);
        }
        assert_eq!(page_read(&clipboard), None);
        assert!(!clipboard.write_text("page"));
        assert_eq!(pasteboard.text().as_deref(), Some("kept"));
    }

    fn html_and_text() -> Vec<PasteboardItem> {
        vec![
            PasteboardItem {
                mime: "text/plain".to_owned(),
                bytes: b"a".to_vec(),
            },
            PasteboardItem {
                mime: "text/html".to_owned(),
                bytes: b"<b>a</b>".to_vec(),
            },
        ]
    }

    #[test]
    fn a_user_copy_writes_html_and_text_to_the_pasteboard() {
        let pasteboard = Rc::new(MemoryPasteboard::default());
        let (clipboard, uses) = tab(&pasteboard, false);
        clipboard.user_command(ClipboardCommand::Copy);
        assert_eq!(
            clipboard.write_items(
                ClipboardSource::UserAction,
                &same_origin(false),
                &html_and_text(),
                None,
            ),
            Ok(())
        );
        assert_eq!(pasteboard.text().as_deref(), Some("a"));
        // User Copy uses the ClipboardGate user-action window and never queries browser activation.
        assert!(uses.borrow().is_empty());
    }

    #[test]
    fn a_copy_image_write_reaches_the_pasteboard_as_an_image() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("the user's"));
        let (clipboard, uses) = tab(&pasteboard, false);
        clipboard.context_menu_chosen(ContextMenuAction::CopyImage);
        let image = PasteboardImage {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 255],
        };
        // Copy Image sends no items, only the pixels.
        assert_eq!(
            clipboard.write_items(
                ClipboardSource::ContextMenu,
                &same_origin(false),
                &[],
                Some(&image),
            ),
            Ok(())
        );
        // A real copy: the image replaces the old contents instead of wiping them to nothing.
        assert_eq!(pasteboard.text(), None);
        assert_eq!(pasteboard.image(), Some(image));
        assert!(uses.borrow().is_empty());
    }

    #[test]
    fn a_user_write_outside_the_user_window_is_refused_even_with_browser_activation() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("the user's"));
        let (clipboard, uses) = tab(&pasteboard, true);
        assert_eq!(
            clipboard.write_items(
                ClipboardSource::UserAction,
                &same_origin(true),
                &html_and_text(),
                None,
            ),
            Err(ClipboardRefusal::NotAllowed)
        );
        assert_eq!(pasteboard.text().as_deref(), Some("the user's"));
        assert!(uses.borrow().is_empty());
    }

    #[test]
    fn async_write_allows_same_origin_with_activation_and_refuses_cross_origin_or_no_activation() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("the user's"));
        let (clipboard, uses) = tab(&pasteboard, false);
        assert_eq!(
            clipboard.write_items(
                ClipboardSource::AsyncApi,
                &same_origin(true),
                &html_and_text(),
                None,
            ),
            Err(ClipboardRefusal::NoActivation)
        );
        assert_eq!(pasteboard.text().as_deref(), Some("the user's"));
        assert_eq!(*uses.borrow(), vec![ActivationUse::Peek]);

        let (clipboard, _uses) = tab(&pasteboard, true);
        assert_eq!(
            clipboard.write_items(
                ClipboardSource::AsyncApi,
                &cross_origin(true),
                &html_and_text(),
                None,
            ),
            Err(ClipboardRefusal::CrossOrigin)
        );
        assert_eq!(
            clipboard.write_items(
                ClipboardSource::AsyncApi,
                &same_origin(false),
                &html_and_text(),
                None,
            ),
            Err(ClipboardRefusal::NoActivation)
        );
        assert_eq!(pasteboard.text().as_deref(), Some("the user's"));

        assert_eq!(
            clipboard.write_items(
                ClipboardSource::AsyncApi,
                &same_origin(true),
                &html_and_text(),
                None,
            ),
            Ok(())
        );
        assert_eq!(pasteboard.text().as_deref(), Some("a"));
    }

    #[test]
    fn a_user_paste_reads_every_requested_type_without_prompting() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("pasted"));
        let (clipboard, uses) = tab(&pasteboard, true);
        clipboard.user_command(ClipboardCommand::Paste);
        let answers = ItemsAnswers::default();
        assert!(matches!(
            clipboard.read_items(
                ClipboardSource::UserAction,
                &same_origin(true),
                vec!["text/plain".to_owned()],
                FakeItemsAnswer(Rc::clone(&answers)),
            ),
            ClipboardItemsRead::Items(1)
        ));
        assert_eq!(
            *answers.borrow(),
            vec![Ok(vec![PasteboardItem {
                mime: "text/plain".to_owned(),
                bytes: b"pasted".to_vec(),
            }])]
        );
        assert!(uses.borrow().is_empty());

        // A second UserAction read after the paste is consumed never raises an async prompt.
        let answers = ItemsAnswers::default();
        assert!(matches!(
            clipboard.read_items(
                ClipboardSource::UserAction,
                &same_origin(true),
                vec!["text/plain".to_owned()],
                FakeItemsAnswer(Rc::clone(&answers)),
            ),
            ClipboardItemsRead::Refused(ClipboardRefusal::NotAllowed)
        ));
        assert_eq!(*answers.borrow(), vec![Err(ClipboardRefusal::NotAllowed)]);
        assert!(uses.borrow().is_empty());
    }

    #[test]
    fn async_read_asks_permission_and_replies_on_allow_or_deny() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("secret"));
        let (clipboard, uses) = tab(&pasteboard, true);
        let answers = ItemsAnswers::default();
        let ClipboardItemsRead::AskPermission(request) = clipboard.read_items(
            ClipboardSource::AsyncApi,
            &same_origin(true),
            vec!["text/plain".to_owned()],
            FakeItemsAnswer(Rc::clone(&answers)),
        ) else {
            panic!("expected AskPermission for same-origin AsyncApi read with activation");
        };
        assert!(answers.borrow().is_empty());
        assert_eq!(*uses.borrow(), vec![ActivationUse::Take]);

        pasteboard.write_text("fresh");
        request.allow();
        assert_eq!(
            *answers.borrow(),
            vec![Ok(vec![PasteboardItem {
                mime: "text/plain".to_owned(),
                bytes: b"fresh".to_vec(),
            }])]
        );

        let answers = ItemsAnswers::default();
        let ClipboardItemsRead::AskPermission(request) = clipboard.read_items(
            ClipboardSource::AsyncApi,
            &same_origin(true),
            vec!["text/plain".to_owned()],
            FakeItemsAnswer(Rc::clone(&answers)),
        ) else {
            panic!("expected AskPermission");
        };
        request.deny();
        assert_eq!(*answers.borrow(), vec![Err(ClipboardRefusal::NotAllowed)]);
    }

    #[test]
    fn async_read_refuses_cross_origin_and_missing_activation_without_wasting_activation() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("secret"));
        let (clipboard, uses) = tab(&pasteboard, true);
        let answers = ItemsAnswers::default();
        assert!(matches!(
            clipboard.read_items(
                ClipboardSource::AsyncApi,
                &cross_origin(true),
                vec!["text/plain".to_owned()],
                FakeItemsAnswer(Rc::clone(&answers)),
            ),
            ClipboardItemsRead::Refused(ClipboardRefusal::CrossOrigin)
        ));
        assert_eq!(*answers.borrow(), vec![Err(ClipboardRefusal::CrossOrigin)]);
        // Cross-origin frame never consumes the top-level page's user activation.
        assert!(uses.borrow().is_empty());

        let answers = ItemsAnswers::default();
        assert!(matches!(
            clipboard.read_items(
                ClipboardSource::AsyncApi,
                &same_origin(false),
                vec!["text/plain".to_owned()],
                FakeItemsAnswer(Rc::clone(&answers)),
            ),
            ClipboardItemsRead::Refused(ClipboardRefusal::NoActivation)
        ));
        assert!(uses.borrow().is_empty());

        // Missing browser activation refuses with NoActivation.
        let (clipboard, uses) = tab(&pasteboard, false);
        let answers = ItemsAnswers::default();
        assert!(matches!(
            clipboard.read_items(
                ClipboardSource::AsyncApi,
                &same_origin(true),
                vec!["text/plain".to_owned()],
                FakeItemsAnswer(Rc::clone(&answers)),
            ),
            ClipboardItemsRead::Refused(ClipboardRefusal::NoActivation)
        ));
        assert_eq!(*answers.borrow(), vec![Err(ClipboardRefusal::NoActivation)]);
        assert_eq!(*uses.borrow(), vec![ActivationUse::Take]);
    }

    #[test]
    fn a_script_read_is_refused_while_the_gate_is_off() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("the user's"));
        let access = Rc::new(ClipboardAccess::default());
        access.set_pasteboard(Rc::clone(&pasteboard) as Rc<dyn Pasteboard>);
        let uses = Rc::new(RefCell::new(Vec::new()));
        let logged = Rc::clone(&uses);
        access.set_user_activation_check(Rc::new(move |_, activation_use| {
            logged.borrow_mut().push(activation_use);
            true
        }));
        let clipboard = TabClipboard::with_gate(TabId::new(7), access, ClipboardGate::new(false));
        let answers = ItemsAnswers::default();
        assert!(matches!(
            clipboard.read_items(
                ClipboardSource::AsyncApi,
                &same_origin(true),
                vec!["text/plain".to_owned()],
                FakeItemsAnswer(Rc::clone(&answers)),
            ),
            ClipboardItemsRead::Refused(ClipboardRefusal::NotAllowed)
        ));
        assert_eq!(*answers.borrow(), vec![Err(ClipboardRefusal::NotAllowed)]);
        assert!(uses.borrow().is_empty());
    }

    #[test]
    fn sensitive_pasteboard_refuses_async_reads_immediately_but_allows_user_paste() {
        let pasteboard = Rc::new(MemoryPasteboard::with_text("hunter2-password"));
        let sensitive = Arc::new(AtomicBool::new(true));
        let (clipboard, uses) = tab_with_sensitive(&pasteboard, true, Arc::clone(&sensitive));

        // AsyncApi read is refused immediately without prompting or consuming activation.
        let answers = ItemsAnswers::default();
        assert!(matches!(
            clipboard.read_items(
                ClipboardSource::AsyncApi,
                &same_origin(true),
                vec!["text/plain".to_owned()],
                FakeItemsAnswer(Rc::clone(&answers)),
            ),
            ClipboardItemsRead::Refused(ClipboardRefusal::NotAllowed)
        ));
        assert_eq!(*answers.borrow(), vec![Err(ClipboardRefusal::NotAllowed)]);
        assert!(uses.borrow().is_empty());

        // Legacy text read is also refused while sensitive pasteboard is active.
        let legacy = Answers::default();
        assert!(matches!(
            clipboard.read(FakeAnswer(Rc::clone(&legacy))),
            ClipboardRead::Refused
        ));
        assert_eq!(*legacy.borrow(), vec![None]);
        assert!(uses.borrow().is_empty());

        // User Paste STILL works so the user can paste their copied password into a login form.
        clipboard.user_command(ClipboardCommand::Paste);
        let answers = ItemsAnswers::default();
        assert!(matches!(
            clipboard.read_items(
                ClipboardSource::UserAction,
                &same_origin(true),
                vec!["text/plain".to_owned()],
                FakeItemsAnswer(Rc::clone(&answers)),
            ),
            ClipboardItemsRead::Items(1)
        ));
        assert_eq!(
            *answers.borrow(),
            vec![Ok(vec![PasteboardItem {
                mime: "text/plain".to_owned(),
                bytes: b"hunter2-password".to_vec(),
            }])]
        );

        // Once the password clear timer ends, AsyncApi reads can prompt again.
        sensitive.store(false, Ordering::Release);
        let answers = ItemsAnswers::default();
        let ClipboardItemsRead::AskPermission(request) = clipboard.read_items(
            ClipboardSource::AsyncApi,
            &same_origin(true),
            vec!["text/plain".to_owned()],
            FakeItemsAnswer(Rc::clone(&answers)),
        ) else {
            panic!("expected AskPermission once sensitive flag clears");
        };
        // If a password is copied while the prompt is open, Allow still refuses instead of leaking.
        sensitive.store(true, Ordering::Release);
        request.allow();
        assert_eq!(*answers.borrow(), vec![Err(ClipboardRefusal::NotAllowed)]);
    }

    #[test]
    fn sensitive_pasteboard_guard_compares_by_identity() {
        let flag = Arc::new(AtomicBool::new(false));
        let a = SensitivePasteboardGuard::new(Arc::clone(&flag));
        let b = SensitivePasteboardGuard::new(Arc::clone(&flag));
        let c = SensitivePasteboardGuard::new(Arc::new(AtomicBool::new(false)));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(!a.is_active());
        flag.store(true, Ordering::Release);
        assert!(a.is_active());
    }
}
