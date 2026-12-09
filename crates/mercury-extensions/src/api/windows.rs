// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.windows` (EE25): the windows model and its handlers.
//!
//! Behaviour per Chrome's `chrome.windows` reference (<https://developer.chrome.com/docs/extensions/reference/api/windows>):
//! `getCurrent`/`getLastFocused`/`get`/`getAll`, `create`, `update` and `remove`, and the events.
//! This model owns window state only: the tabs of a window live in [`super::tabs::TabModel`],
//! which is why a window value here carries no tab list (the shell fills it when it answers a
//! `getInfo.populate` query, and `windows.create` with a URL is finished by the shell creating
//! the tab). That keeps one owner per piece of state.

use std::collections::{BTreeMap, VecDeque};

use super::dispatch::{ApiResponse, ExtensionContext, field, get_int, get_object, get_opt_int};
use super::limits::Limits;
use super::request::{ApiError, ValidatedCall};
use super::schema::Value;

/// A window id, as the shell numbers them.
pub type WindowId = i64;

/// Chrome's `WindowState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowState {
    /// Normal.
    #[default]
    Normal,
    /// Minimized.
    Minimized,
    /// Maximized.
    Maximized,
    /// Fullscreen.
    Fullscreen,
    /// Fullscreen with the chrome locked.
    LockedFullscreen,
}

impl WindowState {
    /// Chrome's name.
    pub fn name(self) -> &'static str {
        match self {
            WindowState::Normal => "normal",
            WindowState::Minimized => "minimized",
            WindowState::Maximized => "maximized",
            WindowState::Fullscreen => "fullscreen",
            WindowState::LockedFullscreen => "locked-fullscreen",
        }
    }

    /// From Chrome's name.
    pub fn parse(s: &str) -> Option<WindowState> {
        Some(match s {
            "normal" => WindowState::Normal,
            "minimized" => WindowState::Minimized,
            "maximized" => WindowState::Maximized,
            "fullscreen" => WindowState::Fullscreen,
            "locked-fullscreen" => WindowState::LockedFullscreen,
            _ => return None,
        })
    }
}

/// Chrome's `WindowType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowType {
    /// A normal window.
    #[default]
    Normal,
    /// A popup (extension popups and windows.create({type: "popup"})).
    Popup,
    /// A panel.
    Panel,
    /// An app window.
    App,
    /// Devtools.
    Devtools,
}

impl WindowType {
    /// Chrome's name.
    pub fn name(self) -> &'static str {
        match self {
            WindowType::Normal => "normal",
            WindowType::Popup => "popup",
            WindowType::Panel => "panel",
            WindowType::App => "app",
            WindowType::Devtools => "devtools",
        }
    }

    /// From Chrome's name.
    pub fn parse(s: &str) -> Option<WindowType> {
        Some(match s {
            "normal" => WindowType::Normal,
            "popup" => WindowType::Popup,
            "panel" => WindowType::Panel,
            "app" => WindowType::App,
            "devtools" => WindowType::Devtools,
            _ => return None,
        })
    }
}

/// One window.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// The id.
    pub id: WindowId,
    /// Has focus.
    pub focused: bool,
    /// Private.
    pub incognito: bool,
    /// Normal, minimized, ...
    pub state: WindowState,
    /// Normal, popup, ...
    pub kind: WindowType,
    /// On top of other windows.
    pub always_on_top: bool,
    /// Bounds.
    pub left: Option<i32>,
    /// Bounds.
    pub top: Option<i32>,
    /// Bounds.
    pub width: Option<i32>,
    /// Bounds.
    pub height: Option<i32>,
    /// The session id, from the profile's session file.
    pub session_id: Option<String>,
}

