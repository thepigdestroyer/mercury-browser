// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `applicationDockMenu:` on winit's application delegate.
//!
//! The Dock asks for the menu each time it is shown, so it is built fresh from the controller
//! (`super::dock_menu::entries_for`). The items' target is the delegate, which answers
//! `mercuryDockNewTab:` and `mercuryDockSelectTab:`; the tab item's `tag` is its index in a
//! thread-local list, since a menu item carries only a number. Nothing touches the Dock icon.

use std::cell::RefCell;
use std::ffi::CStr;
use std::rc::Rc;

use mercury_ui::MainWindow;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, class, msg_send, sel};
use objc2_app_kit::NSApplication;
use objc2_foundation::NSString;
use slint::ComponentHandle;
use talaria_core::{BrowserController, TabId};

use super::dock_menu::{ControllerDockActions, DockActions, DockEntry, entries_for};
use crate::macos_app_delegate::add_delegate_method;

/// `id applicationDockMenu:(id)sender`: returns an autoreleased `NSMenu`.
const DOCK_MENU_METHOD: &CStr = c"@@:@";
/// `void item:(id)sender`: the menu item sent the action.
const MENU_ACTION_METHOD: &CStr = c"v@:@";

/// `NSControlStateValueOn` and `NSControlStateValueOff`.
const STATE_ON: isize = 1;
const STATE_OFF: isize = 0;

thread_local! {
    static DOCK: RefCell<Option<DockState>> = const { RefCell::new(None) };
    /// The tab each item's `tag` stands for, for the menu last built.
    static TAGS: RefCell<Vec<TabId>> = const { RefCell::new(Vec::new()) };
}

struct DockState {
    actions: Rc<dyn DockActions>,
    controller: std::rc::Weak<RefCell<BrowserController>>,
}

/// Adds the Dock-menu methods to the delegate.
pub(crate) fn install() {
    // SAFETY: each function's signature matches its type encoding: `dock_menu` returns an
    // object and takes `self`, `_cmd` and the sender; the two actions return nothing. None
    // reads the delegate's instance state or unwinds.
    let dock_menu = unsafe {
        std::mem::transmute::<
            unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> *mut AnyObject,
            Imp,
        >(build_dock_menu)
    };
    let new_tab = unsafe {
        std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject), Imp>(
            dock_new_tab,
        )
    };
    let select_tab = unsafe {
        std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject), Imp>(
            dock_select_tab,
        )
    };
    for (selector, imp, types) in [
        (sel!(applicationDockMenu:), dock_menu, DOCK_MENU_METHOD),
        (sel!(mercuryDockNewTab:), new_tab, MENU_ACTION_METHOD),
        (sel!(mercuryDockSelectTab:), select_tab, MENU_ACTION_METHOD),
    ] {
        if let Err(error) = add_delegate_method(selector, imp, types) {
            log::warn!(
                "dock menu: {selector} was not added to the application delegate: {error:?}"
            );
        }
    }
}

/// Gives the Dock menu the controller and the window it acts on.
pub(crate) fn attach(window: &MainWindow, controller: Rc<RefCell<BrowserController>>) {
    let actions = ControllerDockActions::new(controller.clone(), window.as_weak());
    DOCK.with(|dock| {
        *dock.borrow_mut() = Some(DockState {
            actions: Rc::new(actions),
            controller: Rc::downgrade(&controller),
        });
    });
}

unsafe extern "C-unwind" fn build_dock_menu(
    _this: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut AnyObject,
) -> *mut AnyObject {
    // Nothing may unwind into AppKit.
    std::panic::catch_unwind(|| {
        let entries = DOCK.with(|dock| {
            let dock = dock.borrow();
            let Some(dock) = dock.as_ref() else {
                return vec![DockEntry::NewTab];
            };
            match dock.controller.upgrade() {
                Some(controller) => entries_for(&controller),
                None => vec![DockEntry::NewTab],
            }
        });
        // SAFETY: `menu` is Foundation/AppKit with these types; the menu is autoreleased for
        // AppKit to keep, and the delegate (the target) outlives it.
        unsafe { make_menu(&entries) }
    })
    .unwrap_or(std::ptr::null_mut())
}

