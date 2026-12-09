// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.declarativeNetRequest` (EE25) over the `mercury-dnr` evaluator (EE28): static,
//! dynamic and session rulesets, the enabled-ruleset set, the budget, regex support, and
//! evaluation of a request.
//!
//! Behaviour per Chrome's `chrome.declarativeNetRequest` reference
//! (<https://developer.chrome.com/docs/extensions/reference/api/declarativeNetRequest>): static
//! rulesets come from the manifest's `rule_resources`, dynamic and session rules are updated at
//! run time (invalid rules reject the whole update), and an update that exceeds a limit is
//! refused. Rule parsing, limits and evaluation are `mercury-dnr`'s.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::Value as Json;
use url::Url;

use mercury_dnr::evaluator::{Evaluator, FrameState};
use mercury_dnr::limits::{
    CountedItem, ExtensionBudget, LimitError, RulesetStats, check_extension_budget,
};
use mercury_dnr::request::RequestMetadata;
use mercury_dnr::rule::{ParsedRuleset, RulesetKind, parse_ruleset};
use mercury_dnr::verdict::{RuleRef, RulesetId, Verdict};

use super::dispatch::{ApiResponse, ExtensionContext, field, field_int, field_str, get_object};
use super::request::{ApiError, ValidatedCall};
use super::schema::Value;

/// One static ruleset of the manifest.
#[derive(Debug, Clone)]
pub struct StaticRuleset {
    /// The manifest's `id`.
    pub id: String,
    /// Whether it is enabled now.
    pub enabled: bool,
    /// The parsed rules.
    pub rules: ParsedRuleset,
}

/// A rule that matched, for `onRuleMatchedDebug` and `getMatchedRules`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedRule {
    /// Which ruleset.
    pub ruleset: String,
    /// The rule id.
    pub rule_id: u32,
    /// The tab, if any.
    pub tab_id: Option<i64>,
}

impl MatchedRule {
    /// The JSON of Chrome's `MatchedRuleInfo`.
    pub fn to_value(&self) -> Value {
        let mut rule = BTreeMap::new();
        rule.insert("rulesetId".to_owned(), Value::Str(self.ruleset.clone()));
        rule.insert("ruleId".to_owned(), Value::Int(i64::from(self.rule_id)));
        let mut o = BTreeMap::new();
        o.insert("rule".to_owned(), Value::Object(rule));
        if let Some(tab) = self.tab_id {
            o.insert("tabId".to_owned(), Value::Int(tab));
        }
        o.insert("timeStamp".to_owned(), Value::Int(0));
        Value::Object(o)
    }
}

fn ruleset_name(id: &RulesetId) -> String {
    match id {
        RulesetId::Static(name) => format!("static:{name}"),
        RulesetId::Dynamic => "dynamic".to_owned(),
        RulesetId::Session => "session".to_owned(),
    }
}

fn verdict_rule(verdict: &Verdict) -> Option<&RuleRef> {
    match verdict {
        Verdict::None => None,
        Verdict::Allow { rule }
        | Verdict::AllowAllRequests { rule, .. }
        | Verdict::Block { rule }
        | Verdict::Upgrade { rule, .. }
        | Verdict::Redirect { rule, .. } => Some(rule),
        Verdict::ModifyHeaders { rules, .. } => rules.first(),
    }
}

fn counted_item_name(item: CountedItem) -> &'static str {
    match item {
        CountedItem::StaticRulesets => "static rulesets",
        CountedItem::EnabledStaticRulesets => "enabled static rulesets",
        CountedItem::StaticRules => "static rules",
        CountedItem::StaticRegexRules => "static regex rules",
        CountedItem::DynamicRules => "dynamic rules",
        CountedItem::UnsafeDynamicRules => "unsafe dynamic rules",
        CountedItem::DynamicRegexRules => "dynamic regex rules",
        CountedItem::SessionRules => "session rules",
        CountedItem::SessionRegexRules => "session regex rules",
    }
}

fn limit_error(error: LimitError) -> ApiError {
    match error {
        LimitError::TooManyRules { item, limit, .. } => ApiError::TooMany {
            what: counted_item_name(item),
            limit,
        },
        _ => ApiError::BadRequest {
            message: "a declarativeNetRequest limit is exceeded",
        },
    }
}

