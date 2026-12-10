// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Dragging a finished download out of the list, to Finder or another application (MF05).
//!
//! Slint has no external drag source, so the row only says "this one can be dragged" and the
//! desktop starts an AppKit drag of the file. The decision of what can be dragged is pure and
//! tested; the AppKit part is a few calls and is tested by hand (owner hardware).

use std::path::PathBuf;

use super::model::{FileFacts, Item, ItemState, file_still_matches};

/// The file a row can be dragged out, if any: a finished download whose file is still the one
/// downloaded, and which was not flagged as dangerous without having been kept.
pub(crate) fn draggable(item: &Item, facts: Option<FileFacts>) -> Option<PathBuf> {
    if item.state != ItemState::Complete || item.danger.is_some() {
        return None;
    }
    let path = item.target_path.clone()?;
    file_still_matches(item, facts).then_some(path)
}

/// Starts a native drag of `path` from the window, at `x`/`y` (Slint window coordinates).
/// A failure is logged by the caller; nothing else happens.
#[cfg(target_os = "macos")]
pub(crate) fn drag_file(
    window: &mercury_ui::MainWindow,
    path: &std::path::Path,
    x: f32,
    y: f32,
) -> Result<(), String> {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSView};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use slint::ComponentHandle;
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let file_name = path.to_str().ok_or("the file name is not valid UTF-8")?;
    window
        .window()
        .with_winit_window(|winit_window| {
            let handle = winit_window
                .window_handle()
                .map_err(|error| format!("no native window: {error}"))?;
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                return Err("the window is not an AppKit window".to_owned());
            };
            // SAFETY: winit's AppKit handle points at the window's content view, which lives as
            // long as the window; it is only used here, on the main thread.
            let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
            let Some(native_window) = view.window() else {
                return Err("the view has no window".to_owned());
            };
            // AppKit's origin is the bottom left; Slint's the top left.
            let bounds = view.bounds();
            let location = NSPoint::new(
                f64::from(x),
                bounds.size.height - f64::from(y),
            );
            // A mouse-dragged event for the session: it places the drag image; the real mouse
            // events that follow come from the system.
            let event =
                NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    NSEventType::LeftMouseDragged,
                    location,
                    NSEventModifierFlags::empty(),
                    0.0,
                    native_window.windowNumber(),
                    None,
                    0,
                    1,
                    1.0,
                )
                .ok_or("the system did not make the drag event")?;
            let name = NSString::from_str(file_name);
            let rect = NSRect::new(location, NSSize::new(1.0, 1.0));
            // Deprecated in 10.13, but the non-deprecated session needs a custom
            // NSDraggingSource class; this one drags the file with the view as its source.
            #[expect(deprecated, reason = "the simple file drag; see above")]
            let started = view.dragFile_fromRect_slideBack_event(&name, rect, true, &event);
            if started {
                Ok(())
            } else {
                Err("the drag did not start".to_owned())
            }
        })
        .unwrap_or(Err("the window is gone".to_owned()))
}

/// Nothing to drag out on other systems.
#[cfg(not(target_os = "macos"))]
pub(crate) fn drag_file(
    _window: &mercury_ui::MainWindow,
    _path: &std::path::Path,
    _x: f32,
    _y: f32,
) -> Result<(), String> {
    Err("dragging a download out is only available on macOS".to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Instant;

    use mercury_downloads::DownloadId;
    use mercury_downloads::safety::{Assessment, Danger};

    use super::*;
    use crate::downloads::model::{DownloadList, FileFacts, NewItem};

    fn finished(assessment: Assessment) -> DownloadList {
        let now = Instant::now();
        let mut list = DownloadList::default();
        list.begin(NewItem {
            guid: "a".into(),
            url: "https://example.com/a.zip".into(),
            referrer: None,
            name_guess: "a.zip".into(),
            transfer: DownloadId(1),
            started_at_ms: 1,
            suggested_name: None,
            refetched: false,
            assessment,
            open_when_finished: false,
        });
        list.apply(
            mercury_downloads::DownloadEvent::Started {
                id: DownloadId(1),
                file_name: "a.zip".into(),
                target_path: PathBuf::from("/dl/a.zip"),
                partial_path: PathBuf::from("/dl/a.zip.part"),
                total_bytes: Some(5),
                mime_type: Some("application/zip".into()),
                final_url: url::Url::parse("https://example.com/a.zip").unwrap(),
                etag: None,
                last_modified: None,
                attachment: false,
            },
            now,
        );
        list.apply(
            mercury_downloads::DownloadEvent::Finished {
                id: DownloadId(1),
                target_path: PathBuf::from("/dl/a.zip"),
                received_bytes: 5,
            },
            now,
        );
        list
    }

    fn present() -> Option<FileFacts> {
        Some(FileFacts {
            regular: true,
            len: 5,
            id: (1, 1),
        })
    }

    #[test]
    fn a_finished_file_that_is_still_there_can_be_dragged() {
        let list = finished(Assessment::default());
        assert_eq!(
            draggable(&list.items()[0], present()),
            Some(PathBuf::from("/dl/a.zip"))
        );
        // Gone, changed, or not a regular file: nothing to drag.
        assert_eq!(draggable(&list.items()[0], None), None);
        assert_eq!(
            draggable(
                &list.items()[0],
                Some(FileFacts {
                    len: 6,
                    ..present().unwrap()
                })
            ),
            None
        );
        assert_eq!(
            draggable(
                &list.items()[0],
                Some(FileFacts {
                    regular: false,
                    ..present().unwrap()
                })
            ),
            None
        );
    }

    #[test]
    fn a_dangerous_download_is_dragged_only_after_keep() {
        let mut list = finished(Assessment {
            insecure: false,
            danger: Some(Danger::Executable),
        });
        assert_eq!(draggable(&list.items()[0], present()), None);
        assert!(list.keep("a"));
        assert_eq!(
            draggable(&list.items()[0], present()),
            Some(PathBuf::from("/dl/a.zip"))
        );
    }

    #[test]
    fn a_running_download_is_not_dragged() {
        let mut list = DownloadList::default();
        list.begin(NewItem {
            guid: "r".into(),
            url: "https://example.com/r.iso".into(),
            referrer: None,
            name_guess: "r.iso".into(),
            transfer: DownloadId(2),
            started_at_ms: 1,
            suggested_name: None,
            refetched: false,
            assessment: Assessment::default(),
            open_when_finished: false,
        });
        assert_eq!(draggable(&list.items()[0], present()), None);
    }
}
