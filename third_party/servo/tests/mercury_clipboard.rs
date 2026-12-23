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
    ClipboardAction, ClipboardDelegate, ClipboardItem, ClipboardRead, ClipboardReadRequest,
    ClipboardSource, ClipboardWrite, ClipboardWriteRequest, InputEvent, JSValue,
    MercuryEmbedderMsg, MouseButton, Preferences, StringRequest, WebView, WebViewBuilder,
    WebViewDelegate,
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
    /// The text held by the string-only clipboard methods (Copy Link and the like).
    text: RefCell<String>,
    /// What a read is answered with (empty: nothing on the clipboard).
    read_answer: Vec<ClipboardItem>,
    drop_replies: bool,
}

impl ClipboardDelegate for ClipboardRecorder {
    fn clear(&self, _webview: WebView) {
        self.text.borrow_mut().clear();
    }

    fn get_text(&self, _webview: WebView, request: StringRequest) {
        request.success(self.text.borrow().clone());
    }

    fn set_text(&self, _webview: WebView, new_contents: String) {
        *self.text.borrow_mut() = new_contents;
    }

    fn set_items(&self, _webview: WebView, request: ClipboardWriteRequest) {
        self.writes.borrow_mut().push(request.write().clone());
        if self.drop_replies {
            // Dropped unanswered on purpose: the request's `Drop` refuses the write.
            return;
        }
        request.accept();
    }

    fn get_items(&self, _webview: WebView, request: ClipboardReadRequest) {
        self.reads.borrow_mut().push(request.read().clone());
        if self.drop_replies {
            return;
        }
        request.items(self.read_answer.clone());
    }
}

impl WebViewDelegate for ClipboardRecorder {
    // The ready-wait of the test helper spins until a frame is ready; only the inner delegate
    // records that flag.
    fn notify_new_frame_ready(&self, webview: WebView) {
        self.inner.notify_new_frame_ready(webview);
    }

    fn notify_mercury_message(&self, webview: WebView, message: MercuryEmbedderMsg) {
        self.inner.notify_mercury_message(webview, message);
    }

    // The context-menu test reads the controls out of the inner delegate.
    fn show_embedder_control(&self, webview: WebView, control: servo::EmbedderControl) {
        self.inner.show_embedder_control(webview, control);
    }

