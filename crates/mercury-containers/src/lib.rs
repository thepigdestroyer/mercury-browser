// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The container model (MB14 UI, MB15): identity, colour/icon and per-tab mapping.
//!
//! A container is an isolated cookie and storage jar inside one window: a tab
//! opened in "Work" never sees the cookies of a tab in "Shopping". The engine
//! half is EF13 (a storage partition id per web view); this crate is the shell
//! half that can be decided without an engine, a window or a file:
//!
//! - [`container`]: [`ContainerId`], [`Container`], [`ContainerKind`],
//!   [`ContainerError`] and [`ContainerBook`], the set of containers a profile
//!   has, with the reserved default container;
//! - [`style`]: [`ContainerColor`], [`ContainerIcon`], [`Style`] and
//!   [`next_style()`], the deterministic colour/icon hand-out;
//! - [`tabs`]: [`TabContainers`], which tab is in which container, with explicit
//!   assignments in insertion order (a container's storage key lives on
//!   [`ContainerId`]).
//!
//! Every type is pure data: nothing here reads the clock, touches the disk,
//! spawns a thread or names Servo, Slint or a tab type. Keys in
//! [`TabContainers`] are any `Copy + Eq + Hash` value (the app uses `TabId`).

#![forbid(unsafe_code)]

pub mod container;
pub mod style;
pub mod tabs;

pub use container::{
    Container, ContainerBook, ContainerError, ContainerId, ContainerKind, MAX_CONTAINER_ID,
    MAX_CONTAINERS, MAX_NAME_BYTES, STORAGE_KEY_PREFIX,
};
pub use style::{ContainerColor, ContainerIcon, Style, next_style};
pub use tabs::TabContainers;
