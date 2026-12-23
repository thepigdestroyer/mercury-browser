// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.permissions` (EE25, EE33): the namespace over the permission model of
//! [`crate::permissions`]. `request` never prompts by itself: the shell must have attached the
//! user gesture of the click that opened the prompt ([`PermissionsApiState::gesture`]), and the
//! prompt is completed by the shell through [`PermissionsApiState::complete`].

use std::collections::VecDeque;

use super::dispatch::{ApiResponse, ExtensionContext, get_object};
use super::request::{ApiError, ValidatedCall};
use super::schema::Value;
use crate::manifest::Manifest;
use crate::match_pattern::MatchPattern;
use crate::permissions::{
    ApiPermission, ExtensionPermissionState, PermissionError, PermissionRequest,
    PermissionRequestPlan, PermissionSet, UserGesture, plan_permission_removal,
    plan_permission_request,
};

/// The `permissions` namespace's state: the extension's grants, the pending request and the event
/// log.
#[derive(Debug)]
pub struct PermissionsApiState {
    /// What the extension has.
    pub state: ExtensionPermissionState,
    /// The gesture of the click that opened the prompt, set by the shell.
    pub gesture: Option<UserGesture>,
    /// A request waiting for the user's answer.
    pub pending: Option<PermissionRequestPlan>,
    /// Granted sets not delivered to `onAdded` yet.
    pub added: VecDeque<PermissionSet>,
    /// Removed sets not delivered to `onRemoved` yet.
    pub removed: VecDeque<PermissionSet>,
}

impl PermissionsApiState {
    /// A state with these grants and no pending request.
    pub fn new(state: ExtensionPermissionState) -> PermissionsApiState {
        PermissionsApiState {
            state,
            gesture: None,
            pending: None,
            added: VecDeque::new(),
            removed: VecDeque::new(),
        }
    }

    /// The current grants as one set.
    pub fn grants(&self) -> PermissionSet {
        PermissionSet {
            api: self.state.api.clone(),
            hosts: self.state.host_grants.effective_hosts(),
        }
    }

    /// `permissions.contains`.
    pub fn contains(&self, request: &PermissionRequest) -> bool {
        request.api.iter().all(|p| self.state.api.contains(p))
            && request.hosts.iter().all(|h| {
                self.state
                    .host_grants
                    .effective_hosts()
                    .covers(&h.with_any_path())
            })
    }

    /// `permissions.getAll` as `{permissions, origins}`.
    pub fn get_all(&self) -> Value {
        let mut o = std::collections::BTreeMap::new();
        o.insert(
            "permissions".to_owned(),
            Value::List(
                self.state
                    .api
                    .iter()
                    .map(|p| Value::Str(p.name().to_owned()))
                    .collect(),
            ),
        );
        o.insert(
            "origins".to_owned(),
            Value::List(
                self.state
                    .host_grants
                    .effective_hosts()
                    .iter()
                    .map(|p| Value::Str(p.to_string()))
                    .collect(),
            ),
        );
        Value::Object(o)
    }

    /// `permissions.request`: plans the prompt. Needs the gesture the shell attached.
    pub fn request(
        &mut self,
        manifest: &Manifest,
        request: &PermissionRequest,
    ) -> Result<PermissionRequestPlan, ApiError> {
        if self.pending.is_some() {
            return Err(ApiError::InvalidState {
                message: "a permission request is already pending",
            });
        }
        let plan =
            plan_permission_request(manifest, &self.grants(), request, self.gesture.as_ref())
                .map_err(|e| ApiError::BadRequest {
                    message: permission_error_message(e),
                })?;
        self.pending = Some(plan.clone());
        Ok(plan)
    }

    /// The user's answer to the pending request: grants what was prompted if `granted`, and
    /// returns what changed.
    pub fn complete(&mut self, granted: bool) -> Option<PermissionSet> {
        let plan = self.pending.take()?;
        self.gesture = None;
        if !granted {
            return None;
        }
        self.state.api.extend(plan.to_prompt.api.iter().cloned());
        for host in plan.to_prompt.hosts.iter() {
            let _ = self.state.host_grants.grant(host.clone());
        }
        self.added.push_back(plan.to_prompt.clone());
        Some(plan.to_prompt)
    }

    /// `permissions.remove`: refuses a required permission, removes an optional one.
    pub fn remove(
        &mut self,
        manifest: &Manifest,
        request: &PermissionRequest,
    ) -> Result<PermissionSet, PermissionError> {
        let out = plan_permission_removal(manifest, request)?;
        self.state.api.retain(|p| !out.api.contains(p));
        for host in out.hosts.iter() {
            self.state.host_grants.withhold(host.clone());
        }
        self.removed.push_back(out.clone());
        Ok(out)
    }

    /// Drains the `onAdded` log.
    pub fn take_added(&mut self) -> Vec<PermissionSet> {
        self.added.drain(..).collect()
    }

