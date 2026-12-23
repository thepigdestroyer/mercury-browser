// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.storage` (EE25): the `local`, `session`, `sync` (local-only, OD-37) and read-only
//! `managed` areas, with Chrome's key semantics, quotas and change records.
//!
//! Behaviour per Chrome's `chrome.storage` reference (<https://developer.chrome.com/docs/extensions/reference/api/storage>):
//! `get` takes `null`, a string, an array of strings or an object of defaults; `set` is atomic;
//! `remove` takes a string or an array; `getBytesInUse` counts keys and values as JSON text.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{Map, Value as Json};

use super::dispatch::{ApiResponse, ExtensionContext};
use super::limits::Limits;
use super::request::{ApiError, EventOp, ValidatedCall};
use super::schema::Value;

/// Longest storage key accepted (Mercury's cap).
pub const MAX_KEY_BYTES: usize = 1_024;

/// The quota of one storage area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    /// Most bytes of keys plus values.
    pub max_bytes: u64,
    /// Most keys.
    pub max_items: usize,
    /// Most bytes in one value.
    pub max_item_bytes: usize,
}

impl Quota {
    /// A quota.
    pub fn new(max_bytes: u64, max_items: usize, max_item_bytes: usize) -> Quota {
        Quota {
            max_bytes,
            max_items,
            max_item_bytes,
        }
    }
}

/// Whether an area can be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessLevel {
    /// Readable and writable.
    ReadWrite,
    /// Readable only (`managed`).
    ReadOnly,
}

/// One key's change: the old and new value, each absent when it was not there.
#[derive(Debug, Clone, PartialEq)]
pub struct StorageChange {
    /// The key.
    pub key: String,
    /// The value before, if any.
    pub old_value: Option<Json>,
    /// The value after, if any.
    pub new_value: Option<Json>,
}

/// The changes of one call, per area.
#[derive(Debug, Clone, PartialEq)]
pub struct StorageChangeRecord {
    /// The area name as `onChanged` reports it (`local`, `session`, `sync`, `managed`).
    pub area: &'static str,
    /// The changes, by key.
    pub changes: BTreeMap<String, StorageChange>,
}

/// One storage area.
#[derive(Debug, Clone)]
pub struct StorageArea {
    /// The items, by key. Values are JSON.
    pub items: BTreeMap<String, Json>,
    /// The quota.
    pub quota: Quota,
    /// Readable, or readable and writable.
    pub access: AccessLevel,
    /// The area's name, for errors (`storage.local`).
    pub name: &'static str,
    used: u64,
}

fn value_bytes(value: &Json) -> u64 {
    serde_json::to_string(value)
        .map(|s| s.len() as u64)
        .unwrap_or(u64::MAX)
}

impl StorageArea {
    /// An empty area.
    pub fn new(name: &'static str, quota: Quota, access: AccessLevel) -> StorageArea {
        StorageArea {
            items: BTreeMap::new(),
            quota,
            access,
            name,
            used: 0,
        }
    }

    /// Bytes used: the JSON length of every key and value.
    pub fn used_bytes(&self) -> u64 {
        self.used
    }

    fn recompute(&mut self) {
        self.used = self.items.iter().fold(0u64, |acc, (k, v)| {
            acc.saturating_add(k.len() as u64)
                .saturating_add(value_bytes(v))
        });
    }

    /// `get`: the selected items.
    pub fn get(&self, keys: Option<&Json>) -> Result<Json, ApiError> {
        let mut out = Map::new();
        match keys {
            None | Some(Json::Null) => {
                for (k, v) in &self.items {
                    out.insert(k.clone(), v.clone());
                }
            }
            Some(Json::String(key)) => {
                if let Some(v) = self.items.get(key) {
                    out.insert(key.clone(), v.clone());
                }
            }
            Some(Json::Array(list)) => {
                for key in list {
                    let Json::String(key) = key else {
                        return Err(ApiError::BadRequest {
                            message: "keys must be strings",
                        });
                    };
                    if let Some(v) = self.items.get(key) {
                        out.insert(key.clone(), v.clone());
                    }
                }
            }
            Some(Json::Object(defaults)) => {
                for (key, default) in defaults {
                    out.insert(
                        key.clone(),
                        self.items
                            .get(key)
                            .cloned()
                            .unwrap_or_else(|| default.clone()),
                    );
                }
            }
            Some(_) => {
                return Err(ApiError::BadRequest {
                    message: "keys must be null, a string, an array or an object",
                });
            }
        }
        Ok(Json::Object(out))
    }

