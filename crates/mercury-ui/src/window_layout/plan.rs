// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What a window shows for the stored settings, the window's session values, whether the interface
//! is live and the platform.

use mercury_settings::{AppearanceSettings, DockStart};

use super::{ChromePlan, Layout, Platform, WindowChrome};

/// What a window shows for these settings and session values. With `interface_live` false the
/// window has no tab-group interface.
pub fn plan(
    appearance: &AppearanceSettings,
    session: &WindowChrome,
    interface_live: bool,
    platform: Platform,
) -> ChromePlan {
    if !interface_live {
        return ChromePlan::todays_window();
    }
    let groups = &appearance.tab_groups;
    let layout = Layout::from_id(&appearance.layout);
    let show_pill = match layout {
        Layout::Mercury => groups.dock,
        Layout::Classic => groups.dock_in_classic,
    };
    ChromePlan {
        layout,
        show_tab_row: layout == Layout::Classic || !show_pill,
        show_pill,
        pill_small: session
            .pill_small
            .unwrap_or(groups.dock_starts == DockStart::Shrunk),
        integrated_title_bar: platform == Platform::MacOs,
    }
}