    /// Drains the `onRemoved` log.
    pub fn take_removed(&mut self) -> Vec<PermissionSet> {
        self.removed.drain(..).collect()
    }
}

/// Reads a Chrome `Permissions` object (`{permissions: [...], origins: [...]}`).
pub fn permission_request(
    object: &std::collections::BTreeMap<String, Value>,
) -> Result<PermissionRequest, ApiError> {
    let mut request = PermissionRequest::default();
    if let Some(list) = object.get("permissions") {
        let Value::List(items) = list else {
            return Err(ApiError::BadRequest {
                message: "permissions must be an array",
            });
        };
        for item in items {
            let Value::Str(name) = item else {
                return Err(ApiError::BadRequest {
                    message: "permissions must be strings",
                });
            };
            request.api.push(ApiPermission::parse(name));
        }
    }
    if let Some(list) = object.get("origins") {
        let Value::List(items) = list else {
            return Err(ApiError::BadRequest {
                message: "origins must be an array",
            });
        };
        for item in items {
            let Value::Str(pattern) = item else {
                return Err(ApiError::BadRequest {
                    message: "origins must be strings",
                });
            };
            request.hosts.push(
                MatchPattern::parse(pattern).map_err(|_| ApiError::BadRequest {
                    message: "invalid origin pattern",
                })?,
            );
        }
    }
    Ok(request)
}

/// Handles one validated `permissions` call.
pub fn dispatch_permissions(
    state: &mut PermissionsApiState,
    ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_permissions_inner(state, ctx, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_permissions_inner(
    state: &mut PermissionsApiState,
    ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    if call.event().is_some() {
        return Ok(ApiResponse::EventAdded(true));
    }
    let response = match call.member {
        "contains" => {
            let object = get_object(&call.args, 0, "permissions")?;
            let request = permission_request(&object)?;
            ApiResponse::Ok(Value::Bool(state.contains(&request)))
        }
        "getAll" => ApiResponse::Ok(state.get_all()),
        "request" => {
            let object = get_object(&call.args, 0, "permissions")?;
            let request = permission_request(&object)?;
            state.request(&ctx.manifest, &request)?;
            // The answer comes through the shell's prompt; nothing is granted yet.
            ApiResponse::Ok(Value::Bool(false))
        }
        "remove" => {
            let object = get_object(&call.args, 0, "permissions")?;
            let request = permission_request(&object)?;
            let removed =
                state
                    .remove(&ctx.manifest, &request)
                    .map_err(|e| ApiError::BadRequest {
                        message: permission_error_message(e),
                    })?;
            ApiResponse::Ok(Value::Bool(
                !(removed.api.is_empty() && removed.hosts.is_empty()),
            ))
        }
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "permissions",
                member: call.member,
            });
        }
    };
    Ok(response)
}

