// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Open File… (⌘O) and files dropped on the window (nav-basics, MN09).
//!
//! A chosen or dropped file becomes a `file://` navigation that the user made (the same call as
//! the address bar's Return: `BrowserController::queue_navigation`), in the active tab if it
//! shows the new-tab page, else in a new tab. Only a user gesture produces `file:` addresses:
//! the panel and the drop are the gesture, and a web page still cannot open `file:`.
//!
//! The panel is the system open panel of `controls::file_panel`, attached to the browser window
//! as a sheet; automated runs never open it.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use mercury_ui::MainWindow;
use slint::ComponentHandle;
use talaria_core::{BrowserController, TabActivation};

use super::Context;

/// At most this many dropped files are opened; the rest are ignored with one log line.
pub(crate) const MAX_DROPPED_FILES: usize = 10;

/// Where a dropped or chosen file goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DropTarget {
    /// The active tab shows the new-tab page and takes the file.
    ActiveTab(String),
    /// A new tab, in the background.
    NewTab(String),
}

/// The `file://` URL of `path`, if it is an existing file: directories and vanished paths are
/// ignored (non-UTF-8 names are percent-encoded by the URL).
pub(crate) fn url_for_path(path: &Path) -> Option<String> {
    if !std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return None;
    }
    file_url(path)
}

/// The `file://` URL of `path`, whatever the filesystem says (non-UTF-8 names are
/// percent-encoded by the URL).
fn file_url(path: &Path) -> Option<String> {
    url::Url::from_file_path(path)
        .ok()
        .map(|url| url.to_string())
}

/// What opening `paths` does: the first file goes to the active tab when it shows the new-tab
/// page, every other to a new tab; at most `MAX_DROPPED_FILES` are opened, and directories and
/// vanished files are skipped without counting.
pub(crate) fn plan_drop(paths: &[PathBuf], active_is_new_tab_page: bool) -> Vec<DropTarget> {
    let mut targets = Vec::new();
    let mut active_takes_it = active_is_new_tab_page;
    for path in paths {
        if targets.len() == MAX_DROPPED_FILES {
            break;
        }
        let Some(url) = url_for_path(path) else {
            continue;
        };
        if active_takes_it {
            active_takes_it = false;
            targets.push(DropTarget::ActiveTab(url));
        } else {
            targets.push(DropTarget::NewTab(url));
        }
    }
    targets
}

fn open_targets(
    window: &MainWindow,
    controller: &RefCell<BrowserController>,
    targets: Vec<DropTarget>,
) {
    if targets.is_empty() {
        return;
    }
    for target in targets {
        let (address, activation) = match target {
            DropTarget::ActiveTab(address) => (address, None),
            DropTarget::NewTab(address) => (address, Some(TabActivation::Background)),
        };
        let result = match activation {
            None => controller
                .borrow_mut()
                .queue_navigation(&address)
                .map(|_| ()),
            Some(activation) => controller
                .borrow_mut()
                .open_tab_with(Some(&address), activation)
                .map(|_| ()),
        };
        if let Err(error) = result {
            log::warn!("could not open {address}: {error}");
        }
    }
    crate::ui_sync::sync_ui(window, &controller.borrow());
    window.window().request_redraw();
}

/// What the drop hook (a window event, with no controller of its own) and the panel need,
/// kept for the window's lifetime by `install`.
struct Installed {
    window: slint::Weak<MainWindow>,
    controller: Rc<RefCell<BrowserController>>,
}

thread_local! {
    static INSTALLED: RefCell<Option<Installed>> = const { RefCell::new(None) };
}

fn with_installed(action: impl FnOnce(&MainWindow, &Rc<RefCell<BrowserController>>)) {
    INSTALLED.with(|installed| {
        let installed = installed.borrow();
        let Some(installed) = installed.as_ref() else {
            return;
        };
        if let Some(window) = installed.window.upgrade() {
            action(&window, &installed.controller);
        }
    });
}

/// The controller the window runs on, for work that outlives the call that started it (the
/// file panel's completion).
fn controller_in_use() -> Option<Rc<RefCell<BrowserController>>> {
    INSTALLED.with(|installed| {
        installed
            .borrow()
            .as_ref()
            .map(|installed| Rc::clone(&installed.controller))
    })
}

