// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.extension` (EE25): the extension's URL, its open views, and whether it may run in
//! private windows or touch `file:` pages.
//!
//! Behaviour per Chrome's `chrome.extension` reference (<https://developer.chrome.com/docs/extensions/reference/api/extension>).
//! `getViews` returns view ids here (the Rust side has no page objects; the prelude maps an id to
//! its window), and `getBackgroundPage` is `null` because MV3 has no background page.

use super::dispatch::{ApiResponse, ExtensionContext, get_opt_object};
use super::permissions_api::PermissionsApiState;
use super::request::{ApiError, ValidatedCall};
use super::runtime::RuntimeState;
use super::schema::Value;
use super::views::ViewKind;
use crate::manifest::Incognito;
use crate::permissions::{FileAccess, IncognitoPolicy};

/// Handles one validated `extension` call.
pub fn dispatch_extension(
    ctx: &ExtensionContext,
    runtime: &mut RuntimeState,
    permissions: &PermissionsApiState,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_extension_inner(ctx, runtime, permissions, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_extension_inner(
    ctx: &ExtensionContext,
    runtime: &mut RuntimeState,
    permissions: &PermissionsApiState,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    let response = match call.member {
        "getURL" => {
            let path = super::dispatch::get_str(&call.args, 0, "path")?;
            ApiResponse::Ok(Value::Str(ctx.url_for(&path)?.to_string()))
        }
        "getViews" => {
            let props = get_opt_object(&call.args, 0, "fetchProperties")?;
            let mut kind = None;
            let mut window = None;
            let mut tab = None;
            if let Some(props) = props {
                if let Some(raw) = super::dispatch::field(&props, "type") {
                    let Value::Str(raw) = raw else {
                        return Err(ApiError::BadRequest {
                            message: "type must be a string",
                        });
                    };
                    kind = Some(ViewKind::parse(raw).ok_or(ApiError::BadRequest {
                        message: "invalid view type",
                    })?);
                }
                window = super::dispatch::field_int(&props, "windowId")?;
                tab = super::dispatch::field_int(&props, "tabId")?;
            }
            ApiResponse::Ok(Value::List(
                runtime
                    .views
                    .get_views(kind, window, tab)
                    .into_iter()
                    .map(|v| Value::Int(v.id.0 as i64))
                    .collect(),
            ))
        }
        "isAllowedIncognitoAccess" => ApiResponse::Ok(Value::Bool(
            permissions.state.manifest_incognito != Incognito::NotAllowed
                && permissions.state.incognito_choice == IncognitoPolicy::AllowedByUser,
        )),
        "isAllowedFileSchemeAccess" => ApiResponse::Ok(Value::Bool(
            permissions.state.file_access == FileAccess::Allowed,
        )),
        "getBackgroundPage" => ApiResponse::Ok(Value::Null),
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "extension",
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
    use crate::api::limits::Limits;
    use crate::api::registry::ApiRegistry;
    use crate::api::request::{ApiRequest, validate};
    use crate::api::runtime::PlatformInfo;
    use crate::id::ExtensionId;
    use crate::manifest::{Manifest, ManifestLimits};
    use crate::permissions::{Defaults, ExtensionPermissionState};

    fn ctx(json: &str) -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(json.as_bytes(), &ManifestLimits::default()).unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn default_ctx() -> ExtensionContext {
        ctx(r#"{"manifest_version":3,"name":"T","version":"1"}"#)
    }

    fn permission(ctx: &ExtensionContext) -> PermissionsApiState {
        PermissionsApiState::new(ExtensionPermissionState::new(
            ctx.id.clone(),
            &ctx.manifest,
            &Defaults::default(),
        ))
    }

    fn runtime(limits: Limits) -> RuntimeState {
        RuntimeState::new(PlatformInfo::current(), limits)
    }

    fn call(
        ctx: &ExtensionContext,
        runtime: &mut RuntimeState,
        permissions: &PermissionsApiState,
        member: &str,
        args: Vec<Value>,
    ) -> ApiResponse {
        let request = ApiRequest::call("extension", member, args);
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        dispatch_extension(ctx, runtime, permissions, &validated)
    }

    #[test]
    fn get_url_is_the_extension_url() {
        let ctx = default_ctx();
        let mut rt = runtime(Limits::default());
        let p = permission(&ctx);
        assert_eq!(
            call(
                &ctx,
                &mut rt,
                &p,
                "getURL",
                vec![Value::Str("a.html".into())]
            ),
            ApiResponse::Ok(Value::Str(
                "mercury-extension://abcdefghijklmnopabcdefghijklmnop/a.html".into()
            ))
        );
    }

    #[test]
    fn get_views_returns_open_view_ids() {
        let ctx = default_ctx();
        let mut rt = runtime(Limits::default());
        let p = permission(&ctx);
        let id = rt
            .views
            .open(
                ctx.id.clone(),
                ViewKind::Options,
                crate::api::views::ViewPlacement {
                    tab: Some(2),
                    window: Some(1),
                    incognito: false,
                },
                url::Url::parse("mercury-extension://abcdefghijklmnopabcdefghijklmnop/o.html")
                    .unwrap(),
                0,
            )
            .unwrap();
        let response = call(
            &ctx,
            &mut rt,
            &p,
            "getViews",
            vec![Value::Object(Default::default())],
        );
        assert_eq!(
            response,
            ApiResponse::Ok(Value::List(vec![Value::Int(id.0 as i64)]))
        );
        let typed = Value::Object(std::collections::BTreeMap::from([(
            "type".to_owned(),
            Value::Str("tab".into()),
        )]));
        let response = call(&ctx, &mut rt, &p, "getViews", vec![typed]);
        assert_eq!(
            response,
            ApiResponse::Ok(Value::List(vec![Value::Int(id.0 as i64)]))
        );
        let none = Value::Object(std::collections::BTreeMap::from([(
            "type".to_owned(),
            Value::Str("popup".into()),
        )]));
        let response = call(&ctx, &mut rt, &p, "getViews", vec![none]);
        assert_eq!(response, ApiResponse::Ok(Value::List(vec![])));
    }

    #[test]
    fn an_invalid_view_type_is_refused() {
        let ctx = default_ctx();
        let mut rt = runtime(Limits::default());
        let p = permission(&ctx);
        let bad = Value::Object(std::collections::BTreeMap::from([(
            "type".to_owned(),
            Value::Str("nope".into()),
        )]));
        assert!(call(&ctx, &mut rt, &p, "getViews", vec![bad]).is_error());
    }

    #[test]
    fn private_and_file_access_follow_the_permission_state() {
        let ctx = default_ctx();
        let mut rt = runtime(Limits::default());
        let mut p = permission(&ctx);
        assert_eq!(
            call(&ctx, &mut rt, &p, "isAllowedIncognitoAccess", vec![]),
            ApiResponse::Ok(Value::Bool(false))
        );
        assert_eq!(
            call(&ctx, &mut rt, &p, "isAllowedFileSchemeAccess", vec![]),
            ApiResponse::Ok(Value::Bool(false))
        );
        p.state.incognito_choice = IncognitoPolicy::AllowedByUser;
        p.state.file_access = FileAccess::Allowed;
        assert_eq!(
            call(&ctx, &mut rt, &p, "isAllowedIncognitoAccess", vec![]),
            ApiResponse::Ok(Value::Bool(true))
        );
        assert_eq!(
            call(&ctx, &mut rt, &p, "isAllowedFileSchemeAccess", vec![]),
            ApiResponse::Ok(Value::Bool(true))
        );
    }

    #[test]
    fn a_not_allowed_manifest_never_gets_private_access() {
        let ctx =
            ctx(r#"{"manifest_version":3,"name":"T","version":"1","incognito":"not_allowed"}"#);
        let mut rt = runtime(Limits::default());
        let mut p = permission(&ctx);
        p.state.incognito_choice = IncognitoPolicy::AllowedByUser;
        assert_eq!(
            call(&ctx, &mut rt, &p, "isAllowedIncognitoAccess", vec![]),
            ApiResponse::Ok(Value::Bool(false))
        );
    }

    #[test]
    fn get_background_page_is_null() {
        let ctx = default_ctx();
        let mut rt = runtime(Limits::default());
        let p = permission(&ctx);
        assert_eq!(
            call(&ctx, &mut rt, &p, "getBackgroundPage", vec![]),
            ApiResponse::Ok(Value::Null)
        );
    }
}