    fn hide_embedder_control(&self, webview: WebView, id: servo::EmbedderControlId) {
        self.inner.hide_embedder_control(webview, id);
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
            .clipboard_delegate(recorder.clone())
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

// A dropped reply (the embedder forgets the request, or the tab is gone) rejects the page's
// promise through the request's `Drop` instead of leaving it pending.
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
        "document.getElementById('b').addEventListener('click', () => {\
           navigator.clipboard.writeText('x').then(\
             () => window.clipboardResult = 'resolved',\
             e => window.clipboardResult = e.name);\
         })",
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

/// Runs `script`, whose completion value is a promise, and returns the string it settles with:
/// `value:<v>` when it fulfils with a string, `error:<name>` when it rejects.
fn settle(test: &ClipboardTest, script: &str) -> JSValue {
    test.evaluate(&format!(
        "window.clipboardResult = 'pending';\
         ({script}).then(\
           v => window.clipboardResult = 'value:' + v,\
           e => window.clipboardResult = 'error:' + e.name);"
    ));
    test.servo_test
        .spin(|| test.evaluate("window.clipboardResult") == JSValue::String("pending".into()));
    test.evaluate("window.clipboardResult")
}

#[test]
fn writetext_without_activation_is_refused_by_the_engine() {
    let test = ClipboardTest::new("<body></body>");
    let result = settle(&test, "navigator.clipboard.writeText('x')");
    assert_eq!(result, JSValue::String("error:NotAllowedError".into()));
    assert!(test.recorder.writes.borrow().is_empty());
}

#[test]
fn writetext_in_a_cross_origin_iframe_is_refused() {
    // A data: iframe is opaque-origin, so the parent cannot script into it: the page inside
    // runs the write and posts its promise's outcome back.
    let test = ClipboardTest::new(
        "<iframe src='data:text/html,<script>\
           navigator.clipboard.writeText(%22x%22).then(\
             () => parent.postMessage(%22resolved%22, %22*%22),\
             e => parent.postMessage(e.name, %22*%22))\
         </script>'></iframe>\
         <script>window.clipboardResult = 'pending';\
           window.addEventListener('message', e => window.clipboardResult = e.data);</script>",
    );
    test.servo_test
        .spin(|| test.evaluate("window.clipboardResult") == JSValue::String("pending".into()));
    let result = test.evaluate("window.clipboardResult");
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

fn item(items: &[ClipboardItem], mime: &str) -> Option<String> {
    items
        .iter()
        .find(|item| item.mime == mime)
        .map(|item| String::from_utf8_lossy(&item.bytes).into_owned())
}

#[test]
fn copy_of_bold_text_has_text_html_with_b() {
    let test = ClipboardTest::new("<p>one <b id=b>two</b> three</p>");
    test.evaluate("document.getSelection().selectAllChildren(document.getElementById('b'))");
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("a copy sends one write");
    assert_eq!(item(&write.items, "text/plain").as_deref(), Some("two"));
    let html = item(&write.items, "text/html").expect("a copy of a selection sends HTML");
    assert!(html.contains("<b>two</b>"), "{html}");
    assert!(html.contains("<meta charset"), "{html}");
}

#[test]
fn copy_across_inline_markup_keeps_the_markup() {
    let test = ClipboardTest::new("<p id=p>a<i>b</i>c</p>");
    test.evaluate("document.getSelection().selectAllChildren(document.getElementById('p'))");
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("a copy sends one write");
    let html = item(&write.items, "text/html").expect("a copy of a selection sends HTML");
    assert!(html.contains("<i>b</i>"), "{html}");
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
    assert_eq!(item(&write.items, "text/plain").as_deref(), Some("hello"));
    assert_eq!(item(&write.items, "text/html"), None);
}

#[test]
fn copy_in_a_password_field_sends_nothing() {
    let test = ClipboardTest::new("<input type=password id=p value=secret>");
    test.evaluate("document.getElementById('p').focus(); document.getElementById('p').select()");
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Copy));
    // A later script runs after the input event was handled (same script thread, in order), so
    // the assertion cannot pass before the copy was processed.
    let _ = test.evaluate("1");
    assert!(test.recorder.writes.borrow().is_empty());
}

fn select_range(test: &ClipboardTest, id: &str, start: u32, end: u32) {
    test.evaluate(&format!(
        "(() => {{ let e = document.getElementById('{id}'); e.focus();\
          let r = document.createRange(); r.setStart(e.firstChild, {start});\
          r.setEnd(e.firstChild, {end});\
          let s = document.getSelection(); s.removeAllRanges(); s.addRange(r); }})()"
    ));
}

#[test]
fn cut_in_contenteditable_removes_the_selection() {
    let test = ClipboardTest::new("<div contenteditable id=e>hello</div>");
    select_range(&test, "e", 1, 4);
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Cut));
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("a cut sends one write");
    assert_eq!(item(&write.items, "text/plain").as_deref(), Some("ell"));
    drop(writes);
    // The write is sent before the selection is removed: synchronise with the script thread
    // before checking the document.
    let _ = test.evaluate("1");
    assert_eq!(
        test.evaluate("document.getElementById('e').textContent"),
        JSValue::String("ho".into())
    );
}

#[test]
fn paste_text_into_contenteditable_inserts_it() {
    let test = ClipboardTest::with_recorder(
        "<div contenteditable id=e>hello</div>",
        ClipboardRecorder {
            read_answer: vec![ClipboardItem {
                mime: "text/plain".to_owned(),
                bytes: b"XY".to_vec(),
            }],
            ..ClipboardRecorder::default()
        },
    );
    select_range(&test, "e", 1, 1);
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Paste));
    test.servo_test
        .spin(|| test.recorder.reads.borrow().is_empty());
    test.servo_test.spin(|| {
        test.evaluate("document.getElementById('e').textContent")
            .eq(&JSValue::String("hello".into()))
    });
    assert_eq!(
        test.evaluate("document.getElementById('e').textContent"),
        JSValue::String("hXYello".into())
    );
}

