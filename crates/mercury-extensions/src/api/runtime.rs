// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.runtime` and messaging (EE25): the extension's own identity, its platform info, the
//! manifest as JSON, one-way messages, ports (`connect`, `postMessage`, `disconnect`) and event
//! listeners.
//!
//! Behaviour per Chrome's `chrome.runtime` reference (<https://developer.chrome.com/docs/extensions/reference/api/runtime>):
//! `sendMessage` is one-way (a response comes back through the callback), `connect` returns a
//! port, and an event has `addListener`/`removeListener`/`hasListener`. Message delivery itself is
//! the shell's: this model queues what was sent and what arrived, and records fired events.

use std::collections::{BTreeMap, VecDeque};

use url::Url;

use crate::id::ExtensionId;

use super::dispatch::{ApiResponse, ExtensionContext, get_opt_str, get_str};
use super::limits::Limits;
use super::request::{ApiError, CallbackId, EventOp, ValidatedCall};
use super::schema::Value;
use super::views::ViewRegistry;

/// The operating system and CPU Chrome's `getPlatformInfo` reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformInfo {
    /// `os`: `mac`, `win`, `linux`, `cros`, `android`, `openbsd`, `fuchsia`.
    pub os: String,
    /// `arch`: `arm`, `arm64`, `x86-32`, `x86-64`, `mips`, ...
    pub arch: String,
}

impl PlatformInfo {
    /// The platform this build runs on.
    pub fn current() -> PlatformInfo {
        PlatformInfo {
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
        }
    }

    /// The JSON object Chrome returns.
    pub fn to_value(&self) -> Value {
        Value::Object(BTreeMap::from([
            ("os".to_owned(), Value::Str(self.os.clone())),
            ("arch".to_owned(), Value::Str(self.arch.clone())),
        ]))
    }
}

/// An event's identity: namespace and event name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ListenerKey {
    /// The namespace (`runtime`).
    pub namespace: &'static str,
    /// The event (`onMessage`).
    pub event: &'static str,
}

impl ListenerKey {
    /// A key.
    pub const fn new(namespace: &'static str, event: &'static str) -> ListenerKey {
        ListenerKey { namespace, event }
    }
}

/// Who sent a message or connected a port.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MessageSender {
    /// The extension's id (absent for a web page).
    pub id: Option<ExtensionId>,
    /// The document's URL.
    pub url: Option<Url>,
    /// The origin.
    pub origin: Option<String>,
    /// The tab, if the sender is a content script.
    pub tab: Option<i64>,
    /// The frame id.
    pub frame_id: Option<i64>,
    /// The document id.
    pub document_id: Option<String>,
}

impl MessageSender {
    /// The sender for a document of `ctx`.
    pub fn from_extension(ctx: &ExtensionContext) -> MessageSender {
        MessageSender {
            id: Some(ctx.id.clone()),
            url: Some(ctx.base_url.clone()),
            origin: Some(ctx.base_url.origin().ascii_serialization()),
            tab: None,
            frame_id: None,
            document_id: None,
        }
    }

    /// The JSON form of Chrome's `MessageSender`.
    pub fn to_value(&self) -> Value {
        let mut o = BTreeMap::new();
        if let Some(id) = &self.id {
            o.insert("id".to_owned(), Value::Str(id.as_str().to_owned()));
        }
        if let Some(url) = &self.url {
            o.insert("url".to_owned(), Value::Str(url.to_string()));
        }
        if let Some(origin) = &self.origin {
            o.insert("origin".to_owned(), Value::Str(origin.clone()));
        }
        if let Some(tab) = self.tab {
            o.insert("tab".to_owned(), Value::Int(tab));
        }
        if let Some(frame) = self.frame_id {
            o.insert("frameId".to_owned(), Value::Int(frame));
        }
        if let Some(document) = &self.document_id {
            o.insert("documentId".to_owned(), Value::Str(document.clone()));
        }
        Value::Object(o)
    }
}

/// A port from `connect`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PortId(pub u64);

