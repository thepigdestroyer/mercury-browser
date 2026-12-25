// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The modifier keys held right now, for ⌘-click on a link (nav-basics).
//!
//! The pure mapping from flags to [`Keys`] is `keys_from_flags`; only the reading of the
//! current flags is platform code (macOS: the current `NSEvent`'s modifier flags, as AppKit
//! reports them for the click being handled; elsewhere all false).

/// The modifier keys that change what a click on a link does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Keys {
    pub(crate) command: bool,
    pub(crate) shift: bool,
    pub(crate) option: bool,
    pub(crate) control: bool,
}

/// The flags as winit/AppKit report them (each `true` when the key is held).
#[cfg(any(target_os = "macos", test))]
pub(crate) const fn keys_from_flags(
    command: bool,
    shift: bool,
    option: bool,
    control: bool,
) -> Keys {
    Keys {
        command,
        shift,
        option,
        control,
    }
}

/// The modifiers held for the event being handled now.
#[cfg(target_os = "macos")]
pub(crate) fn current() -> Keys {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags};

    let flags = NSEvent::modifierFlags_class();
    keys_from_flags(
        flags.contains(NSEventModifierFlags::Command),
        flags.contains(NSEventModifierFlags::Shift),
        flags.contains(NSEventModifierFlags::Option),
        flags.contains(NSEventModifierFlags::Control),
    )
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn current() -> Keys {
    Keys::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_flag_is_carried_through() {
        assert_eq!(keys_from_flags(false, false, false, false), Keys::default());
        assert_eq!(
            keys_from_flags(true, true, false, false),
            Keys {
                command: true,
                shift: true,
                option: false,
                control: false,
            }
        );
        assert_eq!(
            keys_from_flags(false, false, true, true),
            Keys {
                command: false,
                shift: false,
                option: true,
                control: true,
            }
        );
    }
}
