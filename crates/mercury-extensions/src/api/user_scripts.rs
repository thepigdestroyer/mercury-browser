// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.userScripts` (MV3) and the `GM_*` metadata of user scripts (EE36): the registered
//! user scripts, their worlds, and the `==UserScript==` metadata block with its grants.
//!
//! Behaviour per Chrome's `chrome.userScripts` reference (<https://developer.chrome.com/docs/extensions/reference/api/userScripts>):
//! the API is unavailable until the user allows user scripts (a toggle, or developer mode), scripts
//! are registered with match patterns and code, and `configureWorld` sets a world's CSP and
//! messaging. The `GM_*` metadata is Violentmonkey's documented format (MIT, ideas only): the
//! `@grant` list decides which `GM_*` functions the prelude exposes. The functions themselves run
//! in the extension's JavaScript prelude; this crate owns the metadata and the grant set.

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use crate::match_pattern::MatchPatternSet;
use crate::permissions::ApiPermission;

use super::dispatch::{ApiResponse, ExtensionContext, field_str, get_object};
use super::limits::Limits;
use super::request::{ApiError, ValidatedCall};
use super::schema::Value;

/// Longest metadata block accepted (Mercury's cap).
pub const MAX_METADATA_BYTES: usize = 64 * 1024;
/// Most metadata lines accepted (Mercury's cap).
pub const MAX_METADATA_LINES: usize = 1_000;
/// Longest metadata line accepted (Mercury's cap).
pub const MAX_METADATA_LINE: usize = 4_096;

/// Which JavaScript world a user script runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExecutionWorld {
    /// The page's own world.
    Main,
    /// The extension's world for user scripts.
    #[default]
    UserScript,
    /// An isolated world.
    Isolated,
}

impl ExecutionWorld {
    /// Chrome's name.
    pub fn name(self) -> &'static str {
        match self {
            ExecutionWorld::Main => "MAIN",
            ExecutionWorld::UserScript => "USER_SCRIPT",
            ExecutionWorld::Isolated => "ISOLATED",
        }
    }

    /// From Chrome's name.
    pub fn parse(s: &str) -> Option<ExecutionWorld> {
        Some(match s {
            "MAIN" => ExecutionWorld::Main,
            "USER_SCRIPT" => ExecutionWorld::UserScript,
            "ISOLATED" => ExecutionWorld::Isolated,
            _ => return None,
        })
    }
}

/// One registered user script.
#[derive(Debug, Clone, PartialEq)]
pub struct UserScript {
    /// The id.
    pub id: String,
    /// Where it runs.
    pub matches: MatchPatternSet,
    /// Where it does not.
    pub exclude_matches: MatchPatternSet,
    /// Include globs.
    pub include_globs: Vec<String>,
    /// Exclude globs.
    pub exclude_globs: Vec<String>,
    /// The code files.
    pub js: Vec<String>,
    /// The style files.
    pub css: Vec<String>,
    /// `document_start`, `document_end` or `document_idle`.
    pub run_at: String,
    /// In every frame.
    pub all_frames: bool,
    /// Which world.
    pub world: ExecutionWorld,
    /// The world's id, for an isolated world.
    pub world_id: Option<String>,
    /// `AUTO`, `MAIN` or `ISOLATED` injection.
    pub inject_into: Option<String>,
    /// Bytes of source.
    pub source_bytes: usize,
}

/// A world's configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorldProperties {
    /// The world id (`""` is the default user-script world).
    pub world_id: String,
    /// The CSP for scripts in the world.
    pub csp: Option<String>,
    /// Whether `GM_*` messaging is available.
    pub messaging: bool,
}

/// Whether `userScripts` may be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UserScriptsAccess {
    /// The user allowed it.
    Allowed,
    /// Only in developer mode.
    #[default]
    DeveloperModeOnly,
    /// Not at all.
    Disallowed,
}

