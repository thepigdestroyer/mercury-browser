// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The schema model of the extension API surface: API arguments as data.
//!
//! Behaviour per Chrome's extension API reference (<https://developer.chrome.com/docs/extensions/reference/>)
//! and MDN's `browser.*` pages: positional arguments, optional arguments that shift left when an
//! earlier one is omitted, defaults, ranges, enums and object properties. No code was copied: the
//! shapes are documented behaviour.
//!
//! Unknown object properties are an error unless the schema says `additional` (Firefox's
//! normaliser rejects them; Chrome ignores some and rejects others, and each schema here says
//! which). A [`Value`] is JSON-shaped: the dispatcher converts `serde_json` values into it.

use std::collections::BTreeMap;

use serde_json::Value as Json;
use thiserror::Error;

/// Deepest [`Value`] accepted from an extension (Mercury's cap, the same as the manifest's).
pub const MAX_VALUE_DEPTH: usize = 64;

/// A runtime value of an API argument.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// A boolean.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A number.
    Double(f64),
    /// A string.
    Str(String),
    /// A list.
    List(Vec<Value>),
    /// An object. Keys keep their order (the normaliser moves optional arguments by position).
    Object(BTreeMap<String, Value>),
    /// Any other JSON (kept so `serde_json`-only shapes, like colours' arrays, still validate).
    Json(Json),
}

impl From<Json> for Value {
    fn from(json: Json) -> Value {
        Value::from_json(&json)
    }
}

impl Value {
    /// How deeply the value nests (a scalar is 1).
    pub fn depth(&self) -> usize {
        match self {
            Value::List(items) => 1 + items.iter().map(Value::depth).max().unwrap_or(0),
            Value::Object(map) => 1 + map.values().map(Value::depth).max().unwrap_or(0),
            Value::Json(json) => {
                fn json_depth(json: &Json) -> usize {
                    match json {
                        Json::Array(items) => 1 + items.iter().map(json_depth).max().unwrap_or(0),
                        Json::Object(map) => 1 + map.values().map(json_depth).max().unwrap_or(0),
                        _ => 1,
                    }
                }
                json_depth(json)
            }
            _ => 1,
        }
    }

    /// The `serde_json` form.
    pub fn to_json(&self) -> Json {
        match self {
            Value::Null => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Int(i) => Json::from(*i),
            Value::Double(d) => Json::from(*d),
            Value::Str(s) => Json::String(s.clone()),
            Value::List(items) => Json::Array(items.iter().map(Value::to_json).collect()),
            Value::Object(map) => {
                Json::Object(map.iter().map(|(k, v)| (k.clone(), v.to_json())).collect())
            }
            Value::Json(json) => json.clone(),
        }
    }

    /// Reads a `serde_json` value into a [`Value`].
    pub fn from_json_owned(json: Json) -> Value {
        Value::from_json(&json)
    }

    /// Reads a `serde_json` value into a [`Value`].
    pub fn from_json(json: &Json) -> Value {
        match json {
            Json::Null => Value::Null,
            Json::Bool(b) => Value::Bool(*b),
            Json::Number(n) => match n.as_i64() {
                Some(i) => Value::Int(i),
                None => match n.as_f64() {
                    Some(d) => Value::Double(d),
                    None => Value::Json(json.clone()),
                },
            },
            Json::String(s) => Value::Str(s.clone()),
            Json::Array(items) => Value::List(items.iter().map(Value::from_json).collect()),
            Json::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), Value::from_json(v)))
                    .collect(),
            ),
        }
    }

    /// The name of the type, for error messages (never the value).
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Int(_) => "integer",
            Value::Double(_) => "number",
            Value::Str(_) => "string",
            Value::List(_) => "array",
            Value::Object(_) => "object",
            Value::Json(json) => match json {
                Json::Null => "null",
                Json::Bool(_) => "boolean",
                Json::Number(_) => "number",
                Json::String(_) => "string",
                Json::Array(_) => "array",
                Json::Object(_) => "object",
            },
        }
    }
}

/// An inclusive-or-open numeric range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    /// Smallest allowed value, if any.
    pub min: Option<f64>,
    /// Largest allowed value, if any.
    pub max: Option<f64>,
}

impl Range {
    /// Contains `value`.
    pub fn contains(&self, value: f64) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }
}

