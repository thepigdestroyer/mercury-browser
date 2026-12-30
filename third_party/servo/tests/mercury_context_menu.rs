/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: new file (lane txt-2, EB12). The context-menu details (selection, link text, frame and
// page URLs, media and editable state) and the media actions. Kept out of Servo's own
// `context_menu.rs` so that a Servo bump does not conflict with them. Run by `make engine-tests`.

//! Mercury context-menu tests: link and image details, selection clamp, password fields, media.
mod common;

use std::rc::Rc;

// Mercury: the details and media types of the context-menu tests (EB12).
use servo::{
    ContextMenu, ContextMenuAction, ContextMenuElementInformationFlags, ContextMenuItem,
    EmbedderControl, JSValue, MediaContextAction, MediaDetails, MediaKind, MouseButton, WebView,
    WebViewBuilder,
};
use url::Url;
use webrender_api::units::DevicePoint;

use crate::common::{
    ServoTest, WebViewDelegateImpl, click_at_point, evaluate_javascript,
    show_webview_and_wait_for_rendering_to_be_ready,
};

struct ContextMenuDetailsTest {
    servo_test: ServoTest,
    webview: WebView,
    delegate: Rc<WebViewDelegateImpl>,
}

impl ContextMenuDetailsTest {
    fn new(body: &str) -> Self {
        let servo_test = ServoTest::new();
        let delegate = Rc::new(WebViewDelegateImpl::default());
        let webview = WebViewBuilder::new(servo_test.servo(), servo_test.rendering_context.clone())
            .delegate(delegate.clone())
            .url(Url::parse(format!("data:text/html,{body}").as_str()).unwrap())
            .build();
        show_webview_and_wait_for_rendering_to_be_ready(&servo_test, &webview, &delegate);
        Self {
            servo_test,
            webview,
            delegate,
        }
    }

    fn evaluate(&self, script: &str) -> Option<JSValue> {
        evaluate_javascript(&self.servo_test, self.webview.clone(), script).ok()
    }

    fn open_context_menu(&self, point: DevicePoint) -> ContextMenu {
        click_at_point(&self.webview, point, MouseButton::Secondary);
        let captured_delegate = self.delegate.clone();
        self.servo_test.spin(move || {
            !captured_delegate
                .controls_shown
                .borrow()
                .iter()
                .any(|control| matches!(control, EmbedderControl::ContextMenu(_)))
        });
        let mut controls = self.delegate.controls_shown.borrow_mut();
        let Some(index) = controls
            .iter()
            .position(|control| matches!(control, EmbedderControl::ContextMenu(_)))
        else {
            unreachable!("Expected to find context menu in controls");
        };
        let EmbedderControl::ContextMenu(context_menu) = controls.remove(index) else {
            unreachable!("Expected embedder control to be a ContextMenu");
        };
        context_menu
    }
}

#[test]
fn link_around_an_image_has_both_urls_and_link_text() {
    let test = ContextMenuDetailsTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <a href='https://example.test/x'>go<img id='i' width='50' height='50' \
         src='data:image/gif;base64,R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw=='></a>\
         </body>",
    );
    // The anchor's text comes first in the inline flow: (30, 10) is on the image.
    let context_menu = test.open_context_menu(DevicePoint::new(30.0, 10.0));
    let info = context_menu.element_info();
    assert!(
        info.flags
            .contains(ContextMenuElementInformationFlags::Link)
    );
    assert!(
        info.flags
            .contains(ContextMenuElementInformationFlags::Image)
    );
    assert!(info.link_url.is_some());
    assert!(info.image_url.is_some());
    let details = info.details.as_ref().expect("details");
    assert_eq!(details.link_text.as_deref(), Some("go"));
}

#[test]
fn a_selection_gives_selection_text_clamped() {
    let long_text = "a".repeat(3_000);
    let test = ContextMenuDetailsTest::new(&format!(
        "<!DOCTYPE html><body style='margin:0'><p id='p'>{long_text}</p></body>"
    ));
    test.evaluate("let r = document.createRange(); r.selectNodeContents(document.getElementById('p')); getSelection().removeAllRanges(); getSelection().addRange(r);");
    let context_menu = test.open_context_menu(DevicePoint::new(10.0, 10.0));
    let details = context_menu
        .element_info()
        .details
        .as_ref()
        .expect("details")
        .clone();
    assert_eq!(
        details.selection_text.expect("selection").chars().count(),
        2_000
    );
}

