/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-2, ED15). The date and time pickers, `showPicker()` and the
// validation message, kept out of Servo's own tests so that a Servo bump does not conflict with
// them. Run by `make engine-tests`.

//! Mercury form tests: picker requests and answers, `showPicker` errors, the validation message.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

// Mercury: the picker, validation and embedder-control types of these tests (ED15).
use servo::{
    DateTimeKind, DateTimePicker, EmbedderControl, FieldFocus, JSValue, MercuryEmbedderMsg,
    MouseButton, PasswordSubmission, Preferences, TextMsg, WebView, WebViewBuilder,
    WebViewDelegate,
};
use url::Url;
use webrender_api::units::DevicePoint;

use crate::common::{
    ServoTest, WebViewDelegateImpl, click_at_point, evaluate_javascript,
    show_webview_and_wait_for_rendering_to_be_ready,
};

// Mercury: `execCommand` (the value is set and the events fire through it) and the
// `showPicker()` backport need their prefs on.
fn form_preferences() -> Preferences {
    Preferences {
        dom_exec_command_enabled: true,
        ..Preferences::default()
    }
}

/// Records the form messages of the text lane (a focused field, a submitted password form)
/// and forwards everything else to the inner delegate.
#[derive(Default)]
struct FormRecorder {
    inner: Rc<WebViewDelegateImpl>,
    focuses: RefCell<Vec<FieldFocus>>,
    submissions: RefCell<Vec<PasswordSubmission>>,
}

impl WebViewDelegate for FormRecorder {
    fn notify_new_frame_ready(&self, webview: WebView) {
        self.inner.notify_new_frame_ready(webview);
    }

    fn show_embedder_control(&self, webview: WebView, control: EmbedderControl) {
        self.inner.show_embedder_control(webview, control);
    }

    fn hide_embedder_control(&self, webview: WebView, id: servo::EmbedderControlId) {
        self.inner.hide_embedder_control(webview, id);
    }

    fn notify_mercury_message(&self, webview: WebView, message: MercuryEmbedderMsg) {
        match message {
            MercuryEmbedderMsg::Text(TextMsg::FieldFocus(focus)) => {
                self.focuses.borrow_mut().push(*focus)
            },
            MercuryEmbedderMsg::Text(TextMsg::PasswordSubmitted(submission)) => {
                self.submissions.borrow_mut().push(*submission)
            },
            other => self.inner.notify_mercury_message(webview, other),
        }
    }
}

struct FormTest {
    servo_test: ServoTest,
    webview: WebView,
    delegate: Rc<WebViewDelegateImpl>,
    recorder: Rc<FormRecorder>,
}

impl FormTest {
    fn new(body: &str) -> Self {
        let servo_test =
            ServoTest::new_with_builder(|builder| builder.preferences(form_preferences()));
        let recorder = Rc::new(FormRecorder::default());
        let delegate = Rc::clone(&recorder.inner);
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .delegate(recorder.clone())
            .url(Url::parse(format!("data:text/html,{body}").as_str()).unwrap())
            .build();
        show_webview_and_wait_for_rendering_to_be_ready(&servo_test, &webview, &delegate);
        Self {
            servo_test,
            webview,
            delegate,
            recorder,
        }
    }

    fn evaluate(&self, script: &str) -> Option<JSValue> {
        evaluate_javascript(&self.servo_test, self.webview.clone(), script).ok()
    }

    /// Clicks at `point` and returns the first control of the kind `take` accepts.
    fn click_and_take<T>(
        &self,
        point: DevicePoint,
        take: impl Fn(EmbedderControl) -> Result<T, EmbedderControl>,
    ) -> T {
        click_at_point(&self.webview, point, MouseButton::Primary);
        let delegate = Rc::clone(&self.delegate);
        self.servo_test.spin(move || {
            !delegate.controls_shown.borrow().iter().any(|control| {
                matches!(
                    control,
                    EmbedderControl::DateTimePicker(_) | EmbedderControl::ValidationBubble(_)
                )
            })
        });
        let mut controls = self.delegate.controls_shown.borrow_mut();
        let index = controls
            .iter()
            .position(|control| {
                matches!(
                    control,
                    EmbedderControl::DateTimePicker(_) | EmbedderControl::ValidationBubble(_)
                )
            })
            .expect("a picker or validation control");
        let control = controls.remove(index);
        match take(control) {
            Ok(taken) => taken,
            Err(_) => panic!("the control was not of the expected kind"),
        }
    }

