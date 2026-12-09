// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The dispatcher's shared pieces: the response type, the extension context every handler gets,
//! and the argument extractors that turn an already-validated [`ValidatedCall`] into typed values
//! without ever panicking.

use url::Url;

use crate::id::ExtensionId;
use crate::manifest::{Manifest, ManifestVersion};
use crate::permissions::ApiPermission;

use super::registry::ApiRegistry;
use super::request::{ApiError, ApiRequest, ValidatedCall, validate};
use super::schema::{ApiVersion, SchemaError, Value};

/// What a handler answered.
#[derive(Debug, Clone, PartialEq)]
pub enum ApiResponse {
    /// The return value (Chrome's callback's arguments as one value).
    Ok(Value),
    /// A refusal.
    Error(ApiError),
    /// `addListener`: whether the listener was added (`false` if it was already there).
    EventAdded(bool),
    /// `removeListener`: whether a listener was removed.
    EventRemoved(bool),
    /// `hasListener`.
    EventHas(bool),
}

impl ApiResponse {
    /// Whether this is an error.
    pub fn is_error(&self) -> bool {
        matches!(self, ApiResponse::Error(_))
    }
}

impl From<Result<Value, ApiError>> for ApiResponse {
    fn from(result: Result<Value, ApiError>) -> Self {
        match result {
            Ok(value) => ApiResponse::Ok(value),
            Err(error) => ApiResponse::Error(error),
        }
    }
}

/// How the extension was installed (Chrome's `InstallType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum InstallType {
    /// A normal install from a signed package.
    #[default]
    Normal,
    /// Loaded unpacked, in developer mode.
    Development,
    /// A `.crx` dropped on the browser.
    Sideloaded,
    /// Installed by policy.
    Admin,
}

impl InstallType {
    /// The name Chrome uses.
    pub fn name(self) -> &'static str {
        match self {
            InstallType::Normal => "normal",
            InstallType::Development => "development",
            InstallType::Sideloaded => "sideload",
            InstallType::Admin => "admin",
        }
    }
}

/// Everything a handler needs to know about the extension making the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionContext {
    /// The extension's id.
    pub id: ExtensionId,
    /// Chrome or Firefox flavour.
    pub kind: crate::id::ExtensionKind,
    /// MV2 or MV3.
    pub manifest_version: ManifestVersion,
    /// The manifest's version string.
    pub version: String,
    /// The parsed manifest.
    pub manifest: Manifest,
    /// `mercury-extension://<id>/`.
    pub base_url: Url,
    /// How it was installed.
    pub install_type: InstallType,
}

impl ExtensionContext {
    /// Builds the context of an installed extension.
    pub fn new(
        id: ExtensionId,
        manifest: Manifest,
        install_type: InstallType,
    ) -> Result<ExtensionContext, ApiError> {
        let base_url =
            Url::parse(&format!("mercury-extension://{}/", id.host_label())).map_err(|_| {
                ApiError::InvalidState {
                    message: "the extension id does not make a URL",
                }
            })?;
        Ok(ExtensionContext {
            kind: id.kind(),
            manifest_version: manifest.manifest_version,
            version: manifest.version.clone(),
            id,
            manifest,
            base_url,
            install_type,
        })
    }

    /// The URL of a package path: `mercury-extension://<id>/<path>`.
    ///
    /// A path that would leave the extension's origin (`//other.host/x`, an absolute URL) is
    /// refused. `..` stays inside the origin, as in Chrome's `getURL`.
    pub fn url_for(&self, path: &str) -> Result<Url, ApiError> {
        /// Longest path accepted (Mercury's cap, the manifest's).
        const MAX_PATH_LEN: usize = 2_048;
        if path.len() > MAX_PATH_LEN {
            return Err(ApiError::BadRequest {
                message: "the path is too long",
            });
        }
        let joined = self.base_url.join(path).map_err(|_| ApiError::BadRequest {
            message: "invalid path",
        })?;
        if joined.scheme() != self.base_url.scheme()
            || joined.host_str() != self.base_url.host_str()
        {
            return Err(ApiError::BadRequest {
                message: "the path leaves the extension",
            });
        }
        Ok(joined)
    }

