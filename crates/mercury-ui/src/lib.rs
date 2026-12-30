// SPDX-License-Identifier: MPL-2.0
slint::include_modules!();

// tabs-plus
mod tab_rows;
pub use tab_rows::{chip_offsets, drop_index, run_starts, update_tab_rows};

// theme-plumbing
mod theme;
pub use theme::{Look, apply_look};

// txt-2: the date and time picker's pure model
pub mod date_picker;

// settings-ui: the Appearance and Tab groups sections of the settings window
pub mod settings_sections;
pub mod tab_pill;

// layout-switch: the layouts, the plan and the feed of the tab-group overlays
pub mod window_layout;
