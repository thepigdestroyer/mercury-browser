// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Standalone Web App installation, listing, launching and uninstallation.
//!
//! Uses `mercury_app_launcher` for manifest validation, installability checks, stable W3C
//! web-app identities, `launch.json` configuration and macOS `.app` bundle generation, and
//! writes Freedesktop `.desktop` launchers on Linux. Installed web apps are tracked in
//! `<apps_root>/web-apps.json` (mode `0600` on Unix) so listing and uninstallation stay confined
//! strictly inside `apps_root`.

use std::cell::RefCell;
use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use mercury_app_launcher::manifest::is_http;
#[cfg(any(target_os = "macos", test))]
use mercury_app_launcher::{
    BundleInfo, BundleSpec, LAUNCHER_EXECUTABLE, bundle_file_name, write_bundle,
};
use mercury_app_launcher::{
    BundleKind, Installability, LaunchConfig, LaunchTarget, WebAppId, WebAppManifest,
    bundle_identifier, installability, web_app_id,
};
use url::Url;

/// Metadata registry of installed Web Apps inside `apps_root`.
const WEB_APPS_REGISTRY_FILE: &str = "web-apps.json";
/// Defensive read cap for `web-apps.json` (1 MiB).
const MAX_REGISTRY_BYTES: u64 = 1024 * 1024;
/// Maximum number of installed Web Apps tracked in one apps directory.
const MAX_WEB_APPS: usize = 200;

static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

/// One installed standalone Web App.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct WebAppSummary {
    pub id: String,
    pub name: String,
    pub url: String,
    pub bundle_identifier: String,
    pub launcher_path: PathBuf,
}

#[derive(Default)]
struct State {
    apps_root: Option<PathBuf>,
    browser_executable: Option<PathBuf>,
    apps: Vec<WebAppSummary>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Configures the Web Apps installation directory and Mercury executable for this run.
///
/// When `apps_root` is `None`, no filesystem paths (including `~/Applications`) are touched.
pub(crate) fn install(apps_root: Option<&Path>, browser_executable: Option<&Path>) {
    let apps = apps_root.map_or_else(Vec::new, load_registry);
    STATE.with(|state| {
        *state.borrow_mut() = State {
            apps_root: apps_root.map(Path::to_path_buf),
            browser_executable: browser_executable.map(Path::to_path_buf),
            apps,
        };
    });
}

/// Lists every installed standalone Web App.
pub(crate) fn list_web_apps() -> Vec<WebAppSummary> {
    STATE.with(|state| state.borrow().apps.clone())
}

/// Validates `url` as an `http(s)` address and installs a standalone Web App launcher inside the
/// configured `apps_root` using `mercury_app_launcher`.
pub(crate) fn install_web_app(name: &str, url: &str) -> Result<WebAppSummary, String> {
    let parsed = validate_web_app_url(url)?;
    let manifest_json = serde_json::json!({
        "name": name.trim(),
        "start_url": parsed.as_str(),
        "display": "standalone",
    });
    let manifest_bytes = serde_json::to_vec(&manifest_json)
        .map_err(|error| format!("could not serialise web app manifest: {error}"))?;
    let manifest = WebAppManifest::parse(&manifest_bytes, &parsed, &parsed)
        .map_err(|error| error.to_string())?;

    if let Installability::NotInstallable(refusal) = installability(Ok(&manifest)) {
        return Err(refusal.to_string());
    }

    let id = web_app_id(&manifest);
    let bundle_id = bundle_identifier(BundleKind::WebApp, id.as_str());

    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let apps_root = state
            .apps_root
            .clone()
            .ok_or_else(|| "Web apps directory is not configured.".to_owned())?;
        let executable = resolve_browser_executable(state.browser_executable.as_deref())?;
        let launch = LaunchConfig::for_target(&executable, &LaunchTarget::WebApp(id.clone()));
        launch.target().map_err(|error| error.to_string())?;

        create_directory(&apps_root).map_err(|error| {
            format!(
                "cannot create web apps directory {}: {error}",
                apps_root.display()
            )
        })?;

        let existing_index = state.apps.iter().position(|app| app.id == id.as_str());
        if existing_index.is_none() && state.apps.len() >= MAX_WEB_APPS {
            return Err(format!("At most {MAX_WEB_APPS} Web Apps can be installed."));
        }

        // If reinstalling the same web app id, remove its previous launcher first so it can
        // keep a clean bundle name and never leave orphaned files behind.
        if let Some(index) = existing_index {
            let previous_path = state.apps[index].launcher_path.clone();
            remove_launcher_if_confined(&apps_root, &previous_path)?;
        }

        let launcher_path = write_platform_launcher(
            &apps_root,
            &executable,
            &manifest.name,
            &id,
            &bundle_id,
            &launch,
        )?;

        let summary = WebAppSummary {
            id: id.as_str().to_owned(),
            name: manifest.name,
            url: manifest.start_url.to_string(),
            bundle_identifier: bundle_id,
            launcher_path,
        };

        let mut next = state.apps.clone();
        if let Some(index) = existing_index {
            next[index] = summary.clone();
        } else {
            next.push(summary.clone());
        }
        persist_registry(&apps_root, &next)?;
        state.apps = next;
        Ok(summary)
    })
}

