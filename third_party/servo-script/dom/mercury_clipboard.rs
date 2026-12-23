/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-2, EB13 plumbing and ED16 core). The clipboard messages of the
// engine: a write or a read carries its source, its origin and, when a page waits, its reply.

//! Clipboard requests from script to the embedder (TXT-2 T3).

use embedder_traits::{
    ClipboardItem, ClipboardOrigin, ClipboardRead, ClipboardReadMsg, ClipboardReadReply,
    ClipboardRefusal, ClipboardSource, ClipboardWrite, ClipboardWriteMsg, ClipboardWriteReply,
    EmbedderMsg, MercuryEmbedderMsg, RawImage, TextMsg, clamp_items,
};
use servo_base::generic_channel::{GenericCallback, SendError};

use crate::dom::bindings::error::Error;
use crate::dom::window::Window;
use crate::script_bindings::codegen::GenericBindings::WindowBinding::WindowMethods;

/// The origin, top-level origin and frame state of the document that asks for the clipboard.
/// Serialised as the browser's own tracker expects; `"null"` for an opaque origin.
pub(crate) fn origin_of(window: &Window) -> ClipboardOrigin {
    let document = window.Document();
    let origin = document.origin().immutable().ascii_serialization().into_owned();
    let is_top_level = window.is_top_level();
    let top_document = window.top_level_document_if_local();
    let top_level_origin = if is_top_level {
        Some(origin.clone())
    } else {
        top_document
            .as_ref()
            .map(|top| top.origin().immutable().ascii_serialization().into_owned())
    };
    let same_origin_with_top = if is_top_level {
        true
    } else {
        top_document
            .as_ref()
            .is_some_and(|top| document.origin().same_origin(&top.origin()))
    };
    ClipboardOrigin {
        origin,
        top_level_origin,
        is_top_level,
        same_origin_with_top,
        had_transient_activation: window.has_transient_activation(),
    }
}

/// Maps a browser refusal to the DOM error that a page's promise rejects with.
pub(crate) fn refusal_error(_refusal: ClipboardRefusal) -> Error {
    Error::NotAllowed(None)
}

fn send_clipboard_write(
    window: &Window,
    write: ClipboardWrite,
    reply: Option<GenericCallback<ClipboardWriteReply>>,
) {
    window.send_to_embedder(EmbedderMsg::Mercury(
        Some(window.webview_id()),
        MercuryEmbedderMsg::Text(TextMsg::ClipboardWrite(Box::new(ClipboardWriteMsg {
            write,
            reply,
        }))),
    ));
}

/// A write the user asked for (Copy, Cut, a paste-through-drag-data write): no reply is awaited.
/// The items are clamped to the caps first; a write over a cap is dropped, not sent truncated.
pub(crate) fn write_user_content(
    window: &Window,
    source: ClipboardSource,
    items: Vec<ClipboardItem>,
    image: Option<RawImage>,
    clear_first: bool,
) {
    let Ok(items) = clamp_items(items) else {
        return;
    };
    let origin = origin_of(window);
    send_clipboard_write(
        window,
        ClipboardWrite {
            origin,
            source,
            clear_first,
            items,
            image,
        },
        None,
    );
}

/// Reads the clipboard for a paste the user asked for. Blocks on the reply, as the paste path
/// always did; a refusal or a dropped reply reads as no items.
pub(crate) fn read_for_paste(window: &Window) -> Vec<ClipboardItem> {
    let (reply, receiver) = match GenericCallback::new_blocking() {
        Ok(pair) => pair,
        Err(_) => return Vec::new(),
    };
    let read = ClipboardRead {
        origin: origin_of(window),
        source: ClipboardSource::UserAction,
        mimes: Vec::new(),
    };
    window.send_to_embedder(EmbedderMsg::Mercury(
        Some(window.webview_id()),
        MercuryEmbedderMsg::Text(TextMsg::ClipboardRead(Box::new(ClipboardReadMsg {
            read,
            reply,
        }))),
    ));
    match receiver.recv() {
        Ok(ClipboardReadReply::Items(items)) => items,
        _ => Vec::new(),
    }
}

/// Whether a page may use the asynchronous clipboard API: a transient activation and a document
/// same-origin with the top level (spec D7). A failed gate rejects with `NotAllowedError`
/// without asking the embedder.
pub(crate) fn async_gate_passes(window: &Window) -> bool {
    let origin = origin_of(window);
    origin.had_transient_activation && origin.same_origin_with_top
}

/// Starts a page's clipboard write. `on_reply` runs on the clipboard task source with the
/// embedder's answer, or with `Err` when the reply was dropped (the embedder gone, the tab
/// closed), so the page's promise can reject instead of waiting forever.
pub(crate) fn async_write(
    window: &Window,
    items: Vec<ClipboardItem>,
    on_reply: impl FnMut(Result<ClipboardWriteReply, SendError>) + Send + 'static,
) -> Result<(), Error> {
    let items = clamp_items(items).map_err(refusal_error)?;
    let reply = GenericCallback::new(on_reply).map_err(|_| Error::NotAllowed(None))?;
    let origin = origin_of(window);
    send_clipboard_write(
        window,
        ClipboardWrite {
            origin,
            source: ClipboardSource::AsyncApi,
            clear_first: true,
            items,
            image: None,
        },
        Some(reply),
    );
    Ok(())
}

/// Starts a page's clipboard read of the MIME types `mimes` (empty means every type). `on_reply`
/// runs as `async_write`'s does.
pub(crate) fn async_read(
    window: &Window,
    mimes: Vec<String>,
    on_reply: impl FnMut(Result<ClipboardReadReply, SendError>) + Send + 'static,
) -> Result<(), Error> {
    let reply = GenericCallback::new(on_reply).map_err(|_| Error::NotAllowed(None))?;
    let read = ClipboardRead {
        origin: origin_of(window),
        source: ClipboardSource::AsyncApi,
        mimes,
    };
    window.send_to_embedder(EmbedderMsg::Mercury(
        Some(window.webview_id()),
        MercuryEmbedderMsg::Text(TextMsg::ClipboardRead(Box::new(ClipboardReadMsg {
            read,
            reply,
        }))),
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_maps_to_not_allowed_error() {
        for refusal in [
            ClipboardRefusal::NotAllowed,
            ClipboardRefusal::NoActivation,
            ClipboardRefusal::CrossOrigin,
            ClipboardRefusal::Unavailable,
            ClipboardRefusal::TooLarge,
        ] {
            assert!(matches!(refusal_error(refusal), Error::NotAllowed(None)));
        }
    }
}