impl Window {
    /// The JSON of Chrome's `Window` (without the tab list: see the module docs).
    pub fn to_value(&self) -> Value {
        let mut o = BTreeMap::new();
        o.insert("id".to_owned(), Value::Int(self.id));
        o.insert("focused".to_owned(), Value::Bool(self.focused));
        o.insert("incognito".to_owned(), Value::Bool(self.incognito));
        o.insert("state".to_owned(), Value::Str(self.state.name().to_owned()));
        o.insert("type".to_owned(), Value::Str(self.kind.name().to_owned()));
        o.insert("alwaysOnTop".to_owned(), Value::Bool(self.always_on_top));
        for (name, v) in [
            ("left", self.left),
            ("top", self.top),
            ("width", self.width),
            ("height", self.height),
        ] {
            if let Some(v) = v {
                o.insert(name.to_owned(), Value::Int(i64::from(v)));
            }
        }
        if let Some(session) = &self.session_id {
            o.insert("sessionId".to_owned(), Value::Str(session.clone()));
        }
        Value::Object(o)
    }
}

/// What happened to a window.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowEventKind {
    /// `onCreated`.
    Created,
    /// `onRemoved`.
    Removed,
    /// `onFocusChanged`.
    FocusChanged,
    /// `onBoundsChanged`.
    BoundsChanged,
}

/// One row of the window event log.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowEvent {
    /// The window.
    pub window_id: WindowId,
    /// What happened.
    pub kind: WindowEventKind,
}

/// The windows of a browser session.
#[derive(Debug, Clone)]
pub struct WindowModel {
    /// By id.
    pub windows: BTreeMap<WindowId, Window>,
    /// The window with focus.
    pub current: Option<WindowId>,
    /// The window focused last.
    pub last_focused: Option<WindowId>,
    /// Events the shell has not delivered.
    pub events: VecDeque<WindowEvent>,
    /// The caps.
    pub limits: Limits,
    next_id: WindowId,
}

impl WindowModel {
    /// An empty model.
    pub fn new(limits: Limits) -> WindowModel {
        WindowModel {
            windows: BTreeMap::new(),
            current: None,
            last_focused: None,
            events: VecDeque::new(),
            limits,
            next_id: 1,
        }
    }

    fn record(&mut self, window_id: WindowId, kind: WindowEventKind) {
        let cap = self.limits.max_windows.saturating_mul(4).max(1_000);
        if self.events.len() >= cap {
            self.events.pop_front();
        }
        self.events.push_back(WindowEvent { window_id, kind });
    }

    /// Drains the event log.
    pub fn take_events(&mut self) -> Vec<WindowEvent> {
        self.events.drain(..).collect()
    }

