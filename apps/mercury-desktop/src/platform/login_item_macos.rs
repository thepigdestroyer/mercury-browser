// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `SMAppService.mainApp` (ServiceManagement, loaded with `dlopen` at first use) and the
//! relaunch opt-in.
//!
//! ServiceManagement is not linked: `SMAppService` is looked up at first use, as
//! `media_capture/system_access.rs` loads AVFoundation. `+[SMAppService mainAppService]` is
//! asked for its status and registered or unregistered only from the Settings check box: no
//! start-up path calls `register`.

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::NSApplication;
use objc2_foundation::NSString;

use super::login_item::{LoginItemService, LoginItemStatus, app_bundle_path};
use super::relaunch::RelaunchOnLogin;

/// `SMAppServiceStatus` (ServiceManagement/SMAppService.h).
const STATUS_NOT_REGISTERED: isize = 0;
const STATUS_ENABLED: isize = 1;
const STATUS_REQUIRES_APPROVAL: isize = 2;
const STATUS_NOT_FOUND: isize = 3;

unsafe extern "C" {
    fn dlopen(path: *const std::ffi::c_char, mode: std::ffi::c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
}

/// `RTLD_NOW`.
const RTLD_NOW: std::ffi::c_int = 2;
const FRAMEWORK_PATH: &str =
    "/System/Library/Frameworks/ServiceManagement.framework/ServiceManagement";

/// `SMAppService`, once loaded.
fn sm_app_service_class() -> Option<&'static AnyClass> {
    // SAFETY: a framework path and an exported symbol name; both calls are documented C
    // functions. A non-null symbol from the Objective-C runtime image is a `Class`.
    unsafe {
        let handle = dlopen(FRAMEWORK_PATH.as_ptr().cast(), RTLD_NOW);
        if handle.is_null() {
            return None;
        }
        let symbol = dlsym(handle, c"OBJC_CLASS_$_SMAppService".as_ptr());
        if symbol.is_null() {
            return None;
        }
        Some(&*symbol.cast::<AnyClass>())
    }
}

pub(crate) struct SmAppService;

impl SmAppService {
    /// Why the login item cannot be used here, if it cannot.
    fn unavailable() -> Option<&'static str> {
        if app_bundle_path(&std::env::current_exe().ok()?).is_none() {
            return Some("Only the installed application can open at login.");
        }
        None
    }

    fn main_service() -> Result<Retained<AnyObject>, &'static str> {
        if let Some(reason) = Self::unavailable() {
            return Err(reason);
        }
        let class = sm_app_service_class().ok_or("This needs macOS 13 or later.")?;
        // SAFETY: `mainAppService` is a class method that returns the app's service.
        let service: Retained<AnyObject> = unsafe { msg_send![class, mainAppService] };
        Ok(service)
    }
}

impl LoginItemService for SmAppService {
    fn status(&self) -> LoginItemStatus {
        let Ok(service) = Self::main_service() else {
            return LoginItemStatus::Unavailable(Self::unavailable().unwrap_or("needs macOS 13"));
        };
        // SAFETY: `status` returns an `SMAppServiceStatus` (`NSInteger`).
        let status: isize = unsafe { msg_send![&service, status] };
        match status {
            STATUS_NOT_REGISTERED => LoginItemStatus::NotRegistered,
            STATUS_ENABLED => LoginItemStatus::Enabled,
            STATUS_REQUIRES_APPROVAL => LoginItemStatus::RequiresApproval,
            STATUS_NOT_FOUND => LoginItemStatus::NotFound,
            other => {
                log::warn!("login item: unknown SMAppService status {other}");
                LoginItemStatus::NotFound
            }
        }
    }

    fn register(&self) -> Result<(), String> {
        let service = Self::main_service().map_err(str::to_owned)?;
        // SAFETY: `registerAndReturnError:` takes an `NSError **` and returns a `BOOL`.
        unsafe {
            let mut error: *mut AnyObject = std::ptr::null_mut();
            let registered: Bool = msg_send![&service, registerAndReturnError: &mut error];
            if registered.as_bool() {
                Ok(())
            } else {
                Err(error_description(error))
            }
        }
    }

    fn unregister(&self) -> Result<(), String> {
        let service = Self::main_service().map_err(str::to_owned)?;
        // SAFETY: `unregisterAndReturnError:` takes an `NSError **` and returns a `BOOL`.
        unsafe {
            let mut error: *mut AnyObject = std::ptr::null_mut();
            let unregistered: Bool = msg_send![&service, unregisterAndReturnError: &mut error];
            if unregistered.as_bool() {
                Ok(())
            } else {
                Err(error_description(error))
            }
        }
    }
}

/// The error's `localizedDescription`, or a generic message.
///
/// # Safety
/// `error` is null or an `NSError` the call returned.
unsafe fn error_description(error: *mut AnyObject) -> String {
    // SAFETY: the caller's contract.
    let Some(error) = (unsafe { error.as_ref() }) else {
        return "the login item could not be changed".to_owned();
    };
    // SAFETY: `localizedDescription` returns an `NSString`.
    let description: Retained<NSString> = unsafe { msg_send![error, localizedDescription] };
    description.to_string()
}

pub(crate) struct NsRelaunch;

impl RelaunchOnLogin for NsRelaunch {
    fn enable(&self) {
        let Some(mtm) = MainThreadMarker::new() else {
            log::warn!("relaunch: not on the main thread; not enabled");
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        // SAFETY: `enableRelaunchOnLogin` is an `NSApplication` method with no arguments.
        let _: () = unsafe { msg_send![&app, enableRelaunchOnLogin] };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_bare_executable_has_no_login_item() {
        // The test binary is not inside a `.app`, so the real service refuses.
        assert!(app_bundle_path(Path::new("/x/target/release/mercury-browser")).is_none());
        let status = SmAppService.status();
        assert!(
            matches!(status, LoginItemStatus::Unavailable(_)),
            "{status:?}"
        );
        assert!(SmAppService.register().is_err());
        assert!(SmAppService.unregister().is_err());
    }

    #[test]
    fn the_status_constants_are_the_frameworks() {
        assert_eq!(STATUS_NOT_REGISTERED, 0);
        assert_eq!(STATUS_ENABLED, 1);
        assert_eq!(STATUS_REQUIRES_APPROVAL, 2);
        assert_eq!(STATUS_NOT_FOUND, 3);
    }
}