#[test]
fn write_with_a_clipboard_item_sends_text_and_html() {
    let test = ClipboardTest::new("<button id=b style='width:400px;height:400px'>x</button>");
    test.evaluate(
        "document.getElementById('b').addEventListener('click', () => {\
           let item = new ClipboardItem({\
             'text/plain': new Blob(['a'], {type: 'text/plain'}),\
             'text/html': new Blob(['<b>a</b>'], {type: 'text/html'})});\
           navigator.clipboard.write([item]).then(\
             () => window.writeResult = 'resolved', e => window.writeResult = e.name);\
         })",
    );
    click_at_point(&test.webview, Point2D::new(50., 50.), MouseButton::Primary);
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("a write sends one write");
    assert_eq!(write.source, ClipboardSource::AsyncApi);
    assert_eq!(item(&write.items, "text/plain").as_deref(), Some("a"));
    assert_eq!(item(&write.items, "text/html").as_deref(), Some("<b>a</b>"));
}

#[test]
fn write_with_an_unsupported_type_rejects() {
    let test = ClipboardTest::new("<button id=b style='width:400px;height:400px'>x</button>");
    test.evaluate(
        "document.getElementById('b').addEventListener('click', () => {\
           let item = new ClipboardItem({'application/x-foo': new Blob(['x'])});\
           navigator.clipboard.write([item]).then(\
             () => window.writeResult = 'resolved', e => window.writeResult = e.name);\
         })",
    );
    click_at_point(&test.webview, Point2D::new(50., 50.), MouseButton::Primary);
    test.servo_test.spin(|| {
        test.evaluate("window.writeResult === undefined")
            .eq(&JSValue::Boolean(true))
    });
    assert_eq!(
        test.evaluate("window.writeResult"),
        JSValue::String("NotAllowedError".into())
    );
    assert!(test.recorder.writes.borrow().is_empty());
}

#[test]
fn read_returns_the_types_the_delegate_gave() {
    let test = ClipboardTest::with_recorder(
        "<button id=b style='width:400px;height:400px'>x</button>",
        ClipboardRecorder {
            read_answer: vec![
                ClipboardItem {
                    mime: "text/plain".to_owned(),
                    bytes: b"p".to_vec(),
                },
                ClipboardItem {
                    mime: "text/html".to_owned(),
                    bytes: b"<i>h</i>".to_vec(),
                },
            ],
            ..ClipboardRecorder::default()
        },
    );
    test.evaluate(
        "document.getElementById('b').addEventListener('click', () => {\
           navigator.clipboard.read().then(async items => {\
             window.readTypes = items[0].types.join(',');\
             window.readHtml = await (await items[0].getType('text/html')).text();\
           }, e => window.readError = e.name);\
         })",
    );
    click_at_point(&test.webview, Point2D::new(50., 50.), MouseButton::Primary);
    test.servo_test.spin(|| {
        test.evaluate("window.readHtml === undefined")
            .eq(&JSValue::Boolean(true))
    });
    let types = test.evaluate("window.readTypes");
    let JSValue::String(types) = types else {
        panic!("types should be a string, got {types:?}");
    };
    assert!(types.contains("text/plain"), "{types}");
    assert!(types.contains("text/html"), "{types}");
    assert_eq!(
        test.evaluate("window.readHtml"),
        JSValue::String("<i>h</i>".into())
    );
}