/// The `userScripts` namespace's state.
#[derive(Debug, Clone)]
pub struct UserScriptRegistry {
    /// By id.
    pub scripts: BTreeMap<String, UserScript>,
    /// World configurations by world id.
    pub worlds: BTreeMap<String, WorldProperties>,
    /// Whether the API is available.
    pub access: UserScriptsAccess,
    /// Whether developer mode is on (for [`UserScriptsAccess::DeveloperModeOnly`]).
    pub developer_mode: bool,
    /// The caps.
    pub limits: Limits,
}

impl UserScriptRegistry {
    /// An empty registry.
    pub fn new(access: UserScriptsAccess, limits: Limits) -> UserScriptRegistry {
        UserScriptRegistry {
            scripts: BTreeMap::new(),
            worlds: BTreeMap::new(),
            access,
            developer_mode: false,
            limits,
        }
    }

    /// Whether the API may be called now.
    pub fn is_available(&self) -> bool {
        match self.access {
            UserScriptsAccess::Allowed => true,
            UserScriptsAccess::DeveloperModeOnly => self.developer_mode,
            UserScriptsAccess::Disallowed => false,
        }
    }

    fn check_access(&self) -> Result<(), ApiError> {
        if self.is_available() {
            Ok(())
        } else {
            Err(ApiError::PermissionMissing {
                permission: ApiPermission::UserScripts,
            })
        }
    }

    /// `register`.
    pub fn register(&mut self, scripts: Vec<UserScript>) -> Result<(), ApiError> {
        self.check_access()?;
        for script in &scripts {
            if self.scripts.contains_key(&script.id) {
                return Err(ApiError::AlreadyExists {
                    what: "user script",
                });
            }
        }
        if self.scripts.len().saturating_add(scripts.len()) > self.limits.max_user_scripts {
            return Err(ApiError::TooMany {
                what: "user scripts",
                limit: self.limits.max_user_scripts,
            });
        }
        for script in scripts {
            self.scripts.insert(script.id.clone(), script);
        }
        Ok(())
    }

    /// `update`: each script must already exist.
    pub fn update(&mut self, scripts: Vec<UserScript>) -> Result<(), ApiError> {
        self.check_access()?;
        for script in &scripts {
            if !self.scripts.contains_key(&script.id) {
                return Err(ApiError::NotFound {
                    what: "user script",
                });
            }
        }
        for script in scripts {
            self.scripts.insert(script.id.clone(), script);
        }
        Ok(())
    }

    /// `unregister`: unknown ids are ignored, as in Chrome.
    pub fn unregister(&mut self, ids: &[String]) {
        for id in ids {
            self.scripts.remove(id);
        }
    }

    /// `getScripts`.
    pub fn get_scripts(&self) -> Vec<&UserScript> {
        self.scripts.values().collect()
    }

    /// `configureWorld`.
    pub fn configure_world(&mut self, props: WorldProperties) -> Result<(), ApiError> {
        self.check_access()?;
        if props.world_id.len() > 256 {
            return Err(ApiError::BadRequest {
                message: "invalid world id",
            });
        }
        self.worlds.insert(props.world_id.clone(), props);
        Ok(())
    }

    /// `resetWorld`: forget a world's configuration (the default world when `None`).
    pub fn reset_world(&mut self, world_id: Option<&str>) {
        self.worlds.remove(world_id.unwrap_or(""));
    }

    /// `getWorldConfigurations`.
    pub fn get_world_configurations(&self) -> Vec<&WorldProperties> {
        self.worlds.values().collect()
    }
}

/// A `GM_*` function a user script may use.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GmGrant {
    /// `@grant none`: no `GM_*` functions.
    None,
    /// `GM_getValue`.
    GetValue,
    /// `GM_setValue`.
    SetValue,
    /// `GM_xmlhttpRequest`.
    XmlHttpRequest,
    /// `GM_addStyle`.
    AddStyle,
    /// `GM_log`.
    Log,
    /// `GM_notification`.
    Notification,
    /// `GM_openInTab`.
    OpenInTab,
    /// `GM_info`.
    Info,
    /// A grant Mercury does not implement.
    Unknown(String),
}

