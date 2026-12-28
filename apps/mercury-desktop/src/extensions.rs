// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Desktop browser extensions and Declarative Net Request (DNR) manager.
//!
//! Combines `mercury-extensions` (MV3 manifest validation, CRX3 verification, permission
//! summaries, surface blocking), `mercury-dnr` (static DNR ruleset parsing, budget enforcement,
//! and multi-extension verdict merging), and `mercury-userscripts` (compiling extension content
//! scripts and stylesheets into `InjectionSpec` registrations).
//!
//! Installed extension metadata and enabled/disabled flags persist atomically to
//! `<profile_root>/extensions/registry.json` (mode `0600` on Unix). Private runs never read or
//! write disk state.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use mercury_dnr::evaluator::{Evaluator, FrameState};
use mercury_dnr::limits::{
    ExtensionBudget, Limits as DnrLimits, RulesetStats, check_extension_budget,
};
use mercury_dnr::request::{RequestMetadata, ResourceType};
use mercury_dnr::rule::{ParsedRuleset, RulesetKind, parse_ruleset};
use mercury_dnr::verdict::{RulesetId, merge_verdicts};
use mercury_extensions::archive::Limits as ArchiveLimits;
use mercury_extensions::crx::CrxPolicy;
use mercury_extensions::id::ExtensionId;
use mercury_extensions::install::{InstallOptions, commit_install, plan_crx, plan_unpacked};
use mercury_extensions::manifest::{
    ContentScriptWorld, Manifest, ManifestLimits, RunAt as ManifestRunAt,
};
use mercury_extensions::match_pattern::MatchPatternSet;
use mercury_extensions::permissions::{
    ManifestPermissions, SurfaceClass, classify_surface, install_warnings,
};
use mercury_userscripts::{
    CssOrigin, EntryId, InjectInto, InjectionSpec, RunAt as UserscriptRunAt, ScriptMetadata,
    UserScriptEntry, World, parse_script_metadata, parse_style_metadata, to_injection,
};
use serde_json::{Value, json};
use url::Url;

const REGISTRY_VERSION: u64 = 1;
const EXTENSIONS_SUBDIR: &str = "extensions";
const REGISTRY_FILE_NAME: &str = "registry.json";
const UNPACKED_SUBDIR: &str = "unpacked";
/// Maximum size of a single extension content script or stylesheet (4 MiB).
const MAX_CONTENT_SCRIPT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum URL length matched against content-script globs (matches `mercury-extensions`).
const MAX_GLOB_URL_BYTES: usize = 64 * 1024;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Summary of an installed extension for Settings and diagnostic views.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExtensionSummary {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) description: String,
    pub(crate) enabled: bool,
    pub(crate) permission_labels: Vec<String>,
}

struct CompiledContentScript {
    matches: MatchPatternSet,
    exclude_matches: MatchPatternSet,
    include_globs: Vec<String>,
    exclude_globs: Vec<String>,
    spec: InjectionSpec,
}

impl CompiledContentScript {
    fn matches_url(&self, url: &Url) -> bool {
        if !self.matches.matches(url) || self.exclude_matches.matches(url) {
            return false;
        }
        let text = url.as_str();
        if text.len() > MAX_GLOB_URL_BYTES {
            return false;
        }
        if !self.include_globs.is_empty()
            && !self
                .include_globs
                .iter()
                .any(|glob| content_glob_matches(glob, text))
        {
            return false;
        }
        if self
            .exclude_globs
            .iter()
            .any(|glob| content_glob_matches(glob, text))
        {
            return false;
        }
        true
    }
}

struct LoadedExtension {
    id: ExtensionId,
    name: String,
    version: String,
    description: String,
    enabled: bool,
    install_order: u64,
    root_dir: PathBuf,
    /// True when the files were extracted by Mercury into `<profile>/extensions/unpacked/<id>`.
    managed_copy: bool,
    permission_labels: Vec<String>,
    dnr_evaluator: Evaluator,
    content_scripts: Vec<CompiledContentScript>,
}

impl LoadedExtension {
    fn summary(&self) -> ExtensionSummary {
        ExtensionSummary {
            id: self.id.as_str().to_owned(),
            name: self.name.clone(),
            version: self.version.clone(),
            description: self.description.clone(),
            enabled: self.enabled,
            permission_labels: self.permission_labels.clone(),
        }
    }
}

struct RegistryEntry {
    id: String,
    path: PathBuf,
    enabled: bool,
    install_order: u64,
    managed_copy: bool,
}

/// Manages installed extensions, their compiled `mercury-dnr` evaluators, and content scripts.
#[derive(Default)]
pub(crate) struct ExtensionsState {
    extensions_dir: Option<PathBuf>,
    registry_path: Option<PathBuf>,
    private: bool,
    next_install_order: u64,
    extensions: Vec<LoadedExtension>,
}