/// The type of a value.
#[derive(Debug, Clone, PartialEq)]
pub enum ValueType {
    /// Any JSON value.
    Any,
    /// A boolean.
    Bool,
    /// An integer, optionally in a range.
    Int(Option<Range>),
    /// A number, optionally in a range.
    Double(Option<Range>),
    /// A string, with a length range and optionally a fixed set of values.
    Str {
        /// Shortest allowed length, in bytes.
        min: usize,
        /// Longest allowed length, if any.
        max: Option<usize>,
        /// The only allowed values, if given.
        enum_values: Option<Vec<String>>,
    },
    /// One of a fixed set of strings.
    Enum(Vec<String>),
    /// A list of values of one argument type.
    List(Box<Arg>),
    /// An object with named properties.
    Object(ObjectSchema),
    /// An array of values of one argument type.
    Array(Box<Arg>),
}

impl ValueType {
    /// A short description for error messages.
    pub fn describe(&self) -> String {
        match self {
            ValueType::Any => "any".to_owned(),
            ValueType::Bool => "boolean".to_owned(),
            ValueType::Int(_) => "integer".to_owned(),
            ValueType::Double(_) => "number".to_owned(),
            ValueType::Str { .. } => "string".to_owned(),
            ValueType::Enum(values) => format!("one of {}", values.join(", ")),
            ValueType::List(_) => "array".to_owned(),
            ValueType::Object(_) => "object".to_owned(),
            ValueType::Array(_) => "array".to_owned(),
        }
    }
}

/// One property of an object.
#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    /// The property name.
    pub name: &'static str,
    /// Its value.
    pub arg: Arg,
    /// Whether it may be absent.
    pub optional: bool,
}

/// An object schema. The property order is the order of the documented signature.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectSchema {
    /// The properties, in signature order.
    pub props: Vec<Prop>,
    /// The type of properties not named (unknown properties are an error when this is `None`).
    pub additional: Option<Box<Arg>>,
    /// Most properties allowed, if capped.
    pub max_props: Option<usize>,
}

impl ObjectSchema {
    /// Checks `object` against the schema and fills in defaults.
    pub fn normalise(
        &self,
        object: &mut BTreeMap<String, Value>,
        path: &str,
    ) -> Result<(), SchemaError> {
        if let Some(max) = self.max_props
            && object.len() > max
        {
            return Err(SchemaError::TooManyProperties {
                path: path.to_owned(),
                limit: max,
            });
        }
        let known: Vec<&str> = self.props.iter().map(|p| p.name).collect();
        for key in object.keys() {
            if !known.contains(&key.as_str()) && self.additional.is_none() {
                return Err(SchemaError::UnknownProperty {
                    path: format!("{path}.{key}"),
                });
            }
        }
        // Values first, then defaults: a default is not validated against a later property.
        for prop in &self.props {
            match object.get_mut(prop.name) {
                Some(value) => prop
                    .arg
                    .normalise(value, &format!("{path}.{}", prop.name))?,
                None if prop.optional => {}
                None => {
                    return Err(SchemaError::MissingArgument {
                        path: format!("{path}.{}", prop.name),
                    });
                }
            }
        }
        for prop in &self.props {
            if prop.optional
                && !object.contains_key(prop.name)
                && let Some(default) = &prop.arg.default
            {
                object.insert(prop.name.to_owned(), default.clone());
            }
        }
        Ok(())
    }
}

/// One positional argument of a function or event, or a nested value.
#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    /// The argument name.
    pub name: &'static str,
    /// Its type.
    pub ty: ValueType,
    /// Whether it may be omitted.
    pub optional: bool,
    /// The value used when it is omitted.
    pub default: Option<Value>,
    /// Most values when the argument repeats (a trailing variadic), if any.
    pub max_args: Option<usize>,
    /// Fewest values when the argument repeats, if any.
    pub min_args: Option<usize>,
}

impl Arg {
    /// A required argument.
    pub fn required(name: &'static str, ty: ValueType) -> Arg {
        Arg {
            name,
            ty,
            optional: false,
            default: None,
            max_args: None,
            min_args: None,
        }
    }

    /// An optional argument.
    pub fn optional(name: &'static str, ty: ValueType) -> Arg {
        Arg {
            name,
            ty,
            optional: true,
            default: None,
            max_args: None,
            min_args: None,
        }
    }