/// The `declarativeNetRequest` namespace's state.
#[derive(Debug)]
pub struct DnrState {
    /// Static rulesets by manifest id.
    pub static_rulesets: BTreeMap<String, StaticRuleset>,
    /// The dynamic rules as JSON, in rule-id order.
    pub dynamic_raw: Vec<Json>,
    /// The dynamic rules parsed.
    pub dynamic: ParsedRuleset,
    /// The session rules as JSON.
    pub session_raw: Vec<Json>,
    /// The session rules parsed.
    pub session: ParsedRuleset,
    /// Static rule ids the extension disabled, per ruleset.
    pub disabled_rule_ids: BTreeMap<String, BTreeSet<u32>>,
    /// The extension's own origin, for `extensionPath` redirects.
    pub extension_base: Option<Url>,
    /// The caps.
    pub limits: mercury_dnr::limits::Limits,
    /// The badge count set by `setExtensionActionOptions`.
    pub action_badge_count: Option<i64>,
    /// Rules that matched, for the debug event.
    pub matched: VecDeque<MatchedRule>,
    evaluator: Evaluator,
}

impl DnrState {
    /// An empty state. `extension_base` is `mercury-extension://<id>/`.
    pub fn new(extension_base: Option<Url>, limits: mercury_dnr::limits::Limits) -> DnrState {
        DnrState {
            static_rulesets: BTreeMap::new(),
            dynamic_raw: Vec::new(),
            dynamic: ParsedRuleset::default(),
            session_raw: Vec::new(),
            session: ParsedRuleset::default(),
            disabled_rule_ids: BTreeMap::new(),
            extension_base: extension_base.clone(),
            limits,
            action_badge_count: None,
            matched: VecDeque::new(),
            evaluator: Evaluator::new(std::iter::empty(), extension_base),
        }
    }

    /// Loads (or replaces) a static ruleset from its file bytes. Invalid static rules are
    /// skipped with a warning, as Chrome does. Returns the number of valid rules.
    pub fn load_static(
        &mut self,
        id: &str,
        enabled: bool,
        bytes: &[u8],
    ) -> Result<usize, ApiError> {
        let rules = parse_ruleset(bytes, RulesetKind::Static, &self.limits).map_err(|_| {
            ApiError::BadRequest {
                message: "invalid static ruleset",
            }
        })?;
        let count = rules.rules.len();
        let previous = self.static_rulesets.insert(
            id.to_owned(),
            StaticRuleset {
                id: id.to_owned(),
                enabled,
                rules,
            },
        );
        if let Err(error) = self.check_budget() {
            match previous {
                Some(old) => {
                    self.static_rulesets.insert(id.to_owned(), old);
                }
                None => {
                    self.static_rulesets.remove(id);
                }
            }
            return Err(error);
        }
        self.rebuild();
        Ok(count)
    }

