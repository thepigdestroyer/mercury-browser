// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The model of a Mercury web app and of the small Dock apps generated for profiles and web
//! apps.
//!
//! A generated app bundle holds the tiny [`mercury-app-launcher`] executable, an `Info.plist`,
//! a `launch.json` that says which Mercury executable to run and with which arguments, and an
//! icon. This crate builds that model in memory and writes a bundle into a directory; it never
//! registers anything with LaunchServices, never signs, and never touches the Mercury
//! application bundle or its `Info.plist`.
//!
//! The same model parses a page's web app manifest ([`manifest`]), decides whether it can be
//! installed ([`installability`]) and gives it a stable identity ([`identity`]).

#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod bundle;
pub mod identity;
pub mod installability;
pub mod launch;
pub mod manifest;
pub mod plist;

pub use bundle::{BundleError, BundleLayout, BundleSpec, FileContents, write_bundle};
pub use identity::{
    BundleKind, MAX_BUNDLE_NAME_CHARS, WebAppId, bundle_file_name, bundle_identifier, web_app_id,
};
pub use installability::{InstallRefusal, Installability, installability};
pub use launch::{
    LAUNCH_CONFIG_FILE, LAUNCHER_EXECUTABLE, MAX_LAUNCH_CONFIG_BYTES, LaunchConfig, LaunchError,
    LaunchTarget,
};
pub use manifest::{
    DisplayMode, IconSize, MAX_MANIFEST_BYTES, ManifestError, ManifestIcon, WebAppManifest,
};
pub use plist::BundleInfo;
