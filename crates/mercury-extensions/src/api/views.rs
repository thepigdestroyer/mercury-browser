// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The extension page model (EE27): the popup, options page, side panel, background and devtools
//! contexts open at once, plus the popup size rule and the manifest's page URLs.
//!
//! Behaviour per Chrome's `chrome.extension.getViews` (<https://developer.chrome.com/docs/extensions/reference/api/extension>)
//! and its popup documentation: a popup is at most 800x600 and at least 25x25 CSS pixels, and one tab
//! has at most one popup per extension (opening another replaces it).

use std::collections::BTreeMap;

use url::Url;

use crate::id::ExtensionId;

use super::dispatch::{ApiResponse, ExtensionContext};
use super::limits::Limits;
use super::request::{ApiError, ValidatedCall};
use super::schema::Value;

/// Which page a view is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ViewKind {
    /// The action popup.
    Popup,
    /// The options page.
    Options,
    /// The side panel.
    SidePanel,
    /// A background page (MV2).
    Background,
    /// The devtools page.
    Devtools,
}

impl ViewKind {
    /// Chrome's lowercase name (the `getViews` type).
    pub fn name(self) -> &'static str {
        match self {
            ViewKind::Popup => "popup",
            ViewKind::Options => "tab",
            ViewKind::SidePanel => "side_panel",
            ViewKind::Background => "background",
            ViewKind::Devtools => "devtools",
        }
    }

    /// Chrome's `ExtensionContextType` name (`runtime.getContexts`).
    pub fn context_type(self) -> &'static str {
        match self {
            ViewKind::Popup => "POPUP",
            ViewKind::Options => "TAB",
            ViewKind::SidePanel => "SIDE_PANEL",
            ViewKind::Background => "BACKGROUND",
            ViewKind::Devtools => "DEVTOOLS",
        }
    }

    /// From `getViews`' `type` (`popup`, `tab`, `side_panel`, `background`, `devtools`).
    pub fn parse(s: &str) -> Option<ViewKind> {
        Some(match s {
            "popup" => ViewKind::Popup,
            "tab" => ViewKind::Options,
            "side_panel" => ViewKind::SidePanel,
            "background" => ViewKind::Background,
            "devtools" => ViewKind::Devtools,
            _ => return None,
        })
    }
}

/// A view id, unique in the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(pub u64);

/// One open extension page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// The id.
    pub id: ViewId,
    /// Which extension.
    pub extension: ExtensionId,
    /// Which page.
    pub kind: ViewKind,
    /// The tab it belongs to, if any.
    pub tab: Option<i64>,
    /// The window it belongs to, if any.
    pub window: Option<i64>,
    /// The page's URL.
    pub document_url: Url,
    /// Open from a private window.
    pub incognito: bool,
    /// When it opened, in unix ms.
    pub opened_at: i64,
}

impl View {
    /// The JSON of Chrome's `ExtensionContext` (what `runtime.getContexts` returns).
    pub fn to_context_value(&self) -> Value {
        let mut o = BTreeMap::new();
        o.insert(
            "contextType".to_owned(),
            Value::Str(self.kind.context_type().to_owned()),
        );
        o.insert(
            "documentUrl".to_owned(),
            Value::Str(self.document_url.to_string()),
        );
        o.insert(
            "documentOrigin".to_owned(),
            Value::Str(self.document_url.origin().ascii_serialization()),
        );
        o.insert("incognito".to_owned(), Value::Bool(self.incognito));
        o.insert("frameId".to_owned(), Value::Int(0));
        if let Some(tab) = self.tab {
            o.insert("tabId".to_owned(), Value::Int(tab));
        }
        if let Some(window) = self.window {
            o.insert("windowId".to_owned(), Value::Int(window));
        }
        Value::Object(o)
    }
}

/// Where a view lives: the tab and window it belongs to, and whether it is a private window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewPlacement {
    /// The tab, if any.
    pub tab: Option<i64>,
    /// The window, if any.
    pub window: Option<i64>,
    /// Opened from a private window.
    pub incognito: bool,
}

/// The extension pages open in the browser.
#[derive(Debug, Clone, Default)]
pub struct ViewRegistry {
    /// By id.
    pub views: BTreeMap<ViewId, View>,
    /// The caps.
    pub limits: Limits,
    next_id: u64,
}

impl ViewRegistry {
    /// An empty registry.
    pub fn new(limits: Limits) -> ViewRegistry {
        ViewRegistry {
            views: BTreeMap::new(),
            limits,
            next_id: 1,
        }
    }