/// One end of a connected port.
#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    /// The id.
    pub id: PortId,
    /// The name given to `connect`.
    pub name: String,
    /// The other extension, if it is not this one.
    pub peer: Option<ExtensionId>,
    /// The sender.
    pub sender: MessageSender,
    /// Messages received on this port, oldest first.
    pub received: VecDeque<Value>,
    /// How many were posted through it.
    pub posted: usize,
    /// Why it was disconnected, if it was.
    pub disconnected: Option<String>,
}

/// A message between contexts.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// Who sent it.
    pub from: MessageSender,
    /// The extension it is for (`None`: this extension's own contexts).
    pub to: Option<ExtensionId>,
    /// The port, for a port message.
    pub port: Option<PortId>,
    /// The message itself.
    pub payload: Value,
    /// When, in unix ms.
    pub at: i64,
}

/// One fired event, waiting for the shell to deliver it.
#[derive(Debug, Clone, PartialEq)]
pub struct EventRecord {
    /// Which event.
    pub key: ListenerKey,
    /// The arguments the listeners get.
    pub args: Vec<Value>,
    /// When, in unix ms.
    pub at: i64,
}

/// The answer to an event operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventOutcome {
    /// `addListener`: whether it was added.
    Added(bool),
    /// `removeListener`: whether one was removed.
    Removed(bool),
    /// `hasListener`.
    Has(bool),
}

/// The state behind `chrome.runtime`.
#[derive(Debug, Clone)]
pub struct RuntimeState {
    /// `getPlatformInfo`.
    pub platform: PlatformInfo,
    /// `runtime.lastError`, set by the shell when a callback failed.
    pub last_error: Option<String>,
    /// `setUninstallURL`'s URL, opened by the shell on uninstall.
    pub uninstall_url: Option<Url>,
    /// Set by `reload`; the shell restarts the extension when it sees it.
    pub reload_requested: bool,
    /// The page the shell last opened for `openOptionsPage`.
    pub options_page_opened: Option<Url>,
    /// Open ports.
    pub ports: BTreeMap<PortId, Port>,
    /// Registered listeners, per event.
    pub listeners: BTreeMap<ListenerKey, Vec<CallbackId>>,
    /// Messages this extension sent, waiting for the shell.
    pub outgoing: VecDeque<Message>,
    /// Messages that arrived for this extension, waiting.
    pub incoming: VecDeque<Message>,
    /// Fired events, waiting for the shell.
    pub events: VecDeque<EventRecord>,
    /// The extension pages open at once.
    pub views: ViewRegistry,
    /// The caps.
    pub limits: Limits,
    next_port: u64,
}

impl RuntimeState {
    /// A fresh state.
    pub fn new(platform: PlatformInfo, limits: Limits) -> RuntimeState {
        let views = ViewRegistry::new(limits.clone());
        RuntimeState {
            platform,
            last_error: None,
            uninstall_url: None,
            reload_requested: false,
            options_page_opened: None,
            ports: BTreeMap::new(),
            listeners: BTreeMap::new(),
            outgoing: VecDeque::new(),
            incoming: VecDeque::new(),
            events: VecDeque::new(),
            views,
            limits,
            next_port: 1,
        }
    }

    /// Records an event for the shell to deliver.
    pub fn fire(&mut self, key: ListenerKey, args: Vec<Value>, now: i64) {
        /// Most fired events kept before the shell drains them.
        const EVENT_LOG: usize = 1_000;
        if self.events.len() >= EVENT_LOG {
            self.events.pop_front();
        }
        self.events.push_back(EventRecord { key, args, at: now });
    }

    /// Drains the fired events.
    pub fn take_events(&mut self) -> Vec<EventRecord> {
        self.events.drain(..).collect()
    }

    /// Adds a listener; `false` if it was already registered.
    pub fn add_listener(
        &mut self,
        key: ListenerKey,
        callback: CallbackId,
    ) -> Result<bool, ApiError> {
        let total: usize = self.listeners.values().map(Vec::len).sum();
        if total >= self.limits.max_event_listeners {
            return Err(ApiError::TooMany {
                what: "event listeners",
                limit: self.limits.max_event_listeners,
            });
        }
        let list = self.listeners.entry(key).or_default();
        if list.contains(&callback) {
            return Ok(false);
        }
        list.push(callback);
        Ok(true)
    }

