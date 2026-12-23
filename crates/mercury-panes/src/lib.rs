// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The pure layout model of split view, glance and web panels: a pane tree with split
//! ratios, focus order and rectangle layout, with no engine, window or disk.
//!
//! The pieces, each in its own module so that they can be written and tested apart:
//!
//! - [`geometry`]: [`Axis`], [`Direction`], [`Size`] and [`Rect`] with the split maths;
//! - [`ratio`]: [`Ratio`], the share of a split its first pane gets, in permille;
//! - [`tree`]: [`PaneTree`], two to four panes in a binary tree with focus, ratios,
//!   layout and hit testing;
//! - [`snapshot`]: [`PaneTreeSnapshot`], the plain form the session stores;
//! - [`panels`]: [`PanelSidebar`], the web panels beside the page;
//! - [`glance`]: [`Glance`], the floating link preview.
//!
//! The desktop app instantiates `PaneTree<TabId>`; this crate names no tab type, reads
//! no clock and touches no disk.

#![forbid(unsafe_code)]

pub mod geometry;
pub mod glance;
pub mod panels;
pub mod ratio;
pub mod snapshot;
pub mod tree;

pub use geometry::{Axis, Direction, Rect, Size};
pub use glance::{Glance, GlancePane};
pub use panels::{
    DEFAULT_PANEL_WIDTH, MAX_PANEL_WIDTH, MAX_PANELS, MIN_PANEL_WIDTH, PANEL_MAX_ZOOM,
    PANEL_MIN_ZOOM, PanelError, PanelId, PanelSide, PanelSidebar, WebPanel,
};
pub use ratio::{MAX_RATIO, MIN_RATIO, Ratio};
pub use snapshot::{PaneNodeSnapshot, PaneTreeSnapshot};
pub use tree::{MAX_PANES, PaneError, PaneId, PanePlacement, PaneTree};
