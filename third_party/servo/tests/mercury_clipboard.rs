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
    /// What a read is answered with (empty by default).
    read_items: Vec<ClipboardItem>,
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
                    let _ = msg
                        .reply
                        .send(ClipboardReadReply::Items(self.read_items.clone()));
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
    item_of(items, "text/plain")
}

fn text_html(items: &[ClipboardItem]) -> Option<String> {
    item_of(items, "text/html")
}

fn item_of(items: &[ClipboardItem], mime: &str) -> Option<String> {
    items
        .iter()
        .find(|item| item.mime == mime)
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

/// Selects the contents of `selector` (a text node's parent) in the document.
fn select_contents(test: &ClipboardTest, selector: &str) {
    test.evaluate(&format!(
        "let r = document.createRange(); \
         r.selectNodeContents(document.querySelector('{selector}')); \
         getSelection().removeAllRanges(); getSelection().addRange(r);"
    ));
}

/// The context menu shown after a secondary click at `point`, taken out of the delegate.
fn open_context_menu(
    test: &ClipboardTest,
    point: Point2D<f32, euclid::UnknownUnit>,
) -> servo::ContextMenu {
    click_at_point(&test.webview, point, MouseButton::Secondary);
    let delegate = Rc::clone(&test.recorder.inner);
    test.servo_test.spin(move || {
        !delegate
            .controls_shown
            .borrow()
            .iter()
            .any(|control| matches!(control, servo::EmbedderControl::ContextMenu(_)))
    });
    let mut controls = test.recorder.inner.controls_shown.borrow_mut();
    let index = controls
        .iter()
        .position(|control| matches!(control, servo::EmbedderControl::ContextMenu(_)))
        .expect("a context menu");
    let servo::EmbedderControl::ContextMenu(menu) = controls.remove(index) else {
        unreachable!("just found a context menu")
    };
    menu
}

#[test]
fn copy_of_bold_text_has_text_html_with_b() {
    let test = ClipboardTest::new("<p>one <b id=b>two</b> three</p>");
    select_contents(&test, "#b");
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("a copy sends one write");
    assert_eq!(text_plain(&write.items).as_deref(), Some("two"));
    let html = text_html(&write.items).expect("the copy has HTML");
    assert!(html.contains("<b>two</b>"), "html: {html}");
    assert!(html.contains("<meta charset"), "html: {html}");
}

#[test]
fn copy_across_inline_markup_keeps_the_markup() {
    let test = ClipboardTest::new("<p id=p>a<i>b</i>c</p>");
    select_contents(&test, "#p");
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("a copy sends one write");
    assert_eq!(text_plain(&write.items).as_deref(), Some("abc"));
    let html = text_html(&write.items).expect("the copy has HTML");
    assert!(html.contains("<i>b</i>"), "html: {html}");
}

#[test]
fn copy_of_a_text_field_selection_is_text_only() {
    let test = ClipboardTest::new("<textarea id=t>hello</textarea>");
    test.evaluate("document.getElementById('t').focus(); document.getElementById('t').select()");
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("a copy sends one write");
    assert_eq!(text_plain(&write.items).as_deref(), Some("hello"));
    assert!(text_html(&write.items).is_none());
}

#[test]
fn copy_in_a_password_field_sends_nothing() {
    let test = ClipboardTest::new("<input id=p type=password value=hunter2>");
    test.evaluate("document.getElementById('p').focus(); document.getElementById('p').select()");
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
    // A later script runs after the input event was handled (same script thread, in order).
    test.evaluate("1");
    assert!(test.recorder.writes.borrow().is_empty());
}

#[test]
fn copy_image_sends_raw_pixels() {
    // A 2x2 RGBA PNG.
    let test = ClipboardTest::new(
        "<body style='margin:0'><img id=i width=50 height=50 \
         src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAEklEQVR4nGP4z8DwHwyBNBgAAEnICff5q7YNAAAAAElFTkSuQmCC'>\
         </body>",
    );
    // The image decodes asynchronously: wait until it is complete.
    test.servo_test.spin(|| {
        test.evaluate(
            "document.getElementById('i').complete && document.getElementById('i').naturalWidth",
        ) != JSValue::Number(0.)
    });
    let mut menu = open_context_menu(&test, Point2D::new(10., 10.));
    menu.select(servo::ContextMenuAction::CopyImage);
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("Copy Image sends one write");
    let image = write.image.as_ref().expect("the pixels travel as an image");
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(image.rgba.len(), 16);
}

#[test]
fn cut_in_contenteditable_removes_the_selection() {
    let test = ClipboardTest::new("<div id=e contenteditable>hello</div>");
    test.evaluate(
        "let e = document.getElementById('e'); e.focus(); \
         let r = document.createRange(); \
         r.setStart(e.firstChild, 1); r.setEnd(e.firstChild, 4); \
         getSelection().removeAllRanges(); getSelection().addRange(r);",
    );
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Cut));
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("a cut sends one write");
    assert_eq!(text_plain(&write.items).as_deref(), Some("ell"));
    drop(writes);
    test.servo_test.spin(|| {
        test.evaluate("document.getElementById('e').textContent") == JSValue::String("ho".into())
    });
    assert_eq!(
        test.evaluate("document.getElementById('e').textContent"),
        JSValue::String("ho".into())
    );
}

#[test]
fn paste_text_into_contenteditable_inserts_it() {
    let test = ClipboardTest::with_recorder(
        "<div id=e contenteditable>hello</div>",
        ClipboardRecorder {
            read_items: vec![ClipboardItem {
                mime: "text/plain".to_owned(),
                bytes: b"XY".to_vec(),
            }],
            ..ClipboardRecorder::default()
        },
    );
    test.evaluate(
        "let e = document.getElementById('e'); e.focus(); \
         let r = document.createRange(); r.setStart(e.firstChild, 1); r.collapse(true); \
         getSelection().removeAllRanges(); getSelection().addRange(r);",
    );
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Paste));
    test.servo_test.spin(|| {
        test.evaluate("document.getElementById('e').textContent")
            == JSValue::String("hXYello".into())
    });
    assert_eq!(
        test.evaluate("document.getElementById('e').textContent"),
        JSValue::String("hXYello".into())
    );
}

#[test]
fn paste_event_sees_sanitised_html() {
    let test = ClipboardTest::with_recorder(
        "<div id=e contenteditable>hello</div>",
        ClipboardRecorder {
            read_items: vec![ClipboardItem {
                mime: "text/html".to_owned(),
                bytes: b"<b onclick=alert(1)>x</b><script>y</script>".to_vec(),
            }],
            ..ClipboardRecorder::default()
        },
    );
    test.evaluate(
        "document.addEventListener('paste', event => { \
           window.pastedHtml = event.clipboardData.getData('text/html'); \
           event.preventDefault(); \
         }); \
         let e = document.getElementById('e'); e.focus();",
    );
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Paste));
    test.servo_test
        .spin(|| test.evaluate("window.pastedHtml || ''") == JSValue::String("".into()));
    let JSValue::String(html) = test.evaluate("window.pastedHtml") else {
        panic!("the page's paste handler recorded no HTML");
    };
    assert!(html.contains("<b>x</b>"), "html: {html}");
    assert!(!html.contains("onclick"), "html: {html}");
    assert!(!html.contains("script"), "html: {html}");
}
