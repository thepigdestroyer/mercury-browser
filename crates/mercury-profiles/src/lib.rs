// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Mercury Browser's profile registry: the named, coloured identities a user browses as, each
//! with its own data directory under the application's data directory.
//!
//! The registry is one JSON file, `profiles.json`, beside the profile directories. It is the
//! only place a profile's identity lives: a profile's directory never moves when it is renamed
//! or recoloured, and names are never used to build paths (ids are).
//!
//! This crate is the model: it reads and writes the registry file and validates it, but it does
//! not create profile directories, open the browser's profile path, or know about windows. The
//! desktop app decides what to do with a [`Registry`](registry::Registry) entry.
//!
//! The first run, and any installation that never touched profiles, has one profile: the
//! default one at `<app dir>/Default` (the historical directory). Loading a missing registry
//! returns that entry in memory and writes nothing.

#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod colour;
pub mod mode;
pub mod name;
pub mod profile;
pub mod registry;
pub mod selection;

pub use colour::{ColourError, ProfileColour};
pub use mode::Mode;
pub use name::{IdError, MAX_NAME_CHARS, NameError, ProfileId, ProfileName};
pub use profile::{DirectoryError, Profile, ProfilePaths, RelativeDirectory};
pub use registry::{
    FORMAT_VERSION, MAX_REGISTRY_BYTES, REGISTRY_FILE, Registry, RegistryError, RegistryLoad,
    RegistryProblem,
};
pub use selection::{SelectError, select};
