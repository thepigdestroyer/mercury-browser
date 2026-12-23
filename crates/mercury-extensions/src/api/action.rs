// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.action` (EE25): the toolbar button's badge text and colour, title, popup and icon,
//! globally or per tab, with the per-tab override falling back to the global value.
//!
//! Behaviour per Chrome's `chrome.action` reference (<https://developer.chrome.com/docs/extensions/reference/api/action>):
//! badge text is at most 4 characters, badge colours are CSS colours (`#rgb`, `#rrggbb`,
//! `#rrggbbaa`, `rgb()` and the basic named colours), and `enable`/`disable` take a tab id.

use std::collections::{BTreeMap, VecDeque};

use super::dispatch::{ApiResponse, ExtensionContext, field, get_object, get_opt_int};
use super::limits::Limits;
use super::request::{ApiError, ValidatedCall};
use super::schema::Value;

/// The basic CSS colour names Chrome accepts (the extended names are a follow-up).
pub const NAMED_COLORS: &[(&str, [u8; 4])] = &[
    ("aqua", [0, 255, 255, 255]),
    ("black", [0, 0, 0, 255]),
    ("blue", [0, 0, 255, 255]),
    ("fuchsia", [255, 0, 255, 255]),
    ("gray", [128, 128, 128, 255]),
    ("green", [0, 128, 0, 255]),
    ("lime", [0, 255, 0, 255]),
    ("maroon", [128, 0, 0, 255]),
    ("navy", [0, 0, 128, 255]),
    ("olive", [128, 128, 0, 255]),
    ("purple", [128, 0, 128, 255]),
    ("red", [255, 0, 0, 255]),
    ("silver", [192, 192, 192, 255]),
    ("teal", [0, 128, 128, 255]),
    ("white", [255, 255, 255, 255]),
    ("yellow", [255, 255, 0, 255]),
];

fn hex_pair(s: &str) -> Option<u8> {
    u8::from_str_radix(s, 16).ok()
}

fn hex_nibble(s: &str) -> Option<u8> {
    let n = hex_pair(&format!("{s}{s}"))?;
    Some(n)
}

/// Parses a Chrome badge colour: an `[r, g, b]` or `[r, g, b, a]` array, `#rgb`, `#rrggbb`,
/// `#rrggbbaa`, `rgb(r, g, b)` or a basic CSS name.
pub fn parse_color(value: &Value) -> Result<[u8; 4], ApiError> {
    let invalid = || ApiError::BadRequest {
        message: "invalid colour",
    };
    match value {
        Value::List(items) => {
            let mut channels = [255u8; 4];
            if items.len() < 3 || items.len() > 4 {
                return Err(invalid());
            }
            for (i, item) in items.iter().enumerate() {
                let Value::Int(n) = item else {
                    return Err(invalid());
                };
                let n = u8::try_from(*n).map_err(|_| invalid())?;
                channels[i] = n;
            }
            Ok(channels)
        }
        Value::Str(s) => {
            let s = s.trim().to_ascii_lowercase();
            if let Some(name) = s.strip_prefix('#') {
                return match name.len() {
                    3 => {
                        let mut it = name.chars();
                        let (r, g, b) = (
                            hex_nibble(&it.next().map(String::from).ok_or_else(invalid)?),
                            hex_nibble(&it.next().map(String::from).ok_or_else(invalid)?),
                            hex_nibble(&it.next().map(String::from).ok_or_else(invalid)?),
                        );
                        Ok([
                            r.ok_or_else(invalid)?,
                            g.ok_or_else(invalid)?,
                            b.ok_or_else(invalid)?,
                            255,
                        ])
                    }
                    6 | 8 => {
                        let r = hex_pair(&name[0..2]).ok_or_else(invalid)?;
                        let g = hex_pair(&name[2..4]).ok_or_else(invalid)?;
                        let b = hex_pair(&name[4..6]).ok_or_else(invalid)?;
                        let a = if name.len() == 8 {
                            hex_pair(&name[6..8]).ok_or_else(invalid)?
                        } else {
                            255
                        };
                        Ok([r, g, b, a])
                    }
                    _ => Err(invalid()),
                };
            }
            if let Some(inner) = s.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
                let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
                if parts.len() != 3 {
                    return Err(invalid());
                }
                let mut channels = [0u8; 3];
                for (i, part) in parts.iter().enumerate() {
                    channels[i] = part.parse::<u8>().map_err(|_| invalid())?;
                }
                return Ok([channels[0], channels[1], channels[2], 255]);
            }
            NAMED_COLORS
                .iter()
                .find(|(name, _)| *name == s)
                .map(|(_, c)| *c)
                .ok_or_else(invalid)
        }
        _ => Err(invalid()),
    }
}

