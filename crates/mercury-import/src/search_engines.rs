// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The search engines another browser has, as neutral [`ImportedEngine`]s for Mercury's engine
//! list.
//!
//! Firefox keeps them in `search.json.mozlz4`: `engines[]` with `name`, optional `alias` (the
//! address-bar keyword, `@ddg`), `hidden`, and `urls[]` whose `template` carries
//! `{searchTerms}`. `metaData.aliasMap` maps an alias to an engine id for engines that do not
//! repeat it themselves. Hidden engines (locale defaults the browser hides) are left out.
//!
//! Chromium family browsers keep them in the `Web Data` database, table `keywords`
//! (`short_name`, `keyword`, `url`, with `{searchTerms}` in the URL). The database is copied
//! first and the copy read, like history, so a running browser's lock does not matter.

use std::path::Path;

use serde_json::Value;

use crate::model::{ImportError, ImportedEngine, ReadContext, read_file_bounded};
use crate::mozlz4;
use crate::snapshot::{self, file_name};

/// More than a real `search.json` (a few hundred kilobytes).
const MAX_SEARCH_JSON_BYTES: u64 = 32 << 20;
/// Mercury keeps at most this many custom engines; reading more is pointless.
const MAX_ENGINES: usize = 50;
const MAX_NAME_CHARS: usize = 100;
const MAX_KEYWORD_CHARS: usize = 32;
const MAX_TEMPLATE_CHARS: usize = 2048;
const PLACEHOLDER: &str = "{searchTerms}";

/// Whether `template` is one Mercury's engine list can take: http or https, exactly one
/// `{searchTerms}` after the host, no other placeholder, and a valid URL once filled. The same
/// rule `mercury-settings` enforces on its own engines, applied here so an imported value is
/// already safe for a caller that trusts this crate's output.
fn template_is_importable(template: &str) -> bool {
    let mut places = template.match_indices(PLACEHOLDER);
    let Some((position, _)) = places.next() else {
        return false;
    };
    if places.next().is_some() {
        return false;
    }
    let rest = template.replacen(PLACEHOLDER, "", 1);
    if rest.contains(['{', '}']) {
        return false;
    }
    let Some((scheme, after_scheme)) = template[..position].split_once("://") else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return false;
    }
    // The placeholder must be in the path, query or fragment, never in the host.
    if !after_scheme.contains(['/', '?', '#']) {
        return false;
    }
    let Ok(url) = url::Url::parse(&template.replacen(PLACEHOLDER, "test", 1)) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
}

/// The search engines of the Firefox profile at `profile`, in the browser's order.
pub fn read_firefox_search_engines(profile: &Path) -> Result<Vec<ImportedEngine>, ImportError> {
    let path = profile.join("search.json.mozlz4");
    let bytes = read_file_bounded(&path, MAX_SEARCH_JSON_BYTES)?;
    let json = mozlz4::decode(&bytes).ok_or_else(|| {
        ImportError::Malformed(format!("{}: not a complete mozLz4 file", file_name(&path)))
    })?;
    let value: Value = serde_json::from_slice(&json)
        .map_err(|error| ImportError::Malformed(format!("{}: {error}", file_name(&path))))?;
    let engines = value
        .get("engines")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ImportError::Malformed(format!(
                "{}: no \"engines\" array (not a search settings file)",
                file_name(&path)
            ))
        })?;
    let aliases = value.get("metaData").and_then(|meta| meta.get("aliasMap"));

    let mut imported = Vec::new();
    for engine in engines {
        if imported.len() >= MAX_ENGINES {
            break;
        }
        if engine.get("hidden").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(name) = engine
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let Some(template) = engine
            .get("urls")
            .and_then(Value::as_array)
            .and_then(|urls| {
                urls.iter()
                    .filter_map(|url| url.get("template").and_then(Value::as_str))
                    .find(|template| template_is_importable(template))
            })
        else {
            continue;
        };
        if template.chars().count() > MAX_TEMPLATE_CHARS {
            continue;
        }
        let id = engine.get("id").and_then(Value::as_str);
        let keyword = engine
            .get("alias")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|alias| !alias.is_empty())
            .or_else(|| alias_for(aliases, id).map(str::trim))
            .filter(|keyword| !keyword.is_empty())
            .map(|keyword| keyword.chars().take(MAX_KEYWORD_CHARS).collect());
        imported.push(ImportedEngine {
            name: name.chars().take(MAX_NAME_CHARS).collect(),
            keyword,
            url_template: template.to_owned(),
        });
    }
    Ok(imported)
}

/// The alias `metaData.aliasMap` gives an engine id (`{"@ddg": "duckduckgo"}`).
fn alias_for<'a>(aliases: Option<&'a Value>, id: Option<&str>) -> Option<&'a str> {
    let id = id?;
    aliases?
        .as_object()?
        .iter()
        .find(|(_, engine)| engine.as_str() == Some(id))
        .map(|(alias, _)| alias.as_str())
}

/// The search engines in the Chromium-family profile at `profile` (`Web Data`, `keywords`).
pub fn read_chromium_search_engines(
    profile: &Path,
    context: &ReadContext,
) -> Result<Vec<ImportedEngine>, ImportError> {
    let path = profile.join("Web Data");
    let database = snapshot::open(&path, context)?;
    database.require("keywords", &["short_name", "keyword", "url"])?;
    let mut imported: Vec<ImportedEngine> = Vec::new();
    database.rows(
        "SELECT sub.short_name, sub.keyword, sub.url FROM (
             SELECT substr(short_name, 1, 100) AS short_name,
                    substr(keyword, 1, 32) AS keyword,
                    substr(url, 1, 2048) AS url
             FROM keywords
             WHERE url LIKE '%{searchTerms}%'
             ORDER BY id
         ) AS sub",
        |row| {
            let name: String = row.get(0)?;
            let keyword: String = row.get(1)?;
            let template: String = row.get(2)?;
            let name = name.trim();
            if !name.is_empty() && template_is_importable(&template) {
                imported.push(ImportedEngine {
                    name: name.to_owned(),
                    keyword: Some(keyword)
                        .filter(|keyword| !keyword.trim().is_empty())
                        .map(|keyword| keyword.trim().to_owned()),
                    url_template: template,
                });
            }
            Ok(imported.len() < MAX_ENGINES)
        },
    )?;
    Ok(imported)
}
