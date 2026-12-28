// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Per-site CSS/JS Boosts for Mercury Browser.
//!
//! Persists per-site CSS, zapped selectors, fonts, and JavaScript boosts in
//! `<profile>/boosts.json` (written atomically with mode 0600 on Unix) using
//! [`mercury_boosts::Boosts`], and compiles matching enabled boosts into safe page injection
//! scripts through [`mercury_userscripts::style`] and [`mercury_userscripts::to_injection`].

use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use mercury_boosts::{Boosts, RunAt as BoostRunAt, Scope, Site, UserScript};
use mercury_settings::write_private_atomic;
use mercury_userscripts::style::{StyleMetadata, parse_style_metadata};
use mercury_userscripts::{
    EntryId, InjectInto, InjectionSpec, RunAt as ScriptRunAt, ScriptMetadata, UserScriptEntry,
    parse_script_metadata, to_injection,
};
use serde_json::{Value, json};
use url::Url;

const BOOSTS_FILE_NAME: &str = "boosts.json";
const STORAGE_FORMAT_VERSION: u64 = 1;

/// Summary of one per-site Boost, as shown in Settings and panels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoostSummary {
    /// Canonical host pattern (`example.com` or `*.example.com`).
    pub(crate) host: String,
    /// Custom CSS for this site.
    pub(crate) css: String,
    /// Custom JavaScript for this site.
    pub(crate) js: String,
    /// Whether this boost is currently active on matching pages.
    pub(crate) enabled: bool,
    /// Number of zapped element selectors recorded for this site.
    pub(crate) zapped_count: usize,
}

#[derive(Default)]
struct State {
    boosts: Boosts,
    /// Canonical site keys (`Site::to_string()`) currently toggled off.
    disabled: BTreeSet<String>,
    file_path: Option<PathBuf>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Loads `boosts.json` from `profile_root` (if provided) and installs the thread-local boosts
/// state for this run. When `profile_root` is `None`, boosts stay in memory only.
pub(crate) fn install(profile_root: Option<&Path>) {
    let (boosts, disabled, file_path) = match profile_root {
        Some(root) => {
            let path = root.join(BOOSTS_FILE_NAME);
            let (boosts, disabled) = load_from_path(&path);
            (boosts, disabled, Some(path))
        }
        None => (Boosts::new(), BTreeSet::new(), None),
    };
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.boosts = boosts;
        state.disabled = disabled;
        state.file_path = file_path;
    });
}

fn load_from_path(path: &Path) -> (Boosts, BTreeSet<String>) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (Boosts::new(), BTreeSet::new());
        }
        Err(error) => {
            log::warn!("boosts.json could not be read: {error}; starting empty");
            return (Boosts::new(), BTreeSet::new());
        }
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        log::warn!("boosts.json is not valid JSON; starting empty");
        return (Boosts::new(), BTreeSet::new());
    };

    // Envelope format: `{"format_version": 1, "boosts": {...}, "disabled": [...]}`.
    if let Some(boosts_value) = value.get("boosts") {
        if value.get("format_version").and_then(Value::as_u64) != Some(STORAGE_FORMAT_VERSION) {
            log::warn!("boosts.json has an unsupported format version; starting empty");
            return (Boosts::new(), BTreeSet::new());
        }
        let boosts = match Boosts::from_json(&boosts_value.to_string()) {
            Ok(boosts) => boosts,
            Err(error) => {
                log::warn!("boosts.json boosts payload was invalid: {error}; starting empty");
                return (Boosts::new(), BTreeSet::new());
            }
        };
        let disabled = value
            .get("disabled")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<BTreeSet<_>>()
            })
            .unwrap_or_default();
        return (boosts, disabled);
    }

    // Bare `mercury_boosts::Boosts` JSON document fallback.
    match Boosts::from_json(&text) {
        Ok(boosts) => (boosts, BTreeSet::new()),
        Err(error) => {
            log::warn!("boosts.json could not be loaded: {error}; starting empty");
            (Boosts::new(), BTreeSet::new())
        }
    }
}

