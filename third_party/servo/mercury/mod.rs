/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file is Mercury's own (K0 engine base, R14 section 3.4). It delivers the one
// `Mercury` message variant of each channel to the delegates and sends Mercury's messages to the
// constellation, so that a lane adds its messages in its own files and never edits `servo.rs`.
// Nothing in upstream Servo refers to it except the two match arms in `servo.rs`.

//! Delivery of Mercury's lane messages to the embedder, and the way back to the constellation.
//!
//! * [`EmbedderMsg::Mercury`](crate::EmbedderMsg::Mercury) and
//!   `ConstellationToEmbedderMsg::Mercury` both end in [`deliver`], which calls
//!   [`WebViewDelegate::notify_mercury_message`](crate::WebViewDelegate::notify_mercury_message)
//!   when the message names a web view that still exists and
//!   [`ServoDelegate::notify_mercury_message`](crate::ServoDelegate::notify_mercury_message)
//!   otherwise.
//! * [`Servo::send_mercury_message`] sends a [`MercuryEmbedderToConstellation`] message to the
//!   constellation.
//!
//! The message types of the constellation's lane files (for example `CoreEmbedderMsg`) are
//! re-exported from the crate root next to the embedder's (`CoreMsg`, `MercuryEmbedderMsg`), so an
//! embedder reaches all of them as `servo::*`.

use std::rc::Rc;

use embedder_traits::{
    ClipboardReadReply, ClipboardRefusal, ClipboardWriteReply, MercuryEmbedderMsg, TextMsg,
};

use crate::clipboard_delegate::{ClipboardReadRequest, ClipboardWriteRequest};
use log::debug;
use servo_base::id::WebViewId;
use servo_constellation_traits::EmbedderToConstellationMessage;
// Mercury: the lane files of `servo_constellation_traits::mercury` reach `servo::*` through this
// glob, so a lane that adds a payload type there never edits `lib.rs` here.
pub use servo_constellation_traits::mercury::*;

use crate::Servo;
use crate::servo_delegate::ServoDelegate;
use crate::webview::WebView;

/// Deliver a Mercury lane message: to the delegate of `webview` when the web view still exists,
/// and to the delegate of the whole `Servo` instance when the message names no web view or the web
/// view is gone. `webview_id` is only used for the log line about a vanished web view.
///
/// The message is never printed in full: its `Debug` output is only the variant path.
pub(crate) fn deliver(
    webview_id: Option<WebViewId>,
    webview: Option<WebView>,
    servo_delegate: &Rc<dyn ServoDelegate>,
    message: MercuryEmbedderMsg,
) {
    match webview {
        Some(webview) => match message {
            // Mercury: text lane, TXT-2 T2. Rich clipboard requests go to the clipboard delegate.
            MercuryEmbedderMsg::Text(TextMsg::ClipboardWrite(write)) => {
                let delegate = webview.clipboard_delegate();
                delegate.set_items(webview.clone(), ClipboardWriteRequest::from(*write));
            },
            MercuryEmbedderMsg::Text(TextMsg::ClipboardRead(read)) => {
                let delegate = webview.clipboard_delegate();
                delegate.get_items(webview.clone(), ClipboardReadRequest::from(*read));
            },
            message => webview.delegate().notify_mercury_message(webview, message),
        },
        None => {
            if let Some(webview_id) = webview_id {
                debug!("Mercury message {message:?} for gone web view {webview_id:?}");
            }
            // Mercury: text lane, TXT-2 T2. A clipboard request with no web view to answer for
            // it is refused on its own reply channel, so the caller never waits on a dropped one.
            let message = match refuse_clipboard_without_web_view(message) {
                Some(message) => message,
                None => return,
            };
            servo_delegate.notify_mercury_message(message);
        },
    }
}