    /// `set`: every item or none. Returns the changes.
    pub fn set(
        &mut self,
        items: &Map<String, Json>,
        limits: &Limits,
    ) -> Result<Vec<StorageChange>, ApiError> {
        if self.access == AccessLevel::ReadOnly {
            return Err(ApiError::Unsupported {
                namespace: "storage",
                member: "set",
            });
        }
        // Validate everything before changing anything.
        let mut after = self.used;
        for (key, value) in items {
            if key.is_empty() || key.len() > MAX_KEY_BYTES {
                return Err(ApiError::BadRequest {
                    message: "a storage key is empty or too long",
                });
            }
            if value_bytes(value) > self.quota.max_item_bytes as u64
                || value_bytes(value) > limits.max_storage_item_bytes as u64
            {
                return Err(ApiError::TooLarge {
                    what: "a storage value",
                    limit: self.quota.max_item_bytes.min(limits.max_storage_item_bytes),
                });
            }
            if json_depth(value) > limits.max_storage_depth {
                return Err(ApiError::TooLarge {
                    what: "a storage value's nesting",
                    limit: limits.max_storage_depth,
                });
            }
            let old = self.items.get(key).map_or(0, value_bytes);
            let key_bytes = if self.items.contains_key(key) {
                0
            } else {
                key.len() as u64
            };
            after = after
                .saturating_sub(old)
                .saturating_add(value_bytes(value))
                .saturating_add(key_bytes);
        }
        let new_keys = items
            .keys()
            .filter(|k| !self.items.contains_key(*k))
            .count();
        if self.items.len().saturating_add(new_keys)
            > self.quota.max_items.min(limits.max_storage_keys)
        {
            return Err(ApiError::TooMany {
                what: "storage keys",
                limit: self.quota.max_items.min(limits.max_storage_keys),
            });
        }
        if after > self.quota.max_bytes {
            return Err(ApiError::QuotaExceeded {
                area: self.name,
                limit: self.quota.max_bytes,
                used: after,
            });
        }
        let mut changes = Vec::new();
        for (key, value) in items {
            let old_value = self.items.insert(key.clone(), value.clone());
            changes.push(StorageChange {
                key: key.clone(),
                old_value,
                new_value: Some(value.clone()),
            });
        }
        self.recompute();
        Ok(changes)
    }

    /// `remove`: the removed keys. Unknown keys are ignored, as in Chrome.
    pub fn remove(&mut self, keys: &[String]) -> Vec<StorageChange> {
        let mut changes = Vec::new();
        for key in keys {
            if let Some(old) = self.items.remove(key) {
                changes.push(StorageChange {
                    key: key.clone(),
                    old_value: Some(old),
                    new_value: None,
                });
            }
        }
        self.recompute();
        changes
    }

    /// `clear`: every item.
    pub fn clear(&mut self) -> Vec<StorageChange> {
        let keys: Vec<String> = self.items.keys().cloned().collect();
        self.remove(&keys)
    }

    /// `getBytesInUse`: the bytes of the selected items (all when `keys` is `None`).
    pub fn get_bytes_in_use(&self, keys: Option<&Json>) -> Result<u64, ApiError> {
        match keys {
            None | Some(Json::Null) => Ok(self.used),
            Some(key) => {
                let selected = self.get(Some(key))?;
                Ok(match selected {
                    Json::Object(items) => items.iter().fold(0u64, |acc, (k, v)| {
                        acc.saturating_add(k.len() as u64)
                            .saturating_add(value_bytes(v))
                    }),
                    _ => 0,
                })
            }
        }
    }
}

