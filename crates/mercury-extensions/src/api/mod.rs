// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The `chrome.*`/`browser.*` API surface of extensions (EE25), without the engine: the schema
//! model, the registry of namespaces, request validation and the dispatcher, plus the handlers of
//! the namespaces this stage implements (storage, runtime messaging, tabs and windows models,
//! alarms, i18n, permissions, declarativeNetRequest over `mercury-dnr`, action, contextMenus,
//! userScripts), the view model of extension pages (popup, options, side panel; EE27) and the
//! `contextMenus` model (EE34).
//!
//! The JavaScript prelude that builds the namespace objects in an extension page is not here: it
//! runs inside the extension's own pages and workers (OD-30), which the shell hosts. This crate
//! receives a JSON-shaped [`ApiRequest`](request::ApiRequest) and answers with an
//! [`ApiResponse`](dispatch::ApiResponse). Nothing here reads the clock, the file system or the
//! network: the shell passes time in ([`dispatch::ApiHost::now`]) and owns the real backends.

pub mod action;
pub mod alarms;
pub mod dispatch;
pub mod dnr;
pub mod extension;
pub mod host;
pub mod i18n;
pub mod limits;
pub mod menus;
pub mod permissions_api;
pub mod registry;
pub mod request;
pub mod runtime;
pub mod schema;
pub mod storage;
pub mod tabs;
pub mod user_scripts;
pub mod views;
pub mod windows;
