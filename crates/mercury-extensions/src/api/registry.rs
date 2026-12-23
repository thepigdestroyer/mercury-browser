// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The table of namespaces, members and their permission gates: the `chrome.*`/`browser.*`
//! surface of this stage as data.
//!
//! Behaviour per Chrome's extension API reference (<https://developer.chrome.com/docs/extensions/reference/>)
//! and MDN's `browser.*` pages, which list each namespace's members, their arguments and the
//! manifest permissions they need. No schema file was copied: the table is written from those
//! public pages (Firefox's JSON schemas were read for shape ideas only, see THIRD-PARTY-NOTICES).
//!
//! A member is visible to an extension when the browser version is at least the member's
//! [`ApiVersion`] and the extension holds the member's permission (some members accept any of
//! several, [`RequiredPermissions::AnyOf`]).

use std::sync::LazyLock;

use crate::permissions::ApiPermission;

pub use super::schema::ApiVersion;
use super::schema::{
    Access, Arg, EventSchema, FunctionSchema, PropertySchema, TypeSchema, ValueType,
};

/// What an extension needs to call a member. Permissions are named by their manifest string
/// (`"storage"`): [`ApiPermission`] is not `Copy` (it keeps unknown names), so the static table
/// cannot hold the values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequiredPermissions {
    /// Nothing.
    None,
    /// Exactly this one.
    One(&'static str),
    /// Any one of these.
    AnyOf(&'static [&'static str]),
}

impl RequiredPermissions {
    /// Whether a set of granted permissions allows the member.
    pub fn allows(&self, has: impl Fn(&ApiPermission) -> bool) -> bool {
        match self {
            RequiredPermissions::None => true,
            RequiredPermissions::One(name) => has(&ApiPermission::parse(name)),
            RequiredPermissions::AnyOf(list) => {
                list.iter().any(|name| has(&ApiPermission::parse(name)))
            }
        }
    }

    /// The permission to show in a prompt: the first one.
    pub fn primary(&self) -> Option<ApiPermission> {
        match self {
            RequiredPermissions::None => None,
            RequiredPermissions::One(name) => Some(ApiPermission::parse(name)),
            RequiredPermissions::AnyOf(list) => list.first().map(|name| ApiPermission::parse(name)),
        }
    }
}

/// One namespace: its functions, events, types and properties.
#[derive(Debug)]
pub struct NamespaceSchema {
    /// The namespace name (`storage`).
    pub name: &'static str,
    /// Its functions.
    pub functions: &'static [FunctionSchema],
    /// Its events.
    pub events: &'static [EventSchema],
    /// Its named types.
    pub types: &'static [TypeSchema],
    /// Its properties.
    pub properties: &'static [PropertySchema],
}

