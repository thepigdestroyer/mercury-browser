// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The dictionary popover (`showDefinitionForAttributedString:atPoint:`).

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{MainThreadMarker, class, msg_send};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSPoint, NSString};

use super::look_up::Dictionary;

pub(crate) struct NsDictionary;

impl Dictionary for NsDictionary {
    fn show(&self, text: &str) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            log::debug!("look up: not on the main thread");
            return false;
        };
        let Some(window) = NSApplication::sharedApplication(mtm).keyWindow() else {
            log::debug!("look up: no key window");
            return false;
        };
        let Some(view) = window.contentView() else {
            log::debug!("look up: the key window has no content view");
            return false;
        };
        let text = NSString::from_str(text);
        // SAFETY: `NSAttributedString` and `NSEvent` messages with their documented types:
        // `initWithString:` makes an attributed string from an `NSString`, `mouseLocation` is a
        // point in screen coordinates, and the view's `convertPointFromScreen:` and
        // `convertPoint:fromView:` (nil view: window coordinates) take points. The
        // `showDefinitionForAttributedString:atPoint:` selector is the dictionary panel's
        // (AppKit), called on the content view with the attributed string and a point.
        unsafe {
            let attributed: Retained<AnyObject> = msg_send![
                msg_send![class!(NSAttributedString), alloc],
                initWithString: &*text
            ];
            let screen: NSPoint = msg_send![class!(NSEvent), mouseLocation];
            let in_window: NSPoint = msg_send![&view, convertPointFromScreen: screen];
            let point: NSPoint =
                msg_send![&view, convertPoint: in_window, fromView: std::ptr::null::<AnyObject>()];
            let shown: Bool = msg_send![
                &view,
                showDefinitionForAttributedString: &*attributed,
                atPoint: point
            ];
            shown.as_bool()
        }
    }
}