#[test]
fn a_password_field_has_no_selection_text_and_is_password() {
    let test = ContextMenuDetailsTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <input id='p' type='password' value='hunter2' style='font-size:20px'></body>",
    );
    test.evaluate("document.getElementById('p').select();");
    let context_menu = test.open_context_menu(DevicePoint::new(20.0, 20.0));
    let details = context_menu
        .element_info()
        .details
        .as_ref()
        .expect("details")
        .clone();
    assert!(details.selection_text.is_none());
    assert!(details.is_password);
}

#[test]
fn a_video_has_media_details() {
    let test = ContextMenuDetailsTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <video id='v' width='160' height='120' src='data:video/mp4;base64,AAAA' controls muted loop>\
         </video></body>",
    );
    let context_menu = test.open_context_menu(DevicePoint::new(20.0, 20.0));
    let details = context_menu
        .element_info()
        .details
        .as_ref()
        .expect("details")
        .clone();
    assert_eq!(
        details.media,
        Some(MediaDetails {
            kind: MediaKind::Video,
            src: Url::parse("data:video/mp4;base64,AAAA").ok(),
            paused: true,
            muted: true,
            looping: true,
            controls: true,
        })
    );
}

#[test]
fn media_play_pause_action_toggles_paused() {
    // It loops: the sound lasts 1 ms, and its end would pause it before the second action.
    let test = ContextMenuDetailsTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <video id='v' width='160' height='120' loop \
         src='data:audio/wav;base64,UklGRiwAAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YQgAAACAgICAgICAgA=='></video></body>",
    );
    let context_menu = test.open_context_menu(DevicePoint::new(20.0, 20.0));
    context_menu.select(ContextMenuAction::Media(MediaContextAction::PlayPause));
    assert_eq!(
        test.evaluate("document.getElementById('v').paused"),
        Some(JSValue::Boolean(false))
    );
    let context_menu = test.open_context_menu(DevicePoint::new(20.0, 20.0));
    context_menu.select(ContextMenuAction::Media(MediaContextAction::PlayPause));
    assert_eq!(
        test.evaluate("document.getElementById('v').paused"),
        Some(JSValue::Boolean(true))
    );
}

#[test]
fn an_iframe_page_reports_is_top_level_false() {
    let test = ContextMenuDetailsTest::new(
        "<!DOCTYPE html><body style='margin:0'><iframe id='f' width='200' height='200' \
         srcdoc='<p>inner</p>'></iframe></body>",
    );
    // The srcdoc document loads after the top-level page: wait for it, or the click hits the
    // iframe element in the top-level document instead of the frame's page.
    test.servo_test.spin(|| {
        test.evaluate("f.contentDocument && f.contentDocument.readyState === 'complete'")
            != Some(JSValue::Boolean(true))
    });
    let context_menu = test.open_context_menu(DevicePoint::new(20.0, 20.0));
    let details = context_menu
        .element_info()
        .details
        .as_ref()
        .expect("details")
        .clone();
    assert!(!details.is_top_level_frame);
}

#[test]
fn copy_image_item_is_listed_for_an_image_only() {
    let test = ContextMenuDetailsTest::new(
        "<!DOCTYPE html><body style='margin:0'>\
         <img id='i' width='50' height='50' \
         src='data:image/gif;base64,R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw=='>\
         <p id='t' style='margin-top:120px'>text</p></body>",
    );
    let on_image = test.open_context_menu(DevicePoint::new(10.0, 10.0));
    assert!(on_image.items().iter().any(|item| matches!(
        item,
        ContextMenuItem::Item {
            action: ContextMenuAction::CopyImage,
            ..
        }
    )));
    let on_text = test.open_context_menu(DevicePoint::new(10.0, 150.0));
    assert!(!on_text.items().iter().any(|item| matches!(
        item,
        ContextMenuItem::Item {
            action: ContextMenuAction::CopyImage,
            ..
        }
    )));
}
