// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The files a print writes: the user's saved PDF or PNG (written as `.part`, renamed at the
//! end, so a failure leaves nothing half-written) and the temporary PDF handed to the printer
//! (in a private directory, readable by this user only, removed once the job is handed over).

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use super::{FilePicker, PanelOwner};
use crate::controls::file_panel::FileChosen;

/// A temporary PDF older than this is left from an earlier run and removed.
const STALE_AFTER: Duration = Duration::from_secs(60 * 60);

/// The folder a saved file is suggested in: the platform's Downloads folder.
pub(crate) fn downloads_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("Downloads"))
}

/// Writes `bytes` to `path` through `<path>.part`, renamed at the end. A failure removes the
/// part file.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = part_path(path);
    let result = (|| {
        let mut file = File::create(&part)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&part, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

fn part_path(path: &Path) -> PathBuf {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    PathBuf::from(part)
}

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// The private print directory of this run: `<dir>` itself with mode 0700, stale files removed.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let old = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|modified| SystemTime::now().duration_since(modified).ok())
                .is_some_and(|age| age > STALE_AFTER);
            if old {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

/// Writes `bytes` to a new file in `dir` (mode 0600) and returns its path.
pub(crate) fn write_private(dir: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    private_dir(dir)?;
    let name = format!(
        "{}-{}.pdf",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    );
    let path = dir.join(name);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(path)
}

/// The system's save panel for a print's file: an `NSSavePanel`, a sheet on the window the file is
/// saved from.
///
/// The event loop opens it, not [`FilePicker::save`] itself: the controller is pumped while the
/// browser window draws a frame, and making a panel can run an event loop of its own, which would
/// draw that window again. Not a timer either: Slint panics if a timer's callback runs an event
/// loop.
#[derive(Default)]
pub(crate) struct SystemFilePicker {
    /// The Print window's panel, while it is open.
    #[cfg(target_os = "macos")]
    print_panel:
        std::rc::Rc<std::cell::RefCell<Option<objc2::rc::Retained<objc2_app_kit::NSSavePanel>>>>,
}

#[cfg(target_os = "macos")]
impl FilePicker for SystemFilePicker {
    fn save(&self, owner: PanelOwner, suggested: &str, dir: &Path, done: FileChosen) {
        use objc2_app_kit::NSSavePanel;
        use objc2_foundation::{MainThreadMarker, NSString, NSURL};

        let suggested = suggested.to_owned();
        let dir = dir.to_owned();
        let print_panel = std::rc::Rc::clone(&self.print_panel);
        let opened = slint::spawn_local(async move {
            let _slint = crate::callback_scope::InSlintCallback::enter();
            let open_panel = std::rc::Rc::clone(&print_panel);
            let answered = move |path| {
                if owner == PanelOwner::PrintWindow {
                    open_panel.take();
                }
                done(path);
                // The next pump uses the answer, and a covered window would put that off.
                crate::engine::request_engine_pump();
            };
            let window = match owner {
                PanelOwner::Browser => crate::menus::browser_window(),
                PanelOwner::PrintWindow => super::window::print_ns_window(),
            };
            let (Some(main_thread), Some(window)) = (MainThreadMarker::new(), window) else {
                log::warn!("print: there is no window to attach the save panel to");
                answered(None);
                return;
            };
            let panel = NSSavePanel::savePanel(main_thread);
            panel.setNameFieldStringValue(&NSString::from_str(&suggested));
            let directory = NSURL::fileURLWithPath(&NSString::from_str(&dir.display().to_string()));
            panel.setDirectoryURL(Some(&directory));
            if owner == PanelOwner::PrintWindow {
                print_panel.replace(Some(panel.clone()));
            }
            crate::controls::file_panel::run_file_sheet(&window, panel, Box::new(answered));
        });
        if let Err(error) = opened {
            log::warn!("print: could not open the save panel: {error}");
        }
    }

    fn dismiss(&self) {
        let Some(panel) = self.print_panel.take() else {
            return;
        };
        if let Some(window) = panel.sheetParent() {
            window.endSheet(&panel);
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl FilePicker for SystemFilePicker {
    fn save(&self, _owner: PanelOwner, _suggested: &str, _dir: &Path, done: FileChosen) {
        log::warn!("print: no save panel on this platform yet");
        done(None);
    }

    fn dismiss(&self) {}

    fn available(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_file_is_written_through_a_part_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("page.pdf");
        write_atomically(&path, b"%PDF-1.7").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"%PDF-1.7");
        assert!(!part_path(&path).exists());
    }

    #[test]
    fn an_unwritable_target_leaves_no_part_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing").join("page.pdf");
        assert!(write_atomically(&path, b"x").is_err());
        assert!(!part_path(&path).exists());
    }

    #[cfg(unix)]
    #[test]
    fn the_temporary_pdf_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("print");
        let path = write_private(&dir, b"%PDF-1.7").unwrap();
        let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
        assert_eq!(fs::read(&path).unwrap(), b"%PDF-1.7");
        // A second write gets a different name.
        let second = write_private(&dir, b"%PDF-1.7").unwrap();
        assert_ne!(path, second);
    }

    #[test]
    fn a_stale_temporary_pdf_is_removed() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("print");
        fs::create_dir_all(&dir).unwrap();
        let stale = dir.join("old.pdf");
        fs::write(&stale, b"x").unwrap();
        let old = SystemTime::now() - STALE_AFTER - Duration::from_secs(60);
        let file = OpenOptions::new().write(true).open(&stale).unwrap();
        file.set_modified(old).unwrap();
        drop(file);
        let fresh = write_private(&dir, b"y").unwrap();
        assert!(!stale.exists());
        assert!(fresh.exists());
    }
}
