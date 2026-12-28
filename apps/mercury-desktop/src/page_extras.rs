// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Page notes, bookmarklets, page watches, and browser UI modes wired onto
//! [`mercury_page_extras`].
//!
//! Persists page notes, bookmarklets, and page watches (including their baseline text digests)
//! in `<profile>/page-extras.json`, written atomically with mode 0600 on Unix.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mercury_page_extras::bookmarklets::{
    ClickAction, LinkKind, bookmarklet_source, click_action, link_kind,
};
use mercury_page_extras::notes::Notes;
use mercury_page_extras::page_watch::{DEFAULT_INTERVAL, Watches};
use mercury_page_extras::ui_modes::{ChromeVisibility, UiMode, UiModeState};
use mercury_settings::write_private_atomic;
use serde_json::{Value, json};

const PAGE_EXTRAS_FILE_NAME: &str = "page-extras.json";
const STORAGE_FORMAT_VERSION: u64 = 1;

/// Summary of a saved page note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PageNoteSummary {
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) updated_at_ms: i64,
}

/// Summary of a saved bookmarklet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BookmarkletSummary {
    pub(crate) name: String,
    /// Raw JavaScript source (without the leading `javascript:` prefix).
    pub(crate) source: String,
    /// Full `javascript:` bookmarklet URL.
    pub(crate) url: String,
}

/// Summary of a watched page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WatchSummary {
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) enabled: bool,
    pub(crate) interval_secs: u64,
    pub(crate) has_baseline: bool,
    pub(crate) changed: bool,
}

struct State {
    notes: Notes,
    bookmarklets: Vec<BookmarkletSummary>,
    watches: Watches,
    /// Latest content digest per watched URL (persisted across restarts so change detection
    /// keeps its baseline even after reloading `page-extras.json`).
    persisted_digests: HashMap<String, u64>,
    /// Watched URLs that have detected an unread content change.
    changed_urls: BTreeSet<String>,
    ui_mode: UiModeState,
    started_at: Instant,
    file_path: Option<PathBuf>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            notes: Notes::new(),
            bookmarklets: Vec::new(),
            watches: Watches::new(),
            persisted_digests: HashMap::new(),
            changed_urls: BTreeSet::new(),
            ui_mode: UiModeState::new(),
            started_at: Instant::now(),
            file_path: None,
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Loads `page-extras.json` from `profile_root` (if provided) and installs the thread-local
/// state for this run. When `profile_root` is `None`, state stays in memory only.
pub(crate) fn install(profile_root: Option<&Path>) {
    let loaded = match profile_root {
        Some(root) => {
            let path = root.join(PAGE_EXTRAS_FILE_NAME);
            let mut state = load_from_path(&path);
            state.file_path = Some(path);
            state
        }
        None => State::default(),
    };
    STATE.with(|slot| *slot.borrow_mut() = loaded);
}

fn load_from_path(path: &Path) -> State {
    let mut state = State::default();
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return state,
        Err(error) => {
            log::warn!("page-extras.json could not be read: {error}; starting empty");
            return state;
        }
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        log::warn!("page-extras.json is not valid JSON; starting empty");
        return state;
    };
    if value.get("format_version").and_then(Value::as_u64) != Some(STORAGE_FORMAT_VERSION) {
        log::warn!("page-extras.json has an unsupported format version; starting empty");
        return state;
    }

    if let Some(notes) = value.get("notes").and_then(Value::as_array) {
        for entry in notes {
            let Some(url) = entry.get("url").and_then(Value::as_str) else {
                continue;
            };
            let Some(body) = entry.get("text").and_then(Value::as_str) else {
                continue;
            };
            let title = entry
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let updated_at_ms = entry
                .get("updated_at_ms")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            state.notes.add(url, title, body, updated_at_ms);
        }
    }

    if let Some(bookmarklets) = value.get("bookmarklets").and_then(Value::as_array) {
        for entry in bookmarklets {
            let Some(name) = entry.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(source) = entry.get("source").and_then(Value::as_str) else {
                continue;
            };
            if let Ok(summary) = make_bookmarklet_summary(name, source) {
                state.bookmarklets.push(summary);
            }
        }
    }