    /// The action's popup page, if the manifest names one.
    pub fn popup_page(&self) -> Option<Url> {
        [
            &self.manifest.action,
            &self.manifest.browser_action,
            &self.manifest.page_action,
        ]
        .into_iter()
        .flatten()
        .find_map(|action| action.default_popup.as_deref())
        .and_then(|path| self.url_for(path).ok())
    }

    /// The options page, if the manifest names one.
    pub fn options_page(&self) -> Option<Url> {
        self.manifest
            .options
            .as_ref()
            .and_then(|options| self.url_for(&options.page).ok())
    }

    /// The side panel page, if the manifest names one.
    pub fn side_panel_page(&self) -> Option<Url> {
        self.manifest
            .side_panel
            .as_deref()
            .and_then(|path| self.url_for(path).ok())
    }

    /// Whether the manifest declares a required API permission.
    pub fn declares_permission(&self, permission: &ApiPermission) -> bool {
        self.manifest.permissions.contains(permission)
    }

    /// Whether the manifest declares or optionally asks for a permission.
    pub fn mentions_permission(&self, permission: &ApiPermission) -> bool {
        self.manifest.permissions.contains(permission)
            || self.manifest.optional_permissions.contains(permission)
    }
}

fn missing(path: &'static str) -> ApiError {
    ApiError::Schema(SchemaError::MissingArgument {
        path: path.to_owned(),
    })
}

fn wrong(path: &'static str, expected: &str, found: &'static str) -> ApiError {
    ApiError::Schema(SchemaError::WrongType {
        path: path.to_owned(),
        expected: expected.to_owned(),
        found,
    })
}

fn arg<'a>(args: &'a [Value], index: usize, path: &'static str) -> Result<&'a Value, ApiError> {
    args.get(index).ok_or_else(|| missing(path))
}

/// A required string argument.
pub fn get_str(args: &[Value], index: usize, path: &'static str) -> Result<String, ApiError> {
    match arg(args, index, path)? {
        Value::Str(s) => Ok(s.clone()),
        other => Err(wrong(path, "string", other.type_name())),
    }
}

/// An optional string argument (`null` when absent).
pub fn get_opt_str(
    args: &[Value],
    index: usize,
    path: &'static str,
) -> Result<Option<String>, ApiError> {
    match arg(args, index, path)? {
        Value::Null => Ok(None),
        Value::Str(s) => Ok(Some(s.clone())),
        other => Err(wrong(path, "string", other.type_name())),
    }
}

/// A required integer argument.
pub fn get_int(args: &[Value], index: usize, path: &'static str) -> Result<i64, ApiError> {
    match arg(args, index, path)? {
        Value::Int(i) => Ok(*i),
        other => Err(wrong(path, "integer", other.type_name())),
    }
}

/// An optional integer argument.
pub fn get_opt_int(
    args: &[Value],
    index: usize,
    path: &'static str,
) -> Result<Option<i64>, ApiError> {
    match arg(args, index, path)? {
        Value::Null => Ok(None),
        Value::Int(i) => Ok(Some(*i)),
        other => Err(wrong(path, "integer", other.type_name())),
    }
}

/// A required boolean argument.
pub fn get_bool(args: &[Value], index: usize, path: &'static str) -> Result<bool, ApiError> {
    match arg(args, index, path)? {
        Value::Bool(b) => Ok(*b),
        other => Err(wrong(path, "boolean", other.type_name())),
    }
}

/// An optional boolean argument.
pub fn get_opt_bool(
    args: &[Value],
    index: usize,
    path: &'static str,
) -> Result<Option<bool>, ApiError> {
    match arg(args, index, path)? {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(*b)),
        other => Err(wrong(path, "boolean", other.type_name())),
    }
}

/// A required object argument.
pub fn get_object(
    args: &[Value],
    index: usize,
    path: &'static str,
) -> Result<std::collections::BTreeMap<String, Value>, ApiError> {
    match arg(args, index, path)? {
        Value::Object(o) => Ok(o.clone()),
        other => Err(wrong(path, "object", other.type_name())),
    }
}