thread_local! {
    /// Files dropped since the last flush. winit sends one `DroppedFile` event per file, so
    /// the cap has to be applied to the whole drop, not to each event.
    static DROPPED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    /// Opens the drop once the burst of events is over.
    static DROP_FLUSH: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// Files dropped on the window (winit's `DroppedFile`; it carries no position). They are
/// collected until the events of the drop are through, then opened in one plan.
pub(crate) fn file_dropped(path: &Path) {
    DROPPED.with(|dropped| dropped.borrow_mut().push(path.to_path_buf()));
    DROP_FLUSH.with(|flush| {
        let mut flush = flush.borrow_mut();
        let timer = flush.get_or_insert_with(slint::Timer::default);
        // Each event restarts it, so it fires once the whole drop has been delivered.
        timer.start(slint::TimerMode::SingleShot, Duration::ZERO, flush_dropped);
    });
}

fn flush_dropped() {
    let paths = DROPPED.with(|dropped| std::mem::take(&mut *dropped.borrow_mut()));
    if paths.is_empty() {
        return;
    }
    with_installed(|window, controller| {
        let active_is_new_tab_page = controller.borrow().active_state().url().is_empty();
        let targets = plan_drop(&paths, active_is_new_tab_page);
        if paths.len() > MAX_DROPPED_FILES && targets.len() == MAX_DROPPED_FILES {
            log::info!(
                "dropped {} files: only the first {MAX_DROPPED_FILES} are opened",
                paths.len()
            );
        }
        open_targets(window, controller, targets);
    });
}

pub(super) fn install(cx: &Context<'_>) {
    AUTOMATED.with(|automated| automated.set(cx.automated));
    INSTALLED.with(|installed| {
        installed.borrow_mut().replace(Installed {
            window: cx.window.as_weak(),
            controller: Rc::clone(cx.controller),
        });
    });
}

/// "Open File…": the system open panel (files only, one file), then the chosen file opens.
/// Does nothing while another sheet is attached, or in an automated run.
pub(crate) fn open_file_panel(window: &MainWindow, _controller: &RefCell<BrowserController>) {
    if crate::controls::file_panel::sheet_attached() || AUTOMATED.with(Cell::get) {
        return;
    }
    let window_weak = window.as_weak();
    let _sheet = crate::controls::file_panel::choose_files(
        window,
        false,
        &[],
        "Open File",
        Box::new(move |paths| {
            let (Some(window), Some(path)) = (window_weak.upgrade(), paths.first()) else {
                return;
            };
            let Some(controller) = controller_in_use() else {
                return;
            };
            let active_is_new_tab_page = controller.borrow().active_state().url().is_empty();
            let targets = plan_drop(std::slice::from_ref(path), active_is_new_tab_page);
            open_targets(&window, &controller, targets);
        }),
    );
}

thread_local! {
    /// `--exit-after`, `--screenshot` and other diagnostics: no panels.
    static AUTOMATED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nav-file-open-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the fixture directory is created");
        dir
    }

    fn file_in(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, b"x").expect("the fixture file is written");
        path
    }

    #[test]
    fn a_file_path_becomes_a_file_url() {
        let dir = fixture_dir("url");
        let spaced = dir.join("a b");
        std::fs::create_dir(&spaced).expect("the fixture directory is created");
        let page = file_in(&spaced, "c.html");

        let url = url_for_path(&page).expect("an existing file");

        assert!(url.starts_with("file:///"), "{url}");
        assert!(url.ends_with("/a%20b/c.html"), "{url}");
    }

    #[test]
    fn directories_missing_files_and_relative_paths_are_ignored() {
        let dir = fixture_dir("ignored");
        assert_eq!(url_for_path(&dir), None);
        assert_eq!(url_for_path(&dir.join("missing.html")), None);
        assert_eq!(url_for_path(Path::new("relative.html")), None);
    }

    #[test]
    #[cfg(unix)]
    fn a_non_utf8_name_is_still_a_file_url() {
        use std::os::unix::ffi::OsStrExt;

        // Not created: macOS file systems refuse a non-UTF-8 name, but the URL conversion is
        // the same code on every unix.
        let path = std::env::temp_dir().join(std::ffi::OsStr::from_bytes(b"caf\xe9.html"));

        let url = file_url(&path).expect("a file URL");

        assert!(url.starts_with("file:///"), "{url}");
        assert!(url.ends_with("/caf%E9.html"), "{url}");
        assert!(talaria_core::classify_address(&url).is_ok(), "{url}");
    }

    #[test]
    fn drop_paths_become_file_urls_or_are_ignored() {
        let dir = fixture_dir("drop");
        let files = (0..50)
            .map(|index| file_in(&dir, &format!("{index}.html")))
            .collect::<Vec<_>>();
        let mut paths = files;
        paths.push(dir.join("missing.html"));
        paths.push(dir.clone());

        let targets = plan_drop(&paths, false);
        assert_eq!(targets.len(), MAX_DROPPED_FILES);
        assert!(
            targets
                .iter()
                .all(|target| matches!(target, DropTarget::NewTab(_)))
        );
        assert!(matches!(
            &targets[0],
            DropTarget::NewTab(url) if url.ends_with("0.html")
        ));

        let targets = plan_drop(&paths, true);
        assert_eq!(targets.len(), MAX_DROPPED_FILES);
        assert!(matches!(&targets[0], DropTarget::ActiveTab(url) if url.ends_with("0.html")));
        assert!(
            targets[1..]
                .iter()
                .all(|target| matches!(target, DropTarget::NewTab(_)))
        );
    }

    #[test]
    fn a_missing_file_and_a_directory_do_not_count_toward_the_ten() {
        let dir = fixture_dir("count");
        let mut paths = vec![dir.clone(), dir.join("missing.html")];
        paths.extend((0..10).map(|index| file_in(&dir, &format!("{index}.html"))));

        assert_eq!(plan_drop(&paths, false).len(), MAX_DROPPED_FILES);
    }

    #[test]
    fn one_drop_of_many_files_opens_at_most_ten() {
        use talaria_core::BrowserController;

        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the window builds");
        let controller = Rc::new(RefCell::new(BrowserController::default()));
        INSTALLED.with(|installed| {
            installed.borrow_mut().replace(Installed {
                window: window.as_weak(),
                controller: Rc::clone(&controller),
            });
        });
        let dir = fixture_dir("burst");
        let files = (0..25)
            .map(|index| file_in(&dir, &format!("{index}.html")))
            .collect::<Vec<_>>();

        // winit sends one event per file; the burst is planned once, when it is over.
        for path in &files {
            file_dropped(path);
        }
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
        slint::platform::update_timers_and_animations();

        // The new-tab page takes the first file; the other nine open tabs.
        assert_eq!(controller.borrow().tabs().len(), MAX_DROPPED_FILES);
        INSTALLED.with(|installed| installed.borrow_mut().take());
    }
}