impl GmGrant {
    /// The grant name (`GM_getValue`).
    pub fn name(&self) -> &str {
        match self {
            GmGrant::None => "none",
            GmGrant::GetValue => "GM_getValue",
            GmGrant::SetValue => "GM_setValue",
            GmGrant::XmlHttpRequest => "GM_xmlhttpRequest",
            GmGrant::AddStyle => "GM_addStyle",
            GmGrant::Log => "GM_log",
            GmGrant::Notification => "GM_notification",
            GmGrant::OpenInTab => "GM_openInTab",
            GmGrant::Info => "GM_info",
            GmGrant::Unknown(name) => name,
        }
    }

    /// From a grant name.
    pub fn parse(name: &str) -> GmGrant {
        match name {
            "none" => GmGrant::None,
            "GM_getValue" => GmGrant::GetValue,
            "GM_setValue" => GmGrant::SetValue,
            "GM_xmlhttpRequest" => GmGrant::XmlHttpRequest,
            "GM_addStyle" => GmGrant::AddStyle,
            "GM_log" => GmGrant::Log,
            "GM_notification" => GmGrant::Notification,
            "GM_openInTab" => GmGrant::OpenInTab,
            "GM_info" => GmGrant::Info,
            other => GmGrant::Unknown(other.to_owned()),
        }
    }

    /// Whether using it needs a privileged fetch (`connect` host access).
    pub fn needs_host_access(&self) -> bool {
        matches!(self, GmGrant::XmlHttpRequest)
    }
}

/// Why a metadata block was refused. No variant contains the block's text.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MetadataError {
    /// The block is too large.
    #[error("the metadata block is larger than {limit} bytes")]
    TooLarge {
        /// The cap.
        limit: usize,
    },
    /// Too many lines.
    #[error("the metadata block has more than {limit} lines")]
    TooManyLines {
        /// The cap.
        limit: usize,
    },
    /// One line is too long.
    #[error("a metadata line is longer than {limit} bytes")]
    LineTooLong {
        /// The cap.
        limit: usize,
    },
}

/// The parsed `==UserScript==` metadata.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Metadata {
    /// `@name`.
    pub name: Option<String>,
    /// `@namespace`.
    pub namespace: Option<String>,
    /// `@version`.
    pub version: Option<String>,
    /// `@description`.
    pub description: Option<String>,
    /// `@match` patterns (validated).
    pub matches: Vec<String>,
    /// `@include` globs.
    pub includes: Vec<String>,
    /// `@exclude` globs.
    pub excludes: Vec<String>,
    /// `@run-at`.
    pub run_at: Option<String>,
    /// `@grant` names.
    pub grants: BTreeSet<GmGrant>,
    /// `@require` URLs.
    pub requires: Vec<String>,
    /// `@resource` name and URL.
    pub resources: Vec<(String, String)>,
    /// `@inject-into`.
    pub inject_into: Option<String>,
    /// `@sandbox`.
    pub sandbox: Option<String>,
    /// Every key and its values, in order (unknown keys kept).
    pub raw: BTreeMap<String, Vec<String>>,
}

/// The metadata block of a user script: the text between `==UserScript==` and
/// `==/UserScript==`, if both are there.
pub fn metadata_block(source: &str) -> Option<&str> {
    let start = source.find("==UserScript==")?;
    let rest = &source[start + "==UserScript==".len()..];
    let end = rest.find("==/UserScript==")?;
    Some(&rest[..end])
}

