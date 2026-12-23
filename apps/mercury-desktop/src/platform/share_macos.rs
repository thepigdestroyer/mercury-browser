// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The system share sheet (`NSSharingServicePicker`). Installed by `platform::attach` in
//! interactive runs only.

use std::cell::RefCell;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::NSApplication;
use objc2_foundation::{
    MainThreadMarker, NSArray, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSURL,
};

use super::share::{ShareItem, Sharer};

/// Points from the view's right edge to the anchor, so the sheet sits under the toolbar's end.
const ANCHOR_INSET: f64 = 60.0;

thread_local! {
    /// AppKit does not keep a picker that is shown, so the last one stays here until the next share.
    static PICKER: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

pub(crate) struct NsSharingPicker;

impl Sharer for NsSharingPicker {
    fn share(&self, item: &ShareItem) -> bool {
        let Some(main_thread) = MainThreadMarker::new() else {
            log::debug!("share sheet: not on the main thread");
            return false;
        };
        let Some(window) = NSApplication::sharedApplication(main_thread).keyWindow() else {
            log::debug!("share sheet: no key window");
            return false;
        };
        let Some(view) = window.contentView() else {
            log::debug!("share sheet: the key window has no content view");
            return false;
        };
        let Some(url) = NSURL::URLWithString(&NSString::from_str(&item.url)) else {
            log::debug!("share sheet: the address cannot be made into a URL");
            return false;
        };
        let title = NSString::from_str(&item.title);
        let items: Retained<NSArray<AnyObject>> = NSArray::from_retained_slice(&[
            Retained::into_super(Retained::into_super(url)),
            Retained::into_super(Retained::into_super(title)),
        ]);
        let bounds = view.bounds();
        let anchor = NSRect::new(
            NSPoint::new(bounds.size.width - ANCHOR_INSET, bounds.size.height - 1.0),
            NSSize::new(1.0, 1.0),
        );
        // SAFETY: `alloc` and `initWithItems:` make a new picker from an `NSArray` of `NSURL` and
        // `NSString`; `showRelativeToRect:ofView:preferredEdge:` takes an `NSRect`, the window's
        // content view and an edge. All of them are live for the call, and the picker is kept
        // in `PICKER` for as long as AppKit may use it.
        unsafe {
            let allocated: Allocated<AnyObject> = msg_send![class!(NSSharingServicePicker), alloc];
            let picker: Retained<AnyObject> = msg_send![allocated, initWithItems: &*items];
            let _: () = msg_send![
                &*picker,
                showRelativeToRect: anchor,
                ofView: &*view,
                preferredEdge: NSRectEdge::MinY
            ];
            PICKER.with(|kept| kept.replace(Some(picker)));
        }
        true
    }
}