/// Uninstalls the Web App with `id`, removing its generated launcher inside `apps_root`.
pub(crate) fn uninstall_web_app(id: &str) -> Result<(), String> {
    let parsed_id = WebAppId::parse(id).ok_or_else(|| format!("invalid web app id: {id}"))?;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let apps_root = state
            .apps_root
            .clone()
            .ok_or_else(|| "Web apps directory is not configured.".to_owned())?;
        let Some(index) = state
            .apps
            .iter()
            .position(|app| app.id == parsed_id.as_str())
        else {
            return Err(format!("web app '{parsed_id}' is not installed"));
        };

        let launcher_path = state.apps[index].launcher_path.clone();
        remove_launcher_if_confined(&apps_root, &launcher_path)?;

        let mut next = state.apps.clone();
        next.remove(index);
        persist_registry(&apps_root, &next)?;
        state.apps = next;
        Ok(())
    })
}

/// Builds a command that launches the installed Web App `id` with Mercury's `--web-app` flag.
#[allow(dead_code)]
pub(crate) fn launch_web_app_command(id: &str) -> Result<Command, String> {
    let parsed_id = WebAppId::parse(id).ok_or_else(|| format!("invalid web app id: {id}"))?;
    STATE.with(|state| {
        let state = state.borrow();
        if !state.apps.iter().any(|app| app.id == parsed_id.as_str()) {
            return Err(format!("web app '{parsed_id}' is not installed"));
        }
        let executable = resolve_browser_executable(state.browser_executable.as_deref())?;
        let launch = LaunchConfig::for_target(&executable, &LaunchTarget::WebApp(parsed_id));
        launch.target().map_err(|error| error.to_string())?;
        let mut command = Command::new(&launch.executable);
        command.args(&launch.arguments);
        Ok(command)
    })
}

/// Spawns the installed Web App `id` and reaps the child on a background thread.
#[allow(dead_code)]
pub(crate) fn launch_web_app(id: &str) -> Result<(), String> {
    let mut child = launch_web_app_command(id)?
        .spawn()
        .map_err(|error| format!("could not launch web app: {error}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn validate_web_app_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Web App URL cannot be empty.".to_owned());
    }
    let parsed = Url::parse(trimmed).map_err(|error| format!("invalid Web App URL: {error}"))?;
    if !is_http(&parsed) {
        return Err(format!(
            "Web App URL must use http or https (got '{}').",
            parsed.scheme()
        ));
    }
    if parsed.host_str().is_none() {
        return Err("Web App URL must include a host name.".to_owned());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Web App URL must not contain embedded credentials.".to_owned());
    }
    Ok(parsed)
}

fn resolve_browser_executable(configured: Option<&Path>) -> Result<PathBuf, String> {
    let path = match configured {
        Some(path) => path.to_path_buf(),
        None => std::env::current_exe()
            .map_err(|error| format!("cannot locate Mercury executable: {error}"))?,
    };
    if !path.is_absolute() {
        return Err(format!(
            "Mercury executable path {} must be absolute",
            path.display()
        ));
    }
    Ok(path)
}

#[cfg(target_os = "macos")]
fn write_platform_launcher(
    apps_root: &Path,
    browser_executable: &Path,
    display_name: &str,
    _id: &WebAppId,
    bundle_id: &str,
    launch: &LaunchConfig,
) -> Result<PathBuf, String> {
    write_macos_bundle(
        apps_root,
        browser_executable,
        display_name,
        bundle_id,
        launch,
    )
}

#[cfg(not(target_os = "macos"))]
fn write_platform_launcher(
    apps_root: &Path,
    browser_executable: &Path,
    display_name: &str,
    id: &WebAppId,
    bundle_id: &str,
    _launch: &LaunchConfig,
) -> Result<PathBuf, String> {
    write_linux_desktop_entry(apps_root, browser_executable, display_name, id, bundle_id)
}