/// An optional object argument.
pub fn get_opt_object(
    args: &[Value],
    index: usize,
    path: &'static str,
) -> Result<Option<std::collections::BTreeMap<String, Value>>, ApiError> {
    match arg(args, index, path)? {
        Value::Null => Ok(None),
        Value::Object(o) => Ok(Some(o.clone())),
        other => Err(wrong(path, "object", other.type_name())),
    }
}

/// A required argument that is a string or a list of strings (Chrome's `string|string[]`).
pub fn get_string_list(
    args: &[Value],
    index: usize,
    path: &'static str,
) -> Result<Vec<String>, ApiError> {
    match arg(args, index, path)? {
        Value::Str(s) => Ok(vec![s.clone()]),
        Value::List(items) => items
            .iter()
            .map(|item| match item {
                Value::Str(s) => Ok(s.clone()),
                other => Err(wrong(path, "string", other.type_name())),
            })
            .collect(),
        other => Err(wrong(path, "string or array of strings", other.type_name())),
    }
}

/// The member of an object argument, or `None`.
pub fn field<'a>(
    object: &'a std::collections::BTreeMap<String, Value>,
    name: &str,
) -> Option<&'a Value> {
    object.get(name).filter(|v| !matches!(v, Value::Null))
}

/// A string field of an object argument.
pub fn field_str(
    object: &std::collections::BTreeMap<String, Value>,
    name: &str,
) -> Result<Option<String>, ApiError> {
    match field(object, name) {
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(wrong("field", "string", "another type")),
    }
}

/// An integer field of an object argument.
pub fn field_int(
    object: &std::collections::BTreeMap<String, Value>,
    name: &str,
) -> Result<Option<i64>, ApiError> {
    match field(object, name) {
        None => Ok(None),
        Some(Value::Int(i)) => Ok(Some(*i)),
        Some(_) => Err(wrong("field", "integer", "another type")),
    }
}

/// A boolean field of an object argument.
pub fn field_bool(
    object: &std::collections::BTreeMap<String, Value>,
    name: &str,
) -> Result<Option<bool>, ApiError> {
    match field(object, name) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(wrong("field", "boolean", "another type")),
    }
}

/// The state behind the API, as the shell provides it. Each namespace's accessor returns its
/// state when that namespace is available in this context (a popup has no `tabs` model of its
/// own, a worker has no popup), and `None` otherwise, which the dispatcher answers with
/// `ApiError::NoHost` (Chrome's "not available in this context").
pub trait ApiHost {
    /// The storage areas.
    fn storage(&mut self) -> Option<&mut super::storage::StorageAreaSet> {
        None
    }

    /// The runtime state.
    fn runtime(&mut self) -> Option<&mut super::runtime::RuntimeState> {
        None
    }

    /// The tabs.
    fn tabs(&mut self) -> Option<&mut super::tabs::TabModel> {
        None
    }

    /// The windows.
    fn windows(&mut self) -> Option<&mut super::windows::WindowModel> {
        None
    }

    /// The extension making the call.
    fn extension(&self) -> &ExtensionContext;

    /// The current time, in unix milliseconds.
    fn now(&self) -> i64 {
        0
    }

    /// The browser version whose API surface is offered.
    fn api_version(&self) -> ApiVersion {
        ApiVersion::new(u32::MAX, 0)
    }

    /// Whether the extension holds a permission (the manifest's required ones by default; the
    /// shell overrides this with the user's grants).
    fn has_permission(&self, permission: &ApiPermission) -> bool {
        self.extension().declares_permission(permission)
    }
}

fn no_host(call: &ValidatedCall) -> ApiResponse {
    ApiResponse::Error(ApiError::NoHost {
        namespace: call.namespace.to_owned(),
        member: call.member.to_owned(),
    })
}