    /// Removes a listener; whether one was removed.
    pub fn remove_listener(&mut self, key: ListenerKey, callback: CallbackId) -> bool {
        let removed = match self.listeners.get_mut(&key) {
            Some(list) => {
                let before = list.len();
                list.retain(|c| c != &callback);
                before != list.len()
            }
            None => false,
        };
        if self.listeners.get(&key).is_some_and(Vec::is_empty) {
            self.listeners.remove(&key);
        }
        removed
    }

    /// Whether a listener is registered.
    pub fn has_listener(&mut self, key: ListenerKey, callback: CallbackId) -> bool {
        self.listeners
            .get(&key)
            .is_some_and(|list| list.contains(&callback))
    }

    fn message_size(message: &Value) -> usize {
        message.to_json().to_string().len()
    }

    fn check_target(&self, target: &str) -> Result<ExtensionId, ApiError> {
        let id = ExtensionId::parse(target).map_err(|_| ApiError::BadRequest {
            message: "invalid extension id",
        })?;
        Ok(id)
    }

    /// `runtime.sendMessage`: queues a one-way message.
    pub fn send_message(
        &mut self,
        ctx: &ExtensionContext,
        extension_id: Option<String>,
        payload: Value,
        now: i64,
    ) -> Result<(), ApiError> {
        if Self::message_size(&payload) > self.limits.max_message_bytes {
            return Err(ApiError::TooLarge {
                what: "a runtime message",
                limit: self.limits.max_message_bytes,
            });
        }
        let to = match extension_id {
            Some(target) => Some(self.check_target(&target)?),
            None => None,
        };
        let message = Message {
            from: MessageSender::from_extension(ctx),
            to,
            port: None,
            payload,
            at: now,
        };
        self.outgoing.push_back(message);
        Ok(())
    }

    /// `runtime.connect`: opens a port to `extension_id` (or to this extension's own contexts).
    pub fn connect(
        &mut self,
        ctx: &ExtensionContext,
        extension_id: Option<String>,
        name: Option<String>,
    ) -> Result<PortId, ApiError> {
        if self.ports.len() >= self.limits.max_ports {
            return Err(ApiError::TooMany {
                what: "ports",
                limit: self.limits.max_ports,
            });
        }
        let peer = match extension_id {
            Some(target) => Some(self.check_target(&target)?),
            None => None,
        };
        let id = PortId(self.next_port);
        self.next_port = self.next_port.saturating_add(1);
        self.ports.insert(
            id,
            Port {
                id,
                name: name.unwrap_or_default(),
                peer,
                sender: MessageSender::from_extension(ctx),
                received: VecDeque::new(),
                posted: 0,
                disconnected: None,
            },
        );
        Ok(id)
    }

    /// `port.postMessage`.
    pub fn post_message(
        &mut self,
        ctx: &ExtensionContext,
        port: PortId,
        payload: Value,
        now: i64,
    ) -> Result<(), ApiError> {
        if Self::message_size(&payload) > self.limits.max_message_bytes {
            return Err(ApiError::TooLarge {
                what: "a port message",
                limit: self.limits.max_message_bytes,
            });
        }
        let p = self
            .ports
            .get_mut(&port)
            .ok_or(ApiError::NotFound { what: "port" })?;
        if p.disconnected.is_some() {
            return Err(ApiError::InvalidState {
                message: "the port is disconnected",
            });
        }
        if p.posted >= self.limits.max_messages_per_port {
            return Err(ApiError::TooMany {
                what: "messages on one port",
                limit: self.limits.max_messages_per_port,
            });
        }
        p.posted = p.posted.saturating_add(1);
        let peer = p.peer.clone();
        let sender = p.sender.clone();
        self.outgoing.push_back(Message {
            from: sender,
            to: peer,
            port: Some(port),
            payload,
            at: now,
        });
        let _ = ctx;
        Ok(())
    }