fn json_depth(value: &Json) -> usize {
    match value {
        Json::Array(items) => 1 + items.iter().map(json_depth).max().unwrap_or(0),
        Json::Object(map) => 1 + map.values().map(json_depth).max().unwrap_or(0),
        _ => 1,
    }
}

/// The four areas and the change log.
#[derive(Debug, Clone)]
pub struct StorageAreaSet {
    /// `storage.local`: unlimited unless the `unlimitedStorage` cap is lowered.
    pub local: StorageArea,
    /// `storage.session`: 10 MiB.
    pub session: StorageArea,
    /// `storage.sync`: local-only for now (OD-37), with Chrome's 100 KiB quota.
    pub sync: StorageArea,
    /// `storage.managed`: read-only.
    pub managed: StorageArea,
    /// The caps.
    pub limits: Limits,
    /// Changes waiting for the shell to deliver to `storage.onChanged`.
    pub changes: VecDeque<StorageChangeRecord>,
}

impl StorageAreaSet {
    /// The areas with Chrome's quotas (and Mercury's lowered local cap if set).
    pub fn new(limits: Limits) -> StorageAreaSet {
        StorageAreaSet {
            local: StorageArea::new(
                "storage.local",
                Quota::new(
                    limits.max_storage_bytes_local,
                    limits.max_storage_keys,
                    limits.max_storage_item_bytes,
                ),
                AccessLevel::ReadWrite,
            ),
            session: StorageArea::new(
                "storage.session",
                Quota::new(
                    limits.max_storage_bytes_session,
                    limits.max_storage_keys,
                    limits.max_storage_item_bytes,
                ),
                AccessLevel::ReadWrite,
            ),
            sync: StorageArea::new(
                "storage.sync",
                Quota::new(
                    limits.max_storage_bytes_sync,
                    limits.max_storage_keys,
                    limits.max_storage_item_bytes,
                ),
                AccessLevel::ReadWrite,
            ),
            managed: StorageArea::new(
                "storage.managed",
                Quota::new(
                    u64::MAX,
                    limits.max_storage_keys,
                    limits.max_storage_item_bytes,
                ),
                AccessLevel::ReadOnly,
            ),
            changes: VecDeque::new(),
            limits,
        }
    }

    /// The area for a member prefix (`local`, `session`, `sync`, `managed`).
    pub fn area_mut(&mut self, name: &str) -> Option<&mut StorageArea> {
        match name {
            "local" => Some(&mut self.local),
            "session" => Some(&mut self.session),
            "sync" => Some(&mut self.sync),
            "managed" => Some(&mut self.managed),
            _ => None,
        }
    }

    /// The area for a member prefix.
    pub fn area(&self, name: &str) -> Option<&StorageArea> {
        match name {
            "local" => Some(&self.local),
            "session" => Some(&self.session),
            "sync" => Some(&self.sync),
            "managed" => Some(&self.managed),
            _ => None,
        }
    }

    fn record(&mut self, area: &'static str, changes: Vec<StorageChange>) {
        if changes.is_empty() {
            return;
        }
        if self.changes.len() >= self.limits.max_change_log {
            self.changes.pop_front();
        }
        self.changes.push_back(StorageChangeRecord {
            area,
            changes: changes.into_iter().map(|c| (c.key.clone(), c)).collect(),
        });
    }

    /// Drains the change log.
    pub fn take_changes(&mut self) -> Vec<StorageChangeRecord> {
        self.changes.drain(..).collect()
    }
}

fn json_arg_to_value(json: Json) -> Value {
    Value::from_json(&json)
}

