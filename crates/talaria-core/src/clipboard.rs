// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Which of a page's clipboard requests reach the clipboard.
//!
//! Servo sends both user-initiated clipboard edits (`ClipboardSource::UserAction`,
//! `ClipboardSource::ContextMenu`) and script requests (`ClipboardSource::AsyncApi`,
//! `ClipboardSource::ExecCommand`) to the embedder, carrying the requesting document's origin and
//! frame relationship (`ClipboardOrigin`):
//! - Cut and Copy the user chose (Edit menu, its shortcuts, the page's context menu, including
//!   Copy Image) allow the writes that follow within `USER_CLIPBOARD_ACTION_WINDOW`; Paste allows
//!   the first read that follows within it, and never raises a permission prompt;
//! - a script write (`navigator.clipboard.write()` / `writeText()`) is allowed only from a
//!   document same-origin with the top-level document and only while both the engine and the
//!   browser's own activation tracker (`activation.rs`) report a user activation;
//! - a script read (`navigator.clipboard.read()` / `readText()`) requires `CLIPBOARD_READ_FRAME_GATE`
//!   to be on, the same origin and activation checks, no active sensitive-pasteboard timer from the
//!   password manager, and the user's approval (`PagePermission::ClipboardRead`);
//! - everything else is refused.

use std::cell::RefCell;
use std::fmt;
use std::time::Duration;

use crate::{ClipboardCommand, ContextMenuAction, KeyState, KeyboardInput};

/// How long after the user chose Cut, Copy or Paste the page's clipboard access for it is
/// allowed. Servo performs the edit on the page's script thread, which may be busy for a moment.
pub const USER_CLIPBOARD_ACTION_WINDOW: Duration = Duration::from_secs(2);

/// Whether pages get `navigator.clipboard` (Servo's `dom_async_clipboard_enabled`).
///
/// Enabled now that:
/// - the vendored `servo-script` carries `ClipboardSource` (`UserAction`, `ContextMenu`,
///   `AsyncApi`, `ExecCommand`) and `ClipboardOrigin` (`same_origin_with_top`, `is_top_level`,
///   `had_transient_activation`) on every rich clipboard request, refusing cross-origin frames
///   in both the engine and the embedder;
/// - `TabClipboard` checks `async_write_access` / `async_read_access` against the browser's own
///   activation tracker and distinguishes user Cut/Copy/Paste from script calls;
/// - the sensitive-pasteboard guard refuses `AsyncApi` clipboard reads immediately while the
///   password manager's copied-password clear timer is active.
pub const ASYNC_CLIPBOARD_OFFERED: bool = true;

/// The switch for a script's clipboard reads (`navigator.clipboard.read()` / `readText()`) behind
/// the user's permission (`PagePermission::ClipboardRead`).
///
/// Enabled now that every item of the turn-on checklist holds:
/// - the vendored `servo-script` enforces the same-origin frame gate (`same_origin_with_top`) and
///   tags every request with its `ClipboardSource`, so user Paste (`ClipboardSource::UserAction`)
///   uses only the `ClipboardGate` user-action window and never raises a permission prompt while
///   the script thread is blocked waiting for a paste;
/// - `TabClipboard` / `RuntimeOptions` carry a sensitive-pasteboard guard that refuses `AsyncApi`
///   clipboard reads immediately (both at request time and when answering a pending prompt) while
///   the password manager's copied-password timer is active, so copied passwords cannot leak to a
///   page script even when the site has permission;
/// - `ASYNC_CLIPBOARD_OFFERED` is on;
/// - `PagePermission::ClipboardRead::is_promptable()` and `names_its_asker()` are both `true`.
pub const CLIPBOARD_READ_FRAME_GATE: bool = true;

/// One typed value on the clipboard (`text/plain`, `text/html`, `image/png`, ...). Its `Debug`
/// shows the type and the length only: the bytes are the user's or the page's data.
#[derive(Clone, PartialEq, Eq)]
pub struct PasteboardItem {
    pub mime: String,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for PasteboardItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasteboardItem")
            .field("mime", &self.mime)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// A decoded image for the clipboard: `rgba` is `width * height * 4` bytes. Its `Debug` shows
/// the size only.
#[derive(Clone, PartialEq, Eq)]
pub struct PasteboardImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for PasteboardImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasteboardImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

/// The text clipboard pages read and write. The browser uses the system clipboard in a normal
/// run and a `MemoryPasteboard` in automated runs and tests, which must never read or change
/// the user's clipboard.
pub trait Pasteboard {
    /// The plain text on the clipboard, if any.
    fn read_text(&self) -> Option<String>;
    /// Replaces the clipboard's contents with `text`.
    fn write_text(&self, text: &str);
    /// Empties the clipboard.
    fn clear(&self);