    /// Enables or disables a static ruleset.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), ApiError> {
        let ruleset = self
            .static_rulesets
            .get_mut(id)
            .ok_or(ApiError::NotFound { what: "ruleset" })?;
        let old = ruleset.enabled;
        ruleset.enabled = enabled;
        if let Err(error) = self.check_budget() {
            if let Some(ruleset) = self.static_rulesets.get_mut(id) {
                ruleset.enabled = old;
            }
            return Err(error);
        }
        self.rebuild();
        Ok(())
    }

    /// `updateEnabledRulesets`.
    pub fn update_enabled_rulesets(
        &mut self,
        enable: &[String],
        disable: &[String],
    ) -> Result<(), ApiError> {
        for id in enable.iter().chain(disable) {
            if !self.static_rulesets.contains_key(id) {
                return Err(ApiError::NotFound { what: "ruleset" });
            }
        }
        let mut old: Vec<(String, bool)> = Vec::new();
        for id in disable {
            if let Some(r) = self.static_rulesets.get_mut(id) {
                old.push((id.clone(), r.enabled));
                r.enabled = false;
            }
        }
        for id in enable {
            if let Some(r) = self.static_rulesets.get_mut(id) {
                old.push((id.clone(), r.enabled));
                r.enabled = true;
            }
        }
        if let Err(error) = self.check_budget() {
            for (id, enabled) in old {
                if let Some(r) = self.static_rulesets.get_mut(&id) {
                    r.enabled = enabled;
                }
            }
            return Err(error);
        }
        self.rebuild();
        Ok(())
    }

    /// The ids of the enabled static rulesets.
    pub fn enabled_rulesets(&self) -> Vec<&str> {
        self.static_rulesets
            .values()
            .filter(|r| r.enabled)
            .map(|r| r.id.as_str())
            .collect()
    }

    /// `getAvailableStaticRuleCount`.
    pub fn available_static_rule_count(&self) -> usize {
        let used: usize = self
            .static_rulesets
            .values()
            .filter(|r| r.enabled)
            .map(|r| r.rules.rules.len())
            .sum();
        self.limits.guaranteed_static_rules.saturating_sub(used)
    }

    /// `updateStaticRules` for one ruleset.
    pub fn update_static_rules(
        &mut self,
        ruleset_id: &str,
        disable: &[u32],
        enable: &[u32],
    ) -> Result<(), ApiError> {
        if !self.static_rulesets.contains_key(ruleset_id) {
            return Err(ApiError::NotFound { what: "ruleset" });
        }
        let known: BTreeSet<u32> = self
            .static_rulesets
            .get(ruleset_id)
            .map(|r| r.rules.rules.iter().map(|rule| rule.id).collect())
            .unwrap_or_default();
        for id in disable.iter().chain(enable) {
            if !known.contains(id) {
                return Err(ApiError::NotFound { what: "rule" });
            }
        }
        let set = self
            .disabled_rule_ids
            .entry(ruleset_id.to_owned())
            .or_default();
        for id in disable {
            set.insert(*id);
        }
        for id in enable {
            set.remove(id);
        }
        Ok(())
    }

    /// The disabled rule ids of a ruleset.
    pub fn disabled_rule_ids(&self, ruleset_id: &str) -> Vec<u32> {
        self.disabled_rule_ids
            .get(ruleset_id)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    }

    fn parse_merged(&self, raw: &[Json], kind: RulesetKind) -> Result<ParsedRuleset, ApiError> {
        let bytes = serde_json::to_vec(raw).map_err(|_| ApiError::BadRequest {
            message: "invalid rules",
        })?;
        parse_ruleset(&bytes, kind, &self.limits).map_err(|_| ApiError::BadRequest {
            message: "invalid declarativeNetRequest rule",
        })
    }

    fn merge_raw(current: &[Json], add: &[Json], remove: &[u32]) -> Result<Vec<Json>, ApiError> {
        let mut by_id: BTreeMap<u32, Json> = BTreeMap::new();
        for rule in current {
            if let Some(id) = rule
                .get("id")
                .and_then(Json::as_u64)
                .and_then(|v| u32::try_from(v).ok())
            {
                by_id.insert(id, rule.clone());
            }
        }
        for id in remove {
            by_id.remove(id);
        }
        for rule in add {
            let id = rule
                .get("id")
                .and_then(Json::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or(ApiError::BadRequest {
                    message: "a rule needs an id",
                })?;
            if by_id.contains_key(&id) {
                return Err(ApiError::AlreadyExists { what: "rule" });
            }
            by_id.insert(id, rule.clone());
        }
        Ok(by_id.into_values().collect())
    }

    /// `updateDynamicRules`.
    pub fn update_dynamic(&mut self, add: &[Json], remove: &[u32]) -> Result<(), ApiError> {
        let merged = Self::merge_raw(&self.dynamic_raw, add, remove)?;
        let parsed = self.parse_merged(&merged, RulesetKind::Dynamic)?;
        self.check_budget_with(Some(&parsed), None)?;
        self.dynamic_raw = merged;
        self.dynamic = parsed;
        self.rebuild();
        Ok(())
    }

    /// `updateSessionRules`.
    pub fn update_session(&mut self, add: &[Json], remove: &[u32]) -> Result<(), ApiError> {
        let merged = Self::merge_raw(&self.session_raw, add, remove)?;
        let parsed = self.parse_merged(&merged, RulesetKind::Session)?;
        self.check_budget_with(None, Some(&parsed))?;
        self.session_raw = merged;
        self.session = parsed;
        self.rebuild();
        Ok(())
    }

    fn check_budget(&self) -> Result<(), ApiError> {
        self.check_budget_with(None, None)
    }

    fn check_budget_with(
        &self,
        dynamic: Option<&ParsedRuleset>,
        session: Option<&ParsedRuleset>,
    ) -> Result<(), ApiError> {
        let enabled: Vec<RulesetStats> = self
            .static_rulesets
            .values()
            .filter(|r| r.enabled)
            .map(|r| r.rules.stats())
            .collect();
        let budget = ExtensionBudget {
            declared_static_rulesets: self.static_rulesets.len(),
            enabled_static: &enabled,
            dynamic: dynamic.unwrap_or(&self.dynamic).stats(),
            session: session.unwrap_or(&self.session).stats(),
            extra_static_rules: 0,
        };
        check_extension_budget(&self.limits, &budget).map_err(limit_error)
    }

    fn rebuild(&mut self) {
        let mut rulesets: Vec<(RulesetId, ParsedRuleset)> = Vec::new();
        for ruleset in self.static_rulesets.values().filter(|r| r.enabled) {
            rulesets.push((RulesetId::Static(ruleset.id.clone()), ruleset.rules.clone()));
        }
        if !self.dynamic.rules.is_empty() {
            rulesets.push((RulesetId::Dynamic, self.dynamic.clone()));
        }
        if !self.session.rules.is_empty() {
            rulesets.push((RulesetId::Session, self.session.clone()));
        }
        self.evaluator = Evaluator::new(rulesets, self.extension_base.clone());
    }

    /// Evaluates a request and records the match for the debug event.
    pub fn evaluate(&mut self, request: &RequestMetadata, frame: &FrameState) -> Verdict {
        let verdict = self.evaluator.evaluate(request, frame);
        if let Some(rule) = verdict_rule(&verdict) {
            if self.matched.len() >= 1_000 {
                self.matched.pop_front();
            }
            self.matched.push_back(MatchedRule {
                ruleset: ruleset_name(&rule.ruleset),
                rule_id: rule.rule,
                tab_id: request.tab_id,
            });
        }
        verdict
    }

    /// How many rules the evaluator holds.
    pub fn rule_count(&self) -> usize {
        self.evaluator.rule_count()
    }

    /// `isRegexSupported` as `{isSupported, reason?}`.
    pub fn is_regex_supported(
        &self,
        regex: &str,
        case_sensitive: bool,
        require_capturing: bool,
    ) -> Value {
        let mut support = BTreeMap::new();
        if require_capturing && !regex.contains('(') {
            support.insert("isSupported".to_owned(), Value::Bool(false));
            support.insert("reason".to_owned(), Value::Str("syntax".to_owned()));
            return Value::Object(support);
        }
        let rule = serde_json::json!([{
            "id": 1,
            "priority": 1,
            "action": {"type": "block"},
            "condition": {"regexFilter": regex, "isUrlFilterCaseSensitive": case_sensitive}
        }]);
        let bytes = match serde_json::to_vec(&rule) {
            Ok(bytes) => bytes,
            Err(_) => {
                support.insert("isSupported".to_owned(), Value::Bool(false));
                return Value::Object(support);
            }
        };
        let ok = parse_ruleset(&bytes, RulesetKind::Dynamic, &self.limits).is_ok();
        support.insert("isSupported".to_owned(), Value::Bool(ok));
        if !ok {
            support.insert("reason".to_owned(), Value::Str("syntax".to_owned()));
        }
        Value::Object(support)
    }
}