#[allow(dead_code)]
impl ExtensionsState {
    /// Creates a new state, loading persisted extensions from `<profile_root>/extensions/registry.json`
    /// when `profile_root` is provided and `private` is false.
    pub(crate) fn new(profile_root: Option<&Path>, private: bool) -> Self {
        if private {
            return Self {
                extensions_dir: None,
                registry_path: None,
                private: true,
                next_install_order: 1,
                extensions: Vec::new(),
            };
        }

        let extensions_dir = profile_root.map(|root| root.join(EXTENSIONS_SUBDIR));
        let registry_path = extensions_dir
            .as_ref()
            .map(|dir| dir.join(REGISTRY_FILE_NAME));

        let mut state = Self {
            extensions_dir,
            registry_path,
            private: false,
            next_install_order: 1,
            extensions: Vec::new(),
        };
        state.load_persisted();
        state
    }

    /// Lists all installed extensions in install order.
    pub(crate) fn list_extensions(&self) -> Vec<ExtensionSummary> {
        self.extensions
            .iter()
            .map(LoadedExtension::summary)
            .collect()
    }

    /// Validates and loads an unpacked extension directory, compiles its DNR rulesets and content
    /// scripts, and persists the registry.
    pub(crate) fn load_unpacked(&mut self, dir: &Path) -> Result<ExtensionSummary, String> {
        let canonical = fs::canonicalize(dir)
            .map_err(|error| format!("cannot open extension folder: {error}"))?;
        let mut options = install_options()?;
        options.manifest_limits.allow_localhost_csp = true;
        let plan = plan_unpacked(&canonical, &options).map_err(|error| error.to_string())?;
        let id = plan.id.unwrap_or_else(|| derive_unpacked_id(&canonical));
        let install_order = self.allocate_install_order(id.as_str());
        let enabled = self
            .extensions
            .iter()
            .find(|ext| ext.id == id)
            .is_none_or(|ext| ext.enabled);

        let loaded =
            compile_loaded_extension(id, plan.manifest, canonical, enabled, install_order, false)?;
        let summary = loaded.summary();
        self.upsert_loaded(loaded);
        self.persist()?;
        Ok(summary)
    }

    /// Verifies and installs a signed CRX3 archive using `mercury-extensions`, extracts it into
    /// the profile's extensions directory, compiles its DNR rulesets and content scripts, and
    /// persists the registry.
    pub(crate) fn load_crx(&mut self, crx_path: &Path) -> Result<ExtensionSummary, String> {
        let limits = ArchiveLimits::default();
        let bytes = read_file_capped(crx_path, limits.max_package_bytes)?;
        let options = install_options()?;
        let plan =
            plan_crx(&bytes, &CrxPolicy::Developer, &options).map_err(|error| error.to_string())?;
        let id = plan
            .id
            .clone()
            .ok_or_else(|| "CRX archive has no verified extension id".to_owned())?;

        let dest = self.crx_extract_dir(&id)?;
        if dest.exists() {
            fs::remove_dir_all(&dest)
                .map_err(|error| format!("cannot replace existing extension directory: {error}"))?;
        }
        commit_install(&plan, &dest).map_err(|error| error.to_string())?;

        let canonical = fs::canonicalize(&dest)
            .map_err(|error| format!("cannot resolve extracted dir: {error}"))?;
        let install_order = self.allocate_install_order(id.as_str());
        let enabled = self
            .extensions
            .iter()
            .find(|ext| ext.id == id)
            .is_none_or(|ext| ext.enabled);

        let loaded = match compile_loaded_extension(
            id,
            plan.manifest,
            canonical,
            enabled,
            install_order,
            true,
        ) {
            Ok(loaded) => loaded,
            Err(error) => {
                let _ = fs::remove_dir_all(&dest);
                return Err(error);
            }
        };
        let summary = loaded.summary();
        self.upsert_loaded(loaded);
        self.persist()?;
        Ok(summary)
    }

