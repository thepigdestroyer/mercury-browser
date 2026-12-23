// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Stop and hard reload, until the engine's own versions land (EB32 and EF7 replace these).
//!
//! Stop runs `window.stop()` in the top-level document, the page's own way to end its loads.
//!
//! The hard reload is a plain reload for now. A reload re-fetches the page only if its
//! navigation carries the fetch cache mode "reload": Servo records that the navigation is a
//! reload (`Request::reload_navigation`) but `servo-net` 0.8.0 never maps it to a cache mode,
//! and the embedder API has no way to set one. So the page may still be answered from the HTTP
//! cache, memory or disk. Clearing the cache first was tried and removed: `NetworkManager::
//! clear_cache` clears every tab's cache (public and private contexts) and each
//! `ResourceThreads::clear_cache` blocks the calling thread until the net thread answers - it
//! froze the UI thread - and it still raced the reload. Bypassing the disk cache needs the
//! engine's own hard reload (or a `servo-net` change mapping `reload_navigation` to
//! `CacheMode::Reload`), not an embedder workaround.

use servo::WebView;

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

/// Reloads the page. Not yet a cache-bypassing reload; see the module note.
pub(crate) fn hard_reload(web_view: &WebView) {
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