    /// Replaces the clipboard's contents with `items` and `image`. A pasteboard without rich
    /// types keeps the `text/plain` item only, so text copies keep working. A write it cannot
    /// perform at all (an image, or rich items without text) leaves the clipboard alone: a
    /// write that carries nothing writable must never wipe what the user had copied.
    fn write_items(&self, items: &[PasteboardItem], image: Option<&PasteboardImage>) {
        // This pasteboard cannot show an image; nothing else here is writable without text.
        let _ = image;
        if let Some(item) = items.iter().find(|item| is_text_plain(&item.mime)) {
            self.write_text(&String::from_utf8_lossy(&item.bytes));
        }
    }

    /// The clipboard's items of the wanted types, in the order asked for; an empty `mimes`
    /// asks for every type. A pasteboard without rich types offers `text/plain` only.
    fn read_items(&self, mimes: &[String]) -> Vec<PasteboardItem> {
        let wanted = mimes.is_empty() || mimes.iter().any(|mime| is_text_plain(mime));
        match self.read_text() {
            Some(text) if wanted => vec![PasteboardItem {
                mime: TEXT_PLAIN_MIME.to_owned(),
                bytes: text.into_bytes(),
            }],
            _ => Vec::new(),
        }
    }
}

/// The one MIME type of plain text, as it is written and compared.
pub const TEXT_PLAIN_MIME: &str = "text/plain";

/// The essence of a MIME type, without its parameters: `text/plain;charset=utf-8` gives
/// `text/plain`.
pub fn mime_essence(mime: &str) -> &str {
    mime.split(';').next().unwrap_or(mime).trim()
}

/// Whether `mime` is plain text, whatever its parameters.
pub fn is_text_plain(mime: &str) -> bool {
    mime_essence(mime).eq_ignore_ascii_case(TEXT_PLAIN_MIME)
}

/// A clipboard that lives in memory only. It keeps every type, like a system clipboard that
/// supports rich content, so tests can see what a write really put there.
#[derive(Debug, Default)]
pub struct MemoryPasteboard {
    text: RefCell<Option<String>>,
    items: RefCell<Vec<PasteboardItem>>,
    image: RefCell<Option<PasteboardImage>>,
}

impl MemoryPasteboard {
    pub fn with_text(text: impl Into<String>) -> Self {
        Self {
            text: RefCell::new(Some(text.into())),
            ..Self::default()
        }
    }

    /// The plain text the clipboard holds.
    pub fn text(&self) -> Option<String> {
        self.text.borrow().clone()
    }

    /// The items of the last rich write.
    pub fn items(&self) -> Vec<PasteboardItem> {
        self.items.borrow().clone()
    }

    /// The image of the last rich write.
    pub fn image(&self) -> Option<PasteboardImage> {
        self.image.borrow().clone()
    }
}

impl Pasteboard for MemoryPasteboard {
    fn read_text(&self) -> Option<String> {
        self.text()
    }

    fn write_text(&self, text: &str) {
        *self.text.borrow_mut() = Some(text.to_owned());
        self.items.borrow_mut().clear();
        *self.image.borrow_mut() = None;
    }

    fn clear(&self) {
        *self.text.borrow_mut() = None;
        self.items.borrow_mut().clear();
        *self.image.borrow_mut() = None;
    }

    fn write_items(&self, items: &[PasteboardItem], image: Option<&PasteboardImage>) {
        // In memory every type is supported: the write replaces the contents, as on a system
        // clipboard, and an image-only write is a real copy (not a wipe).
        *self.items.borrow_mut() = items.to_vec();
        *self.image.borrow_mut() = image.cloned();
        *self.text.borrow_mut() = items
            .iter()
            .find(|item| is_text_plain(&item.mime))
            .map(|item| String::from_utf8_lossy(&item.bytes).into_owned());
    }