    if let Some(watches) = value.get("watches").and_then(Value::as_array) {
        for entry in watches {
            let Some(url) = entry.get("url").and_then(Value::as_str) else {
                continue;
            };
            let title = entry
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let interval = entry
                .get("interval_secs")
                .and_then(Value::as_u64)
                .map(Duration::from_secs)
                .unwrap_or(DEFAULT_INTERVAL);
            let enabled = entry
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let Some(id) = state.watches.add(url, title, interval) else {
                continue;
            };
            state.watches.set_enabled(id, enabled);
            let canonical_url = url.trim().to_owned();
            if let Some(digest) = entry.get("last_digest").and_then(|val| {
                val.as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| val.as_u64())
            }) {
                state
                    .persisted_digests
                    .insert(canonical_url.clone(), digest);
            }
            if entry
                .get("changed")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                state.changed_urls.insert(canonical_url);
            }
        }
    }

    state
}

fn persist(state: &State) -> Result<(), String> {
    let Some(path) = &state.file_path else {
        return Ok(());
    };
    let notes = state
        .notes
        .all()
        .into_iter()
        .rev()
        .map(|note| {
            json!({
                "url": note.page_url,
                "title": note.page_title,
                "text": note.body,
                "updated_at_ms": note.updated_at_ms,
            })
        })
        .collect::<Vec<_>>();
    let bookmarklets = state
        .bookmarklets
        .iter()
        .map(|item| {
            json!({
                "name": item.name,
                "source": item.source,
            })
        })
        .collect::<Vec<_>>();
    let watches = state
        .watches
        .all()
        .iter()
        .map(|watch| {
            let digest = watch
                .last_digest
                .or_else(|| state.persisted_digests.get(&watch.url).copied())
                .map(|value| value.to_string());
            json!({
                "url": watch.url,
                "title": watch.title,
                "interval_secs": watch.interval.as_secs(),
                "enabled": watch.enabled,
                "last_digest": digest,
                "changed": state.changed_urls.contains(&watch.url),
            })
        })
        .collect::<Vec<_>>();
    let document = json!({
        "format_version": STORAGE_FORMAT_VERSION,
        "notes": notes,
        "bookmarklets": bookmarklets,
        "watches": watches,
    });
    let mut bytes = serde_json::to_vec_pretty(&document)
        .map_err(|error| format!("failed to serialise page extras: {error}"))?;
    bytes.push(b'\n');
    write_private_atomic(path, &bytes)
        .map_err(|error| format!("failed to save {}: {error}", path.display()))
}

// ---- Page notes ----

/// Returns the saved note text for `url`, if any.
pub(crate) fn note_for_url(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    STATE.with(|state| {
        state
            .borrow()
            .notes
            .for_page(url)
            .first()
            .map(|note| note.body.clone())
    })
}

/// Lists all saved page notes, most recently updated first.
pub(crate) fn list_notes() -> Vec<PageNoteSummary> {
    STATE.with(|state| {
        state
            .borrow()
            .notes
            .all()
            .into_iter()
            .map(|note| PageNoteSummary {
                url: note.page_url.clone(),
                title: note.page_title.clone(),
                text: note.body.clone(),
                updated_at_ms: note.updated_at_ms,
            })
            .collect()
    })
}

/// Creates or updates the note for `url` with `text`.
pub(crate) fn save_note(url: &str, text: &str) -> Result<(), String> {
    save_note_with_title(url, "", text)
}

/// Creates or updates the note for `url` with `title` and `text`.
pub(crate) fn save_note_with_title(url: &str, title: &str, text: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("URL must not be empty".to_owned());
    }
    let now = now_ms();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if let Some(existing_id) = state.notes.for_page(url).first().map(|note| note.id) {
            state.notes.set_body(existing_id, text, now);
        } else {
            state.notes.add(url, title.trim(), text, now);
        }
        persist(&state)
    })
}

/// Quotes `selection` as Markdown into the page's note for `url`.
pub(crate) fn quote_selection_to_note(
    url: &str,
    title: &str,
    selection: &str,
) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("URL must not be empty".to_owned());
    }
    let now = now_ms();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state
            .notes
            .quote_selection(url, title.trim(), selection, now)
            .is_none()
        {
            return Err("selection must not be empty".to_owned());
        }
        persist(&state)
    })
}