    /// The same argument with a default.
    pub fn with_default(mut self, default: Value) -> Arg {
        self.default = Some(default);
        self
    }

    /// Checks `value` and replaces `null` in an optional argument's place with its default.
    pub fn normalise(&self, value: &mut Value, path: &str) -> Result<(), SchemaError> {
        if matches!(value, Value::Null) {
            if self.optional {
                if let Some(default) = &self.default {
                    *value = default.clone();
                }
                return Ok(());
            }
            return Err(SchemaError::WrongType {
                path: path.to_owned(),
                expected: self.ty.describe(),
                found: "null",
            });
        }
        self.check(value, path)
    }

    /// Checks `value` without changing it.
    pub fn check(&self, value: &Value, path: &str) -> Result<(), SchemaError> {
        self.ty.check(value, path)
    }
}

impl ValueType {
    /// Normalises `value` in place: an object gets its defaults and is checked property by
    /// property; anything else is only checked. (Optionality belongs to [`Arg`], not here.)
    pub fn normalise(&self, value: &mut Value, path: &str) -> Result<(), SchemaError> {
        match value {
            Value::Object(object) => {
                if let ValueType::Object(schema) = self {
                    return schema.normalise(object, path);
                }
                self.check(&Value::Object(object.clone()), path)
            }
            other => self.check(other, path),
        }
    }

    /// Checks `value` against this type.
    pub fn check(&self, value: &Value, path: &str) -> Result<(), SchemaError> {
        let wrong = |found: &'static str| SchemaError::WrongType {
            path: path.to_owned(),
            expected: self.describe(),
            found,
        };
        match (self, value) {
            (ValueType::Any, _) => Ok(()),
            (ValueType::Bool, Value::Bool(_)) => Ok(()),
            (ValueType::Int(range), Value::Int(i)) => match range {
                Some(range) if !range.contains(*i as f64) => Err(SchemaError::OutOfRange {
                    path: path.to_owned(),
                }),
                Some(_) => Ok(()),
                None => Ok(()),
            },
            (ValueType::Double(range), _) => {
                let d = match value {
                    Value::Double(d) => *d,
                    Value::Int(i) => *i as f64,
                    _ => return Err(wrong(value.type_name())),
                };
                match range {
                    Some(range) if !range.contains(d) => Err(SchemaError::OutOfRange {
                        path: path.to_owned(),
                    }),
                    Some(_) => Ok(()),
                    None => Ok(()),
                }
            }
            (
                ValueType::Str {
                    min,
                    max,
                    enum_values,
                },
                Value::Str(s),
            ) => {
                if s.len() < *min || max.is_some_and(|max| s.len() > max) {
                    return Err(SchemaError::TooLong {
                        path: path.to_owned(),
                    });
                }
                if let Some(values) = enum_values
                    && !values.iter().any(|v| v == s)
                {
                    return Err(SchemaError::NotInEnum {
                        path: path.to_owned(),
                    });
                }
                Ok(())
            }
            (ValueType::Enum(values), Value::Str(s)) => {
                if values.iter().any(|v| v == s) {
                    Ok(())
                } else {
                    Err(SchemaError::NotInEnum {
                        path: path.to_owned(),
                    })
                }
            }
            (ValueType::List(item), Value::List(items))
            | (ValueType::Array(item), Value::List(items)) => {
                for (i, item_value) in items.iter().enumerate() {
                    item.check(item_value, &format!("{path}[{i}]"))?;
                }
                Ok(())
            }
            (ValueType::Object(schema), Value::Object(object)) => {
                let mut object = object.clone();
                schema.normalise(&mut object, path)
            }
            _ => Err(wrong(value.type_name())),
        }
    }
}

/// A Chrome platform version (`minimum_chrome_version`-style), used to gate members added later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct ApiVersion {
    /// The major number.
    pub major: u32,
    /// The minor number.
    pub minor: u32,
}

impl ApiVersion {
    /// The first version of everything.
    pub const ZERO: ApiVersion = ApiVersion { major: 0, minor: 0 };

    /// `major.minor`.
    pub const fn new(major: u32, minor: u32) -> ApiVersion {
        ApiVersion { major, minor }
    }
}