fn permission_error_message(error: PermissionError) -> &'static str {
    match error {
        PermissionError::NoUserGesture => "a permission request needs a user gesture",
        PermissionError::EmptyRequest => "the permission request is empty",
        PermissionError::TooManyItems => "the permission request is too large",
        PermissionError::NotOptional => "a requested permission is not optional in the manifest",
        PermissionError::RemoveRequired => "a required permission cannot be removed",
        PermissionError::NotRequested => "the host is not requested by the manifest",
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
    use crate::permissions::Defaults;

    fn manifest() -> Manifest {
        Manifest::parse(
            br#"{"manifest_version":3,"name":"T","version":"1","permissions":["tabs"],"optional_permissions":["bookmarks","downloads"],"optional_host_permissions":["https://optional.example/*"]}"#,
            &ManifestLimits::default(),
        )
        .unwrap()
    }

    fn ctx() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        ExtensionContext::new(id, manifest(), InstallType::Normal).unwrap()
    }

    fn state() -> PermissionsApiState {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        PermissionsApiState::new(ExtensionPermissionState::new(
            id,
            &manifest(),
            &Defaults::default(),
        ))
    }

    fn request(names: &[&str], origins: &[&str]) -> PermissionRequest {
        PermissionRequest {
            api: names.iter().map(|n| ApiPermission::parse(n)).collect(),
            hosts: origins
                .iter()
                .map(|o| MatchPattern::parse(o).unwrap())
                .collect(),
        }
    }

    #[test]
    fn contains_is_true_for_a_required_permission() {
        let s = state();
        assert!(s.contains(&request(&["tabs"], &[])));
        assert!(!s.contains(&request(&["bookmarks"], &[])));
        assert!(!s.contains(&request(&["nope"], &[])));
    }

    #[test]
    fn get_all_lists_permissions_and_origins() {
        let s = state();
        let Value::Object(o) = s.get_all() else {
            panic!("object")
        };
        let Some(Value::List(names)) = o.get("permissions") else {
            panic!("list")
        };
        assert!(names.contains(&Value::Str("tabs".into())));
        assert!(o.contains_key("origins"));
    }

    #[test]
    fn a_request_without_a_gesture_is_refused() {
        let mut s = state();
        assert!(matches!(
            s.request(&manifest(), &request(&["bookmarks"], &[])),
            Err(ApiError::BadRequest { .. })
        ));
    }

    #[test]
    fn a_request_with_a_gesture_is_planned() {
        let mut s = state();
        s.gesture = Some(UserGesture::from_user_input());
        let plan = s
            .request(&manifest(), &request(&["bookmarks"], &[]))
            .unwrap();
        assert!(plan.to_prompt.api.contains(&ApiPermission::Bookmarks));
        assert!(s.pending.is_some());
    }

    #[test]
    fn a_not_optional_request_is_refused() {
        let mut s = state();
        s.gesture = Some(UserGesture::from_user_input());
        assert!(matches!(
            s.request(&manifest(), &request(&["history"], &[])),
            Err(ApiError::BadRequest { .. })
        ));
    }

    #[test]
    fn completing_granted_adds_the_permission_and_logs_it() {
        let mut s = state();
        s.gesture = Some(UserGesture::from_user_input());
        s.request(&manifest(), &request(&["bookmarks"], &[]))
            .unwrap();
        let granted = s.complete(true).unwrap();
        assert!(granted.api.contains(&ApiPermission::Bookmarks));
        assert!(s.state.api.contains(&ApiPermission::Bookmarks));
        assert!(s.gesture.is_none());
        assert_eq!(s.take_added().len(), 1);
    }

    #[test]
    fn completing_denied_changes_nothing() {
        let mut s = state();
        s.gesture = Some(UserGesture::from_user_input());
        s.request(&manifest(), &request(&["bookmarks"], &[]))
            .unwrap();
        assert_eq!(s.complete(false), None);
        assert!(!s.state.api.contains(&ApiPermission::Bookmarks));
        assert!(s.take_added().is_empty());
    }

    #[test]
    fn a_host_request_grants_the_pattern() {
        let mut s = state();
        s.gesture = Some(UserGesture::from_user_input());
        s.request(&manifest(), &request(&[], &["https://optional.example/*"]))
            .unwrap();
        s.complete(true).unwrap();
        let url = url::Url::parse("https://optional.example/page").unwrap();
        assert!(s.state.host_grants.allows(&url));
    }

    #[test]
    fn removing_a_required_permission_is_refused() {
        let mut s = state();
        assert_eq!(
            s.remove(&manifest(), &request(&["tabs"], &[])),
            Err(PermissionError::RemoveRequired)
        );
    }

    #[test]
    fn removing_an_optional_permission_works_and_is_logged() {
        let mut s = state();
        s.gesture = Some(UserGesture::from_user_input());
        s.request(&manifest(), &request(&["bookmarks"], &[]))
            .unwrap();
        s.complete(true).unwrap();
        let removed = s
            .remove(&manifest(), &request(&["bookmarks"], &[]))
            .unwrap();
        assert!(removed.api.contains(&ApiPermission::Bookmarks));
        assert!(!s.state.api.contains(&ApiPermission::Bookmarks));
        assert_eq!(s.take_removed().len(), 1);
    }

    #[test]
    fn the_handlers_reach_the_state() {
        let mut s = state();
        let c = ctx();
        let call = |s: &mut PermissionsApiState, member: &str, args: Vec<Value>| {
            let request = ApiRequest::call("permissions", member, args);
            let validated =
                validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
            dispatch_permissions(s, &c, &validated)
        };
        let object = |pairs: &[(&str, Value)]| {
            Value::Object(
                pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect(),
            )
        };
        let contains = object(&[("permissions", Value::List(vec![Value::Str("tabs".into())]))]);
        assert_eq!(
            call(&mut s, "contains", vec![contains]),
            ApiResponse::Ok(Value::Bool(true))
        );
        assert!(!call(&mut s, "getAll", vec![]).is_error());
        // No gesture attached yet.
        let request = object(&[(
            "permissions",
            Value::List(vec![Value::Str("bookmarks".into())]),
        )]);
        assert!(call(&mut s, "request", vec![request]).is_error());
        s.gesture = Some(UserGesture::from_user_input());
        let request = object(&[(
            "permissions",
            Value::List(vec![Value::Str("bookmarks".into())]),
        )]);
        assert_eq!(
            call(&mut s, "request", vec![request]),
            ApiResponse::Ok(Value::Bool(false))
        );
    }

    #[test]
    fn a_malformed_permissions_object_is_refused() {
        let mut o = std::collections::BTreeMap::new();
        o.insert("permissions".to_owned(), Value::Str("tabs".into()));
        assert!(permission_request(&o).is_err());
        let mut o = std::collections::BTreeMap::new();
        o.insert(
            "origins".to_owned(),
            Value::List(vec![Value::Str("not a pattern".into())]),
        );
        assert!(permission_request(&o).is_err());
        let mut o = std::collections::BTreeMap::new();
        o.insert("origins".to_owned(), Value::List(vec![Value::Int(1)]));
        assert!(permission_request(&o).is_err());
    }
}