fn persist(state: &State) -> Result<(), String> {
    let Some(path) = &state.file_path else {
        return Ok(());
    };
    let boosts_json = state.boosts.to_json().map_err(|error| error.to_string())?;
    let boosts_value: Value = serde_json::from_str(&boosts_json)
        .map_err(|error| format!("failed to parse serialised boosts: {error}"))?;
    let disabled: Vec<&str> = state.disabled.iter().map(String::as_str).collect();
    let envelope = json!({
        "format_version": STORAGE_FORMAT_VERSION,
        "boosts": boosts_value,
        "disabled": disabled,
    });
    let mut bytes = serde_json::to_vec_pretty(&envelope)
        .map_err(|error| format!("failed to serialise boosts file: {error}"))?;
    bytes.push(b'\n');
    write_private_atomic(path, &bytes)
        .map_err(|error| format!("failed to save {}: {error}", path.display()))
}

fn parse_site(host: &str) -> Result<Site, String> {
    let trimmed = host.trim();
    let site = if let Some(rest) = trimmed.strip_prefix("*.") {
        Site::with_subdomains(rest)
    } else {
        Site::new(trimmed)
    };
    site.map_err(|error| error.to_string())
}

fn script_source_for_site(boosts: &Boosts, site: &Site) -> String {
    boosts
        .user_scripts()
        .filter(|script| matches!(&script.scope, Scope::Site(target) if target == site))
        .map(|script| script.source.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn remove_scripts_for_site(boosts: &mut Boosts, site: &Site) -> bool {
    let indices: Vec<usize> = boosts
        .user_scripts()
        .enumerate()
        .filter_map(|(index, script)| {
            matches!(&script.scope, Scope::Site(target) if target == site).then_some(index)
        })
        .collect();
    let removed = !indices.is_empty();
    for index in indices.into_iter().rev() {
        boosts.remove_user_script(index);
    }
    removed
}

/// Lists all saved per-site Boosts in insertion order.
pub(crate) fn list_boosts() -> Vec<BoostSummary> {
    STATE.with(|state| {
        let state = state.borrow();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for record in state.boosts.records() {
            let key = record.site.to_string();
            seen.insert(key.clone());
            out.push(BoostSummary {
                host: key.clone(),
                css: record.css.clone(),
                js: script_source_for_site(&state.boosts, &record.site),
                enabled: !state.disabled.contains(&key),
                zapped_count: record.zapped.len(),
            });
        }
        // Include any site-scoped user scripts that do not have a BoostRecord yet.
        for script in state.boosts.user_scripts() {
            if let Scope::Site(site) = &script.scope {
                let key = site.to_string();
                if seen.insert(key.clone()) {
                    out.push(BoostSummary {
                        host: key.clone(),
                        css: String::new(),
                        js: script_source_for_site(&state.boosts, site),
                        enabled: !state.disabled.contains(&key),
                        zapped_count: 0,
                    });
                }
            }
        }
        out
    })
}

/// Looks up one saved Boost by host (`example.com` or `*.example.com`).
pub(crate) fn boost_for_host(host: &str) -> Option<BoostSummary> {
    let site = parse_site(host).ok()?;
    let target = site.to_string();
    list_boosts().into_iter().find(|boost| boost.host == target)
}

/// Creates or updates the Boost for `host` with custom `css`, `js`, and `enabled` state.
pub(crate) fn save_boost(host: &str, css: &str, js: &str, enabled: bool) -> Result<(), String> {
    let site = parse_site(host)?;
    let key = site.to_string();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let mut candidate = state.boosts.clone();
        candidate
            .set_css(&site, css)
            .map_err(|error| error.to_string())?;
        remove_scripts_for_site(&mut candidate, &site);
        if !js.trim().is_empty() {
            let script = UserScript {
                scope: Scope::Site(site.clone()),
                name: format!("boost:{key}"),
                source: js.to_owned(),
                run_at: BoostRunAt::DocumentEnd,
            };
            candidate
                .add_user_script(script)
                .map_err(|error| error.to_string())?;
        }
        let mut disabled = state.disabled.clone();
        if enabled {
            disabled.remove(&key);
        } else {
            disabled.insert(key);
        }

        let prev_boosts = std::mem::replace(&mut state.boosts, candidate);
        let prev_disabled = std::mem::replace(&mut state.disabled, disabled);
        if let Err(error) = persist(&state) {
            state.boosts = prev_boosts;
            state.disabled = prev_disabled;
            return Err(error);
        }
        Ok(())
    })
}