/// A function of a namespace.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionSchema {
    /// The namespace (`storage`).
    pub namespace: &'static str,
    /// The member (`local.set`).
    pub name: &'static str,
    /// The positional arguments, callback excluded.
    pub args: Vec<Arg>,
    /// Whether the JavaScript side takes a trailing callback.
    pub callback: bool,
    /// What it returns, if anything.
    pub returns: Option<Arg>,
    /// The browser version that added it, if not the first.
    pub min_version: Option<ApiVersion>,
}

/// An event of a namespace.
#[derive(Debug, Clone, PartialEq)]
pub struct EventSchema {
    /// The namespace.
    pub namespace: &'static str,
    /// The event (`onMessage`).
    pub name: &'static str,
    /// The listener's first argument, if any.
    pub arg: Option<Arg>,
    /// Further listener arguments.
    pub extra_args: Vec<Arg>,
    /// The filter type's name for events that can be filtered, if any.
    pub filters: Option<&'static str>,
    /// The browser version that added it, if not the first.
    pub min_version: Option<ApiVersion>,
}

/// A named type of a namespace.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeSchema {
    /// The type name (`QueryOptions`).
    pub name: &'static str,
    /// Its shape.
    pub value: ValueType,
}

/// How a property is reached from JavaScript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Readable.
    Read,
    /// Writable.
    Write,
    /// Both.
    ReadWrite,
}

/// A property (not a function) of a namespace.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertySchema {
    /// The property name (`lastError`).
    pub name: &'static str,
    /// Its type.
    pub value: ValueType,
    /// How it is reached.
    pub access: Access,
}

