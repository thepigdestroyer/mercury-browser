/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-2, EB13 and ED16). The clipboard requests of script to the embedder:
// the source, the origin, the gates and the replies of a write or a read (TXT-2 T3). Run by
// `make engine-tests`.

//! Mercury clipboard tests: a copy's source, a paste's read, the gates of `writeText` and `readText`, and
//! dropped replies.
mod common;

use std::cell::RefCell;
use std::rc::Rc;

use euclid::Point2D;
use servo::{
    ClipboardAction, ClipboardItem, ClipboardRead, ClipboardReadReply, ClipboardSource,
    ClipboardWrite, ClipboardWriteReply, InputEvent, JSValue, MercuryEmbedderMsg, MouseButton,
    Preferences, TextMsg, WebView, WebViewBuilder, WebViewDelegate,
};
use url::Url;

use crate::common::{
    ServoTest, WebViewDelegateImpl, click_at_point, evaluate_javascript,
    show_webview_and_wait_for_rendering_to_be_ready,
};

/// Records the clipboard requests the text lane sends, and answers their replies unless
/// `drop_replies` is set, in which case a reply is dropped to test the page's rejection.
#[derive(Default)]
struct ClipboardRecorder {
    inner: Rc<WebViewDelegateImpl>,
    writes: RefCell<Vec<ClipboardWrite>>,
    reads: RefCell<Vec<ClipboardRead>>,
    drop_replies: bool,
}

impl WebViewDelegate for ClipboardRecorder {
    fn notify_mercury_message(&self, webview: WebView, message: MercuryEmbedderMsg) {
        match message {
            MercuryEmbedderMsg::Text(TextMsg::ClipboardWrite(msg)) => {
                self.writes.borrow_mut().push(msg.write.clone());
                if let Some(reply) = msg.reply {
                    if !self.drop_replies {
                        let _ = reply.send(ClipboardWriteReply::Written);
                    }
                }
            },
            MercuryEmbedderMsg::Text(TextMsg::ClipboardRead(msg)) => {
                self.reads.borrow_mut().push(msg.read.clone());
                if !self.drop_replies {
                    let _ = msg.reply.send(ClipboardReadReply::Items(Vec::new()));
                }
            },
            other => self.inner.notify_mercury_message(webview, other),
        }
    }
}

struct ClipboardTest {
    servo_test: ServoTest,
    webview: WebView,
    recorder: Rc<ClipboardRecorder>,
}

impl ClipboardTest {
    fn new(body: &str) -> Self {
        Self::with_recorder(body, ClipboardRecorder::default())
    }

    fn with_recorder(body: &str, recorder: ClipboardRecorder) -> Self {
        let servo_test = ServoTest::new_with_builder(|builder| {
            builder.preferences(Preferences {
                dom_async_clipboard_enabled: true,
                dom_exec_command_enabled: true,
                ..Preferences::default()
            })
        });
        let recorder = Rc::new(recorder);
        let url = Url::parse(&format!("data:text/html,{body}")).unwrap();
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .url(url)
            .delegate(recorder.clone())
            .build();
        show_webview_and_wait_for_rendering_to_be_ready(&servo_test, &webview, &recorder.inner);
        Self {
            servo_test,
            webview,
            recorder,
        }
    }

    fn evaluate(&self, script: &str) -> JSValue {
        evaluate_javascript(&self.servo_test, self.webview.clone(), script).unwrap()
    }
}

fn text_plain(items: &[ClipboardItem]) -> Option<String> {
    items
        .iter()
        .find(|item| item.mime == "text/plain")
        .map(|item| String::from_utf8_lossy(&item.bytes).into_owned())
}

#[test]
fn user_copy_sends_text_plain_with_source_user_action() {
    let test = ClipboardTest::new("<p id=a>hello</p>");
    test.evaluate("document.getSelection().selectAllChildren(document.getElementById('a'))");
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("a copy sends one write");
    assert_eq!(write.source, ClipboardSource::UserAction);
    assert_eq!(text_plain(&write.items).as_deref(), Some("hello"));
}

#[test]
fn user_paste_into_textarea_reads_with_source_user_action() {
    let test = ClipboardTest::new("<textarea id=t></textarea>");
    test.evaluate("document.getElementById('t').focus()");
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Paste));
    test.servo_test
        .spin(|| test.recorder.reads.borrow().is_empty());
    let reads = test.recorder.reads.borrow();
    let read = reads.first().expect("a paste sends one read");
    assert_eq!(read.source, ClipboardSource::UserAction);
}

#[test]
fn a_dropped_reply_rejects() {
    let test = ClipboardTest::with_recorder(
        "<button id=b style='width:400px;height:400px'>x</button>",
        ClipboardRecorder {
            drop_replies: true,
            ..ClipboardRecorder::default()
        },
    );
    test.evaluate(
        "document.getElementById('b').onclick = () => navigator.clipboard.writeText('x')\
           .then(() => window.clipboardResult = 'resolved', e => window.clipboardResult = e.name)",
    );
    // A real mouse click, not `element.click()`: only the former gives transient activation.
    click_at_point(&test.webview, Point2D::new(50., 50.), MouseButton::Primary);
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    // A dropped reply rejects the page's promise instead of leaving it pending.
    test.servo_test
        .spin(|| test.evaluate("window.clipboardResult || ''") == JSValue::String("".into()));
    let result = test.evaluate("window.clipboardResult");
    assert_eq!(result, JSValue::String("NotAllowedError".into()));
}

#[test]
fn writetext_without_activation_is_refused_by_the_engine() {
    let test = ClipboardTest::new("<body></body>");
    let result =
        test.evaluate("navigator.clipboard.writeText('x').then(() => 'resolved', e => e.name)");
    assert_eq!(result, JSValue::String("NotAllowedError".into()));
    assert!(test.recorder.writes.borrow().is_empty());
}

#[test]
fn writetext_in_a_cross_origin_iframe_is_refused() {
    let test = ClipboardTest::new("<iframe src='data:text/html,<body></body>'></iframe>");
    let result = test.evaluate(
        "document.querySelector('iframe').contentWindow.navigator.clipboard\
         .writeText('x').then(() => 'resolved', e => e.name)",
    );
    assert_eq!(result, JSValue::String("NotAllowedError".into()));
    assert!(test.recorder.writes.borrow().is_empty());
}

#[test]
fn readtext_after_click_reaches_the_delegate_with_origin() {
    let test = ClipboardTest::new("<button id=b style='width:400px;height:400px'>x</button>");
    // A real mouse click gives the window transient activation; the read then passes the gate.
    test.evaluate(
        "document.getElementById('b').addEventListener('click', \
           () => navigator.clipboard.readText().catch(() => ''))",
    );
    click_at_point(&test.webview, Point2D::new(50., 50.), MouseButton::Primary);
    test.servo_test
        .spin(|| test.recorder.reads.borrow().is_empty());
    let reads = test.recorder.reads.borrow();
    let read = reads.first().expect("a readText sends one read");
    assert!(read.origin.same_origin_with_top);
    assert!(read.origin.had_transient_activation);
}