/// Values the extension set for the action, globally or for one tab. `None` means "not set".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActionValues {
    /// Badge text (empty clears).
    pub badge_text: Option<String>,
    /// Badge background.
    pub badge_color: Option<[u8; 4]>,
    /// Tooltip.
    pub title: Option<String>,
    /// Popup path (empty means no popup).
    pub popup: Option<String>,
    /// Icon paths by pixel size; size 0 is the unsized path.
    pub icon: Option<BTreeMap<u32, String>>,
    /// Whether the button is enabled.
    pub enabled: Option<bool>,
}

impl ActionValues {
    fn merge(base: &ActionValues, over: &ActionValues) -> ActionValues {
        ActionValues {
            badge_text: over.badge_text.clone().or_else(|| base.badge_text.clone()),
            badge_color: over.badge_color.or(base.badge_color),
            title: over.title.clone().or_else(|| base.title.clone()),
            popup: over.popup.clone().or_else(|| base.popup.clone()),
            icon: over.icon.clone().or_else(|| base.icon.clone()),
            enabled: over.enabled.or(base.enabled),
        }
    }
}

/// The action's state, global and per tab.
#[derive(Debug, Clone)]
pub struct ActionState {
    /// Values for every tab that has no override.
    pub global: ActionValues,
    /// Overrides by tab id.
    pub per_tab: BTreeMap<i64, ActionValues>,
    /// Clicks the shell has not delivered.
    pub clicked: VecDeque<i64>,
    /// The caps.
    pub limits: Limits,
}

impl ActionState {
    /// An empty state.
    pub fn new(limits: Limits) -> ActionState {
        ActionState {
            global: ActionValues::default(),
            per_tab: BTreeMap::new(),
            clicked: VecDeque::new(),
            limits,
        }
    }

    /// What the action shows for a tab (or globally when `tab` is `None`).
    pub fn effective(&self, tab: Option<i64>) -> ActionValues {
        match tab.and_then(|id| self.per_tab.get(&id)) {
            Some(over) => ActionValues::merge(&self.global, over),
            None => self.global.clone(),
        }
    }

    fn values_mut(&mut self, tab: Option<i64>) -> &mut ActionValues {
        match tab {
            Some(id) => self.per_tab.entry(id).or_default(),
            None => &mut self.global,
        }
    }

    /// `setBadgeText`.
    pub fn set_badge_text(&mut self, tab: Option<i64>, text: String) -> Result<(), ApiError> {
        if text.chars().count() > self.limits.max_badge_text {
            return Err(ApiError::TooLarge {
                what: "badge text",
                limit: self.limits.max_badge_text,
            });
        }
        self.values_mut(tab).badge_text = Some(text);
        Ok(())
    }

    /// `getBadgeText`.
    pub fn get_badge_text(&self, tab: Option<i64>) -> String {
        self.effective(tab).badge_text.unwrap_or_default()
    }

    /// `setBadgeBackgroundColor`.
    pub fn set_badge_color(&mut self, tab: Option<i64>, color: &Value) -> Result<(), ApiError> {
        self.values_mut(tab).badge_color = Some(parse_color(color)?);
        Ok(())
    }