/// A member found in the registry.
#[derive(Debug, Clone, Copy)]
pub enum Member {
    /// A function.
    Function(&'static FunctionSchema),
    /// An event.
    Event(&'static EventSchema),
    /// A named type.
    Type(&'static TypeSchema),
    /// A property.
    Property(&'static PropertySchema),
}

impl Member {
    /// The member's name.
    pub fn name(&self) -> &'static str {
        match self {
            Member::Function(f) => f.name,
            Member::Event(e) => e.name,
            Member::Type(t) => t.name,
            Member::Property(p) => p.name,
        }
    }
}

static TABLE: LazyLock<Vec<NamespaceSchema>> = LazyLock::new(build_table);

/// The registry of this stage's API surface.
#[derive(Debug, Clone, Copy)]
pub struct ApiRegistry {
    namespaces: &'static [NamespaceSchema],
}

impl Default for ApiRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ApiRegistry {
    /// The registry holding every namespace of this stage.
    pub fn new() -> ApiRegistry {
        ApiRegistry { namespaces: &TABLE }
    }

    /// Every namespace, in table order.
    pub fn namespaces(&self) -> &'static [NamespaceSchema] {
        self.namespaces
    }

    /// The namespace with this name.
    pub fn namespace(&self, name: &str) -> Option<&'static NamespaceSchema> {
        self.namespaces.iter().find(|n| n.name == name)
    }

    /// The member `member` of `namespace`, if the namespace has it.
    pub fn find(&self, namespace: &str, member: &str) -> Option<Member> {
        let ns = self.namespace(namespace)?;
        if let Some(f) = ns.functions.iter().find(|f| f.name == member) {
            return Some(Member::Function(f));
        }
        if let Some(e) = ns.events.iter().find(|e| e.name == member) {
            return Some(Member::Event(e));
        }
        if let Some(t) = ns.types.iter().find(|t| t.name == member) {
            return Some(Member::Type(t));
        }
        ns.properties
            .iter()
            .find(|p| p.name == member)
            .map(Member::Property)
    }

    /// Whether the member exists in this browser version.
    pub fn is_available(&self, namespace: &str, member: &str, version: &ApiVersion) -> bool {
        match self.find(namespace, member) {
            Some(Member::Function(f)) => f.min_version.is_none_or(|v| v <= *version),
            Some(Member::Event(e)) => e.min_version.is_none_or(|v| v <= *version),
            Some(_) => true,
            None => false,
        }
    }

    /// Every member visible in `version` to an extension holding `allowed` permissions, grouped
    /// by namespace: what the JavaScript prelude builds its namespace objects from.
    pub fn filter(
        &self,
        version: &ApiVersion,
        allowed: impl Fn(&ApiPermission) -> bool,
    ) -> Vec<(&'static str, Vec<Member>)> {
        let mut out = Vec::new();
        for ns in self.namespaces {
            let mut members = Vec::new();
            for f in ns.functions {
                if f.min_version.is_none_or(|v| v <= *version)
                    && required_permissions(ns.name, f.name).allows(&allowed)
                {
                    members.push(Member::Function(f));
                }
            }
            // The namespace object exists only when the extension may use part of it: a
            // namespace whose every function is gated out (storage without `storage`) is absent,
            // and its events and properties with it.
            if !members.iter().any(|m| matches!(m, Member::Function(_))) {
                continue;
            }
            for e in ns.events {
                if e.min_version.is_none_or(|v| v <= *version) {
                    members.push(Member::Event(e));
                }
            }
            for p in ns.properties {
                members.push(Member::Property(p));
            }
            out.push((ns.name, members));
        }
        out
    }
}

/// Whether a member exists in Manifest V3 (Chrome removed some MV2-only members).
pub fn chrome_mv3_available(namespace: &str, member: &str) -> bool {
    !matches!(
        (namespace, member),
        ("tabs", "executeScript")
            | ("tabs", "insertCSS")
            | ("tabs", "removeCSS")
            | ("extension", "getBackgroundPage")
            | ("runtime", "getBackgroundPage")
            | ("browserAction", _)
            | ("pageAction", _)
    )
}

/// The permission gate of a member (the first of several when any is accepted).
pub fn required_permission(namespace: &str, member: &str) -> Option<ApiPermission> {
    required_permissions(namespace, member).primary()
}

/// The permission gate of a member.
pub fn required_permissions(namespace: &str, member: &str) -> RequiredPermissions {
    match namespace {
        "storage" => RequiredPermissions::One("storage"),
        "tabs" => match member {
            "get" | "query" | "getCurrent" | "captureVisibleTab" => {
                RequiredPermissions::One("tabs")
            }
            _ => RequiredPermissions::None,
        },
        "alarms" => RequiredPermissions::One("alarms"),
        "declarativeNetRequest" => RequiredPermissions::AnyOf(&[
            "declarativeNetRequest",
            "declarativeNetRequestWithHostAccess",
        ]),
        "contextMenus" | "menus" => RequiredPermissions::One("contextMenus"),
        "sidePanel" => RequiredPermissions::One("sidePanel"),
        "userScripts" => RequiredPermissions::One("userScripts"),
        "runtime" => match member {
            "connectNative" | "sendNativeMessage" => RequiredPermissions::One("nativeMessaging"),
            _ => RequiredPermissions::None,
        },
        _ => RequiredPermissions::None,
    }
}

// ---- table helpers ------------------------------------------------------------------------

fn fun(namespace: &'static str, name: &'static str, args: Vec<Arg>) -> FunctionSchema {
    FunctionSchema {
        namespace,
        name,
        args,
        callback: true,
        returns: None,
        min_version: None,
    }
}

fn fun_since(
    namespace: &'static str,
    name: &'static str,
    args: Vec<Arg>,
    version: ApiVersion,
) -> FunctionSchema {
    FunctionSchema {
        min_version: Some(version),
        ..fun(namespace, name, args)
    }
}

fn event(namespace: &'static str, name: &'static str) -> EventSchema {
    EventSchema {
        namespace,
        name,
        arg: None,
        extra_args: Vec::new(),
        filters: None,
        min_version: None,
    }
}

fn event_with(
    namespace: &'static str,
    name: &'static str,
    arg: Option<Arg>,
    extra_args: Vec<Arg>,
    filters: Option<&'static str>,
) -> EventSchema {
    EventSchema {
        namespace,
        name,
        arg,
        extra_args,
        filters,
        min_version: None,
    }
}

fn ty(name: &'static str, value: ValueType) -> TypeSchema {
    TypeSchema { name, value }
}

fn prop(name: &'static str, value: ValueType, access: Access) -> PropertySchema {
    PropertySchema {
        name,
        value,
        access,
    }
}

fn req(name: &'static str, ty: ValueType) -> Arg {
    Arg::required(name, ty)
}

fn opt(name: &'static str, ty: ValueType) -> Arg {
    Arg::optional(name, ty)
}

fn str_ty() -> ValueType {
    ValueType::Str {
        min: 0,
        max: None,
        enum_values: None,
    }
}

fn int_ty() -> ValueType {
    ValueType::Int(None)
}

fn bool_ty() -> ValueType {
    ValueType::Bool
}

fn any_ty() -> ValueType {
    ValueType::Any
}

fn list_of(item: Arg) -> ValueType {
    ValueType::List(Box::new(item))
}

fn obj(props: Vec<super::schema::Prop>) -> ValueType {
    ValueType::Object(super::schema::ObjectSchema {
        props,
        additional: None,
        max_props: None,
    })
}

fn obj_extra(props: Vec<super::schema::Prop>, additional: Arg) -> ValueType {
    ValueType::Object(super::schema::ObjectSchema {
        props,
        additional: Some(Box::new(additional)),
        max_props: None,
    })
}

fn p(name: &'static str, ty: ValueType) -> super::schema::Prop {
    super::schema::Prop {
        name,
        arg: Arg::required(name, ty),
        optional: false,
    }
}

fn p_opt(name: &'static str, ty: ValueType) -> super::schema::Prop {
    super::schema::Prop {
        name,
        arg: Arg::optional(name, ty),
        optional: true,
    }
}

fn enum_ty(values: &[&str]) -> ValueType {
    ValueType::Enum(values.iter().map(|v| (*v).to_owned()).collect())
}

fn build_table() -> Vec<NamespaceSchema> {
    vec![
        storage_namespace(),
        runtime_namespace(),
        tabs_namespace(),
        windows_namespace(),
        alarms_namespace(),
        i18n_namespace(),
        permissions_namespace(),
        dnr_namespace(),
        action_namespace(),
        menus_namespace("contextMenus"),
        menus_namespace("menus"),
        extension_namespace(),
        side_panel_namespace(),
        user_scripts_namespace(),
    ]
}

fn storage_area_functions(
    ns: &'static str,
    area: &'static str,
    writable: bool,
) -> Vec<FunctionSchema> {
    let mut out = vec![fun(
        ns,
        Box::leak(format!("{area}.get").into_boxed_str()),
        vec![opt("keys", any_ty())],
    )];
    if writable {
        out.push(fun(
            ns,
            Box::leak(format!("{area}.set").into_boxed_str()),
            vec![req("items", obj_extra(Vec::new(), req("item", any_ty())))],
        ));
        out.push(fun(
            ns,
            Box::leak(format!("{area}.remove").into_boxed_str()),
            vec![req("keys", any_ty())],
        ));
        out.push(fun(
            ns,
            Box::leak(format!("{area}.clear").into_boxed_str()),
            Vec::new(),
        ));
    }
    out.push(fun(
        ns,
        Box::leak(format!("{area}.getBytesInUse").into_boxed_str()),
        vec![opt("keys", any_ty())],
    ));
    out
}

fn storage_namespace() -> NamespaceSchema {
    let mut functions = Vec::new();
    for area in ["local", "session", "sync"] {
        functions.extend(storage_area_functions("storage", area, true));
    }
    functions.extend(storage_area_functions("storage", "managed", false));
    NamespaceSchema {
        name: "storage",
        functions: Box::leak(functions.into_boxed_slice()),
        events: Box::leak(
            vec![event_with(
                "storage",
                "onChanged",
                Some(req(
                    "changes",
                    obj_extra(
                        Vec::new(),
                        req(
                            "change",
                            obj(vec![
                                p_opt("oldValue", any_ty()),
                                p_opt("newValue", any_ty()),
                            ]),
                        ),
                    ),
                )),
                vec![req("areaName", str_ty())],
                None,
            )]
            .into_boxed_slice(),
        ),
        types: Box::leak(
            vec![
                ty("StorageArea", any_ty()),
                ty(
                    "StorageChange",
                    obj(vec![
                        p_opt("oldValue", any_ty()),
                        p_opt("newValue", any_ty()),
                    ]),
                ),
            ]
            .into_boxed_slice(),
        ),
        properties: Box::leak(
            ["local", "session", "sync", "managed"]
                .iter()
                .map(|name| prop(name, any_ty(), Access::Read))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        ),
    }
}

fn runtime_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "runtime",
        functions: Box::leak(
            vec![
                fun("runtime", "getURL", vec![req("path", str_ty())]),
                fun("runtime", "getManifest", Vec::new()),
                fun("runtime", "getPlatformInfo", Vec::new()),
                fun(
                    "runtime",
                    "sendMessage",
                    vec![opt("extensionId", str_ty()), req("message", any_ty())],
                ),
                fun(
                    "runtime",
                    "connect",
                    vec![
                        opt("extensionId", str_ty()),
                        opt("connectInfo", obj(vec![p_opt("name", str_ty())])),
                    ],
                ),
                fun_since(
                    "runtime",
                    "getContexts",
                    vec![opt(
                        "filter",
                        obj(vec![
                            p_opt("contextTypes", list_of(req("type", str_ty()))),
                            p_opt("documentIds", list_of(req("id", str_ty()))),
                            p_opt("documentOrigins", list_of(req("origin", str_ty()))),
                            p_opt("documentUrls", list_of(req("url", str_ty()))),
                            p_opt("frameIds", list_of(req("id", int_ty()))),
                            p_opt("incognito", bool_ty()),
                            p_opt("tabIds", list_of(req("id", int_ty()))),
                            p_opt("windowIds", list_of(req("id", int_ty()))),
                        ]),
                    )],
                    ApiVersion::new(116, 0),
                ),
                fun("runtime", "openOptionsPage", Vec::new()),
                fun("runtime", "setUninstallURL", vec![req("url", str_ty())]),
                fun("runtime", "reload", Vec::new()),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(
            vec![
                event_with(
                    "runtime",
                    "onMessage",
                    Some(req("message", any_ty())),
                    vec![req(
                        "sender",
                        obj(vec![
                            p_opt("id", str_ty()),
                            p_opt("url", str_ty()),
                            p_opt("origin", str_ty()),
                            p_opt("tab", any_ty()),
                            p_opt("frameId", int_ty()),
                            p_opt("documentId", str_ty()),
                        ]),
                    )],
                    None,
                ),
                event_with(
                    "runtime",
                    "onMessageExternal",
                    Some(req("message", any_ty())),
                    vec![req("sender", any_ty())],
                    None,
                ),
                event_with(
                    "runtime",
                    "onConnect",
                    Some(req("port", any_ty())),
                    Vec::new(),
                    None,
                ),
                event_with(
                    "runtime",
                    "onConnectExternal",
                    Some(req("port", any_ty())),
                    Vec::new(),
                    None,
                ),
                event("runtime", "onInstalled"),
                event("runtime", "onStartup"),
                event("runtime", "onSuspend"),
                event("runtime", "onUpdateAvailable"),
            ]
            .into_boxed_slice(),
        ),
        types: Box::leak(
            vec![
                ty("Port", any_ty()),
                ty("MessageSender", any_ty()),
                ty(
                    "PlatformInfo",
                    obj(vec![
                        p("os", str_ty()),
                        p("arch", str_ty()),
                        p_opt("nacl_arch", str_ty()),
                    ]),
                ),
                ty("ExtensionContext", any_ty()),
            ]
            .into_boxed_slice(),
        ),
        properties: Box::leak(
            vec![
                prop("id", str_ty(), Access::Read),
                prop("lastError", any_ty(), Access::Read),
            ]
            .into_boxed_slice(),
        ),
    }
}

fn tab_type() -> ValueType {
    obj(vec![
        p("id", int_ty()),
        p("index", int_ty()),
        p("windowId", int_ty()),
        p_opt("openerTabId", int_ty()),
        p("active", bool_ty()),
        p("highlighted", bool_ty()),
        p("pinned", bool_ty()),
        p("audible", bool_ty()),
        p("muted", bool_ty()),
        p("discarded", bool_ty()),
        p_opt("groupId", int_ty()),
        p_opt("url", str_ty()),
        p_opt("pendingUrl", str_ty()),
        p_opt("title", str_ty()),
        p_opt("favIconUrl", str_ty()),
        p("status", enum_ty(&["loading", "complete", "unloaded"])),
        p("incognito", bool_ty()),
        p("frozen", bool_ty()),
        p("attention", bool_ty()),
    ])
}

fn query_info() -> ValueType {
    obj(vec![
        p_opt("active", bool_ty()),
        p_opt("audible", bool_ty()),
        p_opt("currentWindow", bool_ty()),
        p_opt("discarded", bool_ty()),
        p_opt("frozen", bool_ty()),
        p_opt("groupId", int_ty()),
        p_opt("highlighted", bool_ty()),
        p_opt("index", int_ty()),
        p_opt("lastFocusedWindow", bool_ty()),
        p_opt("muted", bool_ty()),
        p_opt("pinned", bool_ty()),
        p_opt("status", enum_ty(&["loading", "complete", "unloaded"])),
        p_opt("title", str_ty()),
        p_opt("url", str_ty()),
        p_opt("windowId", int_ty()),
        p_opt(
            "windowType",
            enum_ty(&["normal", "popup", "panel", "app", "devtools"]),
        ),
    ])
}

fn tabs_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "tabs",
        functions: Box::leak(
            vec![
                fun("tabs", "get", vec![req("tabId", int_ty())]),
                fun("tabs", "query", vec![req("queryInfo", query_info())]),
                fun(
                    "tabs",
                    "create",
                    vec![req(
                        "createProperties",
                        obj(vec![
                            p_opt("windowId", int_ty()),
                            p_opt("index", int_ty()),
                            p_opt("url", str_ty()),
                            p_opt("active", bool_ty()),
                            p_opt("pinned", bool_ty()),
                            p_opt("openerTabId", int_ty()),
                        ]),
                    )],
                ),
                fun(
                    "tabs",
                    "update",
                    vec![
                        opt("tabId", int_ty()),
                        req(
                            "updateProperties",
                            obj(vec![
                                p_opt("url", str_ty()),
                                p_opt("active", bool_ty()),
                                p_opt("highlighted", bool_ty()),
                                p_opt("muted", bool_ty()),
                                p_opt("openerTabId", int_ty()),
                                p_opt("pinned", bool_ty()),
                                p_opt("autoDiscardable", bool_ty()),
                            ]),
                        ),
                    ],
                ),
                fun("tabs", "remove", vec![req("tabIds", any_ty())]),
                fun("tabs", "reload", vec![opt("tabId", int_ty())]),
                fun("tabs", "duplicate", vec![req("tabId", int_ty())]),
                fun(
                    "tabs",
                    "move",
                    vec![
                        req("tabIds", any_ty()),
                        req(
                            "moveProperties",
                            obj(vec![p("index", int_ty()), p_opt("windowId", int_ty())]),
                        ),
                    ],
                ),
                fun("tabs", "discard", vec![opt("tabIds", any_ty())]),
                fun(
                    "tabs",
                    "highlight",
                    vec![req(
                        "highlightInfo",
                        obj(vec![p_opt("windowId", int_ty()), p("tabs", any_ty())]),
                    )],
                ),
                fun("tabs", "getCurrent", Vec::new()),
                fun("tabs", "getZoom", vec![opt("tabId", int_ty())]),
                fun(
                    "tabs",
                    "setZoom",
                    vec![
                        opt("tabId", int_ty()),
                        req("zoomFactor", ValueType::Double(None)),
                    ],
                ),
                fun(
                    "tabs",
                    "sendMessage",
                    vec![
                        req("tabId", int_ty()),
                        req("message", any_ty()),
                        opt(
                            "options",
                            obj(vec![
                                p_opt("frameId", int_ty()),
                                p_opt("documentId", str_ty()),
                            ]),
                        ),
                    ],
                ),
                fun(
                    "tabs",
                    "captureVisibleTab",
                    vec![opt("windowId", int_ty()), opt("options", any_ty())],
                ),
                fun(
                    "tabs",
                    "executeScript",
                    vec![opt("tabId", int_ty()), req("details", any_ty())],
                ),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(
            vec![
                event_with(
                    "tabs",
                    "onCreated",
                    Some(req("tab", tab_type())),
                    Vec::new(),
                    None,
                ),
                event_with(
                    "tabs",
                    "onUpdated",
                    Some(req("tabId", int_ty())),
                    vec![
                        req(
                            "changeInfo",
                            obj(vec![
                                p_opt("status", str_ty()),
                                p_opt("url", str_ty()),
                                p_opt("title", str_ty()),
                                p_opt("audible", bool_ty()),
                                p_opt("mutedInfo", any_ty()),
                                p_opt("favIconUrl", str_ty()),
                                p_opt("pinned", bool_ty()),
                                p_opt("groupId", int_ty()),
                            ]),
                        ),
                        req("tab", tab_type()),
                    ],
                    None,
                ),
                event_with(
                    "tabs",
                    "onMoved",
                    Some(req("tabId", int_ty())),
                    vec![req(
                        "moveInfo",
                        obj(vec![
                            p("windowId", int_ty()),
                            p("fromIndex", int_ty()),
                            p("toIndex", int_ty()),
                        ]),
                    )],
                    None,
                ),
                event_with(
                    "tabs",
                    "onActivated",
                    Some(req(
                        "activeInfo",
                        obj(vec![p("tabId", int_ty()), p("windowId", int_ty())]),
                    )),
                    Vec::new(),
                    None,
                ),
                event_with(
                    "tabs",
                    "onHighlighted",
                    Some(req("highlightInfo", any_ty())),
                    Vec::new(),
                    None,
                ),
                event_with(
                    "tabs",
                    "onRemoved",
                    Some(req("tabId", int_ty())),
                    vec![req("removeInfo", any_ty())],
                    None,
                ),
                event_with(
                    "tabs",
                    "onAttached",
                    Some(req("tabId", int_ty())),
                    vec![req("attachInfo", any_ty())],
                    None,
                ),
                event_with(
                    "tabs",
                    "onDetached",
                    Some(req("tabId", int_ty())),
                    vec![req("detachInfo", any_ty())],
                    None,
                ),
                event_with(
                    "tabs",
                    "onZoomChange",
                    Some(req("zoomChangeInfo", any_ty())),
                    Vec::new(),
                    None,
                ),
            ]
            .into_boxed_slice(),
        ),
        types: Box::leak(
            vec![
                ty("Tab", tab_type()),
                ty("QueryInfo", query_info()),
                ty("TabStatus", enum_ty(&["loading", "complete", "unloaded"])),
            ]
            .into_boxed_slice(),
        ),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn window_type() -> ValueType {
    obj(vec![
        p("id", int_ty()),
        p("focused", bool_ty()),
        p("incognito", bool_ty()),
        p(
            "state",
            enum_ty(&[
                "normal",
                "minimized",
                "maximized",
                "fullscreen",
                "locked-fullscreen",
            ]),
        ),
        p(
            "type",
            enum_ty(&["normal", "popup", "panel", "app", "devtools"]),
        ),
        p("tabs", list_of(req("tab", tab_type()))),
        p("alwaysOnTop", bool_ty()),
        p_opt("left", int_ty()),
        p_opt("top", int_ty()),
        p_opt("width", int_ty()),
        p_opt("height", int_ty()),
        p_opt("sessionId", str_ty()),
    ])
}

fn windows_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "windows",
        functions: Box::leak(
            vec![
                fun(
                    "windows",
                    "get",
                    vec![opt("windowId", int_ty()), opt("getInfo", any_ty())],
                ),
                fun("windows", "getCurrent", vec![opt("getInfo", any_ty())]),
                fun("windows", "getLastFocused", vec![opt("getInfo", any_ty())]),
                fun("windows", "create", vec![opt("createData", any_ty())]),
                fun(
                    "windows",
                    "update",
                    vec![req("windowId", int_ty()), req("updateInfo", any_ty())],
                ),
                fun("windows", "remove", vec![req("windowId", int_ty())]),
                fun("windows", "getAll", vec![opt("getInfo", any_ty())]),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(
            vec![
                event_with(
                    "windows",
                    "onCreated",
                    Some(req("window", window_type())),
                    Vec::new(),
                    None,
                ),
                event_with(
                    "windows",
                    "onRemoved",
                    Some(req("windowId", int_ty())),
                    Vec::new(),
                    None,
                ),
                event_with(
                    "windows",
                    "onFocusChanged",
                    Some(req("windowId", int_ty())),
                    Vec::new(),
                    None,
                ),
                event_with(
                    "windows",
                    "onBoundsChanged",
                    Some(req("window", window_type())),
                    Vec::new(),
                    None,
                ),
            ]
            .into_boxed_slice(),
        ),
        types: Box::leak(vec![ty("Window", window_type())].into_boxed_slice()),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn alarms_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "alarms",
        functions: Box::leak(
            vec![
                fun(
                    "alarms",
                    "create",
                    vec![
                        opt("name", str_ty()),
                        req(
                            "alarmInfo",
                            obj(vec![
                                p_opt("when", ValueType::Double(None)),
                                p_opt("delayInMinutes", ValueType::Double(None)),
                                p_opt("periodInMinutes", ValueType::Double(None)),
                            ]),
                        ),
                    ],
                ),
                fun("alarms", "get", vec![opt("name", str_ty())]),
                fun("alarms", "getAll", Vec::new()),
                fun("alarms", "clear", vec![opt("name", str_ty())]),
                fun("alarms", "clearAll", Vec::new()),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(
            vec![event_with(
                "alarms",
                "onAlarm",
                Some(req(
                    "alarm",
                    obj(vec![
                        p("name", str_ty()),
                        p("scheduledTime", ValueType::Double(None)),
                        p_opt("periodInMinutes", ValueType::Double(None)),
                    ]),
                )),
                Vec::new(),
                None,
            )]
            .into_boxed_slice(),
        ),
        types: Box::leak(
            vec![ty("Alarm", any_ty()), ty("AlarmCreateInfo", any_ty())].into_boxed_slice(),
        ),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn i18n_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "i18n",
        functions: Box::leak(
            vec![
                fun(
                    "i18n",
                    "getMessage",
                    vec![req("messageName", str_ty()), opt("substitutions", any_ty())],
                ),
                fun("i18n", "getUILanguage", Vec::new()),
                fun("i18n", "getAcceptLanguages", Vec::new()),
                fun("i18n", "detectLanguage", vec![req("text", str_ty())]),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(Vec::new().into_boxed_slice()),
        types: Box::leak(Vec::new().into_boxed_slice()),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn permissions_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "permissions",
        functions: Box::leak(
            vec![
                fun(
                    "permissions",
                    "contains",
                    vec![req("permissions", any_ty())],
                ),
                fun("permissions", "getAll", Vec::new()),
                fun("permissions", "request", vec![req("permissions", any_ty())]),
                fun("permissions", "remove", vec![req("permissions", any_ty())]),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(
            vec![
                event_with(
                    "permissions",
                    "onAdded",
                    Some(req("permissions", any_ty())),
                    Vec::new(),
                    None,
                ),
                event_with(
                    "permissions",
                    "onRemoved",
                    Some(req("permissions", any_ty())),
                    Vec::new(),
                    None,
                ),
            ]
            .into_boxed_slice(),
        ),
        types: Box::leak(vec![ty("Permissions", any_ty())].into_boxed_slice()),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn dnr_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "declarativeNetRequest",
        functions: Box::leak(
            vec![
                fun(
                    "declarativeNetRequest",
                    "updateDynamicRules",
                    vec![req(
                        "options",
                        obj(vec![
                            p_opt("removeRuleIds", list_of(req("id", int_ty()))),
                            p_opt("addRules", list_of(req("rule", any_ty()))),
                        ]),
                    )],
                ),
                fun(
                    "declarativeNetRequest",
                    "updateSessionRules",
                    vec![req("options", any_ty())],
                ),
                fun_since(
                    "declarativeNetRequest",
                    "updateStaticRules",
                    vec![req("options", any_ty())],
                    ApiVersion::new(111, 0),
                ),
                fun("declarativeNetRequest", "getDynamicRules", Vec::new()),
                fun("declarativeNetRequest", "getSessionRules", Vec::new()),
                fun_since(
                    "declarativeNetRequest",
                    "getDisabledRuleIds",
                    vec![req("options", any_ty())],
                    ApiVersion::new(111, 0),
                ),
                fun("declarativeNetRequest", "getEnabledRulesets", Vec::new()),
                fun(
                    "declarativeNetRequest",
                    "updateEnabledRulesets",
                    vec![req("options", any_ty())],
                ),
                fun(
                    "declarativeNetRequest",
                    "isRegexSupported",
                    vec![req(
                        "regexOptions",
                        obj(vec![
                            p("regex", str_ty()),
                            p_opt("isCaseSensitive", bool_ty()),
                            p_opt("requireCapturing", bool_ty()),
                        ]),
                    )],
                ),
                fun(
                    "declarativeNetRequest",
                    "getAvailableStaticRuleCount",
                    Vec::new(),
                ),
                fun(
                    "declarativeNetRequest",
                    "setExtensionActionOptions",
                    vec![req("options", any_ty())],
                ),
                fun(
                    "declarativeNetRequest",
                    "getMatchedRules",
                    vec![opt("filter", any_ty())],
                ),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(
            vec![
                event_with(
                    "declarativeNetRequest",
                    "onRuleMatchedDebug",
                    Some(req("info", any_ty())),
                    Vec::new(),
                    None,
                ),
                event_with(
                    "declarativeNetRequest",
                    "onRulesMatched",
                    Some(req("info", any_ty())),
                    Vec::new(),
                    Some("RuleMatchedInfo"),
                ),
            ]
            .into_boxed_slice(),
        ),
        types: Box::leak(
            vec![
                ty("Rule", any_ty()),
                ty(
                    "RuleActionType",
                    enum_ty(&[
                        "block",
                        "redirect",
                        "allow",
                        "upgradeScheme",
                        "modifyHeaders",
                        "allowAllRequests",
                    ]),
                ),
                ty(
                    "ResourceType",
                    enum_ty(&[
                        "main_frame",
                        "sub_frame",
                        "stylesheet",
                        "script",
                        "image",
                        "font",
                        "object",
                        "xmlhttprequest",
                        "ping",
                        "csp_report",
                        "media",
                        "websocket",
                        "webtransport",
                        "webbundle",
                        "other",
                    ]),
                ),
                ty("MatchedRule", any_ty()),
            ]
            .into_boxed_slice(),
        ),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn action_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "action",
        functions: Box::leak(
            vec![
                fun(
                    "action",
                    "setBadgeText",
                    vec![req(
                        "details",
                        obj(vec![p("text", str_ty()), p_opt("tabId", int_ty())]),
                    )],
                ),
                fun(
                    "action",
                    "getBadgeText",
                    vec![req("details", obj(vec![p_opt("tabId", int_ty())]))],
                ),
                fun(
                    "action",
                    "setBadgeBackgroundColor",
                    vec![req(
                        "details",
                        obj(vec![p("color", any_ty()), p_opt("tabId", int_ty())]),
                    )],
                ),
                fun(
                    "action",
                    "getBadgeBackgroundColor",
                    vec![req("details", obj(vec![p_opt("tabId", int_ty())]))],
                ),
                fun(
                    "action",
                    "setTitle",
                    vec![req(
                        "details",
                        obj(vec![p("title", str_ty()), p_opt("tabId", int_ty())]),
                    )],
                ),
                fun(
                    "action",
                    "getTitle",
                    vec![req("details", obj(vec![p_opt("tabId", int_ty())]))],
                ),
                fun(
                    "action",
                    "setIcon",
                    vec![req(
                        "details",
                        obj(vec![
                            p_opt("path", any_ty()),
                            p_opt("imageData", any_ty()),
                            p_opt("tabId", int_ty()),
                        ]),
                    )],
                ),
                fun(
                    "action",
                    "setPopup",
                    vec![req(
                        "details",
                        obj(vec![p("popup", str_ty()), p_opt("tabId", int_ty())]),
                    )],
                ),
                fun(
                    "action",
                    "getPopup",
                    vec![req("details", obj(vec![p_opt("tabId", int_ty())]))],
                ),
                fun("action", "enable", vec![opt("tabId", int_ty())]),
                fun("action", "disable", vec![opt("tabId", int_ty())]),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(
            vec![event_with(
                "action",
                "onClicked",
                Some(req("tab", tab_type())),
                Vec::new(),
                None,
            )]
            .into_boxed_slice(),
        ),
        types: Box::leak(
            vec![
                ty("BadgeTextDetails", any_ty()),
                ty("TitleDetails", any_ty()),
                ty("PopupDetails", any_ty()),
                ty("IconDetails", any_ty()),
                ty("ColorArray", any_ty()),
            ]
            .into_boxed_slice(),
        ),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn menus_namespace(name: &'static str) -> NamespaceSchema {
    NamespaceSchema {
        name,
        functions: Box::leak(
            vec![
                fun(name, "create", vec![req("createProperties", any_ty())]),
                fun(
                    name,
                    "update",
                    vec![req("id", any_ty()), req("updateProperties", any_ty())],
                ),
                fun(name, "remove", vec![req("menuItemId", any_ty())]),
                fun(name, "removeAll", Vec::new()),
                fun(name, "get", vec![req("menuItemId", any_ty())]),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(
            vec![event_with(
                name,
                "onClicked",
                Some(req("info", any_ty())),
                vec![req("tab", tab_type())],
                None,
            )]
            .into_boxed_slice(),
        ),
        types: Box::leak(
            vec![
                ty(
                    "ContextType",
                    enum_ty(&[
                        "all",
                        "page",
                        "frame",
                        "selection",
                        "link",
                        "editable",
                        "image",
                        "video",
                        "audio",
                        "launcher",
                        "browser_action",
                        "page_action",
                        "action",
                        "tab",
                    ]),
                ),
                ty(
                    "ItemType",
                    enum_ty(&["normal", "checkbox", "radio", "separator"]),
                ),
                ty("CreateProperties", any_ty()),
                ty("OnClickData", any_ty()),
            ]
            .into_boxed_slice(),
        ),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn extension_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "extension",
        functions: Box::leak(
            vec![
                fun("extension", "getURL", vec![req("path", str_ty())]),
                fun(
                    "extension",
                    "getViews",
                    vec![opt("fetchProperties", any_ty())],
                ),
                fun("extension", "isAllowedIncognitoAccess", Vec::new()),
                fun("extension", "isAllowedFileSchemeAccess", Vec::new()),
                fun("extension", "getBackgroundPage", Vec::new()),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(Vec::new().into_boxed_slice()),
        types: Box::leak(Vec::new().into_boxed_slice()),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn side_panel_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "sidePanel",
        functions: Box::leak(
            vec![
                fun("sidePanel", "setOptions", vec![req("options", any_ty())]),
                fun("sidePanel", "getOptions", vec![req("options", any_ty())]),
                fun(
                    "sidePanel",
                    "setPanelBehavior",
                    vec![req("behavior", any_ty())],
                ),
                fun_since(
                    "sidePanel",
                    "open",
                    vec![req("options", any_ty())],
                    ApiVersion::new(116, 0),
                ),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(Vec::new().into_boxed_slice()),
        types: Box::leak(
            vec![
                ty("PanelOptions", any_ty()),
                ty("OpenOptions", any_ty()),
                ty("PanelBehavior", any_ty()),
            ]
            .into_boxed_slice(),
        ),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

fn user_scripts_namespace() -> NamespaceSchema {
    NamespaceSchema {
        name: "userScripts",
        functions: Box::leak(
            vec![
                fun(
                    "userScripts",
                    "register",
                    vec![req("scripts", list_of(req("script", any_ty())))],
                ),
                fun("userScripts", "getScripts", Vec::new()),
                fun(
                    "userScripts",
                    "unregister",
                    vec![req("ids", list_of(req("id", str_ty())))],
                ),
                fun(
                    "userScripts",
                    "update",
                    vec![req("scripts", list_of(req("script", any_ty())))],
                ),
                fun_since(
                    "userScripts",
                    "configureWorld",
                    vec![req("properties", any_ty())],
                    ApiVersion::new(126, 0),
                ),
                fun_since(
                    "userScripts",
                    "resetWorld",
                    vec![opt("worldId", str_ty())],
                    ApiVersion::new(126, 0),
                ),
                fun_since(
                    "userScripts",
                    "getWorldConfigurations",
                    Vec::new(),
                    ApiVersion::new(126, 0),
                ),
            ]
            .into_boxed_slice(),
        ),
        events: Box::leak(Vec::new().into_boxed_slice()),
        types: Box::leak(
            vec![
                ty("RegisteredUserScript", any_ty()),
                ty(
                    "ExecutionWorld",
                    enum_ty(&["MAIN", "USER_SCRIPT", "ISOLATED"]),
                ),
                ty("WorldProperties", any_ty()),
            ]
            .into_boxed_slice(),
        ),
        properties: Box::leak(Vec::new().into_boxed_slice()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_namespace_name_is_unique() {
        let registry = ApiRegistry::new();
        let set: BTreeSet<&str> = registry.namespaces().iter().map(|n| n.name).collect();
        assert_eq!(set.len(), registry.namespaces().len());
    }

    #[test]
    fn every_member_name_is_unique_within_its_namespace() {
        let registry = ApiRegistry::new();
        for ns in registry.namespaces() {
            let mut names = BTreeSet::new();
            for f in ns.functions {
                assert!(names.insert(f.name), "{}.{} repeated", ns.name, f.name);
                assert_eq!(f.namespace, ns.name);
            }
            for e in ns.events {
                assert!(names.insert(e.name), "{}.{} repeated", ns.name, e.name);
                assert_eq!(e.namespace, ns.name);
            }
            for t in ns.types {
                assert!(names.insert(t.name), "{}.{} repeated", ns.name, t.name);
            }
            for p in ns.properties {
                assert!(names.insert(p.name), "{}.{} repeated", ns.name, p.name);
            }
        }
    }

    #[test]
    fn every_function_argument_name_is_unique_and_non_empty() {
        let registry = ApiRegistry::new();
        for ns in registry.namespaces() {
            for f in ns.functions {
                let mut names = BTreeSet::new();
                for a in &f.args {
                    assert!(!a.name.is_empty());
                    assert!(
                        names.insert(a.name),
                        "{}.{}: repeated argument",
                        ns.name,
                        f.name
                    );
                }
            }
        }
    }

    #[test]
    fn every_required_permission_is_a_known_permission() {
        let registry = ApiRegistry::new();
        let known: BTreeSet<&str> = ApiPermission::KNOWN_NAMES.iter().copied().collect();
        for ns in registry.namespaces() {
            for f in ns.functions {
                match required_permissions(ns.name, f.name) {
                    RequiredPermissions::None => {}
                    RequiredPermissions::One(name) => assert!(known.contains(name)),
                    RequiredPermissions::AnyOf(list) => {
                        assert!(!list.is_empty());
                        for name in list {
                            assert!(known.contains(name));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_documented_permission_gates() {
        assert_eq!(required_permission("runtime", "getURL"), None);
        assert_eq!(
            required_permission("tabs", "query"),
            Some(ApiPermission::Tabs)
        );
        assert_eq!(required_permission("i18n", "getMessage"), None);
        assert_eq!(
            required_permission("declarativeNetRequest", "updateDynamicRules"),
            Some(ApiPermission::DeclarativeNetRequest)
        );
        assert!(
            required_permissions("declarativeNetRequest", "updateDynamicRules")
                .allows(|p| { p == &ApiPermission::DeclarativeNetRequestWithHostAccess })
        );
        assert_eq!(
            required_permission("userScripts", "register"),
            Some(ApiPermission::UserScripts)
        );
        assert_eq!(
            required_permission("alarms", "create"),
            Some(ApiPermission::Alarms)
        );
        assert_eq!(
            required_permission("contextMenus", "create"),
            Some(ApiPermission::ContextMenus)
        );
        assert_eq!(
            required_permission("menus", "create"),
            Some(ApiPermission::ContextMenus)
        );
        assert_eq!(
            required_permission("storage", "local.get"),
            Some(ApiPermission::Storage)
        );
        assert_eq!(required_permission("windows", "create"), None);
    }

    #[test]
    fn the_namespace_snapshot() {
        let registry = ApiRegistry::new();
        let names: Vec<&str> = registry.namespaces().iter().map(|n| n.name).collect();
        assert_eq!(
            names,
            vec![
                "storage",
                "runtime",
                "tabs",
                "windows",
                "alarms",
                "i18n",
                "permissions",
                "declarativeNetRequest",
                "action",
                "contextMenus",
                "menus",
                "extension",
                "sidePanel",
                "userScripts",
            ]
        );
    }

    #[test]
    fn find_returns_each_kind_of_member() {
        let registry = ApiRegistry::new();
        assert!(matches!(
            registry.find("storage", "local.get"),
            Some(Member::Function(_))
        ));
        assert!(matches!(
            registry.find("storage", "onChanged"),
            Some(Member::Event(_))
        ));
        assert!(matches!(
            registry.find("tabs", "Tab"),
            Some(Member::Type(_))
        ));
        assert!(matches!(
            registry.find("runtime", "id"),
            Some(Member::Property(_))
        ));
        assert!(registry.find("runtime", "nope").is_none());
        assert!(registry.find("nope", "id").is_none());
    }

    #[test]
    fn a_member_added_later_is_hidden_before_its_version() {
        let registry = ApiRegistry::new();
        assert!(!registry.is_available("runtime", "getContexts", &ApiVersion::new(115, 0)));
        assert!(registry.is_available("runtime", "getContexts", &ApiVersion::new(116, 0)));
        assert!(registry.is_available("runtime", "getURL", &ApiVersion::ZERO));
    }

    #[test]
    fn filter_keeps_only_allowed_members() {
        let registry = ApiRegistry::new();
        let all = registry.filter(&ApiVersion::new(200, 0), |_| true);
        assert!(
            all.iter()
                .any(|(ns, members)| *ns == "tabs" && members.iter().any(|m| m.name() == "query"))
        );
        let nothing = registry.filter(&ApiVersion::ZERO, |_| false);
        assert!(!nothing.iter().any(|(ns, _)| *ns == "storage"));
        assert!(nothing.iter().any(|(ns, _)| *ns == "runtime"));
        let only_tabs = registry.filter(&ApiVersion::new(200, 0), |p| p == &ApiPermission::Tabs);
        assert!(
            only_tabs
                .iter()
                .any(|(ns, members)| *ns == "tabs" && members.iter().any(|m| m.name() == "query"))
        );
        assert!(!only_tabs.iter().any(|(ns, _)| *ns == "storage"));
    }

    #[test]
    fn mv3_availability() {
        assert!(!chrome_mv3_available("tabs", "executeScript"));
        assert!(!chrome_mv3_available("extension", "getBackgroundPage"));
        assert!(chrome_mv3_available("tabs", "query"));
        assert!(chrome_mv3_available("action", "setBadgeText"));
    }
}