/// Deletes all saved notes for `url`.
pub(crate) fn delete_note(url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let ids: Vec<_> = state
            .notes
            .for_page(url)
            .into_iter()
            .map(|note| note.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        for id in ids {
            state.notes.remove(id);
        }
        if let Err(error) = persist(&state) {
            log::warn!("could not persist note deletion: {error}");
        }
    });
}

// ---- Bookmarklets ----

fn make_bookmarklet_summary(name: &str, source: &str) -> Result<BookmarkletSummary, String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("bookmarklet name must not be empty".to_owned());
    }
    let raw_script = bookmarklet_source(source)
        .map(str::trim)
        .unwrap_or_else(|| source.trim());
    if raw_script.is_empty() {
        return Err("bookmarklet source must not be empty".to_owned());
    }
    let url = format!("javascript:{raw_script}");
    if link_kind(&url) != LinkKind::Bookmarklet {
        return Err("invalid bookmarklet source".to_owned());
    }
    Ok(BookmarkletSummary {
        name: clean_name.to_owned(),
        source: raw_script.to_owned(),
        url,
    })
}

/// Lists all saved bookmarklets in insertion order.
pub(crate) fn bookmarklets() -> Vec<BookmarkletSummary> {
    STATE.with(|state| state.borrow().bookmarklets.clone())
}

/// Adds or replaces a bookmarklet named `name` with JavaScript `source` (accepting either raw
/// JS or a `javascript:...` URL).
pub(crate) fn add_bookmarklet(name: &str, source: &str) -> Result<(), String> {
    let summary = make_bookmarklet_summary(name, source)?;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if let Some(existing) = state
            .bookmarklets
            .iter_mut()
            .find(|item| item.name == summary.name)
        {
            *existing = summary;
        } else {
            state.bookmarklets.push(summary);
        }
        persist(&state)
    })
}

/// Removes the bookmarklet named `name`, if present.
pub(crate) fn remove_bookmarklet(name: &str) {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return;
    }
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let before = state.bookmarklets.len();
        state.bookmarklets.retain(|item| item.name != clean_name);
        if state.bookmarklets.len() != before
            && let Err(error) = persist(&state)
        {
            log::warn!("could not persist bookmarklet removal: {error}");
        }
    });
}

/// Returns the script to evaluate when the user explicitly clicks bookmarklet `name` (enforcing
/// O-11 via [`mercury_page_extras::bookmarklets::click_action`]).
pub(crate) fn bookmarklet_click_script(name: &str) -> Option<String> {
    let clean_name = name.trim();
    STATE.with(|state| {
        let state = state.borrow();
        let item = state
            .bookmarklets
            .iter()
            .find(|item| item.name == clean_name)?;
        match click_action(&item.url, false) {
            ClickAction::RunBookmarklet(script) => Some(script),
            ClickAction::Open(_) | ClickAction::OpenMenu => None,
        }
    })
}

// ---- Page watches ----

/// Lists all watched pages in insertion order.
pub(crate) fn watches() -> Vec<WatchSummary> {
    STATE.with(|state| {
        let state = state.borrow();
        state
            .watches
            .all()
            .iter()
            .map(|watch| WatchSummary {
                url: watch.url.clone(),
                title: watch.title.clone(),
                enabled: watch.enabled,
                interval_secs: watch.interval.as_secs(),
                has_baseline: watch.last_digest.is_some()
                    || state.persisted_digests.contains_key(&watch.url),
                changed: state.changed_urls.contains(&watch.url),
            })
            .collect()
    })
}

/// Starts watching `url` (with display `title`) for content changes.
pub(crate) fn watch_url(url: &str, title: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("URL must not be empty".to_owned());
    }
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.watches.all().iter().any(|watch| watch.url == url) {
            return Ok(());
        }
        if state.watches.add(url, title, DEFAULT_INTERVAL).is_none() {
            return Err("maximum number of page watches reached".to_owned());
        }
        persist(&state)
    })
}

