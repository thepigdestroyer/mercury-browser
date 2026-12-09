// SPDX-License-Identifier: MPL-2.0
//! The initial URLs of tabs whose pages do not exist yet.
//!
//! The engine creates a tab's web view from its initial URL at its next pump; until then the
//! URL is the only address the tab has. Per-site rules (zoom, autoplay, sound, permissions)
//! read it so that a restored tab gets its site's settings as soon as it loads.

use std::collections::HashMap;

use crate::{BrowserController, TabId};

/// The initial URL of every tab that has one and has not loaded yet, by tab id (the active
/// tab's included: its URL is taken on the engine's next pump).
pub fn tab_initials(controller: &BrowserController) -> HashMap<TabId, String> {
    controller
        .tabs()
        .filter_map(|tab| tab.pending_initial_url().map(|url| (tab.id(), url.clone())))
        .collect()
}