    /// Opens a page. A popup replaces the same extension's popup in the same tab.
    pub fn open(
        &mut self,
        extension: ExtensionId,
        kind: ViewKind,
        placement: ViewPlacement,
        document_url: Url,
        now: i64,
    ) -> Result<ViewId, ApiError> {
        let ViewPlacement {
            tab,
            window,
            incognito,
        } = placement;
        if kind == ViewKind::Popup
            && let Some(tab) = tab
        {
            let old = self
                .views
                .iter()
                .find(|(_, v)| {
                    v.kind == ViewKind::Popup && v.tab == Some(tab) && v.extension == extension
                })
                .map(|(id, _)| *id);
            if let Some(old) = old {
                self.views.remove(&old);
            }
        }
        if self.views.len() >= self.limits.max_contexts {
            return Err(ApiError::TooMany {
                what: "extension contexts",
                limit: self.limits.max_contexts,
            });
        }
        let id = ViewId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.views.insert(
            id,
            View {
                id,
                extension,
                kind,
                tab,
                window,
                document_url,
                incognito,
                opened_at: now,
            },
        );
        Ok(id)
    }

    /// Closes a page.
    pub fn close(&mut self, id: ViewId) -> Option<View> {
        self.views.remove(&id)
    }

    /// The first page of a kind in a tab.
    pub fn find(&self, kind: ViewKind, tab: Option<i64>) -> Option<&View> {
        self.views.values().find(|v| v.kind == kind && v.tab == tab)
    }

    /// Every page of one extension.
    pub fn for_extension(&self, extension: &ExtensionId) -> Vec<&View> {
        self.views
            .values()
            .filter(|v| &v.extension == extension)
            .collect()
    }

    /// The pages matching `getViews`' fetch properties.
    pub fn get_views(
        &self,
        kind: Option<ViewKind>,
        window: Option<i64>,
        tab: Option<i64>,
    ) -> Vec<&View> {
        self.views
            .values()
            .filter(|v| {
                kind.is_none_or(|k| v.kind == k)
                    && window.is_none_or(|w| v.window == Some(w))
                    && tab.is_none_or(|t| v.tab == Some(t))
            })
            .collect()
    }

    /// How many pages are open.
    pub fn len(&self) -> usize {
        self.views.len()
    }

    /// Whether none is open.
    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    /// Every page as `runtime.getContexts` returns it.
    pub fn contexts_json(&self) -> Value {
        Value::List(self.views.values().map(View::to_context_value).collect())
    }
}

/// Chrome's popup size range: at least 25x25, at most 800x600 CSS pixels.
pub const POPUP_MIN: (f64, f64) = (25.0, 25.0);
/// See [`POPUP_MIN`].
pub const POPUP_MAX: (f64, f64) = (800.0, 600.0);

/// Clamps a popup's content size (the document's `scrollWidth`/`scrollHeight`) into Chrome's
/// range and rounds it up to whole pixels.
pub fn clamp_popup_size(content: (f64, f64)) -> Result<(u32, u32), ApiError> {
    clamp_size(content, POPUP_MIN, POPUP_MAX)
}

/// Clamps `content` into `min..=max`, rounded up.
pub fn clamp_size(
    content: (f64, f64),
    min: (f64, f64),
    max: (f64, f64),
) -> Result<(u32, u32), ApiError> {
    let bad = || ApiError::BadRequest {
        message: "the size must be finite and the range valid",
    };
    if !content.0.is_finite()
        || !content.1.is_finite()
        || !min.0.is_finite()
        || !min.1.is_finite()
        || !max.0.is_finite()
        || !max.1.is_finite()
        || min.0 > max.0
        || min.1 > max.1
        || min.0 < 0.0
        || min.1 < 0.0
    {
        return Err(bad());
    }
    let clamp = |v: f64, lo: f64, hi: f64| -> Result<u32, ApiError> {
        let v = v.ceil().clamp(lo, hi);
        u32::try_from(v as u64).map_err(|_| bad())
    };
    Ok((
        clamp(content.0, min.0, max.0)?,
        clamp(content.1, min.1, max.1)?,
    ))
}

/// The action popup's URL, if the manifest names one.
pub fn popup_url(ctx: &ExtensionContext) -> Option<Url> {
    ctx.popup_page()
}

/// The options page's URL, if the manifest names one.
pub fn options_url(ctx: &ExtensionContext) -> Option<Url> {
    ctx.options_page()
}

/// The side panel's URL, if the manifest names one.
pub fn side_panel_url(ctx: &ExtensionContext) -> Option<Url> {
    ctx.side_panel_page()
}