    /// Enables or disables an installed extension and updates `registry.json`.
    pub(crate) fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let Some(extension) = self.extensions.iter_mut().find(|ext| ext.id.as_str() == id) else {
            return Err(format!("extension `{id}` is not installed"));
        };
        extension.enabled = enabled;
        self.persist()
    }

    /// Uninstalls an extension, cleans up any managed CRX extraction directory, and updates
    /// `registry.json`.
    pub(crate) fn remove_extension(&mut self, id: &str) -> Result<(), String> {
        let Some(position) = self.extensions.iter().position(|ext| ext.id.as_str() == id) else {
            return Err(format!("extension `{id}` is not installed"));
        };
        let removed = self.extensions.remove(position);
        if removed.managed_copy
            && let Some(unpacked_root) = self
                .extensions_dir
                .as_ref()
                .map(|d| d.join(UNPACKED_SUBDIR))
            && let Ok(canonical_root) = fs::canonicalize(&unpacked_root)
            && removed.root_dir.starts_with(&canonical_root)
        {
            let _ = fs::remove_dir_all(&removed.root_dir);
        }
        self.persist()
    }

    /// Evaluates all enabled extensions' compiled `mercury-dnr` rulesets against a network request
    /// and returns `true` if the merged verdict blocks the request.
    pub(crate) fn should_block_request(
        &self,
        url: &str,
        initiator: Option<&str>,
        resource_type: &str,
    ) -> bool {
        let Ok(parsed_url) = Url::parse(url) else {
            return false;
        };
        let mut metadata = RequestMetadata::new(
            parsed_url.clone(),
            "GET",
            parse_resource_type(resource_type),
        );
        if let Some(init) = initiator.map(str::trim).filter(|value| !value.is_empty()) {
            metadata = metadata.with_initiator(init).with_top_level_site(init);
            if let Some(third_party) = compute_is_third_party(&parsed_url, init) {
                metadata = metadata.with_third_party(third_party);
            }
        }
        let frame = FrameState::new();
        let verdicts = self.extensions.iter().filter(|ext| ext.enabled).map(|ext| {
            (
                ext.install_order,
                ext.dnr_evaluator.evaluate(&metadata, &frame),
            )
        });
        merge_verdicts(verdicts).is_block()
    }

    /// Collects injectable JavaScript sources (including CSS wrapped as style-tag injection) from
    /// all enabled extensions whose content scripts match `url`.
    pub(crate) fn content_scripts_for_url(&self, url: &str) -> Vec<String> {
        let Ok(parsed_url) = Url::parse(url) else {
            return Vec::new();
        };
        if matches!(
            classify_surface(&parsed_url, None, true),
            SurfaceClass::Blocked(_)
        ) {
            return Vec::new();
        }
        let mut scripts = Vec::new();
        for extension in self.extensions.iter().filter(|ext| ext.enabled) {
            for script in &extension.content_scripts {
                if script.matches_url(&parsed_url) {
                    scripts.push(script.spec.source.clone());
                }
            }
        }
        scripts
    }

    fn allocate_install_order(&mut self, id: &str) -> u64 {
        if let Some(existing) = self.extensions.iter().find(|ext| ext.id.as_str() == id) {
            return existing.install_order;
        }
        let order = self.next_install_order.max(1);
        self.next_install_order = order.saturating_add(1);
        order
    }

    fn upsert_loaded(&mut self, loaded: LoadedExtension) {
        if let Some(existing) = self.extensions.iter_mut().find(|ext| ext.id == loaded.id) {
            *existing = loaded;
        } else {
            self.extensions.push(loaded);
        }
    }

    fn crx_extract_dir(&self, id: &ExtensionId) -> Result<PathBuf, String> {
        if let Some(extensions_dir) = &self.extensions_dir {
            let unpacked_root = extensions_dir.join(UNPACKED_SUBDIR);
            ensure_private_dir(&unpacked_root)?;
            return Ok(unpacked_root.join(id.host_label()));
        }
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "mercury-ext-{}-{seq}-{}",
            std::process::id(),
            id.host_label()
        ));
        Ok(dir)
    }

    fn load_persisted(&mut self) {
        let Some(path) = self.registry_path.clone() else {
            return;
        };
        let (next_order, entries) = match read_registry(&path) {
            Ok(Some(data)) => data,
            Ok(None) => return,
            Err(error) => {
                log::warn!("extensions: could not read {}: {error}", path.display());
                return;
            }
        };
        self.next_install_order = next_order.max(1);
        for entry in entries {
            let Ok(canonical) = fs::canonicalize(&entry.path) else {
                log::warn!(
                    "extensions: skipping `{}` because {} is unavailable",
                    entry.id,
                    entry.path.display()
                );
                continue;
            };
            let Ok(mut options) = install_options() else {
                continue;
            };
            options.manifest_limits.allow_localhost_csp = !entry.managed_copy;
            let plan = match plan_unpacked(&canonical, &options) {
                Ok(plan) => plan,
                Err(error) => {
                    log::warn!("extensions: skipping `{}`: {error}", entry.id);
                    continue;
                }
            };
            let id = ExtensionId::parse(&entry.id)
                .ok()
                .or(plan.id)
                .unwrap_or_else(|| derive_unpacked_id(&canonical));
            let order = if entry.install_order > 0 {
                entry.install_order
            } else {
                self.allocate_install_order(id.as_str())
            };
            self.next_install_order = self.next_install_order.max(order.saturating_add(1));
            match compile_loaded_extension(
                id,
                plan.manifest,
                canonical,
                entry.enabled,
                order,
                entry.managed_copy,
            ) {
                Ok(loaded) => self.upsert_loaded(loaded),
                Err(error) => {
                    log::warn!("extensions: failed to compile `{}`: {error}", entry.id);
                }
            }
        }
    }

    fn persist(&self) -> Result<(), String> {
        if self.private {
            return Ok(());
        }
        let Some(path) = &self.registry_path else {
            return Ok(());
        };
        write_registry(path, self.next_install_order, &self.extensions)
    }
}