    fn read_items(&self, mimes: &[String]) -> Vec<PasteboardItem> {
        let items = self.items.borrow();
        let mut kept: Vec<PasteboardItem> = items
            .iter()
            .filter(|item| {
                mimes.is_empty()
                    || mimes
                        .iter()
                        .any(|mime| mime_essence(mime) == mime_essence(&item.mime))
            })
            .cloned()
            .collect();
        drop(items);
        // A clipboard seeded with text only has no items: offer the text.
        if kept.is_empty()
            && (mimes.is_empty() || mimes.iter().any(|mime| is_text_plain(mime)))
            && let Some(text) = self.text()
        {
            kept.push(PasteboardItem {
                mime: TEXT_PLAIN_MIME.to_owned(),
                bytes: text.into_bytes(),
            });
        }
        kept
    }
}

/// Who asked for a clipboard write or read, as the engine reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardSourceKind {
    /// The user's own Cut, Copy or Paste (menu, shortcut, context menu).
    User,
    /// A page's script (`navigator.clipboard`, `execCommand`).
    Script,
}

/// Where a page's clipboard request came from, as the engine reports it. `same_origin_with_top`
/// and `had_transient_activation` are the engine's own view: the browser checks its own
/// activation tracker as well (`async_write_access`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardRequestOrigin {
    pub same_origin_with_top: bool,
    pub is_top_level: bool,
    pub had_transient_activation: bool,
}

/// Why a page's clipboard access is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalReason {
    /// The request is from a frame that is not same-origin with the top-level document.
    CrossOrigin,
    /// The browser saw no user activation in the page.
    NoActivation,
    /// Script reads are off (`CLIPBOARD_READ_FRAME_GATE`).
    ReadsOff,
}

/// The browser's decision for a script's clipboard access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsyncAccess {
    Allow,
    /// Ask the user first (`PagePermission::ClipboardRead`).
    AskPermission,
    Refuse(RefusalReason),
}

/// Whether a script's write may reach the clipboard. A cross-origin frame is refused whatever
/// the engine says; otherwise the browser's own activation tracker must agree with the engine.
pub fn async_write_access(
    origin: &ClipboardRequestOrigin,
    browser_has_activation: bool,
) -> AsyncAccess {
    if !origin.same_origin_with_top {
        AsyncAccess::Refuse(RefusalReason::CrossOrigin)
    } else if !origin.had_transient_activation || !browser_has_activation {
        AsyncAccess::Refuse(RefusalReason::NoActivation)
    } else {
        AsyncAccess::Allow
    }
}

/// Whether a script's read may reach the clipboard: refused while script reads are off, then
/// the same origin and activation checks as a write, and otherwise asked of the user.
pub fn async_read_access(
    origin: &ClipboardRequestOrigin,
    browser_has_activation: bool,
    frame_gate_on: bool,
) -> AsyncAccess {
    if !frame_gate_on {
        AsyncAccess::Refuse(RefusalReason::ReadsOff)
    } else if !origin.same_origin_with_top {
        AsyncAccess::Refuse(RefusalReason::CrossOrigin)
    } else if !origin.had_transient_activation || !browser_has_activation {
        AsyncAccess::Refuse(RefusalReason::NoActivation)
    } else {
        AsyncAccess::AskPermission
    }
}

/// What to do with a page's request to read the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardReadDecision {
    /// The user chose Paste: give the page the clipboard's text.
    Read,
    /// A script asked right after a user activation: ask the user
    /// (`PagePermission::ClipboardRead`).
    AskPermission,
    /// Give the page no text.
    Refuse,
}

/// One tab's clipboard state. Times are on one monotonic clock chosen by the caller.
#[derive(Debug)]
pub struct ClipboardGate {
    /// When the user last chose Cut or Copy (or a context-menu copy) in this tab.
    user_write_at: Option<Duration>,
    /// When the user last chose Paste in this tab; the first read after it uses it up.
    user_paste_at: Option<Duration>,
    /// Whether a script's read may ask the user (`CLIPBOARD_READ_FRAME_GATE`).
    script_reads: bool,
}

/// The gate a tab starts with: a script's reads are offered as `CLIPBOARD_READ_FRAME_GATE` says.
impl Default for ClipboardGate {
    fn default() -> Self {
        Self::new(CLIPBOARD_READ_FRAME_GATE)
    }
}

impl ClipboardGate {
    /// A gate with no grants; `script_reads`: whether a script's read after a user activation
    /// asks the user (otherwise it is refused).
    pub const fn new(script_reads: bool) -> Self {
        Self {
            user_write_at: None,
            user_paste_at: None,
            script_reads,
        }
    }