/// Stops watching `url`.
pub(crate) fn unwatch_url(url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some(id) = state
            .watches
            .all()
            .iter()
            .find(|watch| watch.url == url)
            .map(|watch| watch.id)
        else {
            return;
        };
        state.watches.remove(id);
        state.persisted_digests.remove(url);
        state.changed_urls.remove(url);
        if let Err(error) = persist(&state) {
            log::warn!("could not persist watch removal: {error}");
        }
    });
}

/// Records the text `content` observed on watched `url`.
///
/// The first observation establishes the baseline and returns `false`. Later observations ignore
/// whitespace-only formatting differences (via [`Watches::digest`]) and return `true` when the
/// page content actually changed.
pub(crate) fn record_watch_check(url: &str, content: &str) -> bool {
    let url = url.trim();
    if url.is_empty() {
        return false;
    }
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some(id) = state
            .watches
            .all()
            .iter()
            .find(|watch| watch.url == url)
            .map(|watch| watch.id)
        else {
            return false;
        };
        let now = state.started_at.elapsed();
        let new_digest = Watches::digest(content);
        let prev_persisted = state.persisted_digests.get(url).copied();
        let observed_change = state.watches.observe(id, content, now).is_some();
        let changed = observed_change || prev_persisted.is_some_and(|prev| prev != new_digest);
        state.persisted_digests.insert(url.to_owned(), new_digest);
        if changed {
            state.changed_urls.insert(url.to_owned());
        }
        if let Err(error) = persist(&state) {
            log::warn!("could not persist watch check: {error}");
        }
        changed
    })
}

// ---- UI view modes ----

/// Current browser UI view mode (`Normal`, `HideToolbar`, `HideAll`, or `Share`).
pub(crate) fn ui_mode() -> UiMode {
    STATE.with(|state| state.borrow().ui_mode.mode())
}

/// Current chrome visibility derived from [`ui_mode`].
pub(crate) fn chrome_visibility() -> ChromeVisibility {
    STATE.with(|state| state.borrow().ui_mode.visibility())
}

/// Toggles "Hide Toolbar" mode and returns the updated visibility.
pub(crate) fn toggle_hide_toolbar() -> ChromeVisibility {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.ui_mode.toggle_hide_toolbar();
        state.ui_mode.visibility()
    })
}

/// Toggles "Hide All Chrome" mode and returns the updated visibility.
pub(crate) fn toggle_hide_all() -> ChromeVisibility {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.ui_mode.toggle_hide_all();
        state.ui_mode.visibility()
    })
}

/// Enters Share mode and returns the updated visibility.
pub(crate) fn enter_share_mode() -> ChromeVisibility {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.ui_mode.enter_share();
        state.ui_mode.visibility()
    })
}