    /// Clicks the middle of an element like a user does. A picker needs a user activation, which
    /// `click()` from a script does not give.
    fn click_element(&self, id: &str) {
        let coordinate = |script: &str| {
            let script = format!(
                "(() => {{ const r = document.getElementById('{id}').getBoundingClientRect(); \
                 return {script}; }})()"
            );
            match self.evaluate(&script) {
                Some(JSValue::Number(value)) => value as f32,
                other => panic!("no position for {id}: {other:?}"),
            }
        };
        let point = DevicePoint::new(
            coordinate("r.x + r.width / 2"),
            coordinate("r.y + r.height / 2"),
        );
        click_at_point(&self.webview, point, MouseButton::Primary);
    }

    fn click_date_input(&self) -> DateTimePicker {
        self.click_element("d");
        self.take_picker()
    }

    fn take_picker(&self) -> DateTimePicker {
        let delegate = Rc::clone(&self.delegate);
        self.servo_test.spin(move || {
            !delegate
                .controls_shown
                .borrow()
                .iter()
                .any(|control| matches!(control, EmbedderControl::DateTimePicker(_)))
        });
        let mut controls = self.delegate.controls_shown.borrow_mut();
        let index = controls
            .iter()
            .position(|control| matches!(control, EmbedderControl::DateTimePicker(_)))
            .expect("a date-time picker");
        let EmbedderControl::DateTimePicker(picker) = controls.remove(index) else {
            unreachable!("just found a date-time picker")
        };
        picker
    }
}

#[test]
fn clicking_a_date_input_requests_a_picker() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id=d type=date value=2026-11-22 min=2026-01-01 style='font-size:20px;width:200px'>\
         </body>",
    );
    let picker = test.click_date_input();
    let request = picker.request();
    assert_eq!(request.kind, DateTimeKind::Date);
    assert_eq!(request.value, "2026-11-22");
    assert_eq!(request.min.as_deref(), Some("2026-01-01"));
}

#[test]
fn a_picker_answer_sets_the_value_and_fires_input_then_change() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id=d type=date value=2026-11-22 style='font-size:20px;width:200px'>\
         <script>window.events = []; \
           d.addEventListener('input', () => events.push('input')); \
           d.addEventListener('change', () => events.push('change'));</script></body>",
    );
    let picker = test.click_date_input();
    picker.submit(Some("2026-12-01".to_owned()));
    test.servo_test
        .spin(|| test.evaluate("d.value") != Some(JSValue::String("2026-12-01".into())));
    assert_eq!(
        test.evaluate("d.value"),
        Some(JSValue::String("2026-12-01".into()))
    );
    assert_eq!(
        test.evaluate("events.join(',')"),
        Some(JSValue::String("input,change".into()))
    );
}

#[test]
fn a_dismissed_picker_changes_nothing() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id=d type=date value=2026-11-22 style='font-size:20px;width:200px'>\
         <script>window.events = []; \
           d.addEventListener('input', () => events.push('input')); \
           d.addEventListener('change', () => events.push('change'));</script></body>",
    );
    let picker = test.click_date_input();
    // Drop = dismiss (the engine's default answer).
    drop(picker);
    test.evaluate("1");
    assert_eq!(
        test.evaluate("d.value"),
        Some(JSValue::String("2026-11-22".into()))
    );
    assert_eq!(
        test.evaluate("events.join(',')"),
        Some(JSValue::String("".into()))
    );
}

#[test]
fn a_picker_answer_out_of_range_is_sanitised() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id=d type=date value=2026-11-22 style='font-size:20px;width:200px'>\
         <script>window.events = []; \
           d.addEventListener('input', () => events.push('input')); \
           d.addEventListener('change', () => events.push('change'));</script></body>",
    );
    let picker = test.click_date_input();
    picker.submit(Some("not a date".to_owned()));
    test.evaluate("1");
    assert_eq!(
        test.evaluate("d.value"),
        Some(JSValue::String("2026-11-22".into()))
    );
    assert_eq!(
        test.evaluate("events.join(',')"),
        Some(JSValue::String("".into()))
    );
}

#[test]
fn show_picker_requires_activation() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <button id=b style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         <input id=d type=date style='font-size:20px;width:200px'></body>",
    );
    // Without activation it throws NotAllowedError.
    assert_eq!(
        test.evaluate(
            "let error = ''; try { d.showPicker(); } catch (e) { error = e.name; } error"
        ),
        Some(JSValue::String("NotAllowedError".into()))
    );
    // A click handler calling it succeeds: the picker arrives.
    test.evaluate("b.addEventListener('click', () => d.showPicker())");
    let _picker = test.click_and_take(DevicePoint::new(50.0, 50.0), |control| match control {
        EmbedderControl::DateTimePicker(picker) => Ok(picker),
        other => Err(other),
    });
}