/// Why an argument was refused. The path names the argument, never its value.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SchemaError {
    /// A required argument is absent.
    #[error("missing argument {path}")]
    MissingArgument {
        /// Where, in the signature.
        path: String,
    },
    /// More arguments than the signature takes.
    #[error("too many arguments (at most {limit})")]
    TooManyArguments {
        /// The cap.
        limit: usize,
    },
    /// A value has the wrong type.
    #[error("{path}: expected {expected}, found {found}")]
    WrongType {
        /// Where, in the signature.
        path: String,
        /// The documented type.
        expected: String,
        /// The type received.
        found: &'static str,
    },
    /// A number outside its range.
    #[error("{path}: out of range")]
    OutOfRange {
        /// Where.
        path: String,
    },
    /// A string outside its enum.
    #[error("{path}: not one of the allowed values")]
    NotInEnum {
        /// Where.
        path: String,
    },
    /// An object property the schema does not know.
    #[error("{path}: unknown property")]
    UnknownProperty {
        /// Where.
        path: String,
    },
    /// More object properties than allowed.
    #[error("{path}: too many properties (at most {limit})")]
    TooManyProperties {
        /// Where.
        path: String,
        /// The cap.
        limit: usize,
    },
    /// A string or list longer than allowed.
    #[error("{path}: too long")]
    TooLong {
        /// Where.
        path: String,
    },
    /// A value nests deeper than allowed.
    #[error("{path}: deeper than {limit} levels")]
    TooDeep {
        /// Where.
        path: String,
        /// The cap.
        limit: usize,
    },
    /// Anything else.
    #[error("{path}: invalid")]
    Invalid {
        /// Where.
        path: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(props: Vec<Prop>) -> ValueType {
        ValueType::Object(ObjectSchema {
            props,
            additional: None,
            max_props: None,
        })
    }

    fn req(name: &'static str, ty: ValueType) -> Prop {
        Prop {
            name,
            arg: Arg::required(name, ty),
            optional: false,
        }
    }

    fn opt(name: &'static str, ty: ValueType) -> Prop {
        Prop {
            name,
            arg: Arg::optional(name, ty),
            optional: true,
        }
    }

    #[test]
    fn an_int_range_accepts_edges_and_refuses_outside() {
        let arg = Arg::required(
            "n",
            ValueType::Int(Some(Range {
                min: Some(1.0),
                max: Some(3.0),
            })),
        );
        assert!(arg.check(&Value::Int(1), "n").is_ok());
        assert!(arg.check(&Value::Int(3), "n").is_ok());
        assert!(matches!(
            arg.check(&Value::Int(0), "n"),
            Err(SchemaError::OutOfRange { .. })
        ));
        assert!(matches!(
            arg.check(&Value::Int(4), "n"),
            Err(SchemaError::OutOfRange { .. })
        ));
    }

    #[test]
    fn an_int_argument_refuses_a_double_and_a_string() {
        let arg = Arg::required("n", ValueType::Int(None));
        assert!(matches!(
            arg.check(&Value::Double(1.5), "n"),
            Err(SchemaError::WrongType {
                found: "number",
                ..
            })
        ));
        assert!(matches!(
            arg.check(&Value::Str("1".into()), "n"),
            Err(SchemaError::WrongType {
                found: "string",
                ..
            })
        ));
    }

    #[test]
    fn a_double_argument_accepts_an_int() {
        let arg = Arg::required("d", ValueType::Double(None));
        assert!(arg.check(&Value::Int(2), "d").is_ok());
        assert!(arg.check(&Value::Double(2.5), "d").is_ok());
    }

    #[test]
    fn a_string_length_range_is_enforced() {
        let arg = Arg::required(
            "s",
            ValueType::Str {
                min: 1,
                max: Some(3),
                enum_values: None,
            },
        );
        assert!(arg.check(&Value::Str("a".into()), "s").is_ok());
        assert!(arg.check(&Value::Str("abc".into()), "s").is_ok());
        assert!(matches!(
            arg.check(&Value::Str(String::new()), "s"),
            Err(SchemaError::TooLong { .. })
        ));
        assert!(matches!(
            arg.check(&Value::Str("abcd".into()), "s"),
            Err(SchemaError::TooLong { .. })
        ));
    }

    #[test]
    fn a_string_enum_is_enforced() {
        let arg = Arg::required(
            "e",
            ValueType::Str {
                min: 0,
                max: None,
                enum_values: Some(vec!["a".into(), "b".into()]),
            },
        );
        assert!(arg.check(&Value::Str("a".into()), "e").is_ok());
        assert!(matches!(
            arg.check(&Value::Str("c".into()), "e"),
            Err(SchemaError::NotInEnum { .. })
        ));
    }

    #[test]
    fn an_enum_accepts_only_its_values() {
        let arg = Arg::required("e", ValueType::Enum(vec!["x".into(), "y".into()]));
        assert!(arg.check(&Value::Str("y".into()), "e").is_ok());
        assert!(matches!(
            arg.check(&Value::Str("z".into()), "e"),
            Err(SchemaError::NotInEnum { .. })
        ));
        assert!(matches!(
            arg.check(&Value::Int(1), "e"),
            Err(SchemaError::WrongType { .. })
        ));
    }

    #[test]
    fn a_list_checks_every_item_and_names_the_index() {
        let arg = Arg::required(
            "l",
            ValueType::List(Box::new(Arg::required("item", ValueType::Int(None)))),
        );
        assert!(
            arg.check(&Value::List(vec![Value::Int(1), Value::Int(2)]), "l")
                .is_ok()
        );
        let err = arg
            .check(
                &Value::List(vec![Value::Int(1), Value::Str("x".into())]),
                "l",
            )
            .unwrap_err();
        assert_eq!(
            err,
            SchemaError::WrongType {
                path: "l[1]".into(),
                expected: "integer".into(),
                found: "string"
            }
        );
    }

    #[test]
    fn an_object_refuses_an_unknown_property() {
        let ty = obj(vec![req("a", ValueType::Int(None))]);
        let mut o = BTreeMap::new();
        o.insert("a".to_owned(), Value::Int(1));
        o.insert("b".to_owned(), Value::Int(2));
        assert!(matches!(
            ty.check(&Value::Object(o), "o"),
            Err(SchemaError::UnknownProperty { .. })
        ));
    }

    #[test]
    fn an_object_accepts_an_unknown_property_when_additional_is_given() {
        let ty = ValueType::Object(ObjectSchema {
            props: vec![req("a", ValueType::Int(None))],
            additional: Some(Box::new(Arg::required("x", ValueType::Any))),
            max_props: None,
        });
        let mut o = BTreeMap::new();
        o.insert("a".to_owned(), Value::Int(1));
        o.insert("b".to_owned(), Value::Str("s".into()));
        assert!(ty.check(&Value::Object(o), "o").is_ok());
    }

    #[test]
    fn max_props_is_enforced() {
        let ty = ValueType::Object(ObjectSchema {
            props: vec![req("a", ValueType::Int(None))],
            additional: Some(Box::new(Arg::required("x", ValueType::Any))),
            max_props: Some(2),
        });
        let mut o = BTreeMap::new();
        o.insert("a".to_owned(), Value::Int(1));
        o.insert("b".to_owned(), Value::Int(2));
        o.insert("c".to_owned(), Value::Int(3));
        assert!(matches!(
            ty.check(&Value::Object(o), "o"),
            Err(SchemaError::TooManyProperties { limit: 2, .. })
        ));
    }

    #[test]
    fn a_missing_required_property_is_named() {
        let ty = obj(vec![
            req("a", ValueType::Int(None)),
            opt("b", ValueType::Bool),
        ]);
        let o = BTreeMap::new();
        assert!(matches!(
            ty.normalise(&mut Value::Object(o), "o"),
            Err(SchemaError::MissingArgument { path }) if path == "o.a"
        ));
    }

    #[test]
    fn a_default_fills_an_absent_optional_property() {
        let ty = obj(vec![
            req("a", ValueType::Int(None)),
            Prop {
                name: "b",
                arg: Arg::optional("b", ValueType::Bool).with_default(Value::Bool(true)),
                optional: true,
            },
        ]);
        let mut o = BTreeMap::new();
        o.insert("a".to_owned(), Value::Int(1));
        let mut v = Value::Object(o);
        ty.normalise(&mut v, "o").unwrap();
        let Value::Object(o) = v else {
            panic!("still an object")
        };
        assert_eq!(o.get("b"), Some(&Value::Bool(true)));
    }

    #[test]
    fn a_null_in_an_optional_argument_gets_its_default() {
        let arg = Arg::optional("b", ValueType::Bool).with_default(Value::Bool(false));
        let mut v = Value::Null;
        arg.normalise(&mut v, "b").unwrap();
        assert_eq!(v, Value::Bool(false));
    }

    #[test]
    fn a_null_in_a_required_argument_is_a_wrong_type() {
        let arg = Arg::required("b", ValueType::Bool);
        let mut v = Value::Null;
        assert!(matches!(
            arg.normalise(&mut v, "b"),
            Err(SchemaError::WrongType { found: "null", .. })
        ));
    }

    #[test]
    fn a_nested_object_is_checked_recursively() {
        let ty = obj(vec![req(
            "outer",
            obj(vec![req(
                "inner",
                ValueType::Str {
                    min: 0,
                    max: Some(2),
                    enum_values: None,
                },
            )]),
        )]);
        let mut inner = BTreeMap::new();
        inner.insert("inner".to_owned(), Value::Str("abc".into()));
        let mut outer = BTreeMap::new();
        outer.insert("outer".to_owned(), Value::Object(inner));
        let err = ty.check(&Value::Object(outer), "o").unwrap_err();
        assert_eq!(
            err,
            SchemaError::TooLong {
                path: "o.outer.inner".into()
            }
        );
    }

    #[test]
    fn describe_names_each_type() {
        assert_eq!(ValueType::Bool.describe(), "boolean");
        assert_eq!(ValueType::Int(None).describe(), "integer");
        assert_eq!(
            ValueType::Enum(vec!["a".into(), "b".into()]).describe(),
            "one of a, b"
        );
        assert_eq!(ValueType::Any.describe(), "any");
    }

    #[test]
    fn a_value_round_trips_through_json() {
        let mut o = BTreeMap::new();
        o.insert(
            "k".to_owned(),
            Value::List(vec![Value::Int(1), Value::Bool(false)]),
        );
        let v = Value::Object(o);
        assert_eq!(Value::from_json(&v.to_json()), v);
        assert_eq!(Value::from_json(&Json::Null), Value::Null);
        assert_eq!(Value::from_json(&Json::from(2.5)), Value::Double(2.5));
    }

    #[test]
    fn an_empty_object_with_no_required_properties_is_valid() {
        let ty = obj(vec![opt("a", ValueType::Int(None))]);
        ty.normalise(&mut Value::Object(BTreeMap::new()), "o")
            .unwrap();
    }

    #[test]
    fn the_error_never_contains_the_value() {
        let arg = Arg::required(
            "s",
            ValueType::Str {
                min: 0,
                max: Some(2),
                enum_values: None,
            },
        );
        let err = arg.check(&Value::Str("SECRET".into()), "s").unwrap_err();
        assert!(!err.to_string().contains("SECRET"));
    }
}
