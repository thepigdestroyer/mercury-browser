// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
use std::time::{SystemTime, UNIX_EPOCH};

use mercury_ui::MainWindow;
use slint::platform::WindowEvent;
use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};

use crate::cli::{ExitBy, ExitRequest};

/// Ends the event loop, as the quit shortcut does; `main` then shuts the engine down in order.
pub(crate) fn request_quit() {
    if let Err(error) = slint::quit_event_loop() {
        log::warn!("could not quit: {error}");
    }
}

/// downloads-ui lane: a quit the user asked for (the quit shortcut, a Quit menu item, the
/// window's close button, closing the last tab): asks "Cancel N downloads and quit?" first
/// while downloads are running. Signals and the session's end quit without asking.
pub(crate) fn request_quit_asking() {
    crate::downloads::confirm_quit(request_quit);
}

/// Closing the window (its close button, or the close request `--exit-by close-request` sends)
/// quits like the quit shortcut. The window stays shown until the event loop has ended and the
/// engine's state has been taken: a window Slint hides by itself is suspended while the loop
/// exits (`suspend_all_hidden_windows`, i-slint-backend-winit-1.17.1/event_loop.rs:120-132,
/// 547-554), which tears rendering down before the engine has shut down.
pub(crate) fn quit_when_the_window_is_closed(window: &MainWindow) {
    window.window().on_close_requested(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        request_quit_asking(); // downloads-ui lane
        CloseRequestResponse::KeepWindowShown
    });
}

/// Starts the diagnostic `--exit-after` timer. The returned timer must be kept alive while the
/// event loop runs.
pub(crate) fn start_exit_request(window: &MainWindow, request: ExitRequest) -> Timer {
    let weak_window = window.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::SingleShot, request.after, move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        log::info!(
            "diagnostics: requesting a quit by {} at unix time {} ms",
            match request.by {
                ExitBy::CloseRequest => "close request",
                ExitBy::Quit => "quit",
                ExitBy::Terminate => "terminate request",
                ExitBy::LogOut => "log-out quit event",
            },
            unix_time_ms()
        );
        // nav-basics: only the requests that can reach the quit warning's question are marked,
        // just before they run, so the mark never outlives its quit (`--exit-by quit` did).
        match request.by {
            ExitBy::Quit => request_quit(),
            #[cfg(target_os = "macos")]
            ExitBy::Terminate => {
                crate::nav::quit_warning::mark_diagnostic_exit();
                crate::macos_terminate::send_terminate();
            }
            #[cfg(all(target_os = "macos", feature = "quit-diagnostics"))]
            ExitBy::LogOut => crate::macos_terminate::log_out_diagnostic::send_log_out_quit_event(),
            #[cfg(not(target_os = "macos"))]
            ExitBy::Terminate => log::warn!("diagnostics: this exit request needs macOS"),
            #[cfg(not(all(target_os = "macos", feature = "quit-diagnostics")))]
            ExitBy::LogOut => {
                log::warn!("diagnostics: this exit request needs a quit-diagnostics macOS build")
            }
            ExitBy::CloseRequest => {
                let Some(window) = weak_window.upgrade() else {
                    return;
                };
                crate::nav::quit_warning::mark_diagnostic_exit();
                // The winit backend makes this same call for the title bar's close button
                // (i-slint-backend-winit-1.17.1/event_loop.rs:240-244).
                if let Err(error) = window
                    .window()
                    .try_dispatch_event(WindowEvent::CloseRequested)
                {
                    crate::nav::quit_warning::clear_diagnostic_exit();
                    log::warn!("diagnostics: the close request failed: {error}");
                }
            }
        }
    });
    timer
}

fn unix_time_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    // nav-basics
    /// The diagnostic mark belongs to the quit that needs it (the ones that can ask), set when
    /// it runs: creating the timer must not leave it set for a later user quit.
    #[test]
    fn creating_the_exit_timer_marks_no_diagnostic_quit() {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the window builds");
        let request = ExitRequest {
            after: std::time::Duration::from_secs(3600),
            by: ExitBy::Quit,
        };
        let _timer = start_exit_request(&window, request);
        assert!(!crate::nav::quit_warning::diagnostic_exit_pending());
    }
}
