/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: text lane, TXT-2 T2. A clipboard request with no web view is refused on its own
// reply channel and never reaches the Servo delegate.

use std::cell::RefCell;
use std::rc::Rc;

use servo::{
    ClipboardOrigin, ClipboardRefusal, ClipboardSource, ClipboardWrite, ClipboardWriteMsg,
    ClipboardWriteReply, MercuryEmbedderMsg, ServoDelegate, TextMsg, deliver_for_test,
};
use servo_base::generic_channel::GenericCallback;

#[derive(Default)]
struct RecordingDelegate {
    seen: RefCell<Vec<String>>,
}

impl ServoDelegate for RecordingDelegate {
    fn notify_mercury_message(&self, message: MercuryEmbedderMsg) {
        self.seen.borrow_mut().push(format!("{message:?}"));
    }
}

#[test]
fn deliver_refuses_a_clipboard_request_without_a_web_view() {
    let recording = Rc::new(RecordingDelegate::default());
    let delegate: Rc<dyn ServoDelegate> = recording.clone();
    let (reply, receiver) = GenericCallback::new_blocking().expect("a callback");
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
    deliver_for_test(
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
