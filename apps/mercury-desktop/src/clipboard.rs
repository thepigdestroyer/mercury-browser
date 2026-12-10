// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

// The clipboard pages use (clipboard lane).
//
// A normal run gives the user's Cut, Copy and Paste the system clipboard, behind the engine's gate
// (`talaria_core::ClipboardGate`). Pages get `navigator.clipboard` only while `talaria_core::
// ASYNC_CLIPBOARD_OFFERED` is on (off today); then the gate also allows a page's writes after a
// user gesture and its reads only once the engine names the frame that asks. Automated runs
// (`--screenshot`, `--background`, `--import-from`) and tests get a clipboard in memory, so that
// they never read or overwrite the user's: in such a run `MERCURY_TEST_CLIPBOARD_TEXT` sets its
// starting text, for test pages that check what a page can read.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use talaria_core::{
    MemoryPasteboard, Pasteboard, PasteboardImage, PasteboardItem, TEXT_PLAIN_MIME, is_text_plain,
    mime_essence,
};
use talaria_servo::{ActivationUse, ServoRuntime};

use crate::activation::{consume_user_activation, has_user_activation};

/// The starting text of an automated run's clipboard.
pub(crate) const TEST_CLIPBOARD_TEXT_VARIABLE: &str = "MERCURY_TEST_CLIPBOARD_TEXT";

thread_local! {
    /// Until `configure` says otherwise, a run is treated as automated: never the real clipboard.
    static AUTOMATED: Cell<bool> = const { Cell::new(true) };
}

/// Called once at start, before the engine is connected.
pub(crate) fn configure(automated: bool) {
    AUTOMATED.with(|cell| cell.set(automated));
}

/// Installs the run's clipboard and the activation check in the engine.
pub(crate) fn connect(runtime: &ServoRuntime) {
    let automated = AUTOMATED.with(Cell::get);
    let seed = std::env::var(TEST_CLIPBOARD_TEXT_VARIABLE).ok();
    runtime.set_pasteboard(pasteboard(pasteboard_for_run(automated, seed)));
    runtime.set_user_activation_check(Rc::new(|tab, activation_use| match activation_use {
        ActivationUse::Peek => has_user_activation(tab, Instant::now()),
        ActivationUse::Take => consume_user_activation(tab, Instant::now()),
    }));
}

#[derive(Debug, PartialEq, Eq)]
enum PasteboardChoice {
    System,
    Memory(Option<String>),
}

fn pasteboard_for_run(automated: bool, seed: Option<String>) -> PasteboardChoice {
    if automated {
        PasteboardChoice::Memory(seed)
    } else {
        PasteboardChoice::System
    }
}

fn pasteboard(choice: PasteboardChoice) -> Rc<dyn Pasteboard> {
    match choice {
        PasteboardChoice::System => Rc::new(SystemPasteboard::default()),
        PasteboardChoice::Memory(Some(text)) => Rc::new(MemoryPasteboard::with_text(text)),
        PasteboardChoice::Memory(None) => Rc::new(MemoryPasteboard::default()),
    }
}

/// The system clipboard (`NSPasteboard.generalPasteboard` on macOS), opened at its first use.
#[derive(Default)]
struct SystemPasteboard {
    clipboard: RefCell<Option<arboard::Clipboard>>,
    /// Set once the "not available" warning has been logged: a machine without a clipboard
    /// (headless Linux, Wayland without data-control) fails at every access, and one warning per
    /// run is enough; later failures are logged at debug level.
    warned: Cell<bool>,
}

impl SystemPasteboard {
    fn with<T>(
        &self,
        action: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Option<T> {
        let mut clipboard = self.clipboard.borrow_mut();
        if clipboard.is_none() {
            match arboard::Clipboard::new() {
                Ok(opened) => *clipboard = Some(opened),
                Err(error) => {
                    if self.warned.replace(true) {
                        log::debug!("the system clipboard is not available: {error}");
                    } else {
                        log::warn!("the system clipboard is not available: {error}");
                    }
                    return None;
                }
            }
        }
        let result = action(clipboard.as_mut()?);
        result
            .map_err(|error| log::debug!("clipboard access failed: {error}"))
            .ok()
    }
}

impl Pasteboard for SystemPasteboard {
    fn read_text(&self) -> Option<String> {
        self.with(|clipboard| clipboard.get_text())
    }

    fn write_text(&self, text: &str) {
        let _written = self.with(|clipboard| clipboard.set_text(text));
    }

    fn clear(&self) {
        let _cleared = self.with(arboard::Clipboard::clear);
    }

    fn write_items(&self, items: &[PasteboardItem], image: Option<&PasteboardImage>) {
        if let Some(item) = items.iter().find(|item| is_text_plain(&item.mime)) {
            self.write_text(&String::from_utf8_lossy(&item.bytes));
            return;
        }
        if let Some(image) = image {
            let _written = self.with(|clipboard| {
                clipboard.set_image(arboard::ImageData {
                    width: image.width as usize,
                    height: image.height as usize,
                    bytes: image.rgba.clone().into(),
                })
            });
            return;
        }
        // Nothing here is writable (rich items without text, no image): keep the clipboard
        // instead of wiping it.
    }

    fn read_items(&self, mimes: &[String]) -> Vec<PasteboardItem> {
        let wants = |mime: &str| {
            mimes.is_empty()
                || mimes
                    .iter()
                    .any(|wanted| mime_essence(wanted).eq_ignore_ascii_case(mime))
        };
        let mut items = Vec::new();
        if wants(TEXT_PLAIN_MIME) {
            if let Some(text) = self.read_text() {
                items.push(PasteboardItem {
                    mime: TEXT_PLAIN_MIME.to_owned(),
                    bytes: text.into_bytes(),
                });
            }
        }
        if wants("image/png") {
            if let Some(png) = self
                .with(|clipboard| clipboard.get_image())
                .and_then(png_of_image)
            {
                items.push(PasteboardItem {
                    mime: "image/png".to_owned(),
                    bytes: png,
                });
            }
        }
        items
    }
}

/// The PNG encoding of an image from the system clipboard, for `read_items`.
fn png_of_image(image: arboard::ImageData<'_>) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &image.bytes,
            image.width as u32,
            image.height as u32,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automated_runs_get_a_clipboard_in_memory() {
        assert_eq!(
            pasteboard_for_run(true, None),
            PasteboardChoice::Memory(None)
        );
        assert_eq!(
            pasteboard_for_run(true, Some("seed".to_owned())),
            PasteboardChoice::Memory(Some("seed".to_owned()))
        );
    }

    #[test]
    fn only_a_normal_run_gets_the_system_clipboard_and_the_test_text_is_ignored_there() {
        assert_eq!(
            pasteboard_for_run(false, Some("seed".to_owned())),
            PasteboardChoice::System
        );
    }

    #[test]
    fn a_seeded_memory_clipboard_starts_with_the_text() {
        let pasteboard = pasteboard(PasteboardChoice::Memory(Some("seed".to_owned())));
        assert_eq!(pasteboard.read_text().as_deref(), Some("seed"));
        pasteboard.write_text("page");
        assert_eq!(pasteboard.read_text().as_deref(), Some("page"));
    }

    #[test]
    fn runs_are_automated_until_configured() {
        assert!(AUTOMATED.with(Cell::get));
    }
}
