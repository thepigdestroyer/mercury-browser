// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! "Set as Default Browser" (ML08): asks macOS's LaunchServices to make Mercury the handler
//! for `http` and `https`. The bundle already declares both schemes
//! (`resources/macos/Info.plist.in`), so nothing else is needed; LaunchServices only accepts a
//! handler it has registered, which the bundled app is. Never called in tests.

/// The identifier in `Info.plist.in`.
#[cfg(target_os = "macos")]
const BUNDLE_ID: &str = "io.github.thepigdestroyer.mercury-browser";

/// Asks the system to open web links with Mercury from now on; returns whether every scheme
/// was accepted. On other platforms there is nothing to offer (`false`).
#[cfg(target_os = "macos")]
pub(crate) fn set_as_default() -> bool {
    use std::ffi::c_void;

    use objc2_core_foundation::{CFRetained, CFString};

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSSetDefaultHandlerForURLScheme(scheme: *const c_void, handler: *const c_void) -> i32;
    }

    let mut accepted = true;
    for scheme in ["http", "https"] {
        let scheme_ref = CFString::from_static_str(scheme);
        let handler = CFString::from_static_str(BUNDLE_ID);
        // SAFETY: both are valid CFStrings living until the call returns; LaunchServices keeps
        // its own reference to whatever it stores.
        let status = unsafe {
            LSSetDefaultHandlerForURLScheme(
                CFRetained::as_ptr(&scheme_ref).as_ptr().cast::<c_void>(),
                CFRetained::as_ptr(&handler).as_ptr().cast::<c_void>(),
            )
        };
        if status != 0 {
            log::warn!("LaunchServices refused {scheme:?} for Mercury: error {status}");
            accepted = false;
        }
    }
    accepted
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn set_as_default() -> bool {
    false
}
