// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.i18n` (EE25): `_locales/<locale>/messages.json`, the locale fallback, `$1`/`$name$`
//! substitution and `__MSG_name__` in manifest strings.
//!
//! Behaviour per Chrome's `chrome.i18n` reference (<https://developer.chrome.com/docs/extensions/reference/api/i18n>)
//! and its internationalisation guide: `$$` is a literal dollar, `$1` a substitution, `$name$` a
//! placeholder whose content is itself substituted, and a missing message is the empty string.
//! Chrome's locale matching is exact, then language, then the default locale.

use std::collections::BTreeMap;

use thiserror::Error;

use super::dispatch::{ApiResponse, ExtensionContext, get_str};
use super::limits::Limits;
use super::request::{ApiError, ValidatedCall};
use super::schema::Value;

/// Longest message accepted (Mercury's cap).
pub const MAX_MESSAGE_BYTES: usize = 8_192;

/// Longest placeholder name accepted (Mercury's cap).
pub const MAX_PLACEHOLDER_NAME: usize = 64;

/// Why a messages file was refused. It never contains the file's text.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum I18nError {
    /// Not a JSON object.
    #[error("the messages file is not a JSON object")]
    NotJson,
    /// More messages than the cap.
    #[error("more than {limit} messages")]
    TooManyMessages {
        /// The cap.
        limit: usize,
    },
    /// A message is too long.
    #[error("a message is longer than {limit} bytes")]
    MessageTooLong {
        /// The cap.
        limit: usize,
    },
    /// A message has no `message` string.
    #[error("a message entry has no message string")]
    InvalidMessage,
    /// A placeholder is malformed.
    #[error("a placeholder is malformed")]
    InvalidPlaceholder,
    /// More locales than the cap.
    #[error("more than {limit} locales")]
    TooManyLocales {
        /// The cap.
        limit: usize,
    },
    /// A locale name is malformed.
    #[error("a locale name is malformed")]
    InvalidLocale,
}

/// One placeholder of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placeholder {
    /// Its content (`$1`, text, ...).
    pub content: String,
    /// The example Chrome shows in documentation.
    pub example: Option<String>,
}

/// One message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The text.
    pub message: String,
    /// The translator's description.
    pub description: Option<String>,
    /// Named placeholders.
    pub placeholders: BTreeMap<String, Placeholder>,
}

/// The messages of one locale.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocaleCatalog {
    /// By message name.
    pub messages: BTreeMap<String, Message>,
}

/// Parses one `messages.json`, capping it.
pub fn parse_messages(bytes: &[u8], limits: &Limits) -> Result<LocaleCatalog, I18nError> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| I18nError::NotJson)?;
    let serde_json::Value::Object(root) = value else {
        return Err(I18nError::NotJson);
    };
    if root.len() > limits.max_messages_per_locale {
        return Err(I18nError::TooManyMessages {
            limit: limits.max_messages_per_locale,
        });
    }
    let mut messages = BTreeMap::new();
    for (name, entry) in root {
        if name.is_empty() || name.len() > MAX_PLACEHOLDER_NAME {
            return Err(I18nError::InvalidMessage);
        }
        let serde_json::Value::Object(entry) = entry else {
            return Err(I18nError::InvalidMessage);
        };
        let message = match entry.get("message") {
            Some(serde_json::Value::String(s)) => s.clone(),
            _ => return Err(I18nError::InvalidMessage),
        };
        if message.len() > MAX_MESSAGE_BYTES {
            return Err(I18nError::MessageTooLong {
                limit: MAX_MESSAGE_BYTES,
            });
        }
        let description = match entry.get("description") {
            Some(serde_json::Value::String(s)) => Some(s.clone()),
            _ => None,
        };
        let mut placeholders = BTreeMap::new();
        if let Some(serde_json::Value::Object(list)) = entry.get("placeholders") {
            if list.len() > 100 {
                return Err(I18nError::InvalidPlaceholder);
            }
            for (pname, pentry) in list {
                if pname.is_empty() || pname.len() > MAX_PLACEHOLDER_NAME {
                    return Err(I18nError::InvalidPlaceholder);
                }
                let serde_json::Value::Object(pentry) = pentry else {
                    return Err(I18nError::InvalidPlaceholder);
                };
                let content = match pentry.get("content") {
                    Some(serde_json::Value::String(s)) if s.len() <= MAX_MESSAGE_BYTES => s.clone(),
                    _ => return Err(I18nError::InvalidPlaceholder),
                };
                let example = match pentry.get("example") {
                    Some(serde_json::Value::String(s)) => Some(s.clone()),
                    _ => None,
                };
                placeholders.insert(pname.clone(), Placeholder { content, example });
            }
        }
        messages.insert(
            name,
            Message {
                message,
                description,
                placeholders,
            },
        );
    }
    Ok(LocaleCatalog { messages })
}

