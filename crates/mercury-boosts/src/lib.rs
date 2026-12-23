// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What a user changes on a site: Boosts (per-site CSS, zapped elements, a site font) and the
//! user style sheets and user scripts of MD44.
//!
//! Data only: records, site matching, limits, validation and the JSON form. Nothing here touches
//! the engine, Slint or the disk; the browser reads the assembled CSS and scripts and injects
//! them.

#![deny(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod boosts;
mod record;
mod site;

pub use boosts::{Boosts, BoostsError, FORMAT_VERSION};
pub use record::{
    BoostRecord, FontSetting, MAX_ASSEMBLED_CSS_BYTES, MAX_CSS_BYTES, MAX_DOCUMENT_BYTES,
    MAX_FONT_FAMILY_LEN, MAX_FONT_SIZE_PERCENT, MAX_RECORDS, MAX_SCRIPT_BYTES, MAX_SELECTOR_LEN,
    MAX_SELECTORS, MIN_FONT_SIZE_PERCENT, RecordError, RunAt, Scope, UserScript, UserStyle,
    check_selector,
};
pub use site::{MAX_HOST_LEN, Site, SiteError};