/// Handles one validated `sidePanel` call.
pub fn dispatch_side_panel(
    state: &mut SidePanelState,
    ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_side_panel_inner(state, ctx, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

/// The side panel's options, as the extension set them.
#[derive(Debug, Clone, Default)]
pub struct SidePanelState {
    /// The path set by `sidePanel.setOptions`.
    pub path: Option<String>,
    /// Whether a click on the action opens the panel.
    pub open_panel_on_action_click: bool,
    /// A panel `sidePanel.open` asked for.
    pub open_requested: Option<i64>,
}

fn dispatch_side_panel_inner(
    state: &mut SidePanelState,
    ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    let response = match call.member {
        "setOptions" => {
            let options = super::dispatch::get_object(&call.args, 0, "options")?;
            state.path = super::dispatch::field_str(&options, "path")?;
            ApiResponse::Ok(Value::Null)
        }
        "getOptions" => {
            let manifest_path = ctx.manifest.side_panel.clone();
            let mut o = BTreeMap::new();
            o.insert(
                "path".to_owned(),
                Value::Str(state.path.clone().or(manifest_path).unwrap_or_default()),
            );
            ApiResponse::Ok(Value::Object(o))
        }
        "setPanelBehavior" => {
            let behavior = super::dispatch::get_object(&call.args, 0, "behavior")?;
            state.open_panel_on_action_click = matches!(
                super::dispatch::field(&behavior, "openPanelOnActionClick"),
                Some(Value::Bool(true))
            );
            ApiResponse::Ok(Value::Null)
        }
        "open" => {
            let options = super::dispatch::get_object(&call.args, 0, "options")?;
            state.open_requested = super::dispatch::field_int(&options, "tabId")?;
            ApiResponse::Ok(Value::Null)
        }
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "sidePanel",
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
    use crate::api::request::{ApiRequest, validate};
    use crate::manifest::{Manifest, ManifestLimits};

    fn ctx(json: &str) -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(json.as_bytes(), &ManifestLimits::default()).unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn popup(registry: &mut ViewRegistry, tab: i64) -> ViewId {
        registry
            .open(
                ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap(),
                ViewKind::Popup,
                ViewPlacement {
                    tab: Some(tab),
                    window: Some(1),
                    incognito: false,
                },
                url("mercury-extension://abcdefghijklmnopabcdefghijklmnop/pop.html"),
                1_000,
            )
            .unwrap()
    }

    #[test]
    fn open_close_and_find() {
        let mut r = ViewRegistry::new(Limits::default());
        let id = popup(&mut r, 3);
        assert_eq!(r.find(ViewKind::Popup, Some(3)).map(|v| v.id), Some(id));
        assert_eq!(r.find(ViewKind::Popup, Some(4)), None);
        assert!(r.close(id).is_some());
        assert!(r.close(id).is_none());
        assert!(r.is_empty());
    }

    #[test]
    fn a_second_popup_in_the_same_tab_replaces_the_first() {
        let mut r = ViewRegistry::new(Limits::default());
        let first = popup(&mut r, 3);
        let second = popup(&mut r, 3);
        assert_ne!(first, second);
        assert_eq!(r.len(), 1);
        assert!(
            r.find(ViewKind::Popup, Some(3))
                .is_some_and(|v| v.id == second)
        );
    }

    #[test]
    fn a_popup_in_another_tab_is_kept() {
        let mut r = ViewRegistry::new(Limits::default());
        popup(&mut r, 3);
        popup(&mut r, 4);
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn the_context_cap_is_enforced() {
        let mut r = ViewRegistry::new(Limits::default());
        r.limits.max_contexts = 1;
        popup(&mut r, 1);
        let second = r.open(
            ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap(),
            ViewKind::Options,
            ViewPlacement {
                tab: Some(2),
                window: Some(1),
                incognito: false,
            },
            url("mercury-extension://abcdefghijklmnopabcdefghijklmnop/o.html"),
            0,
        );
        assert!(matches!(second, Err(ApiError::TooMany { .. })));
    }

    #[test]
    fn views_filter_by_kind_window_and_tab() {
        let mut r = ViewRegistry::new(Limits::default());
        popup(&mut r, 1);
        r.open(
            ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap(),
            ViewKind::Options,
            ViewPlacement {
                tab: Some(2),
                window: Some(5),
                incognito: false,
            },
            url("mercury-extension://abcdefghijklmnopabcdefghijklmnop/options.html"),
            0,
        )
        .unwrap();
        assert_eq!(r.get_views(Some(ViewKind::Popup), None, None).len(), 1);
        assert_eq!(r.get_views(None, Some(5), None).len(), 1);
        assert_eq!(r.get_views(None, None, Some(2)).len(), 1);
        assert_eq!(r.get_views(None, None, None).len(), 2);
    }

    #[test]
    fn contexts_json_has_chromes_fields() {
        let mut r = ViewRegistry::new(Limits::default());
        popup(&mut r, 3);
        let Value::List(items) = r.contexts_json() else {
            panic!("list")
        };
        let Value::Object(o) = &items[0] else {
            panic!("object")
        };
        assert_eq!(o.get("contextType"), Some(&Value::Str("POPUP".into())));
        assert_eq!(o.get("tabId"), Some(&Value::Int(3)));
        assert_eq!(o.get("incognito"), Some(&Value::Bool(false)));
        assert!(o.contains_key("documentUrl"));
        assert!(o.contains_key("documentOrigin"));
    }

    #[test]
    fn the_popup_size_is_clamped_to_chromes_range() {
        assert_eq!(clamp_popup_size((100.0, 100.0)).unwrap(), (100, 100));
        assert_eq!(clamp_popup_size((1.0, 2.0)).unwrap(), (25, 25));
        assert_eq!(clamp_popup_size((900.0, 700.0)).unwrap(), (800, 600));
        assert_eq!(clamp_popup_size((25.0, 25.0)).unwrap(), (25, 25));
        assert_eq!(clamp_popup_size((800.0, 600.0)).unwrap(), (800, 600));
        assert_eq!(clamp_popup_size((10.2, 10.2)).unwrap(), (25, 25));
        assert_eq!(clamp_popup_size((30.2, 30.2)).unwrap(), (31, 31));
    }

    #[test]
    fn a_non_finite_size_or_an_inverted_range_is_refused() {
        assert!(clamp_popup_size((f64::NAN, 10.0)).is_err());
        assert!(clamp_popup_size((10.0, f64::INFINITY)).is_err());
        assert!(clamp_size((10.0, 10.0), (100.0, 0.0), (50.0, 50.0)).is_err());
        assert!(clamp_size((10.0, 10.0), (-1.0, 0.0), (50.0, 50.0)).is_err());
    }

    #[test]
    fn the_manifest_pages_are_found() {
        let c = ctx(
            r#"{"manifest_version":3,"name":"T","version":"1","action":{"default_popup":"pop.html"},"options_ui":{"page":"opt.html"},"side_panel":{"default_path":"side.html"}}"#,
        );
        assert_eq!(popup_url(&c).unwrap().path(), "/pop.html");
        assert_eq!(options_url(&c).unwrap().path(), "/opt.html");
        assert_eq!(side_panel_url(&c).unwrap().path(), "/side.html");
    }

    #[test]
    fn a_manifest_without_pages_has_none() {
        let c = ctx(r#"{"manifest_version":3,"name":"T","version":"1"}"#);
        assert!(popup_url(&c).is_none());
        assert!(options_url(&c).is_none());
        assert!(side_panel_url(&c).is_none());
    }

    #[test]
    fn the_view_kind_names_round_trip() {
        for kind in [
            ViewKind::Popup,
            ViewKind::Options,
            ViewKind::SidePanel,
            ViewKind::Background,
            ViewKind::Devtools,
        ] {
            assert_eq!(ViewKind::parse(kind.name()), Some(kind));
        }
        assert_eq!(ViewKind::parse("nope"), None);
    }

    #[test]
    fn the_side_panel_handlers_reach_the_state() {
        let c = ctx(
            r#"{"manifest_version":3,"name":"T","version":"1","side_panel":{"default_path":"side.html"}}"#,
        );
        let mut state = SidePanelState::default();
        let call = |state: &mut SidePanelState, member: &str, args: Vec<Value>| {
            let request = ApiRequest::call("sidePanel", member, args);
            let validated = validate(
                &ApiRegistry::new(),
                &request,
                &crate::api::registry::ApiVersion::new(200, 0),
                |_| true,
            )
            .unwrap();
            dispatch_side_panel(state, &c, &validated)
        };
        let options = Value::Object(BTreeMap::from([(
            "path".to_owned(),
            Value::Str("other.html".into()),
        )]));
        assert!(!call(&mut state, "setOptions", vec![options]).is_error());
        let ApiResponse::Ok(Value::Object(o)) = call(
            &mut state,
            "getOptions",
            vec![Value::Object(BTreeMap::new())],
        ) else {
            panic!()
        };
        assert_eq!(o.get("path"), Some(&Value::Str("other.html".into())));
        let behavior = Value::Object(BTreeMap::from([(
            "openPanelOnActionClick".to_owned(),
            Value::Bool(true),
        )]));
        assert!(!call(&mut state, "setPanelBehavior", vec![behavior]).is_error());
        assert!(state.open_panel_on_action_click);
        let open = Value::Object(BTreeMap::from([("tabId".to_owned(), Value::Int(4))]));
        assert!(!call(&mut state, "open", vec![open]).is_error());
        assert_eq!(state.open_requested, Some(4));
    }
}