/// Enables or disables an existing Boost for `host`.
pub(crate) fn toggle_boost(host: &str, enabled: bool) -> Result<(), String> {
    let site = parse_site(host)?;
    let key = site.to_string();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let exists = state.boosts.record(&site).is_some()
            || state
                .boosts
                .user_scripts()
                .any(|script| matches!(&script.scope, Scope::Site(target) if target == &site));
        if !exists {
            return Err(format!("no boost found for {key}"));
        }
        let prev_disabled = state.disabled.clone();
        if enabled {
            state.disabled.remove(&key);
        } else {
            state.disabled.insert(key);
        }
        if let Err(error) = persist(&state) {
            state.disabled = prev_disabled;
            return Err(error);
        }
        Ok(())
    })
}

/// Removes the Boost (CSS, zapped selectors, and JS) for `host`.
pub(crate) fn remove_boost(host: &str) -> Result<(), String> {
    let site = parse_site(host)?;
    let key = site.to_string();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let mut candidate = state.boosts.clone();
        let removed_record = candidate.remove_record(&site);
        let removed_scripts = remove_scripts_for_site(&mut candidate, &site);
        if !removed_record && !removed_scripts {
            return Err(format!("no boost found for {key}"));
        }
        let mut disabled = state.disabled.clone();
        disabled.remove(&key);

        let prev_boosts = std::mem::replace(&mut state.boosts, candidate);
        let prev_disabled = std::mem::replace(&mut state.disabled, disabled);
        if let Err(error) = persist(&state) {
            state.boosts = prev_boosts;
            state.disabled = prev_disabled;
            return Err(error);
        }
        Ok(())
    })
}

/// Adds a zapped CSS selector to `host`'s Boost. Returns `true` if newly added.
pub(crate) fn add_zap_selector(host: &str, selector: &str) -> Result<bool, String> {
    let site = parse_site(host)?;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let mut candidate = state.boosts.clone();
        let added = candidate
            .add_zap(&site, selector)
            .map_err(|error| error.to_string())?;
        if !added {
            return Ok(false);
        }
        let prev = std::mem::replace(&mut state.boosts, candidate);
        if let Err(error) = persist(&state) {
            state.boosts = prev;
            return Err(error);
        }
        Ok(true)
    })
}

/// Removes a zapped CSS selector from `host`'s Boost. Returns `true` if it was present.
pub(crate) fn remove_zap_selector(host: &str, selector: &str) -> Result<bool, String> {
    let site = parse_site(host)?;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let mut candidate = state.boosts.clone();
        let removed = candidate.remove_zap(&site, selector);
        if !removed {
            return Ok(false);
        }
        let prev = std::mem::replace(&mut state.boosts, candidate);
        if let Err(error) = persist(&state) {
            state.boosts = prev;
            return Err(error);
        }
        Ok(true)
    })
}

