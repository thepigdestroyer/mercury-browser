// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The CoreSpotlight model for Mercury's history and bookmarks (R13c 3.5, MM11).
//!
//! Mercury indexes history and bookmarks into Spotlight only when the user turns it on
//! (owner decision O-16: off by default, opt-in). This crate is the part of that with no
//! platform inside, so it is tested on every OS:
//!
//! - [`page`]: which pages may be indexed at all ([`is_indexable`]), the title and description
//!   an item shows, and the stable [`stable_id`] that identifies a page;
//! - [`snapshot`]: [`snapshot()`] turns the store's bookmark and history pages into one
//!   [`Snapshot`] of items, one per URL, with the size caps;
//! - [`changes`]: [`diff()`] gives the smallest set of index upserts and deletes between two
//!   snapshots;
//! - [`index`]: the per-profile index name and the per-profile domain identifiers, which are
//!   what makes deletion safe when more than one profile is running.
//!
//! Nothing here reads a clock, touches the disk or names a platform type: the caller ([the
//! desktop app's `platform/spotlight`]) owns the system index and passes in what the store
//! returned.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod changes;
mod index;
mod page;
mod snapshot;

pub use changes::{Changes, diff};
pub use index::{ProfileKey, domain_identifier, index_name, profile_domains, profile_key};
pub use page::{
    Domain, Item, MAX_DESCRIPTION_CHARS, MAX_TITLE_CHARS, MAX_URL_CHARS, Page, is_indexable,
    stable_id,
};
pub use snapshot::{MAX_HISTORY_ITEMS, MAX_ITEMS, Snapshot, snapshot};
