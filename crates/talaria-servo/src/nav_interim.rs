// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Stop and hard reload, until the engine's own versions land (EB32 and EF7 replace these).
//!
//! Stop runs `window.stop()` in the top-level document, the page's own way to end its loads.
//! A hard reload clears the HTTP cache and then reloads, so the page is fetched again.

use servo::{Servo, WebView};

use crate::site_data::contained;

/// Ends the top-level document's loads. The script's result is not needed.
pub(crate) const STOP_SCRIPT: &str = "window.stop();";

/// Stops the page's loads from the top-level document.
pub(crate) fn stop_loading(web_view: &WebView) {
    web_view.evaluate_javascript(STOP_SCRIPT, |result| {
        if let Err(error) = result {
            log::info!("stop script failed: {error:?}");
        }
    });
}

/// Clears the HTTP cache, then reloads the page so that it is fetched again.
pub(crate) fn reload_bypassing_cache(web_view: &WebView, servo: &Servo) {
    contained("clearing the cache for a hard reload", || {
        servo.network_manager().clear_cache();
    });
    // The reload after a failed clear anyway: only the cached copy was lost.
    web_view.reload();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stop_script_is_the_page_stop_call_and_nothing_else() {
        assert_eq!(STOP_SCRIPT, "window.stop();");
    }
}
