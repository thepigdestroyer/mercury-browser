// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Validation and normalisation of an incoming API request: the namespace and member are looked
//! up, the version and permission gates are applied, and the positional arguments are matched
//! against the member's schema (optional arguments shifted by a `null`, defaults filled).
//!
//! Behaviour per Chrome's argument validation (<https://developer.chrome.com/docs/extensions/develop/concepts/declare-permissions>
//! and each namespace's reference page): the callback is not an argument of the schema; a
//! `null` in an optional argument's place means "not given"; extra arguments are an error.

use crate::permissions::ApiPermission;

use super::registry::{ApiRegistry, ApiVersion, Member, RequiredPermissions};
use super::schema::{Arg, EventSchema, FunctionSchema, MAX_VALUE_DEPTH, SchemaError, Value};

/// The id the JavaScript side gave a callback, so the shell can call it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CallbackId(pub u64);

/// What an event request does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventOp {
    /// `addListener`.
    AddListener,
    /// `removeListener`.
    RemoveListener,
    /// `hasListener`.
    HasListener,
}

/// One request from an extension: a function call or an event operation.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiRequest {
    /// The namespace (`tabs`).
    pub namespace: String,
    /// The member (`query`, `onUpdated`).
    pub member: String,
    /// The positional arguments, the callback excluded.
    pub args: Vec<Value>,
    /// The callback, when the JavaScript side passed one.
    pub callback: Option<CallbackId>,
    /// Set for an event operation.
    pub event_op: Option<EventOp>,
}

impl ApiRequest {
    /// A function call.
    pub fn call(namespace: &str, member: &str, args: Vec<Value>) -> ApiRequest {
        ApiRequest {
            namespace: namespace.to_owned(),
            member: member.to_owned(),
            args,
            callback: None,
            event_op: None,
        }
    }

    /// An event operation.
    pub fn event(namespace: &str, member: &str, op: EventOp, callback: CallbackId) -> ApiRequest {
        ApiRequest {
            namespace: namespace.to_owned(),
            member: member.to_owned(),
            args: Vec::new(),
            callback: Some(callback),
            event_op: Some(op),
        }
    }
}

