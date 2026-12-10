// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The rule files: their JSON shape (Brave's `clean-urls.json` and `debounce.json`, extended
//! compatibly for Mercury's own two files), the sources compiled into the crate, and the errors a
//! bad file gives.

use regex::Regex;
use serde::Deserialize;

use crate::debounce::{Action, DebounceRule};
use crate::params::{ParamRule, ParamSpec};
use crate::pattern::Scope;

/// The four files of rule text a [`Cleaner`](crate::Cleaner) is built from.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    /// Bounce-tracking and AMP wrappers (Brave's `debounce.json` format).
    pub debounce: &'a str,
    /// Site-scoped parameters (Brave's `clean-urls.json` format).
    pub scoped: &'a str,
    /// Mercury's parameters for every site, with conditional ones.
    pub general: &'a str,
    /// Parameters only "Copy clean link" removes.
    pub copy: &'a str,
}

pub(crate) const BUNDLED: Sources<'static> = Sources {
    debounce: include_str!("../data/debounce.json"),
    scoped: include_str!("../data/clean-urls.json"),
    general: include_str!("../data/general-params.json"),
    copy: include_str!("../data/copy-clean.json"),
};

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("{file}: {source}")]
    Json {
        file: &'static str,
        source: serde_json::Error,
    },
    #[error("not a match pattern: {0}")]
    Pattern(String),
    #[error("not a regular expression: {0}")]
    Regex(String),
    #[error("debounce rule for {0}: {1}")]
    Rule(String, &'static str),
}

#[derive(Debug, Deserialize)]
struct RawParamRule {
    #[serde(default)]
    include: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
    params: Vec<RawParam>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawParam {
    Name(String),
    Detailed {
        name: String,
        #[serde(default)]
        value_regex: Option<String>,
        #[serde(default)]
        requires: Option<String>,
    },
}

#[derive(Debug, Deserialize)]
struct RawDebounceRule {
    #[serde(default)]
    include: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
    action: String,
    param: String,
    #[serde(default)]
    prepend_scheme: Option<String>,
    #[serde(default)]
    pref: Option<String>,
    #[serde(default)]
    redirect_url_template: Option<String>,
}

/// The preference name Brave puts on its AMP entries; they are the De-AMP rules.
const DE_AMP_PREF: &str = "brave.de_amp.enabled";

fn expression(text: &str) -> Result<Regex, DataError> {
    Regex::new(text).map_err(|_| DataError::Regex(text.to_owned()))
}

pub(crate) fn parse_param_rules(
    file: &'static str,
    text: &str,
    copy_only: bool,
) -> Result<Vec<ParamRule>, DataError> {
    let raw: Vec<RawParamRule> =
        serde_json::from_str(text).map_err(|source| DataError::Json { file, source })?;
    raw.into_iter()
        .map(|rule| {
            let params = rule
                .params
                .into_iter()
                .map(|param| match param {
                    RawParam::Name(name) => Ok(ParamSpec::new(&name, None, None)),
                    RawParam::Detailed {
                        name,
                        value_regex,
                        requires,
                    } => Ok(ParamSpec::new(
                        &name,
                        value_regex.as_deref().map(expression).transpose()?,
                        requires.as_deref(),
                    )),
                })
                .collect::<Result<Vec<_>, DataError>>()?;
            Ok(ParamRule {
                scope: Scope::parse(&rule.include, &rule.exclude)?,
                params,
                copy_only,
            })
        })
        .collect()
}

pub(crate) fn parse_debounce_rules(text: &str) -> Result<Vec<DebounceRule>, DataError> {
    let raw: Vec<RawDebounceRule> =
        serde_json::from_str(text).map_err(|source| DataError::Json {
            file: "debounce.json",
            source,
        })?;
    raw.into_iter()
        .map(|rule| {
            let name = rule.include.first().cloned().unwrap_or_default();
            if rule.include.is_empty() {
                return Err(DataError::Rule(name, "has no include pattern"));
            }
            let action = match rule.action.as_str() {
                "redirect" => Action::Redirect {
                    param: rule.param.clone(),
                    base64: false,
                },
                "base64,redirect" => Action::Redirect {
                    param: rule.param.clone(),
                    base64: true,
                },
                "regex-path" => Action::RegexPath(expression(&rule.param)?),
                "regex-path-template" => Action::RegexPathTemplate {
                    path: expression(&rule.param)?,
                    template: rule.redirect_url_template.clone().ok_or(DataError::Rule(
                        name.clone(),
                        "has no redirect_url_template",
                    ))?,
                },
                _ => return Err(DataError::Rule(name, "has an unknown action")),
            };
            let prepend_scheme = match rule.prepend_scheme.as_deref() {
                None => None,
                Some(scheme @ ("http" | "https")) => Some(scheme.to_owned()),
                Some(_) => return Err(DataError::Rule(name, "has an unknown prepend_scheme")),
            };
            let de_amp = match rule.pref.as_deref() {
                None => false,
                Some(DE_AMP_PREF) => true,
                Some(_) => return Err(DataError::Rule(name, "has an unknown pref")),
            };
            Ok(DebounceRule {
                scope: Scope::parse(&rule.include, &rule.exclude)?,
                action,
                prepend_scheme,
                de_amp,
            })
        })
        .collect()
}