/// Parses a user script's metadata block.
pub fn parse_metadata(source: &str, limits: &Limits) -> Result<Metadata, MetadataError> {
    let block = metadata_block(source).unwrap_or(source);
    if block.len() > MAX_METADATA_BYTES {
        return Err(MetadataError::TooLarge {
            limit: MAX_METADATA_BYTES,
        });
    }
    let mut metadata = Metadata::default();
    let mut lines = 0usize;
    for line in block.lines() {
        lines += 1;
        if lines > MAX_METADATA_LINES {
            return Err(MetadataError::TooManyLines {
                limit: MAX_METADATA_LINES,
            });
        }
        if line.len() > MAX_METADATA_LINE {
            return Err(MetadataError::LineTooLong {
                limit: MAX_METADATA_LINE,
            });
        }
        let line = line.trim();
        let Some(rest) = line.strip_prefix("//") else {
            continue;
        };
        let rest = rest.trim();
        let Some(rest) = rest.strip_prefix('@') else {
            continue;
        };
        let mut parts = rest.splitn(2, char::is_whitespace);
        let key = parts.next().unwrap_or_default();
        let value = parts.next().unwrap_or_default().trim().to_owned();
        if key.is_empty() {
            continue;
        }
        metadata
            .raw
            .entry(key.to_owned())
            .or_default()
            .push(value.clone());
        match key {
            "name" => metadata.name = Some(value),
            "namespace" => metadata.namespace = Some(value),
            "version" => metadata.version = Some(value),
            "description" => metadata.description = Some(value),
            "match" => metadata.matches.push(value),
            "include" => metadata.includes.push(value),
            "exclude" => metadata.excludes.push(value),
            "run-at" => metadata.run_at = Some(value),
            "grant" => {
                let grant = GmGrant::parse(&value);
                if grant == GmGrant::None {
                    metadata.grants.clear();
                } else {
                    metadata.grants.remove(&GmGrant::None);
                    metadata.grants.insert(grant);
                }
            }
            "require" => metadata.requires.push(value),
            "resource" => {
                let mut pair = value.splitn(2, char::is_whitespace);
                let name = pair.next().unwrap_or_default().to_owned();
                let url = pair.next().unwrap_or_default().trim().to_owned();
                if !name.is_empty() {
                    metadata.resources.push((name, url));
                }
            }
            "inject-into" => metadata.inject_into = Some(value),
            "sandbox" => metadata.sandbox = Some(value),
            _ => {}
        }
    }
    let _ = limits;
    Ok(metadata)
}

fn user_script_from(
    object: &BTreeMap<String, Value>,
    limits: &Limits,
) -> Result<UserScript, ApiError> {
    let id = field_str(object, "id")?.ok_or(ApiError::BadRequest {
        message: "a user script needs an id",
    })?;
    if id.is_empty() || id.len() > 256 {
        return Err(ApiError::BadRequest {
            message: "invalid user script id",
        });
    }
    let matches = match object.get("matches") {
        Some(Value::List(items)) => {
            let patterns: Vec<String> = items
                .iter()
                .map(|v| match v {
                    Value::Str(s) => Ok(s.clone()),
                    _ => Err(ApiError::BadRequest {
                        message: "matches must be strings",
                    }),
                })
                .collect::<Result<Vec<_>, _>>()?;
            MatchPatternSet::parse_all(patterns).map_err(|_| ApiError::BadRequest {
                message: "invalid match pattern",
            })?
        }
        _ => {
            return Err(ApiError::BadRequest {
                message: "matches are required",
            });
        }
    };
    let list = |name: &'static str| -> Result<Vec<String>, ApiError> {
        match object.get(name) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::List(items)) => items
                .iter()
                .map(|v| match v {
                    Value::Str(s) => Ok(s.clone()),
                    _ => Err(ApiError::BadRequest {
                        message: "expected strings",
                    }),
                })
                .collect(),
            Some(_) => Err(ApiError::BadRequest {
                message: "expected an array of strings",
            }),
        }
    };
    let js = list("js")?;
    let css = list("css")?;
    if js.is_empty() && css.is_empty() {
        return Err(ApiError::BadRequest {
            message: "a user script needs js or css",
        });
    }
    let source_bytes: usize = js.iter().chain(css.iter()).map(String::len).sum();
    if source_bytes > limits.max_user_script_bytes {
        return Err(ApiError::TooLarge {
            what: "a user script",
            limit: limits.max_user_script_bytes,
        });
    }
    let world = match field_str(object, "world")? {
        None => ExecutionWorld::UserScript,
        Some(s) => ExecutionWorld::parse(&s).ok_or(ApiError::BadRequest {
            message: "invalid execution world",
        })?,
    };
    let exclude_matches =
        MatchPatternSet::parse_all(list("excludeMatches")?).map_err(|_| ApiError::BadRequest {
            message: "invalid exclude match pattern",
        })?;
    Ok(UserScript {
        id,
        matches,
        exclude_matches,
        include_globs: list("includeGlobs")?,
        exclude_globs: list("excludeGlobs")?,
        js,
        css,
        run_at: field_str(object, "runAt")?.unwrap_or_else(|| "document_idle".to_owned()),
        all_frames: matches!(object.get("allFrames"), Some(Value::Bool(true))),
        world,
        world_id: field_str(object, "worldId")?,
        inject_into: field_str(object, "injectInto")?,
        source_bytes,
    })
}