fn ids_from(value: Option<&Value>) -> Result<Vec<u32>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::List(items)) => items
            .iter()
            .map(|v| match v {
                Value::Int(i) => u32::try_from(*i).map_err(|_| ApiError::BadRequest {
                    message: "rule ids must be positive integers",
                }),
                _ => Err(ApiError::BadRequest {
                    message: "rule ids must be integers",
                }),
            })
            .collect(),
        Some(_) => Err(ApiError::BadRequest {
            message: "rule ids must be an array",
        }),
    }
}

fn strings_from(value: Option<&Value>) -> Result<Vec<String>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::List(items)) => items
            .iter()
            .map(|v| match v {
                Value::Str(s) => Ok(s.clone()),
                _ => Err(ApiError::BadRequest {
                    message: "ruleset ids must be strings",
                }),
            })
            .collect(),
        Some(_) => Err(ApiError::BadRequest {
            message: "ruleset ids must be an array",
        }),
    }
}

fn rules_from(value: Option<&Value>) -> Result<Vec<Json>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::List(items)) => Ok(items.iter().map(Value::to_json).collect()),
        Some(_) => Err(ApiError::BadRequest {
            message: "rules must be an array",
        }),
    }
}

/// Handles one validated `declarativeNetRequest` call.
pub fn dispatch_dnr(
    state: &mut DnrState,
    _ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_dnr_inner(state, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_dnr_inner(state: &mut DnrState, call: &ValidatedCall) -> Result<ApiResponse, ApiError> {
    if call.event().is_some() {
        return Ok(ApiResponse::EventAdded(true));
    }
    let response = match call.member {
        "updateDynamicRules" => {
            let options = get_object(&call.args, 0, "options")?;
            let remove = ids_from(options.get("removeRuleIds"))?;
            let add = rules_from(options.get("addRules"))?;
            state.update_dynamic(&add, &remove)?;
            ApiResponse::Ok(Value::Null)
        }
        "updateSessionRules" => {
            let options = get_object(&call.args, 0, "options")?;
            let remove = ids_from(options.get("removeRuleIds"))?;
            let add = rules_from(options.get("addRules"))?;
            state.update_session(&add, &remove)?;
            ApiResponse::Ok(Value::Null)
        }
        "getDynamicRules" => {
            ApiResponse::Ok(Value::from_json(&Json::Array(state.dynamic_raw.clone())))
        }
        "getSessionRules" => {
            ApiResponse::Ok(Value::from_json(&Json::Array(state.session_raw.clone())))
        }
        "updateStaticRules" => {
            let options = get_object(&call.args, 0, "options")?;
            let ruleset = field_str(&options, "rulesetId")?.ok_or(ApiError::BadRequest {
                message: "rulesetId is required",
            })?;
            let disable = ids_from(options.get("disableRuleIds"))?;
            let enable = ids_from(options.get("enableRuleIds"))?;
            state.update_static_rules(&ruleset, &disable, &enable)?;
            ApiResponse::Ok(Value::Null)
        }
        "getDisabledRuleIds" => {
            let options = get_object(&call.args, 0, "options")?;
            let ruleset = field_str(&options, "rulesetId")?.ok_or(ApiError::BadRequest {
                message: "rulesetId is required",
            })?;
            ApiResponse::Ok(Value::List(
                state
                    .disabled_rule_ids(&ruleset)
                    .into_iter()
                    .map(|id| Value::Int(i64::from(id)))
                    .collect(),
            ))
        }
        "getEnabledRulesets" => ApiResponse::Ok(Value::List(
            state
                .enabled_rulesets()
                .into_iter()
                .map(|id| Value::Str(id.to_owned()))
                .collect(),
        )),
        "updateEnabledRulesets" => {
            let options = get_object(&call.args, 0, "options")?;
            let enable = strings_from(options.get("enableRulesetIds"))?;
            let disable = strings_from(options.get("disableRulesetIds"))?;
            state.update_enabled_rulesets(&enable, &disable)?;
            ApiResponse::Ok(Value::Null)
        }
        "getAvailableStaticRuleCount" => {
            let left = state.available_static_rule_count();
            let left = i64::try_from(left).unwrap_or(i64::MAX);
            ApiResponse::Ok(Value::Int(left))
        }
        "isRegexSupported" => {
            let options = get_object(&call.args, 0, "regexOptions")?;
            let regex = field_str(&options, "regex")?.ok_or(ApiError::BadRequest {
                message: "regex is required",
            })?;
            let case_sensitive =
                matches!(field(&options, "isCaseSensitive"), Some(Value::Bool(true)));
            let require_capturing =
                matches!(field(&options, "requireCapturing"), Some(Value::Bool(true)));
            ApiResponse::Ok(state.is_regex_supported(&regex, case_sensitive, require_capturing))
        }
        "setExtensionActionOptions" => {
            let options = get_object(&call.args, 0, "options")?;
            if let Some(tab_update) = options.get("tabUpdate") {
                let Value::Object(tab_update) = tab_update else {
                    return Err(ApiError::BadRequest {
                        message: "tabUpdate must be an object",
                    });
                };
                let increment = field_int(tab_update, "increment")?.unwrap_or(0);
                let current = state.action_badge_count.unwrap_or(0);
                state.action_badge_count = Some(current.saturating_add(increment));
            }
            ApiResponse::Ok(Value::Null)
        }
        "getMatchedRules" => ApiResponse::Ok(Value::List(
            state.matched.iter().map(MatchedRule::to_value).collect(),
        )),
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "declarativeNetRequest",
                member: call.member,
            });
        }
    };
    Ok(response)
}