#[test]
fn paste_event_sees_sanitised_html() {
    let test = ClipboardTest::with_recorder(
        "<div contenteditable id=e onpaste=\"window.seen = event.clipboardData.getData('text/html')\">hello</div>",
        ClipboardRecorder {
            read_answer: vec![ClipboardItem {
                mime: "text/html".to_owned(),
                bytes: b"<b onclick=alert(1)>x</b><script>y</script>".to_vec(),
            }],
            ..ClipboardRecorder::default()
        },
    );
    select_range(&test, "e", 1, 1);
    test.webview
        .notify_input_event(InputEvent::EditingAction(ClipboardAction::Paste));
    test.servo_test
        .spin(|| test.recorder.reads.borrow().is_empty());
    test.servo_test.spin(|| {
        test.evaluate("window.seen === undefined")
            .eq(&JSValue::Boolean(true))
    });
    let seen = test.evaluate("window.seen");
    let JSValue::String(seen) = seen else {
        panic!("the paste handler should have seen a string, got {seen:?}");
    };
    assert!(seen.contains("<b>x</b>"), "{seen}");
    assert!(!seen.contains("onclick"), "{seen}");
    assert!(!seen.contains("script"), "{seen}");
}

#[test]
fn write_of_an_empty_sequence_rejects_with_type_error() {
    let test = ClipboardTest::new("<body></body>");
    let result = settle(&test, "navigator.clipboard.write([])");
    assert_eq!(result, JSValue::String("error:TypeError".into()));
    assert!(test.recorder.writes.borrow().is_empty());
}

#[test]
fn write_of_an_oversized_blob_rejects_without_sending_it() {
    let test = ClipboardTest::new("<button id=b style='width:400px;height:400px'>x</button>");
    test.evaluate(
        "document.getElementById('b').addEventListener('click', () => {\
           let big = new Blob([new Uint8Array(9 * 1024 * 1024)], {type: 'text/plain'});\
           let item = new ClipboardItem({'text/plain': big});\
           navigator.clipboard.write([item]).then(\
             () => window.writeResult = 'resolved', e => window.writeResult = e.name);\
         })",
    );
    click_at_point(&test.webview, Point2D::new(50., 50.), MouseButton::Primary);
    test.servo_test.spin(|| {
        test.evaluate("window.writeResult === undefined")
            .eq(&JSValue::Boolean(true))
    });
    assert_eq!(
        test.evaluate("window.writeResult"),
        JSValue::String("NotAllowedError".into())
    );
    assert!(test.recorder.writes.borrow().is_empty());
}

/// The context menu shown after a secondary click at `point`, taken out of the delegate.
fn open_context_menu(test: &ClipboardTest, point: servo::DevicePoint) -> servo::ContextMenu {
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
fn copy_image_sends_raw_pixels() {
    // A 2x2 RGBA PNG.
    let test = ClipboardTest::new(
        "<body style='margin:0'><img id=i width=50 height=50 \
         src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAEklEQVR4nGP4z8DwHwyBNBgAAEnICff5q7YNAAAAAElFTkSuQmCC'>\
         </body>",
    );
    // The image decodes asynchronously: wait for its load event, then for two frames so it is
    // painted (and has raster data) before the context menu asks for it.
    test.evaluate(
        "window.imageLoaded = false; \
         let img = document.getElementById('i'); \
         if (img.complete) { window.imageLoaded = true; } \
         else { img.addEventListener('load', () => window.imageLoaded = true); }",
    );
    test.servo_test
        .spin(|| test.evaluate("window.imageLoaded") != JSValue::Boolean(true));
    test.evaluate(
        "window.imagePainted = false; \
         requestAnimationFrame(() => requestAnimationFrame(() => window.imagePainted = true));",
    );
    test.servo_test
        .spin(|| test.evaluate("window.imagePainted") != JSValue::Boolean(true));
    let menu = open_context_menu(&test, servo::DevicePoint::new(10., 10.));
    menu.select(servo::ContextMenuAction::CopyImage);
    test.servo_test
        .spin(|| test.recorder.writes.borrow().is_empty());
    let writes = test.recorder.writes.borrow();
    let write = writes.first().expect("Copy Image sends one write");
    let image = write.image.as_ref().expect("the pixels travel as an image");
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(image.rgba.len(), 16);
}