/// Every locale of one extension, and the browser's language choice.
#[derive(Debug, Clone)]
pub struct I18nCatalog {
    /// By locale name as written (`en_US`).
    pub locales: BTreeMap<String, LocaleCatalog>,
    /// The manifest's `default_locale`.
    pub default_locale: String,
    /// The browser's UI language (`en-US`).
    pub ui_language: String,
    /// `navigator.languages`-style list.
    pub accept_languages: Vec<String>,
    /// The caps.
    pub limits: Limits,
}

impl I18nCatalog {
    /// An empty catalog.
    pub fn new(default_locale: &str, ui_language: &str, limits: Limits) -> I18nCatalog {
        I18nCatalog {
            locales: BTreeMap::new(),
            default_locale: default_locale.to_owned(),
            ui_language: ui_language.to_owned(),
            accept_languages: Vec::new(),
            limits,
        }
    }

    /// Adds a locale's messages, capping the number of locales.
    pub fn add_locale(&mut self, locale: &str, bytes: &[u8]) -> Result<(), I18nError> {
        if locale.is_empty()
            || locale.len() > 64
            || !locale
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(I18nError::InvalidLocale);
        }
        if !self.locales.contains_key(locale) && self.locales.len() >= self.limits.max_locales {
            return Err(I18nError::TooManyLocales {
                limit: self.limits.max_locales,
            });
        }
        let catalog = parse_messages(bytes, &self.limits)?;
        self.locales.insert(locale.to_owned(), catalog);
        Ok(())
    }

    /// The locale used for `ui_language`: exact, then language, then the default.
    pub fn select_locale(&self, ui_language: &str) -> Option<&str> {
        let wanted = ui_language.replace('-', "_").to_ascii_lowercase();
        if let Some((name, _)) = self
            .locales
            .iter()
            .find(|(name, _)| name.replace('-', "_").to_ascii_lowercase() == wanted)
        {
            return Some(name);
        }
        let language = wanted.split('_').next().unwrap_or(&wanted);
        if let Some((name, _)) = self.locales.iter().find(|(name, _)| {
            name.replace('-', "_")
                .to_ascii_lowercase()
                .split('_')
                .next()
                == Some(language)
        }) {
            return Some(name);
        }
        self.locales
            .get_key_value(&self.default_locale)
            .map(|(name, _)| name.as_str())
            .or_else(|| self.locales.keys().next().map(String::as_str))
    }

    fn selected(&self) -> Option<&LocaleCatalog> {
        self.select_locale(&self.ui_language)
            .and_then(|name| self.locales.get(name))
            .or_else(|| self.locales.get(&self.default_locale))
    }

    /// `getMessage`: the message with substitutions, or the empty string.
    pub fn get_message(&self, name: &str, substitutions: &[String]) -> String {
        let Some(catalog) = self.selected() else {
            return String::new();
        };
        let message = catalog.messages.get(name).or_else(|| {
            self.locales
                .get(&self.default_locale)
                .and_then(|c| c.messages.get(name))
        });
        let Some(message) = message else {
            return String::new();
        };
        substitute(&message.message, &message.placeholders, substitutions)
    }

    /// Resolves a manifest string: `__MSG_name__` (whole value, name case-insensitive) becomes
    /// the message; any other string is returned unchanged.
    pub fn resolve_manifest_string(&self, text: &str) -> String {
        let trimmed = text.trim();
        if let Some(inner) = trimmed
            .strip_prefix("__MSG_")
            .and_then(|s| s.strip_suffix("__"))
            && !inner.is_empty()
            && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return self.get_message(inner, &[]);
        }
        text.to_owned()
    }

    /// `getUILanguage`.
    pub fn get_ui_language(&self) -> &str {
        &self.ui_language
    }

    /// `getAcceptLanguages`.
    pub fn get_accept_languages(&self) -> &[String] {
        &self.accept_languages
    }
}