thread_local! {
    static STATE: RefCell<ExtensionsState> = RefCell::new(ExtensionsState::default());
}

/// Initializes the desktop extensions manager for the active profile.
#[allow(dead_code)]
pub(crate) fn install(profile_root: Option<&Path>, private: bool) {
    let state = ExtensionsState::new(profile_root, private);
    log::info!(
        "extensions: initialized ({} extension(s), persistent={})",
        state.extensions.len(),
        state.registry_path.is_some()
    );
    STATE.with(|slot| {
        *slot.borrow_mut() = state;
    });
}

/// Lists all installed extensions.
#[allow(dead_code)]
pub(crate) fn list_extensions() -> Vec<ExtensionSummary> {
    STATE.with(|slot| slot.borrow().list_extensions())
}

/// Validates, compiles, and installs an unpacked extension directory.
#[allow(dead_code)]
pub(crate) fn load_unpacked(dir: &Path) -> Result<ExtensionSummary, String> {
    STATE.with(|slot| slot.borrow_mut().load_unpacked(dir))
}

/// Verifies, extracts, compiles, and installs a CRX3 extension archive.
#[allow(dead_code)]
pub(crate) fn load_crx(path: &Path) -> Result<ExtensionSummary, String> {
    STATE.with(|slot| slot.borrow_mut().load_crx(path))
}

/// Enables or disables an installed extension by id.
#[allow(dead_code)]
pub(crate) fn set_enabled(id: &str, enabled: bool) -> Result<(), String> {
    STATE.with(|slot| slot.borrow_mut().set_enabled(id, enabled))
}

/// Removes an installed extension by id.
#[allow(dead_code)]
pub(crate) fn remove_extension(id: &str) -> Result<(), String> {
    STATE.with(|slot| slot.borrow_mut().remove_extension(id))
}

/// Returns `true` if any enabled extension's compiled `mercury-dnr` ruleset blocks the request.
#[allow(dead_code)]
pub(crate) fn should_block_request(
    url: &str,
    initiator: Option<&str>,
    resource_type: &str,
) -> bool {
    STATE.with(|slot| {
        slot.borrow()
            .should_block_request(url, initiator, resource_type)
    })
}

/// Returns matching content scripts (and CSS wrapped as style injectors) for `url`.
#[allow(dead_code)]
pub(crate) fn content_scripts_for_url(url: &str) -> Vec<String> {
    STATE.with(|slot| slot.borrow().content_scripts_for_url(url))
}

// ---- compilation, DNR, userscripts, and persistence helpers -------------------------------------

fn install_options() -> Result<InstallOptions, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let mut options = InstallOptions::new(now).map_err(|error| error.to_string())?;
    options.manifest_limits = ManifestLimits::default();
    Ok(options)
}

fn derive_unpacked_id(canonical_dir: &Path) -> ExtensionId {
    ExtensionId::from_public_key_der(canonical_dir.to_string_lossy().as_bytes())
}

fn permission_labels_for(manifest: &Manifest) -> Vec<String> {
    let warning_set = ManifestPermissions::from(manifest).warning_set();
    let mut labels: Vec<String> = install_warnings(&warning_set, manifest.kind)
        .into_iter()
        .map(|warning| warning.text)
        .collect();
    if labels.is_empty() && !manifest.permissions.is_empty() {
        labels = manifest
            .permissions
            .iter()
            .map(|permission| permission.name().to_owned())
            .collect();
    }
    labels
}

fn compile_loaded_extension(
    id: ExtensionId,
    manifest: Manifest,
    root_dir: PathBuf,
    enabled: bool,
    install_order: u64,
    managed_copy: bool,
) -> Result<LoadedExtension, String> {
    let permission_labels = permission_labels_for(&manifest);
    let dnr_evaluator = compile_dnr(&id, &manifest, &root_dir)?;
    let content_scripts = compile_content_scripts(&id, &manifest, &root_dir)?;

    Ok(LoadedExtension {
        id,
        name: manifest.name,
        version: manifest.version,
        description: manifest.description.unwrap_or_default(),
        enabled,
        install_order,
        root_dir,
        managed_copy,
        permission_labels,
        dnr_evaluator,
        content_scripts,
    })
}