/// Handles one validated `userScripts` call.
pub fn dispatch_user_scripts(
    state: &mut UserScriptRegistry,
    _ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_user_scripts_inner(state, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_user_scripts_inner(
    state: &mut UserScriptRegistry,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    let response = match call.member {
        "register" => {
            let arg = call.args.first().cloned().unwrap_or(Value::Null);
            let Value::List(items) = arg else {
                return Err(ApiError::BadRequest {
                    message: "scripts must be an array",
                });
            };
            let mut scripts = Vec::new();
            for item in &items {
                let Value::Object(object) = item else {
                    return Err(ApiError::BadRequest {
                        message: "a script must be an object",
                    });
                };
                scripts.push(user_script_from(object, &state.limits)?);
            }
            state.register(scripts)?;
            ApiResponse::Ok(Value::Null)
        }
        "update" => {
            let arg = call.args.first().cloned().unwrap_or(Value::Null);
            let Value::List(items) = arg else {
                return Err(ApiError::BadRequest {
                    message: "scripts must be an array",
                });
            };
            let mut scripts = Vec::new();
            for item in &items {
                let Value::Object(object) = item else {
                    return Err(ApiError::BadRequest {
                        message: "a script must be an object",
                    });
                };
                scripts.push(user_script_from(object, &state.limits)?);
            }
            state.update(scripts)?;
            ApiResponse::Ok(Value::Null)
        }
        "unregister" => {
            let ids = match call.args.first() {
                Some(Value::List(items)) => items
                    .iter()
                    .map(|v| match v {
                        Value::Str(s) => Ok(s.clone()),
                        _ => Err(ApiError::BadRequest {
                            message: "ids must be strings",
                        }),
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "ids are required",
                    });
                }
            };
            if !state.is_available() {
                return Err(ApiError::PermissionMissing {
                    permission: ApiPermission::UserScripts,
                });
            }
            state.unregister(&ids);
            ApiResponse::Ok(Value::Null)
        }
        "getScripts" => {
            if !state.is_available() {
                return Err(ApiError::PermissionMissing {
                    permission: ApiPermission::UserScripts,
                });
            }
            ApiResponse::Ok(Value::List(
                state
                    .get_scripts()
                    .into_iter()
                    .map(|s| {
                        let mut o = BTreeMap::new();
                        o.insert("id".to_owned(), Value::Str(s.id.clone()));
                        o.insert("world".to_owned(), Value::Str(s.world.name().to_owned()));
                        o.insert(
                            "matches".to_owned(),
                            Value::List(
                                s.matches
                                    .iter()
                                    .map(|m| Value::Str(m.to_string()))
                                    .collect(),
                            ),
                        );
                        Value::Object(o)
                    })
                    .collect(),
            ))
        }
        "configureWorld" => {
            let object = get_object(&call.args, 0, "properties")?;
            let props = WorldProperties {
                world_id: field_str(&object, "worldId")?.unwrap_or_default(),
                csp: field_str(&object, "csp")?,
                messaging: matches!(object.get("messaging"), Some(Value::Bool(true))),
            };
            state.configure_world(props)?;
            ApiResponse::Ok(Value::Null)
        }
        "resetWorld" => {
            if !state.is_available() {
                return Err(ApiError::PermissionMissing {
                    permission: ApiPermission::UserScripts,
                });
            }
            let id = match call.args.first() {
                Some(Value::Str(s)) => Some(s.clone()),
                _ => None,
            };
            state.reset_world(id.as_deref());
            ApiResponse::Ok(Value::Null)
        }
        "getWorldConfigurations" => {
            if !state.is_available() {
                return Err(ApiError::PermissionMissing {
                    permission: ApiPermission::UserScripts,
                });
            }
            ApiResponse::Ok(Value::List(
                state
                    .get_world_configurations()
                    .into_iter()
                    .map(|w| {
                        let mut o = BTreeMap::new();
                        o.insert("worldId".to_owned(), Value::Str(w.world_id.clone()));
                        o.insert("messaging".to_owned(), Value::Bool(w.messaging));
                        if let Some(csp) = &w.csp {
                            o.insert("csp".to_owned(), Value::Str(csp.clone()));
                        }
                        Value::Object(o)
                    })
                    .collect(),
            ))
        }
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "userScripts",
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

    fn ctx() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            br#"{"manifest_version":3,"name":"T","version":"1","permissions":["userScripts"]}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn registry() -> UserScriptRegistry {
        UserScriptRegistry::new(UserScriptsAccess::Allowed, Limits::default())
    }

    fn script(id: &str) -> UserScript {
        UserScript {
            id: id.to_owned(),
            matches: MatchPatternSet::parse_all(["https://example.com/*"]).unwrap(),
            exclude_matches: Default::default(),
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            js: vec!["console.log(1)".to_owned()],
            css: Vec::new(),
            run_at: "document_idle".to_owned(),
            all_frames: false,
            world: ExecutionWorld::UserScript,
            world_id: None,
            inject_into: None,
            source_bytes: 14,
        }
    }

    fn script_value(id: &str) -> Value {
        Value::Object(BTreeMap::from([
            ("id".to_owned(), Value::Str(id.to_owned())),
            (
                "matches".to_owned(),
                Value::List(vec![Value::Str("https://example.com/*".into())]),
            ),
            (
                "js".to_owned(),
                Value::List(vec![Value::Str("console.log(1)".into())]),
            ),
        ]))
    }

    fn call(r: &mut UserScriptRegistry, member: &str, args: Vec<Value>) -> ApiResponse {
        let request = ApiRequest::call("userScripts", member, args);
        let validated =
            validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
        dispatch_user_scripts(r, &ctx(), &validated)
    }

    // ---- metadata ----

    #[test]
    fn the_metadata_block_is_found() {
        let source = "// ==UserScript==\n// @name X\n// ==/UserScript==\ncode";
        assert_eq!(metadata_block(source), Some("\n// @name X\n// "));
        assert_eq!(metadata_block("no block"), None);
        assert_eq!(metadata_block("// ==UserScript==\nno end"), None);
    }

    #[test]
    fn every_metadata_key_is_parsed() {
        let source = r#"// ==UserScript==
// @name Test
// @namespace ns
// @version 1.2
// @description A test
// @match https://example.com/*
// @include *example.org*
// @exclude *example.net*
// @run-at document-end
// @grant GM_getValue
// @grant GM_xmlhttpRequest
// @require https://example.com/lib.js
// @resource logo https://example.com/logo.png
// @inject-into content
// @sandbox DOM
// @unknown value
// ==/UserScript==
"#;
        let meta = parse_metadata(source, &Limits::default()).unwrap();
        assert_eq!(meta.name.as_deref(), Some("Test"));
        assert_eq!(meta.namespace.as_deref(), Some("ns"));
        assert_eq!(meta.version.as_deref(), Some("1.2"));
        assert_eq!(meta.description.as_deref(), Some("A test"));
        assert_eq!(meta.matches, vec!["https://example.com/*"]);
        assert_eq!(meta.includes, vec!["*example.org*"]);
        assert_eq!(meta.excludes, vec!["*example.net*"]);
        assert_eq!(meta.run_at.as_deref(), Some("document-end"));
        assert!(meta.grants.contains(&GmGrant::GetValue));
        assert!(meta.grants.contains(&GmGrant::XmlHttpRequest));
        assert_eq!(meta.requires, vec!["https://example.com/lib.js"]);
        assert_eq!(
            meta.resources,
            vec![("logo".to_owned(), "https://example.com/logo.png".to_owned())]
        );
        assert_eq!(meta.inject_into.as_deref(), Some("content"));
        assert_eq!(meta.sandbox.as_deref(), Some("DOM"));
        assert_eq!(meta.raw.get("unknown"), Some(&vec!["value".to_owned()]));
    }

    #[test]
    fn grant_none_clears_the_grants() {
        let source = "// @grant GM_getValue\n// @grant none\n// @grant GM_log";
        let meta = parse_metadata(source, &Limits::default()).unwrap();
        assert_eq!(meta.grants, BTreeSet::from([GmGrant::Log]));
    }

    #[test]
    fn an_unknown_grant_is_kept() {
        let meta = parse_metadata("// @grant GM_futureThing", &Limits::default()).unwrap();
        assert!(
            meta.grants
                .contains(&GmGrant::Unknown("GM_futureThing".to_owned()))
        );
    }

    #[test]
    fn a_metadata_block_without_a_name_is_still_parsed() {
        let meta = parse_metadata("// @version 1", &Limits::default()).unwrap();
        assert_eq!(meta.name, None);
        assert_eq!(meta.version.as_deref(), Some("1"));
    }

    #[test]
    fn only_the_gm_xmlhttp_request_grant_needs_host_access() {
        assert!(GmGrant::XmlHttpRequest.needs_host_access());
        assert!(!GmGrant::GetValue.needs_host_access());
        assert_eq!(GmGrant::parse("GM_getValue").name(), "GM_getValue");
    }

    #[test]
    fn the_metadata_caps_are_enforced() {
        let long_line = format!("// @name {}", "x".repeat(MAX_METADATA_LINE));
        assert!(matches!(
            parse_metadata(&long_line, &Limits::default()),
            Err(MetadataError::LineTooLong { .. })
        ));
        let many_lines = "// @x y\n".repeat(MAX_METADATA_LINES + 1);
        assert!(matches!(
            parse_metadata(&many_lines, &Limits::default()),
            Err(MetadataError::TooManyLines { .. })
        ));
        let huge = "x".repeat(MAX_METADATA_BYTES + 1);
        assert!(matches!(
            parse_metadata(&huge, &Limits::default()),
            Err(MetadataError::TooLarge { .. })
        ));
    }

    // ---- registry ----

    #[test]
    fn register_and_get() {
        let mut r = registry();
        r.register(vec![script("a"), script("b")]).unwrap();
        assert_eq!(r.get_scripts().len(), 2);
        r.unregister(&["a".to_owned(), "nope".to_owned()]);
        assert_eq!(r.get_scripts().len(), 1);
    }

    #[test]
    fn a_duplicate_id_is_refused() {
        let mut r = registry();
        r.register(vec![script("a")]).unwrap();
        assert!(matches!(
            r.register(vec![script("a")]),
            Err(ApiError::AlreadyExists { .. })
        ));
    }

    #[test]
    fn the_script_cap_is_enforced() {
        let mut r = registry();
        r.limits.max_user_scripts = 1;
        r.register(vec![script("a")]).unwrap();
        assert!(matches!(
            r.register(vec![script("b")]),
            Err(ApiError::TooMany { .. })
        ));
    }

    #[test]
    fn update_needs_an_existing_script() {
        let mut r = registry();
        assert!(matches!(
            r.update(vec![script("a")]),
            Err(ApiError::NotFound { .. })
        ));
        r.register(vec![script("a")]).unwrap();
        let mut changed = script("a");
        changed.run_at = "document_start".to_owned();
        r.update(vec![changed]).unwrap();
        assert_eq!(r.get_scripts()[0].run_at, "document_start");
    }

    #[test]
    fn the_access_gate_controls_every_member() {
        let mut r = UserScriptRegistry::new(UserScriptsAccess::Disallowed, Limits::default());
        assert!(!r.is_available());
        assert!(matches!(
            r.register(vec![script("a")]),
            Err(ApiError::PermissionMissing { .. })
        ));
        let mut dev =
            UserScriptRegistry::new(UserScriptsAccess::DeveloperModeOnly, Limits::default());
        assert!(!dev.is_available());
        dev.developer_mode = true;
        assert!(dev.is_available());
        dev.register(vec![script("a")]).unwrap();
    }

    #[test]
    fn worlds_are_configured_and_reset() {
        let mut r = registry();
        r.configure_world(WorldProperties {
            world_id: "w1".to_owned(),
            csp: Some("script-src 'self'".to_owned()),
            messaging: true,
        })
        .unwrap();
        r.configure_world(WorldProperties {
            world_id: String::new(),
            csp: None,
            messaging: false,
        })
        .unwrap();
        assert_eq!(r.get_world_configurations().len(), 2);
        r.reset_world(Some("w1"));
        assert_eq!(r.get_world_configurations().len(), 1);
        r.reset_world(None);
        assert!(r.get_world_configurations().is_empty());
    }

    #[test]
    fn the_handlers_reach_the_registry() {
        let mut r = registry();
        assert!(
            !call(
                &mut r,
                "register",
                vec![Value::List(vec![script_value("a")])]
            )
            .is_error()
        );
        assert!(!call(&mut r, "getScripts", vec![]).is_error());
        let update = Value::List(vec![script_value("a")]);
        assert!(!call(&mut r, "update", vec![update]).is_error());
        assert!(
            !call(
                &mut r,
                "unregister",
                vec![Value::List(vec![Value::Str("a".into())])]
            )
            .is_error()
        );
        assert!(r.scripts.is_empty());
    }

    #[test]
    fn a_script_without_matches_or_code_is_refused() {
        let mut r = registry();
        let no_matches = Value::Object(BTreeMap::from([
            ("id".to_owned(), Value::Str("a".into())),
            ("js".to_owned(), Value::List(vec![Value::Str("x".into())])),
        ]));
        assert!(call(&mut r, "register", vec![Value::List(vec![no_matches])]).is_error());
        let no_code = Value::Object(BTreeMap::from([
            ("id".to_owned(), Value::Str("a".into())),
            (
                "matches".to_owned(),
                Value::List(vec![Value::Str("https://example.com/*".into())]),
            ),
        ]));
        assert!(call(&mut r, "register", vec![Value::List(vec![no_code])]).is_error());
    }

    #[test]
    fn an_oversized_script_is_refused() {
        let mut r = registry();
        r.limits.max_user_script_bytes = 4;
        assert!(
            call(
                &mut r,
                "register",
                vec![Value::List(vec![script_value("a")])]
            )
            .is_error()
        );
    }

    #[test]
    fn a_bad_world_name_is_refused() {
        let mut r = registry();
        let bad = Value::Object(BTreeMap::from([
            ("id".to_owned(), Value::Str("a".into())),
            (
                "matches".to_owned(),
                Value::List(vec![Value::Str("https://example.com/*".into())]),
            ),
            ("js".to_owned(), Value::List(vec![Value::Str("x".into())])),
            ("world".to_owned(), Value::Str("MARS".into())),
        ]));
        assert!(call(&mut r, "register", vec![Value::List(vec![bad])]).is_error());
    }
}