/// The kind of member a request resolved to.
#[derive(Debug, Clone, Copy)]
pub enum CallKind {
    /// A function.
    Function(&'static FunctionSchema),
    /// An event operation.
    Event(&'static EventSchema, EventOp),
}

/// A request that passed the gates and whose arguments are normalised.
#[derive(Debug, Clone)]
pub struct ValidatedCall {
    /// The namespace.
    pub namespace: &'static str,
    /// The member.
    pub member: &'static str,
    /// The member and, for events, the operation.
    pub kind: CallKind,
    /// The arguments, defaults filled.
    pub args: Vec<Value>,
    /// The callback, if any.
    pub callback: Option<CallbackId>,
}

impl ValidatedCall {
    /// The function, when this is a function call.
    pub fn function(&self) -> Option<&'static FunctionSchema> {
        match self.kind {
            CallKind::Function(f) => Some(f),
            CallKind::Event(..) => None,
        }
    }

    /// The event and operation, when this is an event call.
    pub fn event(&self) -> Option<(&'static EventSchema, EventOp)> {
        match self.kind {
            CallKind::Event(e, op) => Some((e, op)),
            CallKind::Function(_) => None,
        }
    }
}

/// Why a request was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    /// The namespace or member does not exist.
    #[error("{namespace}.{member} is not a member of the API")]
    UnknownMember {
        /// The namespace.
        namespace: String,
        /// The member.
        member: String,
    },
    /// The member exists but not in this browser version.
    #[error("{namespace}.{member} is not available in this version")]
    NotAllowed {
        /// The namespace.
        namespace: String,
        /// The member.
        member: String,
    },
    /// The extension does not hold the member's permission.
    #[error("the extension does not have the {permission} permission")]
    PermissionMissing {
        /// The permission.
        permission: ApiPermission,
    },
    /// An argument did not match the schema.
    #[error("{0}")]
    Schema(#[from] SchemaError),
    /// A handler's state refused the call.
    #[error("{message}")]
    BadRequest {
        /// What is wrong, without any value.
        message: &'static str,
    },
    /// No handler for the namespace is attached to the host.
    #[error("{namespace}.{member} is not available in this context")]
    NoHost {
        /// The namespace.
        namespace: String,
        /// The member.
        member: String,
    },
    /// The handler exists but this member is not implemented.
    #[error("{namespace}.{member} is not implemented")]
    Unsupported {
        /// The namespace.
        namespace: &'static str,
        /// The member.
        member: &'static str,
    },
    /// Nothing with that id exists.
    #[error("no such {what}")]
    NotFound {
        /// The kind of thing.
        what: &'static str,
    },
    /// The thing already exists.
    #[error("a {what} with that id already exists")]
    AlreadyExists {
        /// The kind of thing.
        what: &'static str,
    },
    /// A storage or ruleset quota would be exceeded.
    #[error("{area}: quota exceeded ({used} of {limit} bytes)")]
    QuotaExceeded {
        /// The area.
        area: &'static str,
        /// The quota.
        limit: u64,
        /// What is in use.
        used: u64,
    },
    /// Too many of something.
    #[error("too many {what} (at most {limit})")]
    TooMany {
        /// What.
        what: &'static str,
        /// The cap.
        limit: usize,
    },
    /// A value is larger than allowed.
    #[error("{what} is too large (at most {limit} bytes)")]
    TooLarge {
        /// What.
        what: &'static str,
        /// The cap in bytes.
        limit: usize,
    },
    /// The state does not allow the call (for example a popup that needs a tab).
    #[error("{message}")]
    InvalidState {
        /// What is wrong.
        message: &'static str,
    },
}

/// Validates `request` against the registry.
///
/// `granted` answers whether the extension holds a permission; a test or a caller with no
/// permission model can pass `|_| true`.
pub fn validate(
    registry: &ApiRegistry,
    request: &ApiRequest,
    version: &ApiVersion,
    granted: impl Fn(&ApiPermission) -> bool,
) -> Result<ValidatedCall, ApiError> {
    let member = registry
        .find(&request.namespace, &request.member)
        .ok_or_else(|| ApiError::UnknownMember {
            namespace: request.namespace.clone(),
            member: request.member.clone(),
        })?;
    if !registry.is_available(&request.namespace, &request.member, version) {
        return Err(ApiError::NotAllowed {
            namespace: request.namespace.clone(),
            member: request.member.clone(),
        });
    }
    match required_permissions_for(&member) {
        RequiredPermissions::None => {}
        gate if !gate.allows(&granted) => {
            let permission = gate
                .primary()
                .unwrap_or(ApiPermission::Unknown(String::new()));
            return Err(ApiError::PermissionMissing { permission });
        }
        _ => {}
    }
    for value in &request.args {
        if value.depth() > MAX_VALUE_DEPTH {
            return Err(SchemaError::TooDeep {
                path: member.name().to_owned(),
                limit: MAX_VALUE_DEPTH,
            }
            .into());
        }
    }
    match member {
        Member::Function(function) => {
            let args = normalise_args(&function.args, &request.args)?;
            Ok(ValidatedCall {
                namespace: function.namespace,
                member: function.name,
                kind: CallKind::Function(function),
                args,
                callback: request.callback,
            })
        }
        Member::Event(event) => {
            let op = request.event_op.ok_or(ApiError::BadRequest {
                message: "an event member needs an operation",
            })?;
            if request.callback.is_none() {
                return Err(ApiError::BadRequest {
                    message: "an event listener needs a callback",
                });
            }
            Ok(ValidatedCall {
                namespace: event.namespace,
                member: event.name,
                kind: CallKind::Event(event, op),
                args: Vec::new(),
                callback: request.callback,
            })
        }
        Member::Type(_) | Member::Property(_) => Err(ApiError::NotAllowed {
            namespace: request.namespace.clone(),
            member: request.member.clone(),
        }),
    }
}

fn required_permissions_for(member: &Member) -> RequiredPermissions {
    match member {
        Member::Function(f) => super::registry::required_permissions(f.namespace, f.name),
        Member::Event(e) => super::registry::required_permissions(e.namespace, e.name),
        Member::Type(_) | Member::Property(_) => RequiredPermissions::None,
    }
}

/// Matches positional arguments against `params`: a value in each position, a `null` accepted
/// where the parameter is optional, a default (or `null`) filled when an argument is missing.
pub fn normalise_args(params: &[Arg], args: &[Value]) -> Result<Vec<Value>, SchemaError> {
    if args.len() > params.len() {
        return Err(SchemaError::TooManyArguments {
            limit: params.len(),
        });
    }
    let mut out = Vec::with_capacity(params.len());
    for (i, param) in params.iter().enumerate() {
        match args.get(i) {
            Some(value) => {
                let mut value = value.clone();
                param.normalise(&mut value, param.name)?;
                out.push(value);
            }
            None => {
                if let Some(default) = &param.default {
                    out.push(default.clone());
                } else if param.optional {
                    out.push(Value::Null);
                } else {
                    return Err(SchemaError::MissingArgument {
                        path: param.name.to_owned(),
                    });
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::schema::Value;

    fn registry() -> ApiRegistry {
        ApiRegistry::new()
    }

    fn all(_: &ApiPermission) -> bool {
        true
    }

    fn none(_: &ApiPermission) -> bool {
        false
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
    fn an_unknown_namespace_is_refused() {
        let err = validate(
            &registry(),
            &ApiRequest::call("nope", "get", Vec::new()),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(err, ApiError::UnknownMember { .. }));
    }

    #[test]
    fn an_unknown_member_is_refused() {
        let err = validate(
            &registry(),
            &ApiRequest::call("tabs", "nope", Vec::new()),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(err, ApiError::UnknownMember { .. }));
    }

    #[test]
    fn a_member_of_a_later_version_is_not_allowed() {
        let err = validate(
            &registry(),
            &ApiRequest::call("runtime", "getContexts", Vec::new()),
            &ApiVersion::new(100, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(err, ApiError::NotAllowed { .. }));
    }

    #[test]
    fn a_missing_permission_is_refused() {
        let err = validate(
            &registry(),
            &ApiRequest::call("storage", "local.get", Vec::new()),
            &ApiVersion::new(200, 0),
            none,
        )
        .unwrap_err();
        assert!(matches!(err, ApiError::PermissionMissing { .. }));
    }

    #[test]
    fn a_held_permission_is_accepted() {
        let call = validate(
            &registry(),
            &ApiRequest::call("storage", "local.get", Vec::new()),
            &ApiVersion::new(200, 0),
            |p| p == &ApiPermission::Storage,
        )
        .unwrap();
        assert_eq!(call.namespace, "storage");
        assert_eq!(call.args, vec![Value::Null]);
    }

    #[test]
    fn tabs_query_takes_its_query_info_object() {
        let query = object(&[("active", Value::Bool(true))]);
        let call = validate(
            &registry(),
            &ApiRequest::call("tabs", "query", vec![query.clone()]),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap();
        assert_eq!(call.args, vec![query]);
    }

    #[test]
    fn a_null_in_an_optional_place_shifts_the_next_argument() {
        let info = object(&[("populate", Value::Bool(true))]);
        let call = validate(
            &registry(),
            &ApiRequest::call("windows", "get", vec![Value::Null, info.clone()]),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap();
        assert_eq!(call.args, vec![Value::Null, info]);
    }

    #[test]
    fn runtime_send_message_takes_null_then_the_message() {
        let call = validate(
            &registry(),
            &ApiRequest::call(
                "runtime",
                "sendMessage",
                vec![Value::Null, Value::Str("hi".into())],
            ),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap();
        assert_eq!(call.args[0], Value::Null);
        assert_eq!(call.args[1], Value::Str("hi".into()));
    }

    #[test]
    fn a_wrong_argument_type_is_refused() {
        let err = validate(
            &registry(),
            &ApiRequest::call("tabs", "get", vec![Value::Str("one".into())]),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(
            err,
            ApiError::Schema(SchemaError::WrongType { .. })
        ));
    }

    #[test]
    fn a_missing_required_argument_is_refused() {
        let err = validate(
            &registry(),
            &ApiRequest::call("tabs", "get", Vec::new()),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(
            err,
            ApiError::Schema(SchemaError::MissingArgument { .. })
        ));
    }

    #[test]
    fn too_many_arguments_are_refused() {
        let err = validate(
            &registry(),
            &ApiRequest::call(
                "runtime",
                "getURL",
                vec![Value::Str("a".into()), Value::Str("b".into())],
            ),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(
            err,
            ApiError::Schema(SchemaError::TooManyArguments { .. })
        ));
    }

    #[test]
    fn an_event_add_listener_needs_a_callback() {
        let err = validate(
            &registry(),
            &ApiRequest {
                namespace: "runtime".into(),
                member: "onMessage".into(),
                args: Vec::new(),
                callback: None,
                event_op: Some(EventOp::AddListener),
            },
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(err, ApiError::BadRequest { .. }));
    }

    #[test]
    fn an_event_add_listener_validates() {
        let call = validate(
            &registry(),
            &ApiRequest::event("runtime", "onMessage", EventOp::AddListener, CallbackId(7)),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap();
        assert_eq!(call.callback, Some(CallbackId(7)));
        assert!(matches!(call.event(), Some((_, EventOp::AddListener))));
    }

    #[test]
    fn an_event_without_an_operation_is_refused() {
        let err = validate(
            &registry(),
            &ApiRequest {
                namespace: "runtime".into(),
                member: "onMessage".into(),
                args: Vec::new(),
                callback: Some(CallbackId(1)),
                event_op: None,
            },
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(err, ApiError::BadRequest { .. }));
    }

    #[test]
    fn the_callback_is_not_counted_as_an_argument() {
        let call = validate(
            &registry(),
            &ApiRequest {
                namespace: "runtime".into(),
                member: "getURL".into(),
                args: vec![Value::Str("a.html".into())],
                callback: Some(CallbackId(3)),
                event_op: None,
            },
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap();
        assert_eq!(call.args.len(), 1);
        assert_eq!(call.callback, Some(CallbackId(3)));
    }

    #[test]
    fn a_default_is_filled_for_a_missing_optional_argument() {
        let params = vec![
            Arg::optional("a", crate::api::schema::ValueType::Int(None)),
            Arg::optional("b", crate::api::schema::ValueType::Bool).with_default(Value::Bool(true)),
        ];
        let out = normalise_args(&params, &[]).unwrap();
        assert_eq!(out, vec![Value::Null, Value::Bool(true)]);
    }

    #[test]
    fn a_too_deeply_nested_value_is_refused() {
        let mut value = Value::Null;
        for _ in 0..(MAX_VALUE_DEPTH + 1) {
            value = Value::List(vec![value]);
        }
        let err = validate(
            &registry(),
            &ApiRequest::call("runtime", "sendMessage", vec![Value::Null, value]),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(err, ApiError::Schema(SchemaError::TooDeep { .. })));
    }

    #[test]
    fn a_type_or_property_member_is_not_callable() {
        let err = validate(
            &registry(),
            &ApiRequest::call("tabs", "Tab", Vec::new()),
            &ApiVersion::new(200, 0),
            all,
        )
        .unwrap_err();
        assert!(matches!(err, ApiError::NotAllowed { .. }));
    }
}