fn compile_dnr(
    id: &ExtensionId,
    manifest: &Manifest,
    root_dir: &Path,
) -> Result<Evaluator, String> {
    let limits = DnrLimits::default();
    let mut enabled_rulesets: Vec<(RulesetId, ParsedRuleset)> = Vec::new();
    let mut enabled_stats: Vec<RulesetStats> = Vec::new();

    for resource in &manifest.dnr_rule_resources {
        let bytes = read_extension_file_bytes(root_dir, &resource.path, limits.max_ruleset_bytes)?;
        let parsed = parse_ruleset(&bytes, RulesetKind::Static, &limits)
            .map_err(|error| format!("DNR ruleset `{}`: {error}", resource.id))?;
        if resource.enabled {
            enabled_stats.push(parsed.stats());
            enabled_rulesets.push((RulesetId::Static(resource.id.clone()), parsed));
        }
    }

    check_extension_budget(
        &limits,
        &ExtensionBudget {
            declared_static_rulesets: manifest.dnr_rule_resources.len(),
            enabled_static: &enabled_stats,
            dynamic: RulesetStats::default(),
            session: RulesetStats::default(),
            extra_static_rules: 0,
        },
    )
    .map_err(|error| format!("DNR ruleset budget exceeded: {error}"))?;

    let extension_base = Url::parse(&format!("mercury-extension://{}/", id.host_label())).ok();
    Ok(Evaluator::new(enabled_rulesets, extension_base))
}

fn compile_content_scripts(
    id: &ExtensionId,
    manifest: &Manifest,
    root_dir: &Path,
) -> Result<Vec<CompiledContentScript>, String> {
    let mut compiled = Vec::new();
    let mut seq = 0u64;

    for cs in &manifest.content_scripts {
        let match_strings: Vec<String> = cs.matches.iter().map(ToString::to_string).collect();
        let exclude_match_strings: Vec<String> =
            cs.exclude_matches.iter().map(ToString::to_string).collect();
        let run_at = match cs.run_at {
            ManifestRunAt::DocumentStart => UserscriptRunAt::DocumentStart,
            ManifestRunAt::DocumentEnd => UserscriptRunAt::DocumentEnd,
            ManifestRunAt::DocumentIdle => UserscriptRunAt::DocumentIdle,
        };
        let inject_into = match cs.world {
            ContentScriptWorld::Main => InjectInto::Page,
            ContentScriptWorld::Isolated => InjectInto::ContentScript,
        };

        for css_path in &cs.css {
            seq += 1;
            let css_source = read_extension_utf8(root_dir, css_path, MAX_CONTENT_SCRIPT_BYTES)?;
            let _ = parse_style_metadata(&css_source);
            let wrapped_js = css_to_injection_js(id.as_str(), &css_source);
            let metadata = ScriptMetadata {
                name: format!("{}:css:{css_path}", manifest.name),
                version: Some(manifest.version.clone()),
                matches: match_strings.clone(),
                exclude_matches: exclude_match_strings.clone(),
                includes: cs.include_globs.clone(),
                excludes: cs.exclude_globs.clone(),
                run_at,
                no_frames: !cs.all_frames,
                inject_into,
                ..ScriptMetadata::default()
            };
            let entry = UserScriptEntry {
                id: EntryId(seq),
                enabled: true,
                source: wrapped_js,
                metadata,
                site_off: BTreeSet::new(),
                installed_from: None,
            };
            let mut spec = to_injection(&entry);
            spec.extension_id = Some(id.as_str().to_owned());
            spec.css_origin = CssOrigin::Author;
            spec.match_about_blank = cs.match_about_blank;
            spec.match_origin_as_fallback = cs.match_origin_as_fallback;
            spec.world = match cs.world {
                ContentScriptWorld::Main => World::Page,
                ContentScriptWorld::Isolated => World::Isolated,
            };
            compiled.push(CompiledContentScript {
                matches: cs.matches.clone(),
                exclude_matches: cs.exclude_matches.clone(),
                include_globs: cs.include_globs.clone(),
                exclude_globs: cs.exclude_globs.clone(),
                spec,
            });
        }

        for js_path in &cs.js {
            seq += 1;
            let source = read_extension_utf8(root_dir, js_path, MAX_CONTENT_SCRIPT_BYTES)?;
            let mut metadata = parse_script_metadata(&source).unwrap_or_default();
            if metadata.name.is_empty() || metadata.name == "Unnamed script" {
                metadata.name = format!("{}:js:{js_path}", manifest.name);
            }
            metadata.version = metadata.version.or_else(|| Some(manifest.version.clone()));
            metadata.matches = match_strings.clone();
            metadata.exclude_matches = exclude_match_strings.clone();
            metadata.includes = cs.include_globs.clone();
            metadata.excludes = cs.exclude_globs.clone();
            metadata.run_at = run_at;
            metadata.no_frames = !cs.all_frames;
            metadata.inject_into = inject_into;

            let entry = UserScriptEntry {
                id: EntryId(seq),
                enabled: true,
                source,
                metadata,
                site_off: BTreeSet::new(),
                installed_from: None,
            };
            let mut spec = to_injection(&entry);
            spec.extension_id = Some(id.as_str().to_owned());
            spec.match_about_blank = cs.match_about_blank;
            spec.match_origin_as_fallback = cs.match_origin_as_fallback;
            spec.world = match cs.world {
                ContentScriptWorld::Main => World::Page,
                ContentScriptWorld::Isolated => World::Isolated,
            };
            compiled.push(CompiledContentScript {
                matches: cs.matches.clone(),
                exclude_matches: cs.exclude_matches.clone(),
                include_globs: cs.include_globs.clone(),
                exclude_globs: cs.exclude_globs.clone(),
                spec,
            });
        }
    }

    Ok(compiled)
}