/// Builds engine-ready [`InjectionSpec`] registrations for every matching enabled Boost script on
/// `url` using [`mercury_userscripts::to_injection`].
pub(crate) fn injection_specs_for_url(url: &str) -> Vec<InjectionSpec> {
    let Some((parsed, host)) = web_url_and_host(url) else {
        return Vec::new();
    };
    let _ = parsed;
    STATE.with(|state| {
        let state = state.borrow();
        let active = active_boosts_view(&state.boosts, &state.disabled);
        let mut specs = Vec::new();
        let mut next_id = 1_u64;
        for when in [
            BoostRunAt::DocumentStart,
            BoostRunAt::DocumentEnd,
            BoostRunAt::Idle,
        ] {
            for script in active.scripts_for(&host, when) {
                let entry = build_userscript_entry(EntryId(next_id), script);
                next_id += 1;
                specs.push(to_injection(&entry));
            }
        }
        specs
    })
}

/// Compiles all matching enabled Boosts (CSS, zapped selectors, fonts, and JS) for `url` into
/// safe JavaScript injection snippets ready to evaluate in the page.
///
/// Disabled boosts and non-`http(s)` URLs produce an empty list. Any UserStyle CSS with
/// `@-moz-document` targets is checked via [`mercury_userscripts::style::parse_style_metadata`],
/// and every script is normalized through [`mercury_userscripts::to_injection`].
pub(crate) fn injection_scripts_for_url(url: &str) -> Vec<String> {
    let Some((parsed, host)) = web_url_and_host(url) else {
        return Vec::new();
    };
    let full_url = parsed.as_str();

    STATE.with(|state| {
        let state = state.borrow();
        let active = active_boosts_view(&state.boosts, &state.disabled);
        let mut compiled = Vec::new();

        // 1. Assemble matching enabled CSS, honouring optional UserStyle `@-moz-document` targets.
        let mut css_parts = Vec::new();
        let raw_css = active.css_for(&host);
        if !raw_css.trim().is_empty() && style_targets_match(&raw_css, full_url, &host) {
            css_parts.push(raw_css);
        }
        for selector in active.zapped_for(&host) {
            css_parts.push(format!("{selector} {{ display: none !important; }}"));
        }
        let combined_css = css_parts.join("\n");
        if !combined_css.trim().is_empty()
            && let Some(script) = compile_css_injection(&combined_css)
        {
            compiled.push(script);
        }

        // 2. Compile matching enabled JS scripts via `mercury_userscripts::to_injection`.
        let mut next_id = 1_u64;
        for when in [
            BoostRunAt::DocumentStart,
            BoostRunAt::DocumentEnd,
            BoostRunAt::Idle,
        ] {
            for script in active.scripts_for(&host, when) {
                let entry = build_userscript_entry(EntryId(next_id), script);
                next_id += 1;
                let spec = to_injection(&entry);
                if !spec.source.trim().is_empty() {
                    compiled.push(compile_js_injection(&spec));
                }
            }
        }

        compiled
    })
}