    /// `port.disconnect`.
    pub fn disconnect(&mut self, port: PortId, reason: Option<String>) -> Result<(), ApiError> {
        let p = self
            .ports
            .get_mut(&port)
            .ok_or(ApiError::NotFound { what: "port" })?;
        if p.disconnected.is_some() {
            return Err(ApiError::InvalidState {
                message: "the port is already disconnected",
            });
        }
        p.disconnected = Some(reason.unwrap_or_default());
        self.ports.remove(&port);
        Ok(())
    }

    /// Delivers a message that arrived from another context.
    pub fn receive(&mut self, message: Message) -> Result<(), ApiError> {
        match message.port {
            Some(port) => {
                let p = self
                    .ports
                    .get_mut(&port)
                    .ok_or(ApiError::NotFound { what: "port" })?;
                if p.received.len() >= self.limits.max_messages_per_port {
                    return Err(ApiError::TooMany {
                        what: "messages on one port",
                        limit: self.limits.max_messages_per_port,
                    });
                }
                p.received.push_back(message.payload);
            }
            None => {
                if self.incoming.len() >= self.limits.max_messages_per_port {
                    return Err(ApiError::TooMany {
                        what: "pending messages",
                        limit: self.limits.max_messages_per_port,
                    });
                }
                self.incoming.push_back(message);
            }
        }
        Ok(())
    }

    /// Drains the incoming messages.
    pub fn take_incoming(&mut self) -> Vec<Message> {
        self.incoming.drain(..).collect()
    }

    /// Drains the outgoing messages.
    pub fn take_outgoing(&mut self) -> Vec<Message> {
        self.outgoing.drain(..).collect()
    }

    /// `runtime.setUninstallURL`: stores the URL (an empty string clears it).
    pub fn set_uninstall_url(&mut self, url: &str) -> Result<(), ApiError> {
        if url.is_empty() {
            self.uninstall_url = None;
            return Ok(());
        }
        let parsed = Url::parse(url).map_err(|_| ApiError::BadRequest {
            message: "invalid URL",
        })?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(ApiError::BadRequest {
                message: "the URL must be http or https",
            });
        }
        self.uninstall_url = Some(parsed);
        Ok(())
    }
}