fn css_to_injection_js(extension_id: &str, css: &str) -> String {
    let encoded_css = serde_json::to_string(css).unwrap_or_else(|_| "\"\"".to_owned());
    let encoded_id = serde_json::to_string(extension_id).unwrap_or_else(|_| "\"\"".to_owned());
    format!(
        "(function(){{var s=document.createElement('style');\
         s.setAttribute('data-mercury-extension',{encoded_id});\
         s.textContent={encoded_css};\
         (document.head||document.documentElement).appendChild(s);}})();"
    )
}

fn checked_relative_join(root: &Path, relative: &str) -> Option<PathBuf> {
    let rel = Path::new(relative);
    if rel.as_os_str().is_empty() {
        return None;
    }
    let mut joined = root.to_path_buf();
    for component in rel.components() {
        match component {
            Component::Normal(part) => joined.push(part),
            _ => return None,
        }
    }
    Some(joined)
}

fn read_extension_file_bytes(root: &Path, relative: &str, cap: usize) -> Result<Vec<u8>, String> {
    let path = checked_relative_join(root, relative)
        .ok_or_else(|| format!("unsafe extension path `{relative}`"))?;
    let meta = fs::symlink_metadata(&path)
        .map_err(|error| format!("cannot read `{relative}`: {error}"))?;
    if !meta.file_type().is_file() {
        return Err(format!("`{relative}` is not a regular file"));
    }
    let canonical =
        fs::canonicalize(&path).map_err(|error| format!("cannot resolve `{relative}`: {error}"))?;
    if !canonical.starts_with(root) {
        return Err(format!("`{relative}` escapes the extension directory"));
    }
    read_file_capped(&canonical, u64::try_from(cap).unwrap_or(u64::MAX))
}

fn read_extension_utf8(root: &Path, relative: &str, cap: usize) -> Result<String, String> {
    let bytes = read_extension_file_bytes(root, relative, cap)?;
    String::from_utf8(bytes).map_err(|_| format!("`{relative}` is not valid UTF-8"))
}

fn read_file_capped(path: &Path, cap: u64) -> Result<Vec<u8>, String> {
    let file =
        fs::File::open(path).map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > cap {
        return Err(format!("{} exceeds the {cap}-byte limit", path.display()));
    }
    Ok(bytes)
}

fn parse_resource_type(name: &str) -> ResourceType {
    let lower = name.trim().to_ascii_lowercase();
    if let Some(resource_type) = ResourceType::from_name(&lower) {
        return resource_type;
    }
    match lower.as_str() {
        "document" => ResourceType::MainFrame,
        "subdocument" | "iframe" => ResourceType::SubFrame,
        "css" => ResourceType::Stylesheet,
        "js" => ResourceType::Script,
        "img" => ResourceType::Image,
        "xhr" | "fetch" => ResourceType::XmlHttpRequest,
        "beacon" => ResourceType::Ping,
        "ws" | "wss" => ResourceType::WebSocket,
        _ => ResourceType::Other,
    }
}

fn compute_is_third_party(request_url: &Url, initiator: &str) -> Option<bool> {
    let req_host = normalise_host(request_url.host_str()?);
    let init_url = Url::parse(initiator)
        .or_else(|_| Url::parse(&format!("https://{initiator}")))
        .ok()?;
    let init_host = normalise_host(init_url.host_str()?);
    let same_site = req_host == init_host
        || is_subdomain(&req_host, &init_host)
        || is_subdomain(&init_host, &req_host);
    Some(!same_site)
}

fn normalise_host(host: &str) -> String {
    let lower = host.to_ascii_lowercase();
    lower.strip_suffix('.').unwrap_or(&lower).to_owned()
}

fn is_subdomain(host: &str, domain: &str) -> bool {
    host.len() > domain.len()
        && host.ends_with(domain)
        && host
            .as_bytes()
            .get(host.len() - domain.len() - 1)
            .is_some_and(|&byte| byte == b'.')
}

/// Iterative glob matcher supporting `*` (any run of bytes) and `?` (any single byte).
fn content_glob_matches(glob: &str, text: &str) -> bool {
    let pattern = glob.as_bytes();
    let input = text.as_bytes();
    let (mut p, mut t) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while t < input.len() {
        match pattern.get(p).copied() {
            Some(b'*') => {
                star = Some(p);
                mark = t;
                p += 1;
            }
            Some(b'?') => {
                p += 1;
                t += 1;
            }
            Some(ch) if ch == input[t] => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some(star_pos) => {
                    p = star_pos + 1;
                    mark += 1;
                    t = mark;
                }
                None => return false,
            },
        }
    }
    pattern
        .get(p..)
        .is_some_and(|rest| rest.iter().all(|&byte| byte == b'*'))
}