fn web_url_and_host(url: &str) -> Option<(Url, String)> {
    let parsed = Url::parse(url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed
        .host_str()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some((parsed, host))
}

fn active_boosts_view(boosts: &Boosts, disabled: &BTreeSet<String>) -> Boosts {
    let mut active = Boosts::new();
    for style in boosts.user_styles() {
        let off = match &style.scope {
            Scope::Everywhere => false,
            Scope::Site(site) => disabled.contains(&site.to_string()),
        };
        if !off {
            let _ = active.add_user_style(style.clone());
        }
    }
    for record in boosts.records() {
        if disabled.contains(&record.site.to_string()) {
            continue;
        }
        let _ = active.set_css(&record.site, &record.css);
        for selector in &record.zapped {
            let _ = active.add_zap(&record.site, selector);
        }
        if let Some(font) = &record.font {
            let _ = active.set_font(&record.site, Some(font.clone()));
        }
    }
    for script in boosts.user_scripts() {
        let off = match &script.scope {
            Scope::Everywhere => false,
            Scope::Site(site) => disabled.contains(&site.to_string()),
        };
        if !off {
            let _ = active.add_user_script(script.clone());
        }
    }
    active
}

fn style_targets_match(css: &str, url: &str, host: &str) -> bool {
    let Ok(meta) = parse_style_metadata(css) else {
        // Plain CSS without UserStyle / `@-moz-document` metadata applies directly to the host.
        return true;
    };
    style_metadata_matches(&meta, url, host)
}

fn style_metadata_matches(meta: &StyleMetadata, url: &str, host: &str) -> bool {
    let has_any_target =
        !meta.domains.is_empty() || !meta.urls.is_empty() || !meta.url_prefixes.is_empty();
    if !has_any_target {
        return true;
    }
    let domain_hit = meta.domains.iter().any(|domain| {
        let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
        !domain.is_empty() && (host == domain || host.ends_with(&format!(".{domain}")))
    });
    let url_hit = meta.urls.iter().any(|target| target == url);
    let prefix_hit = meta
        .url_prefixes
        .iter()
        .any(|prefix| !prefix.is_empty() && url.starts_with(prefix));
    domain_hit || url_hit || prefix_hit
}

fn build_userscript_entry(id: EntryId, script: &UserScript) -> UserScriptEntry {
    let metadata = parse_script_metadata(&script.source).unwrap_or_else(|_| {
        let matches = match &script.scope {
            Scope::Everywhere => vec!["<all_urls>".to_owned()],
            Scope::Site(site) => {
                if site.include_subdomains() {
                    vec![format!("*://*.{}/*", site.host())]
                } else {
                    vec![format!("*://{}/*", site.host())]
                }
            }
        };
        ScriptMetadata {
            name: script.name.clone(),
            matches,
            run_at: match script.run_at {
                BoostRunAt::DocumentStart => ScriptRunAt::DocumentStart,
                BoostRunAt::DocumentEnd => ScriptRunAt::DocumentEnd,
                BoostRunAt::Idle => ScriptRunAt::DocumentIdle,
            },
            inject_into: InjectInto::ContentScript,
            ..ScriptMetadata::default()
        }
    });
    UserScriptEntry {
        id,
        enabled: true,
        source: script.source.clone(),
        metadata,
        site_off: BTreeSet::new(),
        installed_from: None,
    }
}

fn compile_css_injection(css: &str) -> Option<String> {
    let escaped = serde_json::to_string(css)
        .ok()?
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    Some(format!(
        "(() => {{\n\
         const css = {escaped};\n\
         const style = document.createElement('style');\n\
         style.setAttribute('data-mercury-boost', 'true');\n\
         style.textContent = css;\n\
         (document.head || document.documentElement).appendChild(style);\n\
         }})();"
    ))
}

fn compile_js_injection(spec: &InjectionSpec) -> String {
    format!(
        "(function() {{\n\"use strict\";\n{}\n}})();",
        spec.source.trim()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_and_atomic_persistence_round_trip() {
        let dir = tempfile::tempdir().expect("temp profile");
        install(Some(dir.path()));
        assert!(list_boosts().is_empty());

        save_boost(
            "Example.COM.",
            "body { background: #111; }",
            "document.title = 'Boosted';",
            true,
        )
        .expect("saves boost");

        let boosts = list_boosts();
        assert_eq!(boosts.len(), 1);
        assert_eq!(boosts[0].host, "example.com");
        assert_eq!(boosts[0].css, "body { background: #111; }");
        assert_eq!(boosts[0].js, "document.title = 'Boosted';");
        assert!(boosts[0].enabled);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.path().join(BOOSTS_FILE_NAME))
                .expect("boosts.json exists")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Toggle off and reload from disk to verify persistence.
        toggle_boost("example.com", false).expect("disables boost");
        install(Some(dir.path()));
        let reloaded = boost_for_host("example.com").expect("reloaded");
        assert!(!reloaded.enabled);
        assert_eq!(reloaded.css, "body { background: #111; }");
        assert_eq!(reloaded.js, "document.title = 'Boosted';");

        // Remove and reload.
        remove_boost("example.com").expect("removes boost");
        install(Some(dir.path()));
        assert!(list_boosts().is_empty());
        assert!(remove_boost("example.com").is_err());
        assert!(toggle_boost("example.com", true).is_err());
    }

    #[test]
    fn host_matching_subdomain_rules_and_disabled_skip() {
        install(None);
        save_boost(
            "*.docs.example.org",
            "main { max-width: 72ch; }",
            "console.log('docs');",
            true,
        )
        .expect("saves wildcard boost");
        save_boost("exact.example.net", "a { color: orange; }", "", true)
            .expect("saves exact boost");
        save_boost(
            "off.example.com",
            "body { display: none; }",
            "alert(1);",
            false,
        )
        .expect("saves disabled boost");

        // Subdomain match includes apex and subdomains, never a suffix collision.
        let sub_scripts = injection_scripts_for_url("https://api.docs.example.org/v1");
        assert_eq!(sub_scripts.len(), 2);
        assert!(sub_scripts[0].contains("data-mercury-boost"));
        assert!(sub_scripts[0].contains("max-width: 72ch"));
        assert!(sub_scripts[1].contains("console.log('docs');"));
        assert!(!injection_scripts_for_url("https://docs.example.org/").is_empty());
        assert!(injection_scripts_for_url("https://notdocs.example.org/").is_empty());

        // Exact host does not match subdomains.
        assert_eq!(
            injection_scripts_for_url("https://exact.example.net/page").len(),
            1
        );
        assert!(injection_scripts_for_url("https://sub.exact.example.net/").is_empty());

        // Disabled boost produces nothing; non-web schemes produce nothing.
        assert!(injection_scripts_for_url("https://off.example.com/").is_empty());
        assert!(injection_scripts_for_url("about:blank").is_empty());
        assert!(injection_scripts_for_url("mercury-reader:1").is_empty());

        // Re-enabling activates injection.
        toggle_boost("off.example.com", true).expect("enables");
        assert_eq!(
            injection_scripts_for_url("https://off.example.com/").len(),
            2
        );
    }

    #[test]
    fn css_escaping_zapped_selectors_and_userscript_specs_are_safe() {
        install(None);
        save_boost(
            "safe.example",
            "body::after { content: \"</style>'\\n\"; }",
            "// ==UserScript==\n// @name Test\n// @match https://safe.example/*\n// ==/UserScript==\nwindow.boosted = 1;",
            true,
        )
        .expect("saves boost");
        assert!(add_zap_selector("safe.example", ".cookie-banner").expect("adds zap"));
        assert!(!add_zap_selector("safe.example", ".cookie-banner").expect("dedupes zap"));
        assert!(add_zap_selector("safe.example", "bad { selector }").is_err());

        let scripts = injection_scripts_for_url("https://safe.example/home");
        assert_eq!(scripts.len(), 2);
        assert!(scripts[0].contains(".cookie-banner { display: none !important; }"));
        // CSS is JSON-encoded into a string literal, never unescaped markup.
        assert!(scripts[0].contains("style.textContent = css;"));

        let specs = injection_specs_for_url("https://safe.example/home");
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].matches, vec!["https://safe.example/*"]);

        assert!(remove_zap_selector("safe.example", ".cookie-banner").expect("removes zap"));
        assert_eq!(boost_for_host("safe.example").unwrap().zapped_count, 0);
    }

    #[test]
    fn rejects_invalid_hosts_and_nul_payloads() {
        install(None);
        assert!(save_boost("", "body {}", "", true).is_err());
        assert!(save_boost("not a host", "body {}", "", true).is_err());
        assert!(save_boost("example.com", "body { \0 }", "", true).is_err());
        assert!(save_boost("example.com", "", "const x = '\0';", true).is_err());
        assert!(list_boosts().is_empty());
    }
}