#[test]
fn show_picker_on_a_readonly_input_throws_invalid_state() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <button id=b style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         <input id=d type=date readonly style='font-size:20px;width:200px'></body>",
    );
    test.evaluate("b.addEventListener('click', () => { window.error = ''; try { d.showPicker(); } catch (e) { window.error = e.name; } })");
    click_at_point(
        &test.webview,
        DevicePoint::new(50.0, 50.0),
        MouseButton::Primary,
    );
    test.servo_test
        .spin(|| test.evaluate("window.error || ''") == Some(JSValue::String("".into())));
    assert_eq!(
        test.evaluate("window.error"),
        Some(JSValue::String("InvalidStateError".into()))
    );
}

#[test]
fn show_picker_in_a_cross_origin_iframe_throws_security_error() {
    // The frame's document is not readable from the parent (that is what cross-origin means),
    // so the frame runs its own script and posts the error name back.
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <iframe id=f width=300 height=200 src='data:text/html,<input id=d type=date>\
         <script>try { d.showPicker(); } catch (e) { parent.postMessage(e.name, \"*\"); }</script>'>\
         </iframe>\
         <script>window.got = ''; addEventListener('message', e => window.got = e.data);</script>\
         </body>",
    );
    test.servo_test
        .spin(|| test.evaluate("window.got || ''") == Some(JSValue::String("".into())));
    assert_eq!(
        test.evaluate("window.got"),
        Some(JSValue::String("SecurityError".into()))
    );
}

#[test]
fn time_month_week_datetime_local_each_request_their_kind() {
    // One page and one engine: each input is clicked in turn.
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id=t1 type=time value=13:45>\
         <input id=t2 type=month value=2026-11>\
         <input id=t3 type=week value=2026-W47>\
         <input id=t4 type=datetime-local value=2026-11-22T13:45></body>",
    );
    for (id, value, kind) in [
        ("t1", "13:45", DateTimeKind::Time),
        ("t2", "2026-11", DateTimeKind::Month),
        ("t3", "2026-W47", DateTimeKind::Week),
        ("t4", "2026-11-22T13:45", DateTimeKind::DatetimeLocal),
    ] {
        test.click_element(id);
        let picker = test.take_picker();
        assert_eq!(picker.request().kind, kind, "{id}");
        assert_eq!(picker.request().value, value, "{id}");
    }
}

#[test]
fn report_validity_sends_a_validation_message() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <button id=b style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         <input id=r required style='font-size:20px;width:200px'>\
         <script>b.addEventListener('click', () => window.reported = r.reportValidity());</script>\
         </body>",
    );
    let message = test.click_and_take(DevicePoint::new(50.0, 50.0), |control| match control {
        EmbedderControl::ValidationBubble(bubble) => Ok(bubble),
        other => Err(other),
    });
    assert!(!message.message().is_empty());
    assert!(message.message().chars().count() <= 300);
    assert_eq!(
        test.evaluate("document.activeElement === r"),
        Some(JSValue::Boolean(true))
    );
}

#[test]
fn submit_with_an_invalid_field_shows_the_message_for_the_first_invalid_one() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <form id=f>\
         <button id=b type=submit style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         <input id=first required style='font-size:20px;width:200px'>\
         <input id=second required style='font-size:20px;width:200px'></form>\
         </body>",
    );
    // A submit through the form's own validation: the first invalid control gets the message.
    test.evaluate("f.requestSubmit ? f.addEventListener('submit', e => e.preventDefault()) : 0");
    click_at_point(
        &test.webview,
        DevicePoint::new(50.0, 50.0),
        MouseButton::Primary,
    );
    let bubble = test.click_and_take(DevicePoint::new(50.0, 50.0), |control| match control {
        EmbedderControl::ValidationBubble(bubble) => Ok(bubble),
        other => Err(other),
    });
    assert!(!bubble.message().is_empty());
    assert_eq!(
        test.evaluate("document.activeElement === first"),
        Some(JSValue::Boolean(true))
    );
}