#[cfg(any(target_os = "macos", test))]
fn write_macos_bundle(
    apps_root: &Path,
    browser_executable: &Path,
    display_name: &str,
    bundle_id: &str,
    launch: &LaunchConfig,
) -> Result<PathBuf, String> {
    let existing = existing_app_bundle_names(apps_root);
    let app_name = bundle_file_name(display_name, &existing);
    let bundle_path = apps_root.join(format!("{app_name}.app"));

    let mut info = BundleInfo::new(
        bundle_id.to_owned(),
        app_name,
        env!("CARGO_PKG_VERSION").to_owned(),
        "13.0".to_owned(),
    );
    // Standalone web apps launch only their own target rather than registering as a general browser.
    info.url_schemes.clear();

    let spec = BundleSpec {
        info,
        launch: launch.clone(),
        icon: None,
    };
    let launcher = resolve_launcher_bytes(browser_executable, launch);
    let layout = spec.layout(&launcher);

    let counter = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let staging = apps_root.join(format!(
        ".mercury-webapp-staging-{}-{counter}.app",
        std::process::id()
    ));
    if let Err(error) = write_bundle(&layout, &staging) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("could not build Web App bundle: {error}"));
    }
    if let Err(error) = std::fs::rename(&staging, &bundle_path) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!(
            "could not move Web App bundle into place at {}: {error}",
            bundle_path.display()
        ));
    }
    Ok(bundle_path)
}

#[cfg(any(target_os = "macos", test))]
fn existing_app_bundle_names(apps_root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(apps_root) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let text = name.to_str()?;
            text.strip_suffix(".app").map(str::to_owned)
        })
        .collect()
}

/// Uses the compiled `mercury-app-launcher` binary when packaged next to `browser_executable`,
/// falling back to a minimal POSIX shell exec wrapper in unpacked dev/test runs.
#[cfg(any(target_os = "macos", test))]
fn resolve_launcher_bytes(browser_executable: &Path, launch: &LaunchConfig) -> Vec<u8> {
    if let Some(parent) = browser_executable.parent() {
        let candidates = [
            parent.join(LAUNCHER_EXECUTABLE),
            parent.parent().map_or_else(
                || parent.join(LAUNCHER_EXECUTABLE),
                |p| p.join("Helpers").join(LAUNCHER_EXECUTABLE),
            ),
        ];
        for candidate in candidates {
            if let Ok(metadata) = std::fs::symlink_metadata(&candidate)
                && metadata.is_file()
                && !metadata.file_type().is_symlink()
                && let Ok(bytes) = std::fs::read(&candidate)
                && !bytes.is_empty()
            {
                return bytes;
            }
        }
    }

    let mut script = String::from("#!/bin/sh\nexec ");
    script.push_str(&posix_single_quote(&launch.executable.to_string_lossy()));
    for arg in &launch.arguments {
        script.push(' ');
        script.push_str(&posix_single_quote(arg));
    }
    script.push('\n');
    script.into_bytes()
}

#[cfg(any(target_os = "macos", test))]
fn posix_single_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for ch in text.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

#[cfg(any(not(target_os = "macos"), test))]
fn write_linux_desktop_entry(
    apps_root: &Path,
    browser_executable: &Path,
    display_name: &str,
    id: &WebAppId,
    bundle_id: &str,
) -> Result<PathBuf, String> {
    let path = apps_root.join(format!("{bundle_id}.desktop"));
    let contents = render_desktop_entry(display_name, browser_executable, id, bundle_id);
    let counter = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let temporary = apps_root.join(format!(
        ".{bundle_id}.desktop.{}-{counter}.tmp",
        std::process::id()
    ));
    let result = write_file(&temporary, contents.as_bytes(), 0o644)
        .and_then(|()| std::fs::rename(&temporary, &path));
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("could not write {}: {error}", path.display()));
    }
    Ok(path)
}

#[cfg(any(not(target_os = "macos"), test))]
fn render_desktop_entry(
    display_name: &str,
    browser_executable: &Path,
    id: &WebAppId,
    bundle_id: &str,
) -> String {
    let clean_name: String = display_name.chars().filter(|ch| !ch.is_control()).collect();
    let clean_name = clean_name.trim();
    let final_name = if clean_name.is_empty() {
        "Mercury Web App"
    } else {
        clean_name
    };
    let exec_path = escape_desktop_exec_arg(&browser_executable.to_string_lossy());
    format!(
        "[Desktop Entry]\n\
         Version=1.0\n\
         Type=Application\n\
         Name={final_name}\n\
         Exec={exec_path} --web-app {id}\n\
         Terminal=false\n\
         Categories=Network;WebBrowser;\n\
         StartupWMClass={bundle_id}\n"
    )
}