    /// `getBadgeBackgroundColor`.
    pub fn get_badge_color(&self, tab: Option<i64>) -> [u8; 4] {
        self.effective(tab).badge_color.unwrap_or([0, 0, 0, 0])
    }

    /// `setTitle`.
    pub fn set_title(&mut self, tab: Option<i64>, title: String) {
        self.values_mut(tab).title = Some(title);
    }

    /// `getTitle`.
    pub fn get_title(&self, tab: Option<i64>) -> String {
        self.effective(tab).title.unwrap_or_default()
    }

    /// `setPopup`.
    pub fn set_popup(&mut self, tab: Option<i64>, popup: String) {
        self.values_mut(tab).popup = Some(popup);
    }

    /// `getPopup`.
    pub fn get_popup(&self, tab: Option<i64>) -> String {
        self.effective(tab).popup.unwrap_or_default()
    }

    /// `enable`/`disable`.
    pub fn set_enabled(&mut self, tab: Option<i64>, enabled: bool) {
        self.values_mut(tab).enabled = Some(enabled);
    }

    /// Whether the action is enabled for a tab.
    pub fn is_enabled(&self, tab: Option<i64>) -> bool {
        self.effective(tab).enabled.unwrap_or(true)
    }

    /// Records a click for the shell.
    pub fn clicked(&mut self, tab: i64) {
        if self.clicked.len() >= 1_000 {
            self.clicked.pop_front();
        }
        self.clicked.push_back(tab);
    }

    /// Drains the clicks.
    pub fn take_clicks(&mut self) -> Vec<i64> {
        self.clicked.drain(..).collect()
    }
}

fn tab_of(details: &BTreeMap<String, Value>) -> Result<Option<i64>, ApiError> {
    match field(details, "tabId") {
        Some(Value::Int(i)) => Ok(Some(*i)),
        Some(_) => Err(ApiError::BadRequest {
            message: "tabId must be an integer",
        }),
        None => Ok(None),
    }
}

/// Handles one validated `action` call.
pub fn dispatch_action(
    state: &mut ActionState,
    _ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_action_inner(state, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_action_inner(
    state: &mut ActionState,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    if call.event().is_some() {
        return Ok(ApiResponse::EventAdded(true));
    }
    let response = match call.member {
        "setBadgeText" => {
            let details = get_object(&call.args, 0, "details")?;
            let text = get_str_from(&details, "text")?;
            state.set_badge_text(tab_of(&details)?, text)?;
            ApiResponse::Ok(Value::Null)
        }
        "getBadgeText" => {
            let details = get_object(&call.args, 0, "details")?;
            ApiResponse::Ok(Value::Str(state.get_badge_text(tab_of(&details)?)))
        }
        "setBadgeBackgroundColor" => {
            let details = get_object(&call.args, 0, "details")?;
            let color = field(&details, "color")
                .cloned()
                .ok_or(ApiError::BadRequest {
                    message: "color is required",
                })?;
            state.set_badge_color(tab_of(&details)?, &color)?;
            ApiResponse::Ok(Value::Null)
        }
        "getBadgeBackgroundColor" => {
            let details = get_object(&call.args, 0, "details")?;
            let c = state.get_badge_color(tab_of(&details)?);
            ApiResponse::Ok(Value::List(vec![
                Value::Int(i64::from(c[0])),
                Value::Int(i64::from(c[1])),
                Value::Int(i64::from(c[2])),
                Value::Int(i64::from(c[3])),
            ]))
        }
        "setTitle" => {
            let details = get_object(&call.args, 0, "details")?;
            let title = get_str_from(&details, "title")?;
            state.set_title(tab_of(&details)?, title);
            ApiResponse::Ok(Value::Null)
        }
        "getTitle" => {
            let details = get_object(&call.args, 0, "details")?;
            ApiResponse::Ok(Value::Str(state.get_title(tab_of(&details)?)))
        }
        "setIcon" => {
            let details = get_object(&call.args, 0, "details")?;
            let tab = tab_of(&details)?;
            let icon = match field(&details, "path") {
                Some(Value::Str(path)) => BTreeMap::from([(0u32, path.clone())]),
                Some(Value::Object(sizes)) => {
                    let mut map = BTreeMap::new();
                    for (size, path) in sizes {
                        let size: u32 = size.parse().map_err(|_| ApiError::BadRequest {
                            message: "icon sizes must be integers",
                        })?;
                        let Value::Str(path) = path else {
                            return Err(ApiError::BadRequest {
                                message: "icon paths must be strings",
                            });
                        };
                        map.insert(size, path.clone());
                    }
                    map
                }
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "path is required",
                    });
                }
            };
            state.values_mut(tab).icon = Some(icon);
            ApiResponse::Ok(Value::Null)
        }
        "setPopup" => {
            let details = get_object(&call.args, 0, "details")?;
            let popup = get_str_from(&details, "popup")?;
            state.set_popup(tab_of(&details)?, popup);
            ApiResponse::Ok(Value::Null)
        }
        "getPopup" => {
            let details = get_object(&call.args, 0, "details")?;
            ApiResponse::Ok(Value::Str(state.get_popup(tab_of(&details)?)))
        }
        "enable" => {
            state.set_enabled(get_opt_int(&call.args, 0, "tabId")?, true);
            ApiResponse::Ok(Value::Null)
        }
        "disable" => {
            state.set_enabled(get_opt_int(&call.args, 0, "tabId")?, false);
            ApiResponse::Ok(Value::Null)
        }
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "action",
                member: call.member,
            });
        }
    };
    Ok(response)
}

