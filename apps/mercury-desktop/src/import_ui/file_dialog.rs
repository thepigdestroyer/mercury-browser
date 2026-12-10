// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The open panel for a Safari export ZIP, attached to the import window as a sheet. Calls
//! back once, on the main thread, with the chosen path or `None`. The same NSOpenPanel pattern
//! as the passwords window's file dialogs (which are private to that lane).

#[cfg(target_os = "macos")]
use std::cell::Cell;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
use block2::RcBlock;
#[cfg(target_os = "macos")]
use objc2::rc::Retained;
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSView, NSWindow};
#[cfg(target_os = "macos")]
use objc2_foundation::{MainThreadMarker, NSArray, NSString};
#[cfg(target_os = "macos")]
use slint::winit_030::WinitWindowAccessor;
#[cfg(target_os = "macos")]
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(crate) type Chosen = Box<dyn FnOnce(Option<PathBuf>)>;

/// Asks for the ZIP Safari exported. On a platform without the panel the callback gets
/// `None` at once, so the caller has one path to handle.
#[cfg(target_os = "macos")]
pub(crate) fn choose_safari_export(window: &slint::Window, done: Chosen) {
    let (Some(main_thread), Some(ns_window)) = (MainThreadMarker::new(), ns_window(window)) else {
        done(None);
        return;
    };
    let panel = NSOpenPanel::openPanel(main_thread);
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setAllowsMultipleSelection(false);
    panel.setMessage(Some(&NSString::from_str(
        "Choose the .zip file Safari exported (File › Export Browsing Data to File)",
    )));
    // See `controls::file_panel` for why the older file-type list is used.
    #[expect(deprecated)]
    panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str(
        "zip",
    )])));
    let chosen_panel = panel.clone();
    let done = Cell::new(Some(done));
    let handler = RcBlock::new(move |response: NSModalResponse| {
        let path = (response == NSModalResponseOK)
            .then(|| {
                chosen_panel
                    .URLs()
                    .iter()
                    .find_map(|url| url.to_file_path())
            })
            .flatten();
        if let Some(done) = done.take() {
            done(path);
        }
    });
    panel.beginSheetModalForWindow_completionHandler(&ns_window, &handler);
}

#[cfg(target_os = "macos")]
fn ns_window(window: &slint::Window) -> Option<Retained<NSWindow>> {
    window
        .with_winit_window(|winit_window| {
            let handle = winit_window.window_handle().ok()?;
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                return None;
            };
            // SAFETY: winit's AppKit handle points at the window's content view, which lives
            // as long as the window; it is only used here, on the main thread, to find its
            // window.
            let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
            view.window()
        })
        .flatten()
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn choose_safari_export(_window: &slint::Window, done: Chosen) {
    done(None);
}