#[cfg(any(not(target_os = "macos"), test))]
fn escape_desktop_exec_arg(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' | '\\' | '`' | '$' => {
                out.push('\\');
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            ch if ch.is_control() => {}
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn remove_launcher_if_confined(apps_root: &Path, launcher_path: &Path) -> Result<(), String> {
    if !launcher_path.starts_with(apps_root) || launcher_path == apps_root {
        return Err(format!(
            "refusing to remove launcher outside {}: {}",
            apps_root.display(),
            launcher_path.display()
        ));
    }
    match std::fs::symlink_metadata(launcher_path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "cannot inspect {}: {error}",
            launcher_path.display()
        )),
        Ok(metadata) if metadata.file_type().is_symlink() => Err(format!(
            "refusing to remove symbolic link {}",
            launcher_path.display()
        )),
        Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(launcher_path)
            .map_err(|error| format!("cannot remove {}: {error}", launcher_path.display())),
        Ok(_) => std::fs::remove_file(launcher_path)
            .map_err(|error| format!("cannot remove {}: {error}", launcher_path.display())),
    }
}

fn load_registry(apps_root: &Path) -> Vec<WebAppSummary> {
    let path = apps_root.join(WEB_APPS_REGISTRY_FILE);
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            log::warn!("web_apps: cannot inspect {}: {error}", path.display());
            return Vec::new();
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        log::warn!(
            "web_apps: {} is not a regular file; ignoring it",
            path.display()
        );
        return Vec::new();
    }
    if metadata.len() > MAX_REGISTRY_BYTES {
        log::warn!(
            "web_apps: {} exceeds {MAX_REGISTRY_BYTES} bytes; ignoring it",
            path.display()
        );
        return Vec::new();
    }
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("web_apps: cannot read {}: {error}", path.display());
            return Vec::new();
        }
    };
    match serde_json::from_slice::<Vec<WebAppSummary>>(&bytes) {
        Ok(apps) => apps
            .into_iter()
            .filter(|app| {
                WebAppId::parse(&app.id).is_some()
                    && app.launcher_path.starts_with(apps_root)
                    && app.launcher_path != apps_root
            })
            .take(MAX_WEB_APPS)
            .collect(),
        Err(error) => {
            log::warn!("web_apps: cannot parse {}: {error}", path.display());
            Vec::new()
        }
    }
}

fn persist_registry(apps_root: &Path, apps: &[WebAppSummary]) -> Result<(), String> {
    let path = apps_root.join(WEB_APPS_REGISTRY_FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(format!(
                "{} is not a regular file; refusing to overwrite it",
                path.display()
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!("cannot inspect {}: {error}", path.display()));
        }
    }

    let mut json = serde_json::to_vec_pretty(apps)
        .map_err(|error| format!("cannot serialise web apps registry: {error}"))?;
    json.push(b'\n');

    let counter = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let temporary = apps_root.join(format!(
        ".{WEB_APPS_REGISTRY_FILE}.{}-{counter}.tmp",
        std::process::id()
    ));
    let result =
        write_file(&temporary, &json, 0o600).and_then(|()| std::fs::rename(&temporary, &path));
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("cannot save {}: {error}", path.display()));
    }
    Ok(())
}

fn create_directory(path: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

fn write_file(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_browser_path(root: &Path) -> PathBuf {
        root.join("bin").join("mercury-browser")
    }

    #[test]
    fn install_list_launch_and_uninstall_in_temp_dir() {
        let dir = tempfile::tempdir().expect("temp apps root");
        let exe = fake_browser_path(dir.path());
        install(Some(dir.path()), Some(&exe));
        assert!(list_web_apps().is_empty());

        let app =
            install_web_app("Docs", "https://docs.example.com/guide").expect("install web app");
        assert_eq!(app.name, "Docs");
        assert_eq!(app.url, "https://docs.example.com/guide");
        assert!(WebAppId::parse(&app.id).is_some());
        assert!(app.launcher_path.starts_with(dir.path()));
        assert!(app.launcher_path.exists());
        assert_eq!(list_web_apps(), vec![app.clone()]);

        // Verify platform launcher details.
        #[cfg(target_os = "macos")]
        {
            let contents = app.launcher_path.join("Contents");
            let launch = LaunchConfig::read(&contents).expect("launch.json readable");
            assert_eq!(launch.executable, exe);
            assert_eq!(
                launch.target().expect("valid launch target"),
                LaunchTarget::WebApp(WebAppId::parse(&app.id).expect("valid id"))
            );
            assert!(contents.join("Info.plist").is_file());
            assert!(contents.join("MacOS").join(LAUNCHER_EXECUTABLE).is_file());
        }
        #[cfg(not(target_os = "macos"))]
        {
            let desktop =
                std::fs::read_to_string(&app.launcher_path).expect("desktop entry readable");
            assert!(desktop.contains("[Desktop Entry]"));
            assert!(desktop.contains("Name=Docs"));
            assert!(desktop.contains(&format!("--web-app {}", app.id)));
        }

        // Launch command uses --web-app <id>.
        let command = launch_web_app_command(&app.id).expect("launch command");
        assert_eq!(command.get_program(), exe.as_os_str());
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["--web-app", app.id.as_str()]);

        // Reload in a new thread to check persistence.
        let apps_root = dir.path().to_path_buf();
        let expected_app = app.clone();
        std::thread::spawn(move || {
            install(Some(&apps_root), Some(&exe));
            assert_eq!(list_web_apps(), vec![expected_app]);
        })
        .join()
        .expect("reload thread");

        // Uninstall removes both the launcher on disk and the registry entry.
        uninstall_web_app(&app.id).expect("uninstall web app");
        assert!(!app.launcher_path.exists());
        assert!(list_web_apps().is_empty());
        assert!(uninstall_web_app(&app.id).is_err());
    }

    #[test]
    fn invalid_urls_and_unconfigured_root_are_rejected() {
        let dir = tempfile::tempdir().expect("temp apps root");
        let exe = fake_browser_path(dir.path());
        install(Some(dir.path()), Some(&exe));

        for bad in [
            "",
            "   ",
            "not a url",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,hi",
            "ftp://files.example.com",
            "https://user:secret@example.com/",
        ] {
            assert!(
                install_web_app("Bad", bad).is_err(),
                "{bad:?} must be rejected"
            );
        }
        assert!(list_web_apps().is_empty());

        // Without an apps root, nothing touches ~/Applications.
        install(None, Some(&exe));
        assert!(install_web_app("Docs", "https://docs.example.com").is_err());
    }

    #[test]
    fn blank_name_falls_back_to_host_and_reinstall_does_not_duplicate() {
        let dir = tempfile::tempdir().expect("temp apps root");
        let exe = fake_browser_path(dir.path());
        install(Some(dir.path()), Some(&exe));

        let first = install_web_app("   ", "https://notes.example.com/").expect("first install");
        assert_eq!(first.name, "notes.example.com");

        let updated = install_web_app("My Notes", "https://notes.example.com/").expect("reinstall");
        assert_eq!(updated.id, first.id);
        assert_eq!(updated.name, "My Notes");
        assert_eq!(list_web_apps().len(), 1);
    }

    #[test]
    fn macos_bundle_and_linux_desktop_generators_work_on_every_platform() {
        let dir = tempfile::tempdir().expect("temp dir");
        let exe = dir.path().join("Mercury Browser");
        let id = WebAppId::parse("0123456789abcdef0123456789abcdef").expect("valid id");
        let bundle_id = bundle_identifier(BundleKind::WebApp, id.as_str());
        let launch = LaunchConfig::for_target(&exe, &LaunchTarget::WebApp(id.clone()));

        let macos_root = dir.path().join("macos");
        std::fs::create_dir_all(&macos_root).expect("macos dir");
        let app_bundle = write_macos_bundle(&macos_root, &exe, "Mail", &bundle_id, &launch)
            .expect("write macos bundle");
        assert!(app_bundle.join("Contents/Info.plist").is_file());
        let read_back = LaunchConfig::read(&app_bundle.join("Contents")).expect("read launch.json");
        assert_eq!(read_back, launch);

        let linux_root = dir.path().join("linux");
        std::fs::create_dir_all(&linux_root).expect("linux dir");
        let desktop_file =
            write_linux_desktop_entry(&linux_root, &exe, "Mail\nInjected", &id, &bundle_id)
                .expect("write desktop entry");
        let text = std::fs::read_to_string(&desktop_file).expect("desktop text");
        assert!(text.contains("Name=MailInjected\n"));
        assert!(text.contains(&format!("Exec=\"{}\" --web-app {id}\n", exe.display())));
        assert!(text.contains(&format!("StartupWMClass={bundle_id}\n")));
    }
}