    /// Creates a window.
    pub fn create(&mut self, kind: WindowType, incognito: bool) -> Result<Window, ApiError> {
        if self.windows.len() >= self.limits.max_windows {
            return Err(ApiError::TooMany {
                what: "windows",
                limit: self.limits.max_windows,
            });
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let window = Window {
            id,
            focused: self.current.is_none(),
            incognito,
            state: WindowState::Normal,
            kind,
            always_on_top: false,
            left: None,
            top: None,
            width: None,
            height: None,
            session_id: None,
        };
        if window.focused {
            self.current = Some(id);
        }
        self.last_focused = Some(id);
        self.windows.insert(id, window.clone());
        self.record(id, WindowEventKind::Created);
        Ok(window)
    }

    /// One window.
    pub fn get(&self, id: WindowId) -> Result<&Window, ApiError> {
        self.windows
            .get(&id)
            .ok_or(ApiError::NotFound { what: "window" })
    }

    /// Gives focus to a window.
    pub fn focus(&mut self, id: WindowId) -> Result<(), ApiError> {
        if !self.windows.contains_key(&id) {
            return Err(ApiError::NotFound { what: "window" });
        }
        for window in self.windows.values_mut() {
            window.focused = window.id == id;
        }
        self.current = Some(id);
        self.last_focused = Some(id);
        self.record(id, WindowEventKind::FocusChanged);
        Ok(())
    }

    /// Updates a window from `updateInfo`.
    pub fn update(
        &mut self,
        id: WindowId,
        update: &BTreeMap<String, Value>,
    ) -> Result<Window, ApiError> {
        if field(update, "focused") == Some(&Value::Bool(true)) {
            self.focus(id)?;
        }
        let window = self
            .windows
            .get_mut(&id)
            .ok_or(ApiError::NotFound { what: "window" })?;
        let mut bounds_changed = false;
        if let Some(Value::Str(state)) = field(update, "state") {
            window.state = WindowState::parse(state).ok_or(ApiError::BadRequest {
                message: "invalid window state",
            })?;
            bounds_changed = true;
        }
        if let Some(Value::Bool(on_top)) = field(update, "alwaysOnTop") {
            window.always_on_top = *on_top;
        }
        for (name, slot) in [
            ("left", &mut window.left),
            ("top", &mut window.top),
            ("width", &mut window.width),
            ("height", &mut window.height),
        ] {
            if let Some(Value::Int(v)) = field(update, name) {
                *slot = Some(i32::try_from(*v).map_err(|_| ApiError::BadRequest {
                    message: "a window bound is out of range",
                })?);
                bounds_changed = true;
            }
        }
        if bounds_changed {
            self.record(id, WindowEventKind::BoundsChanged);
        }
        self.windows
            .get(&id)
            .cloned()
            .ok_or(ApiError::NotFound { what: "window" })
    }

    /// Removes a window.
    pub fn remove(&mut self, id: WindowId) -> Result<(), ApiError> {
        self.windows
            .remove(&id)
            .ok_or(ApiError::NotFound { what: "window" })?;
        if self.current == Some(id) {
            self.current = None;
        }
        if self.last_focused == Some(id) {
            self.last_focused = self.windows.keys().next_back().copied();
        }
        self.record(id, WindowEventKind::Removed);
        Ok(())
    }

    /// Every window.
    pub fn all(&self) -> Vec<&Window> {
        self.windows.values().collect()
    }
}

/// Handles one validated `windows` call.
pub fn dispatch_windows(
    state: &mut WindowModel,
    _ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_windows_inner(state, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_windows_inner(
    state: &mut WindowModel,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    if call.event().is_some() {
        return Ok(ApiResponse::EventAdded(true));
    }
    let response = match call.member {
        "get" => {
            let id = get_opt_int(&call.args, 0, "windowId")?
                .or(state.current)
                .ok_or(ApiError::NotFound { what: "window" })?;
            ApiResponse::Ok(state.get(id)?.to_value())
        }
        "getCurrent" => {
            let id = state.current.ok_or(ApiError::NotFound {
                what: "current window",
            })?;
            ApiResponse::Ok(state.get(id)?.to_value())
        }
        "getLastFocused" => {
            let id = state
                .last_focused
                .or(state.current)
                .ok_or(ApiError::NotFound { what: "window" })?;
            ApiResponse::Ok(state.get(id)?.to_value())
        }
        "getAll" => ApiResponse::Ok(Value::List(
            state.all().into_iter().map(Window::to_value).collect(),
        )),
        "create" => {
            let info = get_object(&call.args, 0, "createData")?;
            let kind = match field(&info, "type") {
                Some(Value::Str(s)) => WindowType::parse(s).ok_or(ApiError::BadRequest {
                    message: "invalid window type",
                })?,
                _ => WindowType::Normal,
            };
            let incognito = matches!(field(&info, "incognito"), Some(Value::Bool(true)));
            let window = state.create(kind, incognito)?;
            if matches!(field(&info, "focused"), Some(Value::Bool(true))) {
                state.focus(window.id)?;
            }
            ApiResponse::Ok(window.to_value())
        }
        "update" => {
            let id = get_int(&call.args, 0, "windowId")?;
            let info = get_object(&call.args, 1, "updateInfo")?;
            ApiResponse::Ok(state.update(id, &info)?.to_value())
        }
        "remove" => {
            let id = get_int(&call.args, 0, "windowId")?;
            state.remove(id)?;
            ApiResponse::Ok(Value::Null)
        }
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "windows",
                member: call.member,
            });
        }
    };
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::dispatch::{ApiHost, InstallType, dispatch};
    use crate::api::registry::ApiRegistry;
    use crate::api::request::{ApiRequest, validate};
    use crate::id::ExtensionId;
    use crate::manifest::{Manifest, ManifestLimits};