    /// The user chose `command` for this tab's page.
    pub fn user_command(&mut self, command: ClipboardCommand, now: Duration) {
        match command {
            ClipboardCommand::Cut | ClipboardCommand::Copy => self.user_write_at = Some(now),
            ClipboardCommand::Paste => self.user_paste_at = Some(now),
        }
    }

    /// Whether this gate allows script clipboard reads to ask the user.
    pub const fn script_reads_enabled(&self) -> bool {
        self.script_reads
    }

    /// Whether a user-initiated Cut or Copy write is still within `USER_CLIPBOARD_ACTION_WINDOW`.
    pub fn may_user_write(&self, now: Duration) -> bool {
        within_window(self.user_write_at, now)
    }

    /// Consumes a user-initiated Paste grant if it is still within `USER_CLIPBOARD_ACTION_WINDOW`.
    /// Never raises an async permission prompt and never touches page user activation.
    pub fn take_user_paste(&mut self, now: Duration) -> bool {
        within_window(self.user_paste_at.take(), now)
    }

    /// Whether the page may write to (or clear) the clipboard now. `page_has_user_activation`:
    /// the page has a user activation that has not expired (a write does not use it up).
    pub fn may_write(&self, now: Duration, page_has_user_activation: bool) -> bool {
        page_has_user_activation || self.may_user_write(now)
    }

    /// Decides a read. A Paste the user chose is used up by the first read after it, even one
    /// too late to use it; otherwise, if script reads are offered, `take_user_activation` is
    /// called: it uses up the page's user activation if it has one and says whether it did, so
    /// that one click asks at most once. With script reads off it is not called, and the
    /// activation is left alone.
    pub fn read(
        &mut self,
        now: Duration,
        take_user_activation: impl FnOnce() -> bool,
    ) -> ClipboardReadDecision {
        if self.take_user_paste(now) {
            ClipboardReadDecision::Read
        } else if self.script_reads && take_user_activation() {
            ClipboardReadDecision::AskPermission
        } else {
            ClipboardReadDecision::Refuse
        }
    }

    /// A new document started loading in the tab: the Cut, Copy and Paste noted for the last one
    /// do not carry over. Whether script reads are offered is the gate's, not the document's, and
    /// stays.
    pub fn document_started(&mut self) {
        *self = Self::new(self.script_reads);
    }
}

fn within_window(at: Option<Duration>, now: Duration) -> bool {
    at.is_some_and(|at| now.saturating_sub(at) < USER_CLIPBOARD_ACTION_WINDOW)
}

/// The clipboard edit a key press asks Servo to perform in the page: Command-X, C or V on
/// macOS (`command_is_meta`), Control-X, C or V elsewhere, with no other modifier, whether the
/// letter is upper or lower case and whether the key is held down or not. Servo maps the same
/// keys itself (`editing_action_from_keyboard_event`, exact modifiers, any case, auto-repeat
/// included); the browser notes them as the user's command when it forwards them, so that the
/// page's paste is not taken for a script's.
pub fn clipboard_shortcut(
    input: &KeyboardInput,
    command_is_meta: bool,
) -> Option<ClipboardCommand> {
    let modifiers = input.modifiers;
    let command_only = !modifiers.alt
        && !modifiers.shift
        && if command_is_meta {
            modifiers.meta && !modifiers.control
        } else {
            modifiers.control && !modifiers.meta
        };
    if input.state != KeyState::Down || !command_only {
        return None;
    }
    match input.key.as_str() {
        "x" | "X" => Some(ClipboardCommand::Cut),
        "c" | "C" => Some(ClipboardCommand::Copy),
        "v" | "V" => Some(ClipboardCommand::Paste),
        _ => None,
    }
}