#[test]
fn blur_hides_the_validation_message() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <button id=b style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         <input id=r required style='font-size:20px;width:200px'>\
         <script>b.addEventListener('click', () => r.reportValidity());</script>\
         </body>",
    );
    click_at_point(
        &test.webview,
        DevicePoint::new(50.0, 50.0),
        MouseButton::Primary,
    );
    let bubble = test.click_and_take(DevicePoint::new(50.0, 50.0), |control| match control {
        EmbedderControl::ValidationBubble(bubble) => Ok(bubble),
        other => Err(other),
    });
    let hidden_before = test.delegate.number_of_controls_hidden.get();
    drop(bubble);
    test.evaluate("r.blur()");
    test.servo_test
        .spin(|| test.delegate.number_of_controls_hidden.get() <= hidden_before);
}

// passwords (EC47)

#[test]
fn focusing_a_password_field_sends_field_focus() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id=p type=password style='font-size:20px;width:200px'>\
         <input id=t type=text style='font-size:20px;width:200px'></body>",
    );
    click_at_point(
        &test.webview,
        DevicePoint::new(20.0, 20.0),
        MouseButton::Primary,
    );
    test.servo_test
        .spin(|| test.recorder.focuses.borrow().is_empty());
    let focuses = test.recorder.focuses.borrow();
    let focus = focuses.first().expect("a focus message");
    assert_eq!(focus.input_type, servo::InputMethodType::Password);
    assert_eq!(focus.origin, "null", "a data: page has an opaque origin");
    assert!(!focus.is_cross_site_frame);
    assert!(focus.user_initiated, "the click is a user activation");

    // A script focus has no activation.
    drop(focuses);
    test.evaluate("document.getElementById('t').focus()");
    test.servo_test
        .spin(|| test.recorder.focuses.borrow().len() < 2);
    let focuses = test.recorder.focuses.borrow();
    // The click's activation is still live in the same task, so `user_initiated` stays true;
    // what this second message shows is that a text field is reported too.
    assert_eq!(focuses[1].input_type, servo::InputMethodType::Text);
}

#[test]
fn field_focus_carries_no_value() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id=p type=password value=hunter2 style='font-size:20px;width:200px'></body>",
    );
    click_at_point(
        &test.webview,
        DevicePoint::new(20.0, 20.0),
        MouseButton::Primary,
    );
    test.servo_test
        .spin(|| test.recorder.focuses.borrow().is_empty());
    let focuses = test.recorder.focuses.borrow();
    let printed = format!("{:?}", focuses.first().expect("a focus message"));
    assert!(!printed.contains("hunter2"), "{printed}");
}

#[test]
fn submitting_a_login_form_sends_username_and_password() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <form id=f action='https://example.test/login'>\
         <input id=u type=text value=ann>\
         <input id=p type=password value=pw>\
         <button id=b type=submit style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         </form>\
         </body>",
    );
    // Below the inputs, inside the fixed button.
    click_at_point(
        &test.webview,
        DevicePoint::new(50.0, 90.0),
        MouseButton::Primary,
    );
    test.servo_test
        .spin(|| test.recorder.submissions.borrow().is_empty());
    let submissions = test.recorder.submissions.borrow();
    let submission = submissions.first().expect("a submission");
    assert_eq!(submission.username.as_deref(), Some("ann"));
    assert_eq!(submission.password, "pw");
    assert!(submission.action_url.is_some());
    assert!(submission.new_password.is_none());
}

#[test]
fn a_signup_form_with_two_different_passwords_sets_new_password() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <form id=f>\
         <input id=p1 type=password value=one>\
         <input id=p2 type=password value=two>\
         <button id=b type=submit style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         </form>\
         </body>",
    );
    click_at_point(
        &test.webview,
        DevicePoint::new(50.0, 90.0),
        MouseButton::Primary,
    );
    test.servo_test
        .spin(|| test.recorder.submissions.borrow().is_empty());
    let submissions = test.recorder.submissions.borrow();
    let submission = submissions.first().expect("a submission");
    assert_eq!(submission.password, "one");
    assert_eq!(submission.new_password.as_deref(), Some("two"));
}

#[test]
fn a_cancelled_submit_sends_nothing() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <form id=f>\
         <input id=p type=password value=pw>\
         <button id=b type=submit style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         </form>\
         <script>f.addEventListener('submit', e => e.preventDefault());</script></body>",
    );
    click_at_point(
        &test.webview,
        DevicePoint::new(50.0, 50.0),
        MouseButton::Primary,
    );
    test.evaluate("1");
    assert!(test.recorder.submissions.borrow().is_empty());
}