fn read_registry(path: &Path) -> Result<Option<(u64, Vec<RegistryEntry>)>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let root: Value =
        serde_json::from_slice(&bytes).map_err(|_| "registry.json is not valid JSON".to_owned())?;
    if root.get("version").and_then(Value::as_u64) != Some(REGISTRY_VERSION) {
        return Err("unsupported registry.json version".to_owned());
    }
    let next_order = root
        .get("next_install_order")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    let list = root
        .get("extensions")
        .and_then(Value::as_array)
        .ok_or_else(|| "registry.json has no extensions list".to_owned())?;
    let mut entries = Vec::with_capacity(list.len());
    for item in list {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(path_str) = item.get("path").and_then(Value::as_str) else {
            continue;
        };
        let enabled = item.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let install_order = item
            .get("install_order")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let managed_copy = item
            .get("managed_copy")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        entries.push(RegistryEntry {
            id: id.to_owned(),
            path: PathBuf::from(path_str),
            enabled,
            install_order,
            managed_copy,
        });
    }
    Ok(Some((next_order, entries)))
}

fn write_registry(
    path: &Path,
    next_install_order: u64,
    extensions: &[LoadedExtension],
) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "registry path has no parent directory".to_owned())?;
    ensure_private_dir(parent)?;

    let serialized_entries: Vec<Value> = extensions
        .iter()
        .filter_map(|ext| {
            Some(json!({
                "id": ext.id.as_str(),
                "path": ext.root_dir.to_str()?,
                "enabled": ext.enabled,
                "install_order": ext.install_order,
                "managed_copy": ext.managed_copy,
            }))
        })
        .collect();
    let body = serde_json::to_vec_pretty(&json!({
        "version": REGISTRY_VERSION,
        "next_install_order": next_install_order,
        "extensions": serialized_entries,
    }))
    .map_err(|error| format!("cannot serialize extensions registry: {error}"))?;

    atomic_write_private(path, &body)
}

fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    if !dir.exists() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(dir)
            .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    }
    Ok(())
}