/// The `$` substitution of Chrome's i18n messages.
fn substitute(
    message: &str,
    placeholders: &BTreeMap<String, Placeholder>,
    substitutions: &[String],
) -> String {
    // Pass 1: named placeholders ($name$), leaving $$ alone.
    let mut expanded = String::with_capacity(message.len());
    let chars: Vec<char> = message.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != '$' {
            expanded.push(c);
            i += 1;
            continue;
        }
        if chars.get(i + 1) == Some(&'$') {
            expanded.push('$');
            expanded.push('$');
            i += 2;
            continue;
        }
        // $name$: the text up to the next $.
        let rest: String = chars[i + 1..].iter().collect();
        if let Some(end) = rest.find('$') {
            let name = &rest[..end];
            if !name.is_empty()
                && !name.chars().all(|c| c.is_ascii_digit())
                && let Some(placeholder) = placeholders.get(name)
            {
                expanded.push_str(&placeholder.content);
                i += 1 + name.chars().count() + 1;
                continue;
            }
        }
        expanded.push('$');
        i += 1;
    }
    // Pass 2: $$ and $N.
    let mut out = String::with_capacity(expanded.len());
    let chars: Vec<char> = expanded.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '$' && chars.get(i + 1) == Some(&'$') {
            out.push('$');
            i += 2;
        } else if c == '$'
            && let Some(d) = chars.get(i + 1).and_then(|c| c.to_digit(10))
        {
            let index = d as usize;
            if index >= 1
                && let Some(sub) = substitutions.get(index - 1)
            {
                out.push_str(sub);
            }
            i += 2;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Handles one validated `i18n` call.
pub fn dispatch_i18n(
    state: &mut I18nCatalog,
    _ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_i18n_inner(state, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_i18n_inner(
    state: &mut I18nCatalog,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    let response = match call.member {
        "getMessage" => {
            let name = get_str(&call.args, 0, "messageName")?;
            let substitutions: Vec<String> = match call.args.get(1) {
                Some(Value::Str(s)) => vec![s.clone()],
                Some(Value::List(items)) => items
                    .iter()
                    .map(|v| match v {
                        Value::Str(s) => Ok(s.clone()),
                        _ => Err(ApiError::BadRequest {
                            message: "substitutions must be strings",
                        }),
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                _ => Vec::new(),
            };
            ApiResponse::Ok(Value::Str(state.get_message(&name, &substitutions)))
        }
        "getUILanguage" => ApiResponse::Ok(Value::Str(state.get_ui_language().to_owned())),
        "getAcceptLanguages" => ApiResponse::Ok(Value::List(
            state
                .get_accept_languages()
                .iter()
                .map(|l| Value::Str(l.clone()))
                .collect(),
        )),
        "detectLanguage" => ApiResponse::Ok(Value::Str("und".to_owned())),
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "i18n",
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
    use crate::id::ExtensionId;
    use crate::manifest::{Manifest, ManifestLimits};

    const EN: &[u8] = br#"{
        "hello": {"message": "Hello, $1!"},
        "named": {"message": "Bye $who$", "placeholders": {"who": {"content": "$1"}}},
        "dollars": {"message": "Cost: $$5"},
        "missing": {"message": "No substitution: $2"}
    }"#;

    const FR: &[u8] = br#"{"hello": {"message": "Bonjour, $1!"}}"#;

    fn catalog() -> I18nCatalog {
        let mut c = I18nCatalog::new("en", "fr", Limits::default());
        c.add_locale("en", EN).unwrap();
        c.add_locale("fr", FR).unwrap();
        c
    }

    fn ctx() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            br#"{"manifest_version":3,"name":"__MSG_hello__","version":"1"}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    #[test]
    fn a_simple_substitution() {
        let c = catalog();
        assert_eq!(c.get_message("hello", &["Ana".into()]), "Bonjour, Ana!");
    }

    #[test]
    fn a_named_placeholder_expands_to_its_substitution() {
        let c = catalog();
        assert_eq!(c.get_message("named", &["Bo".into()]), "Bye Bo");
    }

    #[test]
    fn a_double_dollar_is_a_literal_dollar() {
        let c = catalog();
        assert_eq!(c.get_message("dollars", &[]), "Cost: $5");
    }

    #[test]
    fn a_missing_substitution_is_dropped() {
        let c = catalog();
        assert_eq!(c.get_message("missing", &[]), "No substitution: ");
    }

    #[test]
    fn an_unknown_message_is_empty() {
        let c = catalog();
        assert_eq!(c.get_message("nope", &[]), "");
    }

    #[test]
    fn the_locale_falls_back_exact_then_language_then_default() {
        let c = catalog();
        assert_eq!(c.select_locale("fr"), Some("fr"));
        assert_eq!(c.select_locale("fr-CA"), Some("fr"));
        assert_eq!(c.select_locale("en-US"), Some("en"));
        assert_eq!(c.select_locale("de-DE"), Some("en"));
        let empty = I18nCatalog::new("en", "de", Limits::default());
        assert_eq!(empty.select_locale("de"), None);
    }

    #[test]
    fn a_regional_locale_matches_its_base_language() {
        let mut c = I18nCatalog::new("en", "pt-BR", Limits::default());
        c.add_locale("pt_PT", br#"{"m": {"message": "pt"}}"#)
            .unwrap();
        assert_eq!(c.select_locale("pt-BR"), Some("pt_PT"));
    }

    #[test]
    fn a_message_missing_from_the_ui_locale_falls_back_to_the_default() {
        let c = catalog();
        // "named" is only in en, and the UI language is fr.
        assert_eq!(c.get_message("named", &["Bo".into()]), "Bye Bo");
    }

    #[test]
    fn the_manifest_placeholder_is_resolved() {
        let c = catalog();
        assert_eq!(c.resolve_manifest_string("__MSG_dollars__"), "Cost: $5");
        assert_eq!(c.resolve_manifest_string("__MSG_nope__"), "");
        assert_eq!(c.resolve_manifest_string("plain"), "plain");
        assert_eq!(
            c.resolve_manifest_string("__MSG_hello__!"),
            "__MSG_hello__!"
        );
    }

    #[test]
    fn a_malformed_messages_file_is_refused() {
        assert_eq!(
            parse_messages(b"not json", &Limits::default()),
            Err(I18nError::NotJson)
        );
        assert_eq!(
            parse_messages(b"[]", &Limits::default()),
            Err(I18nError::NotJson)
        );
        assert_eq!(
            parse_messages(br#"{"a": "x"}"#, &Limits::default()),
            Err(I18nError::InvalidMessage)
        );
        assert_eq!(
            parse_messages(br#"{"a": {"message": 1}}"#, &Limits::default()),
            Err(I18nError::InvalidMessage)
        );
        assert_eq!(
            parse_messages(
                br#"{"a": {"message": "x", "placeholders": {"p": {"content": 1}}}}"#,
                &Limits::default()
            ),
            Err(I18nError::InvalidPlaceholder)
        );
    }

    #[test]
    fn the_caps_are_enforced() {
        let limits = Limits {
            max_messages_per_locale: 1,
            ..Limits::default()
        };
        assert!(matches!(
            parse_messages(
                br#"{"a": {"message": "x"}, "b": {"message": "y"}}"#,
                &limits
            ),
            Err(I18nError::TooManyMessages { .. })
        ));
        let mut c = I18nCatalog::new("en", "en", Limits::default());
        c.limits.max_locales = 1;
        c.add_locale("en", br#"{}"#).unwrap();
        assert!(matches!(
            c.add_locale("fr", br#"{}"#),
            Err(I18nError::TooManyLocales { .. })
        ));
        assert!(matches!(
            c.add_locale("bad locale!", br#"{}"#),
            Err(I18nError::InvalidLocale)
        ));
    }

    #[test]
    fn the_handlers_reach_the_catalog() {
        let mut c = catalog();
        let call = |c: &mut I18nCatalog, member: &str, args: Vec<Value>| {
            let request = ApiRequest::call("i18n", member, args);
            let validated =
                validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
            dispatch_i18n(c, &ctx(), &validated)
        };
        assert_eq!(
            call(
                &mut c,
                "getMessage",
                vec![Value::Str("hello".into()), Value::Str("Ana".into())]
            ),
            ApiResponse::Ok(Value::Str("Bonjour, Ana!".into()))
        );
        assert_eq!(
            call(&mut c, "getUILanguage", vec![]),
            ApiResponse::Ok(Value::Str("fr".into()))
        );
        assert_eq!(
            call(&mut c, "detectLanguage", vec![Value::Str("x".into())]),
            ApiResponse::Ok(Value::Str("und".into()))
        );
        assert!(!call(&mut c, "getAcceptLanguages", vec![]).is_error());
    }
}