/// Builds the `NSMenu` for `entries`.
///
/// # Safety
/// Call on the main thread; the returned menu is autoreleased.
unsafe fn make_menu(entries: &[DockEntry]) -> *mut AnyObject {
    let Some(mtm) = MainThreadMarker::new() else {
        return std::ptr::null_mut();
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(delegate) = app.delegate() else {
        return std::ptr::null_mut();
    };
    let target: &AnyObject = delegate.as_ref();
    let tags = entries
        .iter()
        .filter_map(|entry| match entry {
            DockEntry::Tab { id, .. } => Some(*id),
            _ => None,
        })
        .collect::<Vec<_>>();
    TAGS.with(|stored| *stored.borrow_mut() = tags);
    // SAFETY: `NSMenu` and `NSMenuItem` messages with their documented types. The menu is
    // autoreleased (`alloc` + `initWithTitle:` owned by Rust, then handed to AppKit with
    // `autorelease_return`); its items are autoreleased by `addItemWithTitle:...`.
    unsafe {
        let title = NSString::from_str("");
        let menu: Allocated<AnyObject> = msg_send![class!(NSMenu), alloc];
        let menu: Retained<AnyObject> = msg_send![menu, initWithTitle: &*title];
        let empty = NSString::from_str("");
        let mut tag = 0isize;
        for entry in entries {
            match entry {
                DockEntry::NewTab => {
                    let title = NSString::from_str("New Tab");
                    let item: Retained<AnyObject> = msg_send![
                        &menu,
                        addItemWithTitle: &*title,
                        action: sel!(mercuryDockNewTab:),
                        keyEquivalent: &*empty
                    ];
                    let _: () = msg_send![&item, setTarget: target];
                }
                DockEntry::Separator => {
                    let separator: Retained<AnyObject> =
                        msg_send![class!(NSMenuItem), separatorItem];
                    let _: () = msg_send![&menu, addItem: &*separator];
                }
                DockEntry::Tab { title, active, .. } => {
                    let title = NSString::from_str(title);
                    let item: Retained<AnyObject> = msg_send![
                        &menu,
                        addItemWithTitle: &*title,
                        action: sel!(mercuryDockSelectTab:),
                        keyEquivalent: &*empty
                    ];
                    let _: () = msg_send![&item, setTarget: target];
                    let _: () = msg_send![&item, setTag: tag];
                    let state = if *active { STATE_ON } else { STATE_OFF };
                    let _: () = msg_send![&item, setState: state];
                    tag += 1;
                }
            }
        }
        Retained::autorelease_return(menu).cast()
    }
}

unsafe extern "C-unwind" fn dock_new_tab(
    _this: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut AnyObject,
) {
    let _ = std::panic::catch_unwind(|| {
        DOCK.with(|dock| {
            if let Some(dock) = dock.borrow().as_ref() {
                dock.actions.new_tab();
            }
        });
    });
}

unsafe extern "C-unwind" fn dock_select_tab(
    _this: *mut AnyObject,
    _cmd: Sel,
    sender: *mut AnyObject,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: AppKit passes the menu item that sent the action.
        let Some(sender) = (unsafe { sender.as_ref() }) else {
            return;
        };
        // SAFETY: `tag` is an `NSInteger` message.
        let tag: isize = unsafe { msg_send![sender, tag] };
        let id = TAGS.with(|tags| {
            usize::try_from(tag)
                .ok()
                .and_then(|index| tags.borrow().get(index).copied())
        });
        let Some(id) = id else {
            log::warn!("dock menu: an item has no tab ({tag})");
            return;
        };
        DOCK.with(|dock| {
            if let Some(dock) = dock.borrow().as_ref() {
                dock.actions.select_tab(id);
            }
        });
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selectors_are_the_ones_installed() {
        assert_eq!(
            sel!(applicationDockMenu:).name().to_string_lossy(),
            "applicationDockMenu:"
        );
        assert_eq!(
            sel!(mercuryDockSelectTab:).name().to_string_lossy(),
            "mercuryDockSelectTab:"
        );
        assert_eq!(DOCK_MENU_METHOD.to_str().expect("ASCII"), "@@:@");
        assert_eq!(MENU_ACTION_METHOD.to_str().expect("ASCII"), "v@:@");
    }
}