/// Writes `bytes` to a private (`0600`) temporary file in the same directory and atomically
/// renames it onto `path`.
fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "target path has no parent directory".to_owned())?;
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(
        ".{REGISTRY_FILE_NAME}.{}.{seq}.tmp",
        std::process::id()
    ));

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);

    let mut file = options
        .open(&temp_path)
        .map_err(|error| format!("cannot create temporary registry file: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("cannot set registry permissions: {error}"))?;
    }

    let write_result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("cannot write extensions registry: {error}"));
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("cannot replace extensions registry: {error}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_sample_mv3_extension(dir: &Path) {
        let manifest = json!({
            "manifest_version": 3,
            "name": "Mercury Sample Blocker",
            "version": "1.2.3",
            "description": "Blocks ad requests and injects a page banner script.",
            "permissions": ["declarativeNetRequest", "storage"],
            "host_permissions": ["https://example.com/*"],
            "declarative_net_request": {
                "rule_resources": [
                    {
                        "id": "ads",
                        "enabled": true,
                        "path": "rules.json"
                    }
                ]
            },
            "content_scripts": [
                {
                    "matches": ["https://example.com/*"],
                    "exclude_matches": ["https://example.com/excluded/*"],
                    "js": ["content.js"],
                    "css": ["style.css"],
                    "run_at": "document_end"
                }
            ]
        });
        let rules = json!([
            {
                "id": 1,
                "priority": 1,
                "action": { "type": "block" },
                "condition": {
                    "urlFilter": "||ads.tracker.test^",
                    "resourceTypes": ["script", "image"]
                }
            }
        ]);
        fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).expect("manifest json"),
        )
        .expect("write manifest");
        fs::write(
            dir.join("rules.json"),
            serde_json::to_vec_pretty(&rules).expect("rules json"),
        )
        .expect("write rules");
        fs::write(dir.join("content.js"), "window.__mercuryExtLoaded = true;")
            .expect("write content.js");
        fs::write(
            dir.join("style.css"),
            "body { border-top: 2px solid orange; }",
        )
        .expect("write style.css");
    }

    #[test]
    fn unpacked_mv3_extension_blocks_dnr_urls_injects_scripts_and_toggles() {
        let profile = tempfile::tempdir().expect("profile dir");
        let ext_dir = tempfile::tempdir().expect("ext dir");
        write_sample_mv3_extension(ext_dir.path());

        install(Some(profile.path()), false);
        assert!(list_extensions().is_empty());

        let summary = load_unpacked(ext_dir.path()).expect("load unpacked");
        assert_eq!(summary.name, "Mercury Sample Blocker");
        assert_eq!(summary.version, "1.2.3");
        assert!(summary.enabled);
        assert!(
            summary
                .permission_labels
                .iter()
                .any(|label| label.contains("Block content"))
        );

        // Matching DNR rule blocks the ad script, non-matching request passes.
        assert!(should_block_request(
            "https://ads.tracker.test/pixel.js",
            Some("https://example.com"),
            "script"
        ));
        assert!(!should_block_request(
            "https://cdn.example.com/app.js",
            Some("https://example.com"),
            "script"
        ));
        // Main-frame navigation is not in the rule's resourceTypes.
        assert!(!should_block_request(
            "https://ads.tracker.test/",
            None,
            "main_frame"
        ));

        // Content scripts (CSS injector + JS) match example.com, not excluded path or other sites.
        let matched = content_scripts_for_url("https://example.com/articles/1");
        assert_eq!(matched.len(), 2);
        assert!(matched[0].contains("border-top: 2px solid orange"));
        assert!(matched[1].contains("window.__mercuryExtLoaded = true;"));

        assert!(content_scripts_for_url("https://example.com/excluded/secret").is_empty());
        assert!(content_scripts_for_url("https://other.test/").is_empty());
        assert!(content_scripts_for_url("mercury://settings").is_empty());

        // Disabling stops both DNR blocking and content script injection.
        set_enabled(&summary.id, false).expect("disable");
        assert!(!list_extensions()[0].enabled);
        assert!(!should_block_request(
            "https://ads.tracker.test/pixel.js",
            Some("https://example.com"),
            "script"
        ));
        assert!(content_scripts_for_url("https://example.com/articles/1").is_empty());

        // Re-enabling restores blocking.
        set_enabled(&summary.id, true).expect("re-enable");
        assert!(should_block_request(
            "https://ads.tracker.test/pixel.js",
            Some("https://example.com"),
            "script"
        ));

        // Removing clears extension and stops blocking.
        remove_extension(&summary.id).expect("remove");
        assert!(list_extensions().is_empty());
        assert!(!should_block_request(
            "https://ads.tracker.test/pixel.js",
            Some("https://example.com"),
            "script"
        ));
    }

    #[test]
    fn registry_persists_atomically_with_mode_0600_and_reloads() {
        let profile = tempfile::tempdir().expect("profile dir");
        let ext_dir = tempfile::tempdir().expect("ext dir");
        write_sample_mv3_extension(ext_dir.path());

        install(Some(profile.path()), false);
        let summary = load_unpacked(ext_dir.path()).expect("load");
        set_enabled(&summary.id, false).expect("disable");

        let registry_path = profile
            .path()
            .join(EXTENSIONS_SUBDIR)
            .join(REGISTRY_FILE_NAME);
        assert!(registry_path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&registry_path)
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        // Simulate a fresh browser launch against the same profile directory.
        install(Some(profile.path()), false);
        let reloaded = list_extensions();
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].id, summary.id);
        assert_eq!(reloaded[0].name, "Mercury Sample Blocker");
        assert!(!reloaded[0].enabled);

        // Re-enable after reload and confirm DNR rules were recompiled.
        set_enabled(&summary.id, true).expect("enable after reload");
        assert!(should_block_request(
            "https://ads.tracker.test/banner.png",
            Some("https://example.com"),
            "image"
        ));
    }

    #[test]
    fn private_mode_never_reads_or_writes_registry() {
        let profile = tempfile::tempdir().expect("profile dir");
        let ext_dir = tempfile::tempdir().expect("ext dir");
        write_sample_mv3_extension(ext_dir.path());

        install(Some(profile.path()), true);
        let summary = load_unpacked(ext_dir.path()).expect("load in private session");
        assert_eq!(list_extensions().len(), 1);
        assert!(
            !profile
                .path()
                .join(EXTENSIONS_SUBDIR)
                .join(REGISTRY_FILE_NAME)
                .exists(),
            "private mode must not create registry.json"
        );
        remove_extension(&summary.id).expect("remove");
    }

    #[test]
    fn invalid_manifest_or_missing_dnr_file_is_rejected() {
        let ext_dir = tempfile::tempdir().expect("ext dir");
        fs::write(ext_dir.path().join("manifest.json"), b"not json").expect("write");

        install(None, false);
        assert!(load_unpacked(ext_dir.path()).is_err());

        // Missing referenced rules file.
        let missing_rules = json!({
            "manifest_version": 3,
            "name": "Broken",
            "version": "1.0",
            "declarative_net_request": {
                "rule_resources": [{ "id": "r", "enabled": true, "path": "missing.json" }]
            }
        });
        fs::write(
            ext_dir.path().join("manifest.json"),
            serde_json::to_vec(&missing_rules).expect("json"),
        )
        .expect("write");
        assert!(load_unpacked(ext_dir.path()).is_err());
    }
}