/// The clipboard edit a context-menu item performs: its Cut, Copy and Paste, copying an image,
/// and the copying of a link or image address, which Servo writes to the clipboard itself.
pub const fn context_menu_clipboard_command(action: ContextMenuAction) -> Option<ClipboardCommand> {
    match action {
        ContextMenuAction::Cut => Some(ClipboardCommand::Cut),
        ContextMenuAction::Copy
        | ContextMenuAction::CopyLink
        | ContextMenuAction::CopyImageLink
        | ContextMenuAction::CopyImage => Some(ClipboardCommand::Copy),
        ContextMenuAction::Paste => Some(ClipboardCommand::Paste),
        ContextMenuAction::GoBack
        | ContextMenuAction::GoForward
        | ContextMenuAction::Reload
        | ContextMenuAction::OpenLinkInNewView
        | ContextMenuAction::OpenImageInNewView
        | ContextMenuAction::SelectAll
        | ContextMenuAction::Media(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KeyLocation, KeyboardModifiers, PagePermission};

    const fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn a_memory_pasteboard_keeps_text_in_memory() {
        let pasteboard = MemoryPasteboard::default();
        assert_eq!(pasteboard.read_text(), None);
        pasteboard.write_text("copied");
        assert_eq!(pasteboard.read_text().as_deref(), Some("copied"));
        pasteboard.clear();
        assert_eq!(pasteboard.read_text(), None);
        assert_eq!(
            MemoryPasteboard::with_text("seed").text().as_deref(),
            Some("seed")
        );
    }

    /// A pasteboard that can hold text only, like the system clipboard before rich types.
    #[derive(Default)]
    struct TextOnlyPasteboard(RefCell<Option<String>>);

    impl Pasteboard for TextOnlyPasteboard {
        fn read_text(&self) -> Option<String> {
            self.0.borrow().clone()
        }

        fn write_text(&self, text: &str) {
            *self.0.borrow_mut() = Some(text.to_owned());
        }

        fn clear(&self) {
            *self.0.borrow_mut() = None;
        }
    }

    fn one_pixel_image() -> PasteboardImage {
        PasteboardImage {
            width: 1,
            height: 1,
            rgba: vec![255, 0, 0, 255],
        }
    }

    #[test]
    fn an_image_only_write_leaves_a_text_only_pasteboard_alone() {
        let pasteboard = TextOnlyPasteboard(RefCell::new(Some("the user's".to_owned())));
        pasteboard.write_items(&[], Some(&one_pixel_image()));
        assert_eq!(pasteboard.read_text().as_deref(), Some("the user's"));
        // Rich items without text are not writable either: still no wipe.
        pasteboard.write_items(
            &[PasteboardItem {
                mime: "text/html".to_owned(),
                bytes: b"<b>x</b>".to_vec(),
            }],
            None,
        );
        assert_eq!(pasteboard.read_text().as_deref(), Some("the user's"));
        // A text write still lands.
        pasteboard.write_items(
            &[PasteboardItem {
                mime: "text/plain;charset=utf-8".to_owned(),
                bytes: b"copied".to_vec(),
            }],
            None,
        );
        assert_eq!(pasteboard.read_text().as_deref(), Some("copied"));
    }

    #[test]
    fn a_memory_pasteboard_keeps_an_image_only_write() {
        let pasteboard = MemoryPasteboard::with_text("the user's");
        let image = one_pixel_image();
        pasteboard.write_items(&[], Some(&image));
        // The image replaces the contents (a real copy), rather than clearing to nothing.
        assert_eq!(pasteboard.text(), None);
        assert_eq!(pasteboard.image(), Some(image));
        assert!(pasteboard.items().is_empty());
    }

    #[test]
    fn a_memory_pasteboard_reads_back_the_items_it_kept() {
        let pasteboard = MemoryPasteboard::default();
        let items = vec![
            PasteboardItem {
                mime: "text/plain".to_owned(),
                bytes: b"a".to_vec(),
            },
            PasteboardItem {
                mime: "text/html".to_owned(),
                bytes: b"<b>a</b>".to_vec(),
            },
        ];
        pasteboard.write_items(&items, None);
        assert_eq!(pasteboard.read_items(&[]), items);
        assert_eq!(
            pasteboard.read_items(&["text/html".to_owned()]),
            vec![items[1].clone()]
        );
        assert_eq!(pasteboard.read_text().as_deref(), Some("a"));
    }

    #[test]
    fn a_page_without_activation_or_user_copy_may_not_write() {
        let gate = ClipboardGate::default();
        assert!(!gate.may_write(ms(10), false));
    }

    #[test]
    fn a_page_with_activation_may_write_and_keeps_it() {
        let gate = ClipboardGate::default();
        assert!(gate.may_write(ms(10), true));
        assert!(gate.may_write(ms(10), true));
    }

    #[test]
    fn copy_and_cut_allow_writes_within_the_window() {
        for command in [ClipboardCommand::Copy, ClipboardCommand::Cut] {
            let mut gate = ClipboardGate::default();
            gate.user_command(command, ms(1_000));
            // A copy the page handles itself clears the clipboard, then writes: both pass.
            assert!(gate.may_write(ms(1_000), false));
            assert!(gate.may_write(ms(1_000) + USER_CLIPBOARD_ACTION_WINDOW - ms(1), false));
            assert!(!gate.may_write(ms(1_000) + USER_CLIPBOARD_ACTION_WINDOW, false));
        }
    }

    #[test]
    fn copy_does_not_allow_a_read() {
        let mut gate = ClipboardGate::default();
        gate.user_command(ClipboardCommand::Copy, ms(0));
        assert_eq!(gate.read(ms(0), || false), ClipboardReadDecision::Refuse);
    }

    #[test]
    fn paste_allows_one_read_without_asking() {
        let mut gate = ClipboardGate::new(true);
        gate.user_command(ClipboardCommand::Paste, ms(500));
        let mut activation_taken = false;
        assert_eq!(
            gate.read(ms(600), || {
                activation_taken = true;
                true
            }),
            ClipboardReadDecision::Read
        );
        // The user's paste is not a script's read: the page's activation stays.
        assert!(!activation_taken);
        assert_eq!(gate.read(ms(700), || false), ClipboardReadDecision::Refuse);
    }

    #[test]
    fn paste_does_not_allow_writes() {
        let mut gate = ClipboardGate::default();
        gate.user_command(ClipboardCommand::Paste, ms(0));
        assert!(!gate.may_write(ms(0), false));
    }

    #[test]
    fn an_old_paste_is_not_used() {
        let mut gate = ClipboardGate::default();
        gate.user_command(ClipboardCommand::Paste, ms(0));
        assert_eq!(
            gate.read(USER_CLIPBOARD_ACTION_WINDOW, || false),
            ClipboardReadDecision::Refuse
        );
        // It is gone, not waiting for a later read.
        assert_eq!(
            gate.read(USER_CLIPBOARD_ACTION_WINDOW, || false),
            ClipboardReadDecision::Refuse
        );
    }

    #[test]
    fn a_paste_read_after_the_window_is_taken_for_a_script_read() {
        // Servo blocks the page's script thread for a user Paste (see
        // `CLIPBOARD_READ_FRAME_GATE`): one that reaches the gate too late is a script's read.
        let mut gate = ClipboardGate::new(true);
        gate.user_command(ClipboardCommand::Paste, ms(0));
        assert_eq!(
            gate.read(USER_CLIPBOARD_ACTION_WINDOW, || true),
            ClipboardReadDecision::AskPermission
        );
        // One just inside the window is still the user's.
        let mut gate = ClipboardGate::new(true);
        gate.user_command(ClipboardCommand::Paste, ms(0));
        assert_eq!(
            gate.read(USER_CLIPBOARD_ACTION_WINDOW - ms(1), || true),
            ClipboardReadDecision::Read
        );
    }

    #[test]
    fn a_script_read_after_an_activation_asks() {
        let mut gate = ClipboardGate::new(true);
        assert_eq!(
            gate.read(ms(0), || true),
            ClipboardReadDecision::AskPermission
        );
    }

    #[test]
    fn a_script_read_without_an_activation_is_refused() {
        let mut gate = ClipboardGate::new(true);
        assert_eq!(gate.read(ms(0), || false), ClipboardReadDecision::Refuse);
    }

    #[test]
    fn a_new_document_drops_the_users_commands() {
        let mut gate = ClipboardGate::new(true);
        gate.user_command(ClipboardCommand::Copy, ms(0));
        gate.user_command(ClipboardCommand::Paste, ms(0));
        gate.document_started();
        assert!(!gate.may_write(ms(1), false));
        assert_eq!(gate.read(ms(1), || false), ClipboardReadDecision::Refuse);
        // The switch is the gate's, not the document's.
        assert_eq!(
            gate.read(ms(1), || true),
            ClipboardReadDecision::AskPermission
        );
    }

    /// Pins the async clipboard and frame-gated script reads as offered: both constants are on,
    /// new tabs start with script reads enabled behind `PagePermission::ClipboardRead`, and the
    /// permission names its asker. Password-manager secrets are protected by the sensitive-
    /// pasteboard guard in `talaria-servo`.
    #[test]
    fn async_clipboard_and_script_reads_are_offered() {
        let (api_offered, reads_gate) = (ASYNC_CLIPBOARD_OFFERED, CLIPBOARD_READ_FRAME_GATE);
        assert!(api_offered, "ASYNC_CLIPBOARD_OFFERED should be enabled");
        assert!(reads_gate, "CLIPBOARD_READ_FRAME_GATE should be enabled");
        assert!(ClipboardGate::default().script_reads_enabled());
        assert!(PagePermission::ClipboardRead.is_promptable());
        assert!(PagePermission::ClipboardRead.names_its_asker());
    }

    #[test]
    fn the_gate_a_tab_starts_with_asks_after_activation_and_refuses_without() {
        // `ClipboardGate::default()` is what every tab starts with.
        let mut gate = ClipboardGate::default();
        assert_eq!(gate.read(ms(0), || false), ClipboardReadDecision::Refuse);
        let mut activation_taken = false;
        assert_eq!(
            gate.read(ms(0), || {
                activation_taken = true;
                true
            }),
            ClipboardReadDecision::AskPermission
        );
        assert!(activation_taken);
        // The user's own Paste reads without consuming page activation.
        let mut paste_activation_taken = false;
        gate.user_command(ClipboardCommand::Paste, ms(10));
        assert_eq!(
            gate.read(ms(20), || {
                paste_activation_taken = true;
                true
            }),
            ClipboardReadDecision::Read
        );
        assert!(!paste_activation_taken);
    }

    #[test]
    fn a_gate_with_script_reads_off_refuses_without_taking_activation() {
        let mut gate = ClipboardGate::new(false);
        let mut activation_taken = false;
        assert_eq!(
            gate.read(ms(0), || {
                activation_taken = true;
                true
            }),
            ClipboardReadDecision::Refuse
        );
        // The click is left for whatever else the page does with it (a popup, a write).
        assert!(!activation_taken);
        // The user's own Paste still reads.
        gate.user_command(ClipboardCommand::Paste, ms(10));
        assert_eq!(gate.read(ms(20), || false), ClipboardReadDecision::Read);
    }

    #[test]
    fn user_action_helpers_only_honour_the_user_window() {
        let mut gate = ClipboardGate::new(true);
        assert!(!gate.may_user_write(ms(0)));
        assert!(!gate.take_user_paste(ms(0)));

        gate.user_command(ClipboardCommand::Copy, ms(100));
        assert!(gate.may_user_write(ms(100)));
        assert!(gate.may_user_write(ms(100) + USER_CLIPBOARD_ACTION_WINDOW - ms(1)));
        assert!(!gate.may_user_write(ms(100) + USER_CLIPBOARD_ACTION_WINDOW));

        gate.user_command(ClipboardCommand::Paste, ms(500));
        assert!(gate.take_user_paste(ms(600)));
        // Used up by the first read.
        assert!(!gate.take_user_paste(ms(601)));

        // Expired paste is dropped and never succeeds.
        gate.user_command(ClipboardCommand::Paste, ms(1_000));
        assert!(!gate.take_user_paste(ms(1_000) + USER_CLIPBOARD_ACTION_WINDOW));
    }

    #[test]
    fn async_access_requires_both_engine_and_browser_activation_and_same_origin() {
        let same_no_engine_act = ClipboardRequestOrigin {
            same_origin_with_top: true,
            is_top_level: true,
            had_transient_activation: false,
        };
        assert_eq!(
            async_write_access(&same_no_engine_act, true),
            AsyncAccess::Refuse(RefusalReason::NoActivation)
        );
        assert_eq!(
            async_read_access(&same_no_engine_act, true, true),
            AsyncAccess::Refuse(RefusalReason::NoActivation)
        );

        let cross_origin = ClipboardRequestOrigin {
            same_origin_with_top: false,
            is_top_level: false,
            had_transient_activation: true,
        };
        assert_eq!(
            async_read_access(&cross_origin, true, true),
            AsyncAccess::Refuse(RefusalReason::CrossOrigin)
        );
        assert_eq!(
            async_read_access(&cross_origin, true, false),
            AsyncAccess::Refuse(RefusalReason::ReadsOff)
        );
    }

    #[test]
    fn a_clock_that_goes_back_does_not_extend_a_grant() {
        let mut gate = ClipboardGate::default();
        gate.user_command(ClipboardCommand::Copy, ms(5_000));
        // Not expected of a monotonic clock, but an earlier time is not "within the window"
        // forever either: it counts as no time elapsed.
        assert!(gate.may_write(ms(4_000), false));
    }

    fn key(key: &str, modifiers: KeyboardModifiers) -> KeyboardInput {
        KeyboardInput {
            state: KeyState::Down,
            key: key.to_owned(),
            code: String::new(),
            location: KeyLocation::Standard,
            modifiers,
            repeat: false,
            is_composing: false,
        }
    }

    const META: KeyboardModifiers = KeyboardModifiers {
        alt: false,
        control: false,
        meta: true,
        shift: false,
    };
    const CONTROL: KeyboardModifiers = KeyboardModifiers {
        alt: false,
        control: true,
        meta: false,
        shift: false,
    };

    #[test]
    fn command_keys_are_clipboard_shortcuts_on_macos() {
        assert_eq!(
            clipboard_shortcut(&key("c", META), true),
            Some(ClipboardCommand::Copy)
        );
        assert_eq!(
            clipboard_shortcut(&key("x", META), true),
            Some(ClipboardCommand::Cut)
        );
        assert_eq!(
            clipboard_shortcut(&key("v", META), true),
            Some(ClipboardCommand::Paste)
        );
        // Caps Lock gives an upper-case letter.
        assert_eq!(
            clipboard_shortcut(&key("V", META), true),
            Some(ClipboardCommand::Paste)
        );
        assert_eq!(clipboard_shortcut(&key("v", CONTROL), true), None);
    }

    #[test]
    fn control_keys_are_clipboard_shortcuts_elsewhere() {
        assert_eq!(
            clipboard_shortcut(&key("v", CONTROL), false),
            Some(ClipboardCommand::Paste)
        );
        assert_eq!(clipboard_shortcut(&key("v", META), false), None);
    }

    #[test]
    fn context_menu_copies_and_pastes_are_the_users_commands() {
        assert_eq!(
            context_menu_clipboard_command(ContextMenuAction::CopyLink),
            Some(ClipboardCommand::Copy)
        );
        assert_eq!(
            context_menu_clipboard_command(ContextMenuAction::CopyImageLink),
            Some(ClipboardCommand::Copy)
        );
        assert_eq!(
            context_menu_clipboard_command(ContextMenuAction::CopyImage),
            Some(ClipboardCommand::Copy)
        );
        assert_eq!(
            context_menu_clipboard_command(ContextMenuAction::Copy),
            Some(ClipboardCommand::Copy)
        );
        assert_eq!(
            context_menu_clipboard_command(ContextMenuAction::Cut),
            Some(ClipboardCommand::Cut)
        );
        assert_eq!(
            context_menu_clipboard_command(ContextMenuAction::Paste),
            Some(ClipboardCommand::Paste)
        );
        for action in [
            ContextMenuAction::GoBack,
            ContextMenuAction::GoForward,
            ContextMenuAction::Reload,
            ContextMenuAction::OpenLinkInNewView,
            ContextMenuAction::OpenImageInNewView,
            ContextMenuAction::SelectAll,
        ] {
            assert_eq!(context_menu_clipboard_command(action), None, "{action:?}");
        }
    }

    #[test]
    fn a_held_shortcut_repeats_as_servo_repeats_the_edit() {
        let repeated = KeyboardInput {
            repeat: true,
            ..key("v", META)
        };
        assert_eq!(
            clipboard_shortcut(&repeated, true),
            Some(ClipboardCommand::Paste)
        );
    }

    #[test]
    fn other_keys_releases_and_extra_modifiers_are_not_shortcuts() {
        assert_eq!(
            clipboard_shortcut(&key("v", KeyboardModifiers::default()), true),
            None
        );
        assert_eq!(clipboard_shortcut(&key("a", META), true), None);
        let shifted = KeyboardModifiers {
            shift: true,
            ..META
        };
        assert_eq!(clipboard_shortcut(&key("V", shifted), true), None);
        let with_option = KeyboardModifiers { alt: true, ..META };
        assert_eq!(clipboard_shortcut(&key("v", with_option), true), None);
        let released = KeyboardInput {
            state: KeyState::Up,
            ..key("v", META)
        };
        assert_eq!(clipboard_shortcut(&released, true), None);
    }
}
