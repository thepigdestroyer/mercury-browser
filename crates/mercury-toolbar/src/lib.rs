// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The toolbar's items and their order, as data.
//!
//! A library with no engine, no Slint and no I/O. The interface receives only ordered item ids;
//! nothing here is Slint syntax or a Slint type.
//!
//! - [`ToolbarItem`]: the kinds of control the toolbar can hold, with the string ids
//!   `settings.json` saves.
//! - [`ToolbarLayout`]: the leading and trailing regions around the address field, with the
//!   rules that keep them valid (no duplicates, a size cap, exactly one browser menu).
//! - [`StoredToolbar`] and [`ToolbarNote`]: the saved shape, and the repairs a damaged or
//!   newer-version file gets when it loads.
//! - [`CustomiseSession`]: the edit of a layout with undo, as customise mode makes it.

#![deny(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod edit;
mod item;
mod layout;
mod persist;

pub use edit::{CustomiseSession, MAX_UNDO};
pub use item::ToolbarItem;
pub use layout::{MAX_ITEMS_PER_REGION, ToolbarEditError, ToolbarLayout, ToolbarRegion};
pub use persist::{StoredToolbar, ToolbarNote};