/// Returns to Normal chrome mode (Escape / share exit chip). Returns `true` if mode changed.
pub(crate) fn exit_ui_mode() -> bool {
    STATE.with(|state| state.borrow_mut().ui_mode.exit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_crud_quoting_and_persistence() {
        let dir = tempfile::tempdir().expect("temp profile");
        install(Some(dir.path()));

        assert_eq!(note_for_url("https://a.example/"), None);
        assert!(save_note("   ", "blank").is_err());

        save_note("https://a.example/post", "Remember to check section 3.").expect("saves note");
        assert_eq!(
            note_for_url("https://a.example/post").as_deref(),
            Some("Remember to check section 3.")
        );

        // Updating overwrites the existing note body.
        save_note("https://a.example/post", "Updated thoughts.").expect("updates note");
        assert_eq!(
            note_for_url("https://a.example/post").as_deref(),
            Some("Updated thoughts.")
        );

        quote_selection_to_note("https://a.example/post", "Post", "Quoted line").expect("quotes");
        assert_eq!(
            note_for_url("https://a.example/post").as_deref(),
            Some("Updated thoughts.\n\n> Quoted line")
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.path().join(PAGE_EXTRAS_FILE_NAME))
                .expect("page-extras.json exists")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Reload from disk to verify persistence.
        install(Some(dir.path()));
        assert_eq!(
            note_for_url("https://a.example/post").as_deref(),
            Some("Updated thoughts.\n\n> Quoted line")
        );
        assert_eq!(list_notes().len(), 1);

        delete_note("https://a.example/post");
        assert_eq!(note_for_url("https://a.example/post"), None);
        install(Some(dir.path()));
        assert!(list_notes().is_empty());
    }

    #[test]
    fn bookmarklets_crud_and_persistence() {
        let dir = tempfile::tempdir().expect("temp profile");
        install(Some(dir.path()));

        assert!(add_bookmarklet("", "alert(1)").is_err());
        assert!(add_bookmarklet("Empty", "   ").is_err());
        assert!(add_bookmarklet("Empty scheme", "javascript:   ").is_err());

        add_bookmarklet(
            "Outline",
            "javascript:document.body.style.outline='1px solid red'",
        )
        .expect("adds javascript: bookmarklet");
        add_bookmarklet("Scroll Top", "window.scrollTo(0, 0)").expect("adds raw JS bookmarklet");

        let list = bookmarklets();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Outline");
        assert_eq!(
            list[0].source,
            "document.body.style.outline='1px solid red'"
        );
        assert_eq!(
            list[0].url,
            "javascript:document.body.style.outline='1px solid red'"
        );
        assert_eq!(
            bookmarklet_click_script("Scroll Top").as_deref(),
            Some("window.scrollTo(0, 0)")
        );

        // Reload from disk and verify removal persists.
        install(Some(dir.path()));
        assert_eq!(bookmarklets().len(), 2);
        remove_bookmarklet("Outline");
        install(Some(dir.path()));
        let remaining = bookmarklets();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].name, "Scroll Top");
    }

    #[test]
    fn page_watch_detects_content_changes_and_persists_baseline() {
        let dir = tempfile::tempdir().expect("temp profile");
        install(Some(dir.path()));

        assert!(watch_url("", "Empty").is_err());
        watch_url("https://status.example/", "Status Page").expect("watches URL");
        // Idempotent duplicate watch keeps one entry.
        watch_url("https://status.example/", "Status Page").expect("duplicate ok");
        assert_eq!(watches().len(), 1);
        assert!(!watches()[0].has_baseline);

        // First check establishes baseline (no change reported).
        assert!(!record_watch_check(
            "https://status.example/",
            "All systems operational"
        ));
        assert!(watches()[0].has_baseline);
        assert!(!watches()[0].changed);

        // Whitespace-only reformatting is not a change.
        assert!(!record_watch_check(
            "https://status.example/",
            "All   systems\noperational "
        ));

        // Real content change returns true.
        assert!(record_watch_check(
            "https://status.example/",
            "Degraded performance on API"
        ));
        assert!(watches()[0].changed);

        // Same content again returns false.
        assert!(!record_watch_check(
            "https://status.example/",
            "Degraded performance on API"
        ));

        // Persisted baseline survives reload and detects a later change immediately.
        install(Some(dir.path()));
        assert_eq!(watches().len(), 1);
        assert!(watches()[0].has_baseline);
        assert!(!record_watch_check(
            "https://status.example/",
            "Degraded  performance on API"
        ));
        assert!(record_watch_check(
            "https://status.example/",
            "Incident resolved"
        ));

        // Unwatched URL returns false on check and disappears on reload.
        unwatch_url("https://status.example/");
        assert!(!record_watch_check("https://status.example/", "anything"));
        install(Some(dir.path()));
        assert!(watches().is_empty());
    }

    #[test]
    fn ui_modes_transition_and_exit_to_normal() {
        install(None);
        assert_eq!(ui_mode(), UiMode::Normal);
        assert!(chrome_visibility().toolbar);

        assert!(!toggle_hide_toolbar().toolbar);
        assert_eq!(ui_mode(), UiMode::HideToolbar);

        assert!(!toggle_hide_all().tab_strip);
        assert_eq!(ui_mode(), UiMode::HideAll);

        assert!(!enter_share_mode().status_bar);
        assert_eq!(ui_mode(), UiMode::Share);

        assert!(exit_ui_mode());
        assert_eq!(ui_mode(), UiMode::Normal);
        assert!(!exit_ui_mode());
    }
}