/// Validates `request` and runs it against the host's state.
pub fn dispatch(
    host: &mut dyn ApiHost,
    registry: &ApiRegistry,
    request: &ApiRequest,
) -> ApiResponse {
    let ctx = host.extension().clone();
    let version = host.api_version();
    let validated = match validate(registry, request, &version, |p| host.has_permission(p)) {
        Ok(validated) => validated,
        Err(error) => return ApiResponse::Error(error),
    };
    let now = host.now();
    match validated.namespace {
        "storage" => match host.storage() {
            Some(state) => super::storage::dispatch_storage(state, &ctx, &validated),
            None => no_host(&validated),
        },
        "runtime" => match host.runtime() {
            Some(state) => super::runtime::dispatch_runtime(state, &ctx, now, &validated),
            None => no_host(&validated),
        },
        "tabs" => match host.tabs() {
            Some(state) => super::tabs::dispatch_tabs(state, &ctx, now, &validated),
            None => no_host(&validated),
        },
        "windows" => match host.windows() {
            Some(state) => super::windows::dispatch_windows(state, &ctx, &validated),
            None => no_host(&validated),
        },
        _ => no_host(&validated),
    }
}

/// Checks that a call is the function it should be, for handlers that match on the member.
pub fn expect_function(call: &ValidatedCall) -> Result<(), ApiError> {
    if call.function().is_some() {
        Ok(())
    } else {
        Err(ApiError::BadRequest {
            message: "expected a function call",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::ManifestLimits;

    fn manifest(json: &str) -> Manifest {
        Manifest::parse(json.as_bytes(), &ManifestLimits::default()).unwrap()
    }

    fn context() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        ExtensionContext::new(
            id,
            manifest(r#"{"manifest_version":3,"name":"T","version":"1.0"}"#),
            InstallType::Normal,
        )
        .unwrap()
    }

    #[test]
    fn the_base_url_is_the_extension_origin() {
        assert_eq!(
            context().base_url.as_str(),
            "mercury-extension://abcdefghijklmnopabcdefghijklmnop/"
        );
    }

    #[test]
    fn url_for_joins_relative_and_leading_slash_paths() {
        let ctx = context();
        assert_eq!(
            ctx.url_for("a.html").unwrap().as_str(),
            "mercury-extension://abcdefghijklmnopabcdefghijklmnop/a.html"
        );
        assert_eq!(
            ctx.url_for("/a.html").unwrap().as_str(),
            "mercury-extension://abcdefghijklmnopabcdefghijklmnop/a.html"
        );
        assert_eq!(
            ctx.url_for("sub/a.html").unwrap().as_str(),
            "mercury-extension://abcdefghijklmnopabcdefghijklmnop/sub/a.html"
        );
        assert_eq!(
            ctx.url_for("").unwrap().as_str(),
            "mercury-extension://abcdefghijklmnopabcdefghijklmnop/"
        );
    }

    #[test]
    fn url_for_refuses_another_origin() {
        let ctx = context();
        assert!(ctx.url_for("//evil.example/x").is_err());
        assert!(ctx.url_for("https://evil.example/x").is_err());
        assert!(ctx.url_for("file:///etc/passwd").is_err());
    }

    #[test]
    fn url_for_stays_inside_for_dot_segments() {
        let ctx = context();
        assert_eq!(
            ctx.url_for("../a.html").unwrap().as_str(),
            "mercury-extension://abcdefghijklmnopabcdefghijklmnop/a.html"
        );
    }

    #[test]
    fn the_manifest_pages_are_found() {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let ctx = ExtensionContext::new(
            id,
            manifest(r#"{"manifest_version":3,"name":"T","version":"1.0","action":{"default_popup":"pop.html"},"options_ui":{"page":"opt.html"},"side_panel":{"default_path":"side.html"}}"#),
            InstallType::Development,
        )
        .unwrap();
        assert!(ctx.popup_page().is_some());
        assert!(ctx.options_page().is_some());
        assert!(ctx.side_panel_page().is_some());
    }

    #[test]
    fn a_manifest_without_pages_returns_none() {
        let ctx = context();
        assert!(ctx.popup_page().is_none());
        assert!(ctx.options_page().is_none());
        assert!(ctx.side_panel_page().is_none());
    }

    #[test]
    fn the_extractors_return_the_argument_or_a_typed_error() {
        let args = vec![
            Value::Str("s".into()),
            Value::Int(3),
            Value::Null,
            Value::Bool(true),
        ];
        assert_eq!(get_str(&args, 0, "a").unwrap(), "s");
        assert_eq!(get_int(&args, 1, "b").unwrap(), 3);
        assert_eq!(get_opt_int(&args, 2, "c").unwrap(), None);
        assert!(get_bool(&args, 3, "d").unwrap());
        assert!(get_int(&args, 0, "b").is_err());
        assert!(get_str(&args, 9, "z").is_err());
        assert!(get_opt_str(&args, 2, "c").unwrap().is_none());
    }

    #[test]
    fn get_string_list_accepts_one_string_or_many() {
        let one = vec![Value::Str("a".into())];
        assert_eq!(get_string_list(&one, 0, "x").unwrap(), vec!["a"]);
        let many = vec![Value::List(vec![
            Value::Str("a".into()),
            Value::Str("b".into()),
        ])];
        assert_eq!(get_string_list(&many, 0, "x").unwrap(), vec!["a", "b"]);
        let bad = vec![Value::List(vec![Value::Int(1)])];
        assert!(get_string_list(&bad, 0, "x").is_err());
    }

    #[test]
    fn the_object_field_helpers_skip_null() {
        let object = std::collections::BTreeMap::from([
            ("s".to_owned(), Value::Str("x".into())),
            ("n".to_owned(), Value::Null),
        ]);
        assert_eq!(field_str(&object, "s").unwrap(), Some("x".to_owned()));
        assert_eq!(field_str(&object, "n").unwrap(), None);
        assert_eq!(field_str(&object, "missing").unwrap(), None);
        assert!(field_int(&object, "s").is_err());
    }

    #[test]
    fn dispatch_routes_to_the_namespace_state() {
        struct Host {
            tabs: crate::api::tabs::TabModel,
            ctx: ExtensionContext,
        }
        impl ApiHost for Host {
            fn tabs(&mut self) -> Option<&mut crate::api::tabs::TabModel> {
                Some(&mut self.tabs)
            }
            fn extension(&self) -> &ExtensionContext {
                &self.ctx
            }
        }
        let mut tabs = crate::api::tabs::TabModel::new(crate::api::limits::Limits::default());
        tabs.add_window(1);
        let mut host = Host {
            tabs,
            ctx: context(),
        };
        let request = ApiRequest::call(
            "tabs",
            "create",
            vec![Value::Object(std::collections::BTreeMap::new())],
        );
        let response = dispatch(&mut host, &ApiRegistry::new(), &request);
        assert!(!response.is_error());
        assert_eq!(host.tabs.tabs.len(), 1);
    }

    #[test]
    fn dispatch_refuses_a_namespace_without_a_handler() {
        struct Host {
            ctx: ExtensionContext,
        }
        impl ApiHost for Host {
            fn extension(&self) -> &ExtensionContext {
                &self.ctx
            }
        }
        let mut host = Host { ctx: context() };
        let request = ApiRequest::call("i18n", "getUILanguage", Vec::new());
        let response = dispatch(&mut host, &ApiRegistry::new(), &request);
        assert!(matches!(
            response,
            ApiResponse::Error(ApiError::NoHost { .. })
        ));
    }

    #[test]
    fn dispatch_refuses_a_missing_permission() {
        struct Host {
            storage: crate::api::storage::StorageAreaSet,
            ctx: ExtensionContext,
        }
        impl ApiHost for Host {
            fn storage(&mut self) -> Option<&mut crate::api::storage::StorageAreaSet> {
                Some(&mut self.storage)
            }
            fn extension(&self) -> &ExtensionContext {
                &self.ctx
            }
        }
        // The manifest of `context()` has no storage permission.
        let mut host = Host {
            storage: crate::api::storage::StorageAreaSet::new(crate::api::limits::Limits::default()),
            ctx: context(),
        };
        let response = dispatch(
            &mut host,
            &ApiRegistry::new(),
            &ApiRequest::call("storage", "local.get", Vec::new()),
        );
        assert!(matches!(
            response,
            ApiResponse::Error(ApiError::PermissionMissing { .. })
        ));
    }

    #[test]
    fn install_type_names_are_chromes() {
        assert_eq!(InstallType::Normal.name(), "normal");
        assert_eq!(InstallType::Development.name(), "development");
        assert_eq!(InstallType::Sideloaded.name(), "sideload");
        assert_eq!(InstallType::Admin.name(), "admin");
    }
}