/// Answer a clipboard request that has no web view with a refusal and return `None`. Any other
/// message is handed back for the Servo delegate.
fn refuse_clipboard_without_web_view(message: MercuryEmbedderMsg) -> Option<MercuryEmbedderMsg> {
    match message {
        MercuryEmbedderMsg::Text(TextMsg::ClipboardWrite(write)) => {
            if let Some(reply) = write.reply {
                let _ = reply.send(ClipboardWriteReply::Refused(ClipboardRefusal::NotAllowed));
            }
            None
        },
        MercuryEmbedderMsg::Text(TextMsg::ClipboardRead(read)) => {
            let _ = read
                .reply
                .send(ClipboardReadReply::Refused(ClipboardRefusal::NotAllowed));
            None
        },
        message => Some(message),
    }
}

impl Servo {
    /// Send a message of one of Mercury's lanes to the constellation. It is handled by the
    /// lane's function in the `mercury/` directory of `servo-constellation`.
    pub fn send_mercury_message(&self, message: MercuryEmbedderToConstellation) {
        self.constellation_proxy()
            .send(EmbedderToConstellationMessage::Mercury(message));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use embedder_traits::{
        ClipboardOrigin, ClipboardRefusal, ClipboardSource, ClipboardWrite, ClipboardWriteMsg,
        ClipboardWriteReply, CoreMsg, TextMsg,
    };
    use servo_base::id::{BrowsingContextId, PipelineNamespace, PipelineNamespaceId};

    use super::*;

    #[derive(Default)]
    struct RecordingDelegate {
        seen: RefCell<Vec<String>>,
    }

    impl ServoDelegate for RecordingDelegate {
        fn notify_mercury_message(&self, message: MercuryEmbedderMsg) {
            self.seen.borrow_mut().push(format!("{message:?}"));
        }
    }

    fn probe() -> MercuryEmbedderMsg {
        MercuryEmbedderMsg::Core(CoreMsg::Probe(0xDEAD_BEEF))
    }

    #[test]
    fn a_message_without_a_web_view_goes_to_the_servo_delegate() {
        let recording = Rc::new(RecordingDelegate::default());
        let delegate: Rc<dyn ServoDelegate> = recording.clone();
        deliver(None, None, &delegate, probe());
        assert_eq!(*recording.seen.borrow(), ["Core::Probe"]);
    }

    #[test]
    fn a_message_for_a_gone_web_view_goes_to_the_servo_delegate() {
        PipelineNamespace::install(PipelineNamespaceId(1));
        let webview_id = WebViewId::mock_for_testing(BrowsingContextId::new());
        let recording = Rc::new(RecordingDelegate::default());
        let delegate: Rc<dyn ServoDelegate> = recording.clone();
        deliver(Some(webview_id), None, &delegate, probe());
        assert_eq!(*recording.seen.borrow(), ["Core::Probe"]);
    }

    #[test]
    fn deliver_refuses_a_clipboard_request_without_a_web_view() {
        let recording = Rc::new(RecordingDelegate::default());
        let delegate: Rc<dyn ServoDelegate> = recording.clone();
        let (reply, receiver) = servo_base::generic_channel::GenericCallback::new_blocking()
            .expect("a callback");
        let write = ClipboardWriteMsg {
            write: ClipboardWrite {
                origin: ClipboardOrigin {
                    origin: "https://a.test".to_owned(),
                    top_level_origin: None,
                    is_top_level: true,
                    same_origin_with_top: true,
                    had_transient_activation: true,
                },
                source: ClipboardSource::AsyncApi,
                clear_first: true,
                items: Vec::new(),
                image: None,
            },
            reply: Some(reply),
        };
        deliver(
            None,
            None,
            &delegate,
            MercuryEmbedderMsg::Text(TextMsg::ClipboardWrite(Box::new(write))),
        );
        assert!(recording.seen.borrow().is_empty());
        assert!(matches!(
            receiver.recv(),
            Ok(ClipboardWriteReply::Refused(ClipboardRefusal::NotAllowed))
        ));
    }
}