/// Handles one validated `storage` call.
pub fn dispatch_storage(
    state: &mut StorageAreaSet,
    _ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_storage_inner(state, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_storage_inner(
    state: &mut StorageAreaSet,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    if let Some((_event, op)) = call.event() {
        return Ok(match op {
            EventOp::AddListener => ApiResponse::EventAdded(true),
            EventOp::RemoveListener => ApiResponse::EventRemoved(false),
            EventOp::HasListener => ApiResponse::EventHas(false),
        });
    }
    let (area_name, method) = call.member.split_once('.').ok_or(ApiError::Unsupported {
        namespace: "storage",
        member: call.member,
    })?;
    let keys_arg = call.args.first().map(Value::to_json).unwrap_or(Json::Null);
    match method {
        "get" => {
            let area = state.area(area_name).ok_or(ApiError::NotFound {
                what: "storage area",
            })?;
            let keys = match &keys_arg {
                Json::Null => None,
                other => Some(other),
            };
            Ok(ApiResponse::Ok(json_arg_to_value(area.get(keys)?)))
        }
        "set" => {
            let items = match call.args.first() {
                Some(Value::Object(o)) => o
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect::<Map<String, Json>>(),
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "items must be an object",
                    });
                }
            };
            let limits = state.limits.clone();
            let area = state.area_mut(area_name).ok_or(ApiError::NotFound {
                what: "storage area",
            })?;
            let name = area.name;
            let changes = area.set(&items, &limits)?;
            state.record(
                match name {
                    "storage.local" => "local",
                    "storage.session" => "session",
                    "storage.sync" => "sync",
                    _ => "managed",
                },
                changes,
            );
            Ok(ApiResponse::Ok(Value::Null))
        }
        "remove" => {
            let keys = match call.args.first() {
                Some(Value::Str(s)) => vec![s.clone()],
                Some(Value::List(items)) => items
                    .iter()
                    .map(|v| match v {
                        Value::Str(s) => Ok(s.clone()),
                        _ => Err(ApiError::BadRequest {
                            message: "keys must be strings",
                        }),
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "keys must be a string or an array of strings",
                    });
                }
            };
            let area = state.area_mut(area_name).ok_or(ApiError::NotFound {
                what: "storage area",
            })?;
            let name = area.name;
            let changes = area.remove(&keys);
            state.record(
                match name {
                    "storage.local" => "local",
                    "storage.session" => "session",
                    "storage.sync" => "sync",
                    _ => "managed",
                },
                changes,
            );
            Ok(ApiResponse::Ok(Value::Null))
        }
        "clear" => {
            let area = state.area_mut(area_name).ok_or(ApiError::NotFound {
                what: "storage area",
            })?;
            let name = area.name;
            let changes = area.clear();
            state.record(
                match name {
                    "storage.local" => "local",
                    "storage.session" => "session",
                    "storage.sync" => "sync",
                    _ => "managed",
                },
                changes,
            );
            Ok(ApiResponse::Ok(Value::Null))
        }
        "getBytesInUse" => {
            let area = state.area(area_name).ok_or(ApiError::NotFound {
                what: "storage area",
            })?;
            let keys = match &keys_arg {
                Json::Null => None,
                other => Some(other),
            };
            let bytes = area.get_bytes_in_use(keys)?;
            let bytes = i64::try_from(bytes).unwrap_or(i64::MAX);
            Ok(ApiResponse::Ok(Value::Int(bytes)))
        }
        _ => Err(ApiError::Unsupported {
            namespace: "storage",
            member: call.member,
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
            br#"{"manifest_version":3,"name":"T","version":"1","permissions":["storage"]}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn state() -> StorageAreaSet {
        StorageAreaSet::new(Limits::default())
    }

    fn call(state: &mut StorageAreaSet, member: &str, args: Vec<Value>) -> ApiResponse {
        let request = ApiRequest::call("storage", member, args);
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        dispatch_storage(state, &ctx(), &validated)
    }

    fn object(pairs: &[(&str, Json)]) -> Value {
        Value::Object(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), Value::from_json(v)))
                .collect(),
        )
    }

    #[test]
    fn set_then_get_returns_the_items() {
        let mut s = state();
        let items = object(&[("a", Json::from(1)), ("b", Json::from("x"))]);
        assert_eq!(
            call(&mut s, "local.set", vec![items]),
            ApiResponse::Ok(Value::Null)
        );
        let ApiResponse::Ok(Value::Object(o)) = call(&mut s, "local.get", vec![Value::Null]) else {
            panic!("object")
        };
        assert_eq!(o.len(), 2);
        assert_eq!(o.get("a"), Some(&Value::Int(1)));
    }

    #[test]
    fn get_by_string_array_and_defaults() {
        let mut s = state();
        call(&mut s, "local.set", vec![object(&[("a", Json::from(1))])]);
        let ApiResponse::Ok(Value::Object(o)) =
            call(&mut s, "local.get", vec![Value::Str("a".into())])
        else {
            panic!()
        };
        assert_eq!(o.get("a"), Some(&Value::Int(1)));
        let ApiResponse::Ok(Value::Object(o)) = call(
            &mut s,
            "local.get",
            vec![Value::List(vec![
                Value::Str("a".into()),
                Value::Str("z".into()),
            ])],
        ) else {
            panic!()
        };
        assert_eq!(o.len(), 1);
        let ApiResponse::Ok(Value::Object(o)) =
            call(&mut s, "local.get", vec![object(&[("z", Json::from(9))])])
        else {
            panic!()
        };
        assert_eq!(o.get("z"), Some(&Value::Int(9)));
    }

    #[test]
    fn get_of_an_unknown_key_is_empty() {
        let mut s = state();
        let ApiResponse::Ok(Value::Object(o)) =
            call(&mut s, "local.get", vec![Value::Str("nope".into())])
        else {
            panic!()
        };
        assert!(o.is_empty());
    }

    #[test]
    fn a_bad_keys_argument_is_refused() {
        let mut s = state();
        let out = call(&mut s, "local.get", vec![Value::Int(3)]);
        assert!(out.is_error());
    }

    #[test]
    fn remove_takes_a_string_or_an_array() {
        let mut s = state();
        call(
            &mut s,
            "local.set",
            vec![object(&[("a", Json::from(1)), ("b", Json::from(2))])],
        );
        call(&mut s, "local.remove", vec![Value::Str("a".into())]);
        let ApiResponse::Ok(Value::Object(o)) = call(&mut s, "local.get", vec![Value::Null]) else {
            panic!()
        };
        assert_eq!(o.len(), 1);
        call(
            &mut s,
            "local.remove",
            vec![Value::List(vec![Value::Str("b".into())])],
        );
        let ApiResponse::Ok(Value::Object(o)) = call(&mut s, "local.get", vec![Value::Null]) else {
            panic!()
        };
        assert!(o.is_empty());
    }

    #[test]
    fn clear_empties_the_area_only() {
        let mut s = state();
        call(&mut s, "local.set", vec![object(&[("a", Json::from(1))])]);
        call(&mut s, "session.set", vec![object(&[("a", Json::from(1))])]);
        call(&mut s, "local.clear", Vec::new());
        let ApiResponse::Ok(Value::Object(o)) = call(&mut s, "local.get", vec![Value::Null]) else {
            panic!()
        };
        assert!(o.is_empty());
        let ApiResponse::Ok(Value::Object(o)) = call(&mut s, "session.get", vec![Value::Null])
        else {
            panic!()
        };
        assert_eq!(o.len(), 1);
    }

    #[test]
    fn get_bytes_in_use_counts_keys_and_values() {
        let mut s = state();
        call(&mut s, "local.set", vec![object(&[("ab", Json::from(12))])]);
        let ApiResponse::Ok(Value::Int(n)) = call(&mut s, "local.getBytesInUse", vec![Value::Null])
        else {
            panic!()
        };
        assert!(n > 0);
        let ApiResponse::Ok(Value::Int(one)) =
            call(&mut s, "local.getBytesInUse", vec![Value::Str("ab".into())])
        else {
            panic!()
        };
        assert_eq!(one, n);
    }

    #[test]
    fn the_session_quota_is_enforced_all_or_nothing() {
        let mut s = state();
        s.session.quota = Quota::new(40, 10, 100);
        let out = call(
            &mut s,
            "session.set",
            vec![object(&[
                ("a", Json::from(1)),
                ("b", Json::String("x".repeat(60))),
            ])],
        );
        assert!(matches!(
            out,
            ApiResponse::Error(ApiError::QuotaExceeded { .. })
        ));
        // The first item was not stored either.
        assert!(s.session.items.is_empty());
    }

    #[test]
    fn the_per_item_quota_is_enforced() {
        let mut s = state();
        s.session.quota = Quota::new(1_000, 10, 10);
        let out = call(
            &mut s,
            "session.set",
            vec![object(&[("a", Json::String("x".repeat(60)))])],
        );
        assert!(matches!(out, ApiResponse::Error(ApiError::TooLarge { .. })));
        assert!(s.session.items.is_empty());
    }

    #[test]
    fn the_total_quota_is_enforced() {
        let mut s = state();
        s.local.quota = Quota::new(10, 10, 100);
        let out = call(
            &mut s,
            "local.set",
            vec![object(&[("key", Json::String("0123456789".into()))])],
        );
        assert!(matches!(
            out,
            ApiResponse::Error(ApiError::QuotaExceeded { .. })
        ));
        assert!(s.local.items.is_empty());
    }

    #[test]
    fn the_key_count_quota_is_enforced() {
        let mut s = state();
        s.local.quota = Quota::new(1_000, 1, 100);
        assert!(!call(&mut s, "local.set", vec![object(&[("a", Json::from(1))])]).is_error());
        let out = call(&mut s, "local.set", vec![object(&[("b", Json::from(1))])]);
        assert!(matches!(out, ApiResponse::Error(ApiError::TooMany { .. })));
    }

    #[test]
    fn an_over_long_key_is_refused() {
        let mut s = state();
        let key = "k".repeat(MAX_KEY_BYTES + 1);
        let out = call(&mut s, "local.set", vec![object(&[(&key, Json::from(1))])]);
        assert!(out.is_error());
    }

    #[test]
    fn managed_is_read_only() {
        let mut s = state();
        let items = Map::from_iter([("a".to_owned(), Json::from(1))]);
        assert!(matches!(
            s.managed.set(&items, &Limits::default()),
            Err(ApiError::Unsupported { .. })
        ));
        let out = call(&mut s, "managed.get", vec![Value::Null]);
        assert!(!out.is_error());
    }

    #[test]
    fn a_change_record_holds_old_and_new_values() {
        let mut s = state();
        call(&mut s, "local.set", vec![object(&[("a", Json::from(1))])]);
        call(&mut s, "local.set", vec![object(&[("a", Json::from(2))])]);
        call(&mut s, "local.remove", vec![Value::Str("a".into())]);
        let records = s.take_changes();
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].changes.get("a").unwrap().old_value, None);
        assert_eq!(
            records[1].changes.get("a").unwrap().old_value,
            Some(Json::from(1))
        );
        assert_eq!(
            records[1].changes.get("a").unwrap().new_value,
            Some(Json::from(2))
        );
        assert_eq!(records[2].changes.get("a").unwrap().new_value, None);
        assert_eq!(records[1].area, "local");
        assert!(s.take_changes().is_empty());
    }

    #[test]
    fn the_change_log_is_bounded() {
        let mut s = state();
        s.limits.max_change_log = 2;
        for i in 0..5 {
            call(&mut s, "local.set", vec![object(&[("a", Json::from(i))])]);
        }
        assert_eq!(s.take_changes().len(), 2);
    }

    #[test]
    fn an_unknown_area_is_refused() {
        let mut s = state();
        let function = &ApiRegistry::new().namespace("storage").unwrap().functions[0];
        let validated = crate::api::request::ValidatedCall {
            namespace: "storage",
            member: "nope.get",
            kind: crate::api::request::CallKind::Function(function),
            args: Vec::new(),
            callback: None,
        };
        assert!(dispatch_storage(&mut s, &ctx(), &validated).is_error());
    }

    #[test]
    fn every_area_is_separate() {
        let mut s = state();
        call(
            &mut s,
            "local.set",
            vec![object(&[("k", Json::from("local"))])],
        );
        call(
            &mut s,
            "session.set",
            vec![object(&[("k", Json::from("session"))])],
        );
        call(
            &mut s,
            "sync.set",
            vec![object(&[("k", Json::from("sync"))])],
        );
        let ApiResponse::Ok(Value::Object(o)) =
            call(&mut s, "local.get", vec![Value::Str("k".into())])
        else {
            panic!()
        };
        assert_eq!(o.get("k"), Some(&Value::Str("local".into())));
    }
}