#[test]
fn a_form_without_a_password_sends_nothing() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <form id=f>\
         <input id=u type=text value=ann>\
         <button id=b type=submit style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         </form>\
         <script>f.addEventListener('submit', e => e.preventDefault());</script></body>",
    );
    click_at_point(
        &test.webview,
        DevicePoint::new(50.0, 50.0),
        MouseButton::Primary,
    );
    test.evaluate("1");
    assert!(test.recorder.submissions.borrow().is_empty());
}

#[test]
fn a_hidden_password_field_is_ignored() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <form id=f>\
         <input id=p type=password value=pw style='display:none'>\
         <button id=b type=submit style='position:fixed;left:0;top:0;width:100px;height:100px'>b</button>\
         </form>\
         <script>f.addEventListener('submit', e => e.preventDefault());</script></body>",
    );
    click_at_point(
        &test.webview,
        DevicePoint::new(50.0, 50.0),
        MouseButton::Primary,
    );
    test.evaluate("1");
    assert!(test.recorder.submissions.borrow().is_empty());
}

#[test]
fn fill_input_sets_the_value_with_trusted_events() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id=p type=password style='font-size:20px;width:200px'>\
         <script>window.trusted = []; \
           p.addEventListener('input', e => trusted.push('input:' + e.isTrusted)); \
           p.addEventListener('change', e => trusted.push('change:' + e.isTrusted));</script></body>",
    );
    click_at_point(
        &test.webview,
        DevicePoint::new(20.0, 20.0),
        MouseButton::Primary,
    );
    let delegate = Rc::clone(&test.delegate);
    test.servo_test.spin(move || {
        !delegate
            .controls_shown
            .borrow()
            .iter()
            .any(|control| matches!(control, EmbedderControl::InputMethod(_)))
    });
    let control = {
        let mut controls = test.delegate.controls_shown.borrow_mut();
        let index = controls
            .iter()
            .position(|control| matches!(control, EmbedderControl::InputMethod(_)))
            .expect("an input method control");
        let EmbedderControl::InputMethod(input_method) = controls.remove(index) else {
            unreachable!("just found an input method")
        };
        input_method.id()
    };
    test.webview.fill_input(control, "secret".to_owned());
    test.servo_test
        .spin(|| test.evaluate("p.value") != Some(JSValue::String("secret".into())));
    assert_eq!(
        test.evaluate("p.value"),
        Some(JSValue::String("secret".into()))
    );
    assert_eq!(
        test.evaluate("trusted.join(',')"),
        Some(JSValue::String("input:true,change:true".into()))
    );
}

#[test]
fn fill_refuses_a_retyped_field() {
    let test = FormTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id=p type=password style='font-size:20px;width:200px'></body>",
    );
    click_at_point(
        &test.webview,
        DevicePoint::new(20.0, 20.0),
        MouseButton::Primary,
    );
    let delegate = Rc::clone(&test.delegate);
    test.servo_test.spin(move || {
        !delegate
            .controls_shown
            .borrow()
            .iter()
            .any(|control| matches!(control, EmbedderControl::InputMethod(_)))
    });
    let control = {
        let mut controls = test.delegate.controls_shown.borrow_mut();
        let index = controls
            .iter()
            .position(|control| matches!(control, EmbedderControl::InputMethod(_)))
            .expect("an input method control");
        let EmbedderControl::InputMethod(input_method) = controls.remove(index) else {
            unreachable!("just found an input method")
        };
        input_method.id()
    };
    // The page retypes the field after the focus: the fill must be ignored.
    test.evaluate("p.type = 'checkbox'");
    test.webview.fill_input(control, "secret".to_owned());
    test.evaluate("1");
    assert_eq!(test.evaluate("p.value"), Some(JSValue::String("on".into())));
}

/// The press that opens a list also focuses it, and that focus must not close it again.
#[test]
fn a_click_on_a_list_opens_it_until_the_focus_leaves() {
    let test = FormTest::new("<select id=s><option>Mercury<option>Venus</select>");
    test.click_element("s");
    let delegate = Rc::clone(&test.delegate);
    test.servo_test.spin(move || {
        !delegate
            .controls_shown
            .borrow()
            .iter()
            .any(|control| matches!(control, EmbedderControl::SelectElement(_)))
    });
    assert_eq!(
        test.evaluate("document.activeElement.id"),
        Some(JSValue::String("s".into()))
    );
    assert_eq!(test.delegate.number_of_controls_hidden.get(), 0);

    test.evaluate("document.activeElement.blur()");
    let delegate = Rc::clone(&test.delegate);
    test.servo_test
        .spin(move || delegate.number_of_controls_hidden.get() == 0);
}