    fn ctx() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            br#"{"manifest_version":3,"name":"T","version":"1"}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn model() -> WindowModel {
        WindowModel::new(Limits::default())
    }

    fn call(m: &mut WindowModel, member: &str, args: Vec<Value>) -> ApiResponse {
        let request = ApiRequest::call("windows", member, args);
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        dispatch_windows(m, &ctx(), &validated)
    }

    fn object(pairs: &[(&str, Value)]) -> Value {
        Value::Object(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        )
    }

    #[test]
    fn create_makes_the_first_window_focused() {
        let mut m = model();
        let w = m.create(WindowType::Normal, false).unwrap();
        assert!(w.focused);
        assert_eq!(m.current, Some(w.id));
        assert_eq!(m.last_focused, Some(w.id));
        let second = m.create(WindowType::Popup, true).unwrap();
        assert!(!second.focused);
        assert!(second.incognito);
    }

    #[test]
    fn the_window_cap_is_enforced() {
        let mut m = model();
        m.limits.max_windows = 1;
        m.create(WindowType::Normal, false).unwrap();
        assert!(matches!(
            m.create(WindowType::Normal, false),
            Err(ApiError::TooMany { .. })
        ));
    }

    #[test]
    fn focus_moves_between_windows() {
        let mut m = model();
        let a = m.create(WindowType::Normal, false).unwrap();
        let b = m.create(WindowType::Normal, false).unwrap();
        m.focus(b.id).unwrap();
        assert!(!m.get(a.id).unwrap().focused);
        assert!(m.get(b.id).unwrap().focused);
        assert_eq!(m.current, Some(b.id));
        assert!(matches!(
            m.take_events().last(),
            Some(WindowEvent {
                kind: WindowEventKind::FocusChanged,
                ..
            })
        ));
    }

    #[test]
    fn focus_of_an_unknown_window_is_refused() {
        let mut m = model();
        assert!(m.focus(42).is_err());
    }

    #[test]
    fn update_sets_state_bounds_and_always_on_top() {
        let mut m = model();
        let w = m.create(WindowType::Normal, false).unwrap();
        let info = object(&[
            ("state", Value::Str("maximized".into())),
            ("left", Value::Int(10)),
            ("top", Value::Int(20)),
            ("width", Value::Int(800)),
            ("height", Value::Int(600)),
            ("alwaysOnTop", Value::Bool(true)),
        ]);
        let updated = m
            .update(
                w.id,
                match &info {
                    Value::Object(o) => o,
                    _ => unreachable!(),
                },
            )
            .unwrap();
        assert_eq!(updated.state, WindowState::Maximized);
        assert_eq!(updated.width, Some(800));
        assert!(updated.always_on_top);
        let events = m.take_events();
        assert!(
            events
                .iter()
                .any(|e| e.kind == WindowEventKind::BoundsChanged)
        );
    }

    #[test]
    fn update_refuses_a_bad_state_and_an_out_of_range_bound() {
        let mut m = model();
        let w = m.create(WindowType::Normal, false).unwrap();
        let bad_state = BTreeMap::from([("state".to_owned(), Value::Str("sideways".into()))]);
        assert!(m.update(w.id, &bad_state).is_err());
        let huge = BTreeMap::from([("left".to_owned(), Value::Int(i64::from(i32::MAX) + 1))]);
        assert!(m.update(w.id, &huge).is_err());
    }

    #[test]
    fn update_with_focused_true_focuses_the_window() {
        let mut m = model();
        let _a = m.create(WindowType::Normal, false).unwrap();
        let b = m.create(WindowType::Normal, false).unwrap();
        let info = BTreeMap::from([("focused".to_owned(), Value::Bool(true))]);
        m.update(b.id, &info).unwrap();
        assert_eq!(m.current, Some(b.id));
    }

    #[test]
    fn remove_drops_the_window_and_moves_the_current_one() {
        let mut m = model();
        let a = m.create(WindowType::Normal, false).unwrap();
        let b = m.create(WindowType::Normal, false).unwrap();
        m.focus(b.id).unwrap();
        m.remove(b.id).unwrap();
        assert_eq!(m.current, None);
        assert_eq!(m.last_focused, Some(a.id));
        assert!(matches!(m.remove(b.id), Err(ApiError::NotFound { .. })));
    }

    #[test]
    fn window_to_value_has_chromes_fields() {
        let mut m = model();
        let w = m.create(WindowType::Popup, true).unwrap();
        let Value::Object(o) = w.to_value() else {
            panic!("object")
        };
        assert_eq!(o.get("id"), Some(&Value::Int(w.id)));
        assert_eq!(o.get("type"), Some(&Value::Str("popup".into())));
        assert_eq!(o.get("incognito"), Some(&Value::Bool(true)));
        assert_eq!(o.get("state"), Some(&Value::Str("normal".into())));
        assert!(!o.contains_key("tabs"));
    }

    #[test]
    fn the_state_and_type_names_round_trip() {
        for state in [
            WindowState::Normal,
            WindowState::Minimized,
            WindowState::Maximized,
            WindowState::Fullscreen,
            WindowState::LockedFullscreen,
        ] {
            assert_eq!(WindowState::parse(state.name()), Some(state));
        }
        for kind in [
            WindowType::Normal,
            WindowType::Popup,
            WindowType::Panel,
            WindowType::App,
            WindowType::Devtools,
        ] {
            assert_eq!(WindowType::parse(kind.name()), Some(kind));
        }
        assert_eq!(WindowState::parse("nope"), None);
        assert_eq!(WindowType::parse("nope"), None);
    }

    #[test]
    fn the_handlers_reach_the_model() {
        let mut m = model();
        let ApiResponse::Ok(Value::Object(o)) = call(
            &mut m,
            "create",
            vec![object(&[("type", Value::Str("popup".into()))])],
        ) else {
            panic!()
        };
        let id = match o.get("id") {
            Some(Value::Int(i)) => *i,
            _ => panic!("id"),
        };
        assert!(!call(&mut m, "get", vec![Value::Int(id)]).is_error());
        assert!(!call(&mut m, "getAll", vec![]).is_error());
        assert!(!call(&mut m, "getCurrent", vec![]).is_error());
        assert!(!call(&mut m, "getLastFocused", vec![]).is_error());
        assert!(
            !call(
                &mut m,
                "update",
                vec![
                    Value::Int(id),
                    object(&[("alwaysOnTop", Value::Bool(true))])
                ]
            )
            .is_error()
        );
        assert!(!call(&mut m, "remove", vec![Value::Int(id)]).is_error());
    }

    #[test]
    fn get_current_without_a_window_is_refused() {
        let mut m = model();
        assert!(call(&mut m, "getCurrent", vec![]).is_error());
        assert!(call(&mut m, "getLastFocused", vec![]).is_error());
    }

    #[test]
    fn the_dispatch_router_reaches_windows() {
        struct Host {
            windows: WindowModel,
            ctx: ExtensionContext,
        }
        impl ApiHost for Host {
            fn windows(&mut self) -> Option<&mut WindowModel> {
                Some(&mut self.windows)
            }
            fn extension(&self) -> &ExtensionContext {
                &self.ctx
            }
        }
        let mut host = Host {
            windows: model(),
            ctx: ctx(),
        };
        let response = dispatch(
            &mut host,
            &ApiRegistry::new(),
            &ApiRequest::call("windows", "create", vec![object(&[])]),
        );
        assert!(!response.is_error());
        assert_eq!(host.windows.windows.len(), 1);
    }

    #[test]
    fn events_are_bounded() {
        let mut m = model();
        m.limits.max_windows = 1;
        for _ in 0..2_000 {
            m.record(1, WindowEventKind::Created);
        }
        assert_eq!(m.take_events().len(), 1_000);
    }
}