/// Builds a static ruleset's `getEnabledRulesets` view: enabled ids and their rule counts.
pub fn static_summary(state: &DnrState) -> Vec<(&str, bool, usize)> {
    state
        .static_rulesets
        .values()
        .map(|r| (r.id.as_str(), r.enabled, r.rules.rules.len()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::dispatch::InstallType;
    use crate::api::registry::ApiRegistry;
    use crate::api::request::{ApiRequest, validate};
    use crate::id::ExtensionId;
    use crate::manifest::{Manifest, ManifestLimits};
    use mercury_dnr::request::ResourceType;

    fn ctx() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            br#"{"manifest_version":3,"name":"T","version":"1","permissions":["declarativeNetRequest"]}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn state() -> DnrState {
        let base = Url::parse("mercury-extension://abcdefghijklmnopabcdefghijklmnop/").unwrap();
        DnrState::new(Some(base), mercury_dnr::limits::Limits::default())
    }

    fn call(s: &mut DnrState, member: &str, args: Vec<Value>) -> ApiResponse {
        let request = ApiRequest::call("declarativeNetRequest", member, args);
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        dispatch_dnr(s, &ctx(), &validated)
    }

    fn object(pairs: &[(&str, Value)]) -> Value {
        Value::Object(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        )
    }

    fn block_rule(id: u32, url_filter: &str) -> Value {
        serde_json::json!({
            "id": id,
            "priority": 1,
            "action": {"type": "block"},
            "condition": {"urlFilter": url_filter}
        })
        .into()
    }

    fn request(url: &str) -> RequestMetadata {
        RequestMetadata::new(Url::parse(url).unwrap(), "GET", ResourceType::Script)
    }

    #[test]
    fn dynamic_rules_are_added_and_removed() {
        let mut s = state();
        assert!(
            !call(
                &mut s,
                "updateDynamicRules",
                vec![object(&[(
                    "addRules",
                    Value::List(vec![block_rule(1, "ads")])
                )])]
            )
            .is_error()
        );
        assert_eq!(s.dynamic.rules.len(), 1);
        let ApiResponse::Ok(Value::List(rules)) = call(&mut s, "getDynamicRules", vec![]) else {
            panic!("list")
        };
        assert_eq!(rules.len(), 1);
        assert!(
            !call(
                &mut s,
                "updateDynamicRules",
                vec![object(&[(
                    "removeRuleIds",
                    Value::List(vec![Value::Int(1)])
                )])]
            )
            .is_error()
        );
        assert!(s.dynamic.rules.is_empty());
    }

    #[test]
    fn a_duplicate_dynamic_id_is_refused() {
        let mut s = state();
        s.update_dynamic(&[serde_json::json!({"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "a"}})], &[]).unwrap();
        let err = s.update_dynamic(&[serde_json::json!({"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "b"}})], &[]);
        assert!(matches!(err, Err(ApiError::AlreadyExists { .. })));
    }

    #[test]
    fn an_invalid_dynamic_rule_rejects_the_whole_update() {
        let mut s = state();
        s.update_dynamic(&[serde_json::json!({"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "a"}})], &[]).unwrap();
        let bad = serde_json::json!({"id": 2, "action": {"type": "block"}, "condition": {"urlFilter": "a", "regexFilter": "b"}});
        assert!(s.update_dynamic(&[bad], &[]).is_err());
        // The first rule is still there and nothing was half-applied.
        assert_eq!(s.dynamic.rules.len(), 1);
    }

    #[test]
    fn an_update_over_the_dynamic_budget_is_refused_and_changes_nothing() {
        let mut s = state();
        s.limits.max_dynamic_rules = 1;
        s.update_dynamic(&[serde_json::json!({"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "a"}})], &[]).unwrap();
        let err = s.update_dynamic(&[serde_json::json!({"id": 2, "action": {"type": "block"}, "condition": {"urlFilter": "b"}})], &[]);
        assert!(err.is_err());
        assert_eq!(s.dynamic.rules.len(), 1);
    }

    #[test]
    fn session_rules_are_separate_from_dynamic() {
        let mut s = state();
        s.update_dynamic(&[serde_json::json!({"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "a"}})], &[]).unwrap();
        s.update_session(&[serde_json::json!({"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "b"}})], &[]).unwrap();
        assert_eq!(s.dynamic.rules.len(), 1);
        assert_eq!(s.session.rules.len(), 1);
        let ApiResponse::Ok(Value::List(rules)) = call(&mut s, "getSessionRules", vec![]) else {
            panic!()
        };
        assert_eq!(rules.len(), 1);
    }

    #[test]
    fn a_static_ruleset_is_loaded_with_invalid_rules_skipped() {
        let mut s = state();
        let json = br#"[
            {"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "a"}},
            {"id": 2, "action": {"type": "block"}, "condition": {"urlFilter": "b", "regexFilter": "c"}},
            {"id": 3, "action": {"type": "block"}, "condition": {"urlFilter": "d"}}
        ]"#;
        let count = s.load_static("ads", true, json).unwrap();
        assert_eq!(count, 2);
        assert_eq!(
            s.static_rulesets.get("ads").unwrap().rules.warnings.len(),
            1
        );
        assert_eq!(s.enabled_rulesets(), vec!["ads"]);
    }

    #[test]
    fn enabling_and_disabling_rulesets() {
        let mut s = state();
        s.load_static(
            "a",
            false,
            br#"[{"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "x"}}]"#,
        )
        .unwrap();
        s.load_static(
            "b",
            false,
            br#"[{"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "y"}}]"#,
        )
        .unwrap();
        assert!(s.enabled_rulesets().is_empty());
        s.update_enabled_rulesets(&["a".into()], &[]).unwrap();
        assert_eq!(s.enabled_rulesets(), vec!["a"]);
        s.update_enabled_rulesets(&["b".into()], &["a".into()])
            .unwrap();
        assert_eq!(s.enabled_rulesets(), vec!["b"]);
    }

    #[test]
    fn enabling_an_unknown_ruleset_is_refused() {
        let mut s = state();
        assert!(matches!(
            s.update_enabled_rulesets(&["nope".into()], &[]),
            Err(ApiError::NotFound { .. })
        ));
    }

    #[test]
    fn the_enabled_ruleset_cap_is_enforced() {
        let mut s = state();
        s.limits.max_enabled_static_rulesets = 1;
        s.load_static(
            "a",
            false,
            br#"[{"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "x"}}]"#,
        )
        .unwrap();
        s.load_static(
            "b",
            false,
            br#"[{"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "y"}}]"#,
        )
        .unwrap();
        s.set_enabled("a", true).unwrap();
        let err = s.set_enabled("b", true);
        assert!(matches!(err, Err(ApiError::TooMany { .. })), "got {err:?}");
        assert_eq!(s.enabled_rulesets(), vec!["a"]);
    }

    #[test]
    fn the_available_static_rule_count_drops_as_rules_enable() {
        let mut s = state();
        let full = s.available_static_rule_count();
        s.load_static(
            "a",
            true,
            br#"[{"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "x"}}]"#,
        )
        .unwrap();
        assert_eq!(s.available_static_rule_count(), full - 1);
    }

    #[test]
    fn static_rule_ids_can_be_disabled_and_enabled() {
        let mut s = state();
        s.load_static("a", true, br#"[{"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "x"}}, {"id": 2, "action": {"type": "block"}, "condition": {"urlFilter": "y"}}]"#).unwrap();
        s.update_static_rules("a", &[1], &[]).unwrap();
        assert_eq!(s.disabled_rule_ids("a"), vec![1]);
        s.update_static_rules("a", &[], &[1]).unwrap();
        assert!(s.disabled_rule_ids("a").is_empty());
        assert!(matches!(
            s.update_static_rules("a", &[9], &[]),
            Err(ApiError::NotFound { .. })
        ));
        assert!(matches!(
            s.update_static_rules("nope", &[], &[1]),
            Err(ApiError::NotFound { .. })
        ));
    }

    #[test]
    fn a_regex_is_supported_only_when_it_compiles() {
        let s = state();
        let Value::Object(ok) = s.is_regex_supported("^https://example\\.com/", false, false)
        else {
            panic!()
        };
        assert_eq!(ok.get("isSupported"), Some(&Value::Bool(true)));
        let Value::Object(bad) = s.is_regex_supported("(?=x)", false, false) else {
            panic!()
        };
        assert_eq!(bad.get("isSupported"), Some(&Value::Bool(false)));
        assert_eq!(bad.get("reason"), Some(&Value::Str("syntax".into())));
        let Value::Object(capture) = s.is_regex_supported("abc", false, true) else {
            panic!()
        };
        assert_eq!(capture.get("isSupported"), Some(&Value::Bool(false)));
    }

    #[test]
    fn a_block_rule_stops_a_matching_request() {
        let mut s = state();
        s.update_dynamic(&[serde_json::json!({"id": 1, "priority": 1, "action": {"type": "block"}, "condition": {"urlFilter": "ads"}})], &[]).unwrap();
        let frame = FrameState::new();
        let verdict = s.evaluate(&request("https://example.com/ads/banner.js"), &frame);
        assert!(matches!(verdict, Verdict::Block { .. }));
        assert_eq!(s.matched.len(), 1);
        let verdict = s.evaluate(&request("https://example.com/page"), &frame);
        assert_eq!(verdict, Verdict::None);
        assert_eq!(s.matched.len(), 1);
    }

    #[test]
    fn an_allow_rule_wins_at_the_same_priority() {
        let mut s = state();
        s.update_dynamic(&[
            serde_json::json!({"id": 1, "priority": 1, "action": {"type": "block"}, "condition": {"urlFilter": "ads"}}),
            serde_json::json!({"id": 2, "priority": 2, "action": {"type": "allow"}, "condition": {"urlFilter": "ads/good"}}),
        ], &[]).unwrap();
        let verdict = s.evaluate(
            &request("https://example.com/ads/good.png"),
            &FrameState::new(),
        );
        assert!(matches!(verdict, Verdict::Allow { .. }));
    }

    #[test]
    fn an_extension_path_redirect_uses_the_extension_origin() {
        let mut s = state();
        s.update_dynamic(
            &[serde_json::json!({
                "id": 1,
                "priority": 1,
                "action": {"type": "redirect", "redirect": {"extensionPath": "/blocked.html"}},
                "condition": {"urlFilter": "ads"}
            })],
            &[],
        )
        .unwrap();
        let verdict = s.evaluate(&request("https://example.com/ads"), &FrameState::new());
        match verdict {
            Verdict::Redirect { rewrite, .. } => {
                assert_eq!(
                    rewrite.url.map(|u| u.to_string()),
                    Some(
                        "mercury-extension://abcdefghijklmnopabcdefghijklmnop/blocked.html"
                            .to_owned()
                    )
                );
            }
            other => panic!("expected redirect, got {other:?}"),
        }
    }

    #[test]
    fn the_action_badge_count_accumulates() {
        let mut s = state();
        let options = object(&[(
            "tabUpdate",
            Value::Object(BTreeMap::from([
                ("tabId".to_owned(), Value::Int(1)),
                ("increment".to_owned(), Value::Int(2)),
            ])),
        )]);
        assert!(!call(&mut s, "setExtensionActionOptions", vec![options.clone()]).is_error());
        assert!(!call(&mut s, "setExtensionActionOptions", vec![options]).is_error());
        assert_eq!(s.action_badge_count, Some(4));
    }

    #[test]
    fn get_matched_rules_returns_the_log() {
        let mut s = state();
        s.update_dynamic(&[serde_json::json!({"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "ads"}})], &[]).unwrap();
        let _ = s.evaluate(&request("https://example.com/ads"), &FrameState::new());
        let ApiResponse::Ok(Value::List(items)) =
            call(&mut s, "getMatchedRules", vec![Value::Null])
        else {
            panic!("list")
        };
        assert_eq!(items.len(), 1);
        let Value::Object(o) = &items[0] else {
            panic!("object")
        };
        assert!(o.contains_key("rule"));
    }

    #[test]
    fn the_static_summary_lists_every_ruleset() {
        let mut s = state();
        s.load_static(
            "a",
            true,
            br#"[{"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "x"}}]"#,
        )
        .unwrap();
        s.load_static(
            "b",
            false,
            br#"[{"id": 1, "action": {"type": "block"}, "condition": {"urlFilter": "y"}}]"#,
        )
        .unwrap();
        assert_eq!(static_summary(&s), vec![("a", true, 1), ("b", false, 1)]);
    }

    #[test]
    fn the_enabled_ruleset_handler_answers_sorted_ids() {
        let mut s = state();
        s.load_static("b", true, br#"[]"#).unwrap();
        s.load_static("a", true, br#"[]"#).unwrap();
        assert_eq!(
            call(&mut s, "getEnabledRulesets", vec![]),
            ApiResponse::Ok(Value::List(vec![
                Value::Str("a".into()),
                Value::Str("b".into())
            ]))
        );
    }
}