fn get_str_from(object: &BTreeMap<String, Value>, name: &'static str) -> Result<String, ApiError> {
    match field(object, name) {
        Some(Value::Str(s)) => Ok(s.clone()),
        _ => Err(ApiError::BadRequest {
            message: "a string field is required",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::dispatch::InstallType;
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

    fn state() -> ActionState {
        ActionState::new(Limits::default())
    }

    fn call(s: &mut ActionState, member: &str, args: Vec<Value>) -> ApiResponse {
        let request = ApiRequest::call("action", member, args);
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        dispatch_action(s, &ctx(), &validated)
    }

    fn details(pairs: &[(&str, Value)]) -> Value {
        Value::Object(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        )
    }

    #[test]
    fn badge_text_is_capped_at_four_characters() {
        let mut s = state();
        s.set_badge_text(None, "abcd".into()).unwrap();
        assert!(matches!(
            s.set_badge_text(None, "abcde".into()),
            Err(ApiError::TooLarge { limit: 4, .. })
        ));
    }

    #[test]
    fn a_per_tab_value_overrides_the_global_and_falls_back() {
        let mut s = state();
        s.set_badge_text(None, "G".into()).unwrap();
        s.set_badge_text(Some(7), "T".into()).unwrap();
        assert_eq!(s.get_badge_text(None), "G");
        assert_eq!(s.get_badge_text(Some(7)), "T");
        assert_eq!(s.get_badge_text(Some(8)), "G");
        s.set_title(Some(7), "tab".into());
        assert_eq!(s.get_title(Some(8)), "");
    }

    #[test]
    fn the_colour_forms_are_parsed() {
        assert_eq!(
            parse_color(&Value::Str("#f00".into())).unwrap(),
            [255, 0, 0, 255]
        );
        assert_eq!(
            parse_color(&Value::Str("#00ff00".into())).unwrap(),
            [0, 255, 0, 255]
        );
        assert_eq!(
            parse_color(&Value::Str("#0000ff80".into())).unwrap(),
            [0, 0, 255, 128]
        );
        assert_eq!(
            parse_color(&Value::Str("rgb(1, 2, 3)".into())).unwrap(),
            [1, 2, 3, 255]
        );
        assert_eq!(
            parse_color(&Value::Str("red".into())).unwrap(),
            [255, 0, 0, 255]
        );
        assert_eq!(
            parse_color(&Value::List(vec![
                Value::Int(1),
                Value::Int(2),
                Value::Int(3)
            ]))
            .unwrap(),
            [1, 2, 3, 255]
        );
    }

    #[test]
    fn a_bad_colour_is_refused() {
        for bad in [
            Value::Str("#12".into()),
            Value::Str("#gggggg".into()),
            Value::Str("notacolour".into()),
            Value::Str("rgb(1,2)".into()),
            Value::Str("rgb(300,0,0)".into()),
            Value::List(vec![Value::Int(1)]),
            Value::List(vec![Value::Int(300), Value::Int(0), Value::Int(0)]),
            Value::Int(3),
        ] {
            assert!(parse_color(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn popup_and_title_are_stored_per_tab() {
        let mut s = state();
        s.set_popup(None, "p.html".into());
        s.set_popup(Some(2), "q.html".into());
        assert_eq!(s.get_popup(None), "p.html");
        assert_eq!(s.get_popup(Some(2)), "q.html");
        s.set_title(None, "global".into());
        assert_eq!(s.get_title(Some(3)), "global");
    }

    #[test]
    fn enable_and_disable_are_per_tab() {
        let mut s = state();
        assert!(s.is_enabled(None));
        s.set_enabled(None, false);
        assert!(!s.is_enabled(None));
        assert!(!s.is_enabled(Some(1)));
        s.set_enabled(Some(1), true);
        assert!(s.is_enabled(Some(1)));
        assert!(!s.is_enabled(Some(2)));
    }

    #[test]
    fn clicks_are_recorded_and_drained() {
        let mut s = state();
        s.clicked(3);
        s.clicked(4);
        assert_eq!(s.take_clicks(), vec![3, 4]);
        assert!(s.take_clicks().is_empty());
    }

    #[test]
    fn the_handlers_reach_the_state() {
        let mut s = state();
        assert!(
            !call(
                &mut s,
                "setBadgeText",
                vec![details(&[("text", Value::Str("hi".into()))])]
            )
            .is_error()
        );
        assert_eq!(
            call(&mut s, "getBadgeText", vec![details(&[])]),
            ApiResponse::Ok(Value::Str("hi".into()))
        );
        assert!(
            !call(
                &mut s,
                "setBadgeBackgroundColor",
                vec![details(&[("color", Value::Str("red".into()))])]
            )
            .is_error()
        );
        assert!(!call(&mut s, "getBadgeBackgroundColor", vec![details(&[])]).is_error());
        assert!(
            !call(
                &mut s,
                "setTitle",
                vec![details(&[("title", Value::Str("t".into()))])]
            )
            .is_error()
        );
        assert!(!call(&mut s, "getTitle", vec![details(&[])]).is_error());
        assert!(
            !call(
                &mut s,
                "setPopup",
                vec![details(&[("popup", Value::Str("p".into()))])]
            )
            .is_error()
        );
        assert!(!call(&mut s, "getPopup", vec![details(&[])]).is_error());
        assert!(
            !call(
                &mut s,
                "setIcon",
                vec![details(&[("path", Value::Str("i.png".into()))])]
            )
            .is_error()
        );
        assert!(!call(&mut s, "enable", vec![Value::Null]).is_error());
        assert!(!call(&mut s, "disable", vec![Value::Null]).is_error());
    }

    #[test]
    fn set_icon_accepts_a_size_table() {
        let mut s = state();
        let paths = Value::Object(BTreeMap::from([
            ("16".to_owned(), Value::Str("a.png".into())),
            ("32".to_owned(), Value::Str("b.png".into())),
        ]));
        assert!(!call(&mut s, "setIcon", vec![details(&[("path", paths)])]).is_error());
        assert_eq!(s.global.icon.as_ref().map(BTreeMap::len), Some(2));
    }

    #[test]
    fn a_details_object_without_the_field_is_refused() {
        for member in ["setBadgeText", "setPopup"] {
            let request = ApiRequest::call("action", member, vec![details(&[])]);
            assert!(
                validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).is_err()
            );
        }
    }
}
