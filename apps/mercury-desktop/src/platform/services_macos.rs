// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The Services provider methods, added to winit's application delegate.
//!
//! macOS calls `mercuryOpenURLService:userData:error:` and
//! `mercurySearchService:userData:error:` on `NSApp.servicesProvider` when the user picks one of
//! the two Services entries (declared by `NSServices` in `Info.plist.in`). Each reads the
//! selected text from the pasteboard, parses it (`super::services`), and hands it to `openurl`'s
//! queue; a refusal writes a reason into the `NSError` the calling app can show. Nothing here
//! registers a Service or asks macOS to update its list.

use std::ffi::CStr;
use std::panic::AssertUnwindSafe;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, class, msg_send, sel};
use objc2_app_kit::NSApplication;
use objc2_foundation::NSString;

use super::services::{ServiceKind, ServiceRefusal, ServiceRequest, parse_service_text};
use crate::macos_app_delegate::add_delegate_method;

/// `void method:(id)a second:(id)b third:(id *)c`.
const SERVICE_METHOD: &CStr = c"v@:@@^@";

/// `NSPasteboardTypeString`: the selected text.
const STRING_TYPE: &str = "public.utf8-plain-text";

type ServiceMethod = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    *mut AnyObject,
    *mut *mut AnyObject,
);

/// Adds the provider methods to the delegate and, unless `automated`, makes it the provider.
pub(crate) fn install(automated: bool) {
    // SAFETY: each function's signature matches `SERVICE_METHOD`: no result, `self`, `_cmd`, the
    // pasteboard, `userData` and the error pointer; none reads the delegate's state or unwinds.
    let open = unsafe { std::mem::transmute::<ServiceMethod, Imp>(open_url_service) };
    let search = unsafe { std::mem::transmute::<ServiceMethod, Imp>(search_service) };
    for (selector, imp) in [
        (sel!(mercuryOpenURLService:userData:error:), open),
        (sel!(mercurySearchService:userData:error:), search),
    ] {
        if let Err(error) = add_delegate_method(selector, imp, SERVICE_METHOD) {
            log::warn!("services: {selector} was not added to the application delegate: {error:?}");
        }
    }
    if automated {
        log::debug!("services: automated run: the delegate is not made the Services provider");
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        log::warn!("services: not on the main thread; no Services provider");
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(delegate) = app.delegate() else {
        log::warn!("services: no application delegate; no Services provider");
        return;
    };
    let provider: &AnyObject = delegate.as_ref();
    // SAFETY: the delegate is a live object, and `setServicesProvider:` keeps it weakly; the
    // application owns the delegate for the run.
    unsafe { app.setServicesProvider(Some(provider)) };
}

unsafe extern "C-unwind" fn open_url_service(
    _this: *mut AnyObject,
    _cmd: Sel,
    pasteboard: *mut AnyObject,
    _user_data: *mut AnyObject,
    error: *mut *mut AnyObject,
) {
    service(ServiceKind::OpenUrl, pasteboard, error);
}

unsafe extern "C-unwind" fn search_service(
    _this: *mut AnyObject,
    _cmd: Sel,
    pasteboard: *mut AnyObject,
    _user_data: *mut AnyObject,
    error: *mut *mut AnyObject,
) {
    service(ServiceKind::Search, pasteboard, error);
}

/// The shared body: never unwinds into AppKit.
fn service(kind: ServiceKind, pasteboard: *mut AnyObject, error: *mut *mut AnyObject) {
    let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: AppKit passes the pasteboard and an `NSError **`.
        let text = unsafe { pasteboard_text(pasteboard) }.unwrap_or_default();
        match parse_service_text(kind, &text) {
            Ok(ServiceRequest::Open(url)) => {
                crate::openurl::deliver_accepted(vec![url], "a Service");
            }
            Ok(ServiceRequest::Search(text)) => crate::openurl::deliver_search(text),
            Err(refusal) => {
                // SAFETY: `error` is the `NSError **` AppKit gave; it is written once, with a
                // string AppKit can keep for the caller.
                unsafe { set_error(error, refusal_message(refusal)) };
            }
        }
    }));
}

/// The selected text of the pasteboard, or `None`.
///
/// # Safety
/// `pasteboard` is null or the `NSPasteboard` AppKit passes.
unsafe fn pasteboard_text(pasteboard: *mut AnyObject) -> Option<String> {
    // SAFETY: the caller's contract; `stringForType:` takes an `NSString` and returns an
    // `NSString` or nil.
    let pasteboard = unsafe { pasteboard.as_ref() }?;
    let kind = NSString::from_str(STRING_TYPE);
    let text: Option<Retained<NSString>> = unsafe { msg_send![pasteboard, stringForType: &*kind] };
    text.map(|text| text.to_string())
}

/// Writes the refusal into the `NSError **` AppKit gave (`error` may be null).
///
/// # Safety
/// `error` is null or a valid `NSError **` for the duration of the call.
unsafe fn set_error(error: *mut *mut AnyObject, message: &str) {
    if error.is_null() {
        return;
    }
    let key = NSString::from_str("NSLocalizedDescriptionKey");
    let message = NSString::from_str(message);
    let domain = NSString::from_str("MercuryServicesErrorDomain");
    // SAFETY: `error` is an `NSError **`; the dictionary and error constructors are Foundation
    // messages with these types. The error is autoreleased, as the `NSError **` convention
    // expects, so the caller owns a valid object without releasing it.
    unsafe {
        let info: Retained<AnyObject> =
            msg_send![class!(NSDictionary), dictionaryWithObject: &*message, forKey: &*key];
        let ns_error: Retained<AnyObject> = msg_send![
            class!(NSError),
            errorWithDomain: &*domain,
            code: 1isize,
            userInfo: &*info
        ];
        *error = Retained::autorelease_return(ns_error).cast::<AnyObject>();
    }
}

fn refusal_message(refusal: ServiceRefusal) -> &'static str {
    match refusal {
        ServiceRefusal::Empty => "There is no text to open or search for.",
        ServiceRefusal::NotAnAddress => "Mercury Browser can only open web addresses.",
        ServiceRefusal::TooLong => "The selected text is too long.",
    }
}

/// The message names are the ones in `Info.plist`; the selectors are built from them.
#[cfg(test)]
mod tests {
    use super::super::services::{OPEN_URL_MESSAGE, SEARCH_MESSAGE};
    use super::*;

    #[test]
    fn selectors_are_the_plist_messages() {
        for (selector, message) in [
            (
                sel!(mercuryOpenURLService:userData:error:),
                OPEN_URL_MESSAGE,
            ),
            (sel!(mercurySearchService:userData:error:), SEARCH_MESSAGE),
        ] {
            assert_eq!(
                selector.name().to_string_lossy(),
                format!("{message}:userData:error:")
            );
        }
    }

    #[test]
    fn a_refusal_has_a_message() {
        for refusal in [
            ServiceRefusal::Empty,
            ServiceRefusal::NotAnAddress,
            ServiceRefusal::TooLong,
        ] {
            assert!(!refusal_message(refusal).is_empty());
        }
    }
}