/// Handles one validated `runtime` call.
pub fn dispatch_runtime(
    state: &mut RuntimeState,
    ctx: &ExtensionContext,
    now: i64,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_runtime_inner(state, ctx, now, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_runtime_inner(
    state: &mut RuntimeState,
    ctx: &ExtensionContext,
    now: i64,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    if let Some((event, op)) = call.event() {
        let key = ListenerKey::new(event.namespace, event.name);
        let callback = call.callback.ok_or(ApiError::BadRequest {
            message: "an event listener needs a callback",
        })?;
        return Ok(match op {
            EventOp::AddListener => ApiResponse::EventAdded(state.add_listener(key, callback)?),
            EventOp::RemoveListener => {
                ApiResponse::EventRemoved(state.remove_listener(key, callback))
            }
            EventOp::HasListener => ApiResponse::EventHas(state.has_listener(key, callback)),
        });
    }
    let response = match call.member {
        "getURL" => {
            let path = get_str(&call.args, 0, "path")?;
            ApiResponse::Ok(Value::Str(ctx.url_for(&path)?.to_string()))
        }
        "getManifest" => ApiResponse::Ok(Value::from_json(&ctx.manifest.to_json_value())),
        "getPlatformInfo" => ApiResponse::Ok(state.platform.to_value()),
        "sendMessage" => {
            let extension_id = get_opt_str(&call.args, 0, "extensionId")?;
            let message = call.args.get(1).cloned().ok_or(ApiError::BadRequest {
                message: "message is required",
            })?;
            state.send_message(ctx, extension_id, message, now)?;
            ApiResponse::Ok(Value::Null)
        }
        "connect" => {
            let extension_id = get_opt_str(&call.args, 0, "extensionId")?;
            let info = super::dispatch::get_opt_object(&call.args, 1, "connectInfo")?;
            let name = info.as_ref().and_then(|o| match o.get("name") {
                Some(Value::Str(s)) => Some(s.clone()),
                _ => None,
            });
            let id = state.connect(ctx, extension_id, name)?;
            let id = i64::try_from(id.0).map_err(|_| ApiError::InvalidState {
                message: "port id overflow",
            })?;
            ApiResponse::Ok(Value::Int(id))
        }
        "openOptionsPage" => {
            let url = ctx.options_page().ok_or(ApiError::NotFound {
                what: "options page",
            })?;
            state.options_page_opened = Some(url.clone());
            ApiResponse::Ok(Value::Str(url.to_string()))
        }
        "setUninstallURL" => {
            let url = get_str(&call.args, 0, "url")?;
            state.set_uninstall_url(&url)?;
            ApiResponse::Ok(Value::Null)
        }
        "reload" => {
            state.reload_requested = true;
            ApiResponse::Ok(Value::Null)
        }
        "getContexts" => ApiResponse::Ok(state.views.contexts_json()),
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "runtime",
                member: call.member,
            });
        }
    };
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::dispatch::InstallType;
    use crate::api::registry::ApiRegistry;
    use crate::api::request::validate;
    use crate::id::ExtensionId;
    use crate::manifest::{Manifest, ManifestLimits};

    fn ctx() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            br#"{"manifest_version":3,"name":"Test","version":"1.2.3","permissions":["storage"],"action":{"default_popup":"pop.html"},"options_ui":{"page":"options.html"}}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn state() -> RuntimeState {
        RuntimeState::new(PlatformInfo::current(), Limits::default())
    }

    fn call(
        state: &mut RuntimeState,
        ctx: &ExtensionContext,
        member: &str,
        args: Vec<Value>,
    ) -> ApiResponse {
        let request = crate::api::request::ApiRequest::call("runtime", member, args);
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        dispatch_runtime(state, ctx, 1_000, &validated)
    }

    #[test]
    fn get_url_returns_the_extension_url() {
        let out = call(
            &mut state(),
            &ctx(),
            "getURL",
            vec![Value::Str("a.html".into())],
        );
        assert_eq!(
            out,
            ApiResponse::Ok(Value::Str(
                "mercury-extension://abcdefghijklmnopabcdefghijklmnop/a.html".into()
            ))
        );
    }

    #[test]
    fn get_url_refuses_another_origin() {
        let out = call(
            &mut state(),
            &ctx(),
            "getURL",
            vec![Value::Str("//evil/x".into())],
        );
        assert!(out.is_error());
    }

    #[test]
    fn get_manifest_returns_the_typed_manifest_as_json() {
        let out = call(&mut state(), &ctx(), "getManifest", Vec::new());
        let ApiResponse::Ok(Value::Object(o)) = out else {
            panic!("object")
        };
        assert_eq!(o.get("name"), Some(&Value::Str("Test".into())));
        assert_eq!(o.get("version"), Some(&Value::Str("1.2.3".into())));
        assert_eq!(o.get("manifest_version"), Some(&Value::Int(3)));
    }

    #[test]
    fn get_platform_info_returns_os_and_arch() {
        let out = call(&mut state(), &ctx(), "getPlatformInfo", Vec::new());
        let ApiResponse::Ok(Value::Object(o)) = out else {
            panic!("object")
        };
        assert!(o.contains_key("os"));
        assert!(o.contains_key("arch"));
    }

    #[test]
    fn send_message_to_self_is_queued() {
        let ctx = ctx();
        let mut s = state();
        assert!(
            !call(
                &mut s,
                &ctx,
                "sendMessage",
                vec![Value::Null, Value::Str("hi".into())]
            )
            .is_error()
        );
        let sent = s.take_outgoing();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].payload, Value::Str("hi".into()));
        assert_eq!(sent[0].to, None);
        assert_eq!(sent[0].from.id, Some(ctx.id.clone()));
    }

    #[test]
    fn send_message_to_another_extension_keeps_the_target() {
        let ctx = ctx();
        let mut s = state();
        call(
            &mut s,
            &ctx,
            "sendMessage",
            vec![
                Value::Str("ponmlkjihgfedcbaponmlkjihgfedcba".into()),
                Value::Str("hi".into()),
            ],
        );
        let sent = s.take_outgoing();
        assert_eq!(
            sent[0].to.as_ref().map(ExtensionId::as_str),
            Some("ponmlkjihgfedcbaponmlkjihgfedcba")
        );
    }

    #[test]
    fn send_message_refuses_a_bad_target_id() {
        let mut s = state();
        let out = call(
            &mut s,
            &ctx(),
            "sendMessage",
            vec![Value::Str("nope".into()), Value::Str("x".into())],
        );
        assert!(out.is_error());
    }

    #[test]
    fn send_message_refuses_an_oversized_payload() {
        let ctx = ctx();
        let mut s = state();
        s.limits.max_message_bytes = 4;
        let out = call(
            &mut s,
            &ctx,
            "sendMessage",
            vec![Value::Null, Value::Str("longer than four".into())],
        );
        assert!(out.is_error());
    }

    #[test]
    fn connect_opens_a_port_and_post_message_queues_on_it() {
        let ctx = ctx();
        let mut s = state();
        let ApiResponse::Ok(Value::Int(port)) = call(
            &mut s,
            &ctx,
            "connect",
            vec![
                Value::Null,
                Value::Object(BTreeMap::from([(
                    "name".to_owned(),
                    Value::Str("chan".into()),
                )])),
            ],
        ) else {
            panic!("port id")
        };
        let port = PortId(port as u64);
        assert_eq!(s.ports.get(&port).map(|p| p.name.as_str()), Some("chan"));
        call(&mut s, &ctx, "connect", vec![Value::Null]);
        assert!(
            s.post_message(&ctx, port, Value::Str("m".into()), 5)
                .is_ok()
        );
        assert_eq!(s.ports.get(&port).map(|p| p.posted), Some(1));
        let sent = s.take_outgoing();
        assert_eq!(sent[0].port, Some(port));
    }

    #[test]
    fn the_port_cap_is_enforced() {
        let ctx = ctx();
        let mut s = state();
        s.limits.max_ports = 1;
        assert!(s.connect(&ctx, None, None).is_ok());
        assert!(matches!(
            s.connect(&ctx, None, None),
            Err(ApiError::TooMany { .. })
        ));
    }

    #[test]
    fn post_message_on_an_unknown_port_is_refused() {
        let ctx = ctx();
        let mut s = state();
        assert!(matches!(
            s.post_message(&ctx, PortId(99), Value::Null, 0),
            Err(ApiError::NotFound { .. })
        ));
    }

    #[test]
    fn disconnect_removes_the_port() {
        let ctx = ctx();
        let mut s = state();
        let id = s.connect(&ctx, None, None).unwrap();
        assert!(s.disconnect(id, Some("bye".into())).is_ok());
        assert!(!s.ports.contains_key(&id));
        assert!(s.disconnect(id, None).is_err());
    }

    #[test]
    fn the_message_cap_on_a_port_is_enforced() {
        let ctx = ctx();
        let mut s = state();
        s.limits.max_messages_per_port = 1;
        let id = s.connect(&ctx, None, None).unwrap();
        assert!(s.post_message(&ctx, id, Value::Null, 0).is_ok());
        assert!(matches!(
            s.post_message(&ctx, id, Value::Null, 0),
            Err(ApiError::TooMany { .. })
        ));
    }

    #[test]
    fn receive_delivers_to_a_port_or_the_incoming_queue() {
        let ctx = ctx();
        let mut s = state();
        let id = s.connect(&ctx, None, None).unwrap();
        let message = |port| Message {
            from: MessageSender::default(),
            to: None,
            port,
            payload: Value::Str("x".into()),
            at: 1,
        };
        assert!(s.receive(message(Some(id))).is_ok());
        assert_eq!(s.ports.get(&id).map(|p| p.received.len()), Some(1));
        assert!(s.receive(message(None)).is_ok());
        assert_eq!(s.take_incoming().len(), 1);
    }

    #[test]
    fn set_uninstall_url_accepts_http_and_https_and_empty() {
        let mut s = state();
        assert!(s.set_uninstall_url("https://example.com/bye").is_ok());
        assert!(s.uninstall_url.is_some());
        assert!(s.set_uninstall_url("").is_ok());
        assert!(s.uninstall_url.is_none());
        assert!(s.set_uninstall_url("javascript:alert(1)").is_err());
        assert!(s.set_uninstall_url("not a url").is_err());
    }

    #[test]
    fn reload_sets_the_flag() {
        let mut s = state();
        assert!(!s.reload_requested);
        call(&mut s, &ctx(), "reload", Vec::new());
        assert!(s.reload_requested);
    }

    #[test]
    fn open_options_page_returns_the_page() {
        let mut s = state();
        let out = call(&mut s, &ctx(), "openOptionsPage", Vec::new());
        assert_eq!(
            out,
            ApiResponse::Ok(Value::Str(
                "mercury-extension://abcdefghijklmnopabcdefghijklmnop/options.html".into()
            ))
        );
        assert!(s.options_page_opened.is_some());
    }

    #[test]
    fn open_options_page_without_one_is_refused() {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            br#"{"manifest_version":3,"name":"T","version":"1"}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        let ctx = ExtensionContext::new(id, manifest, InstallType::Normal).unwrap();
        let out = call(&mut state(), &ctx, "openOptionsPage", Vec::new());
        assert!(out.is_error());
    }

    #[test]
    fn an_event_listener_is_added_removed_and_found() {
        let mut s = state();
        let key = ListenerKey::new("runtime", "onMessage");
        assert!(s.add_listener(key, CallbackId(1)).unwrap());
        assert!(!s.add_listener(key, CallbackId(1)).unwrap());
        assert!(s.has_listener(key, CallbackId(1)));
        assert!(s.remove_listener(key, CallbackId(1)));
        assert!(!s.remove_listener(key, CallbackId(1)));
        assert!(!s.has_listener(key, CallbackId(1)));
    }

    #[test]
    fn the_listener_cap_is_enforced() {
        let mut s = state();
        s.limits.max_event_listeners = 1;
        let key = ListenerKey::new("runtime", "onMessage");
        assert!(s.add_listener(key, CallbackId(1)).is_ok());
        assert!(matches!(
            s.add_listener(key, CallbackId(2)),
            Err(ApiError::TooMany { .. })
        ));
    }

    #[test]
    fn an_event_call_through_dispatch_adds_the_listener() {
        let mut s = state();
        let request = crate::api::request::ApiRequest::event(
            "runtime",
            "onMessage",
            EventOp::AddListener,
            CallbackId(4),
        );
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        assert_eq!(
            dispatch_runtime(&mut s, &ctx(), 0, &validated),
            ApiResponse::EventAdded(true)
        );
        assert!(s.has_listener(ListenerKey::new("runtime", "onMessage"), CallbackId(4)));
    }

    #[test]
    fn a_fired_event_is_logged_and_bounded() {
        let mut s = state();
        let key = ListenerKey::new("runtime", "onMessage");
        for i in 0..1_050 {
            s.fire(key, vec![Value::Int(i)], 0);
        }
        let events = s.take_events();
        assert_eq!(events.len(), 1_000);
        assert!(s.take_events().is_empty());
    }

    #[test]
    fn an_unsupported_member_is_a_typed_error() {
        let mut s = state();
        let validated = crate::api::request::ValidatedCall {
            namespace: "runtime",
            member: "nope",
            kind: crate::api::request::CallKind::Function(
                &crate::api::registry::ApiRegistry::new()
                    .namespace("runtime")
                    .unwrap()
                    .functions[0],
            ),
            args: Vec::new(),
            callback: None,
        };
        let out = dispatch_runtime(&mut s, &ctx(), 0, &validated);
        assert!(out.is_error());
    }
}
