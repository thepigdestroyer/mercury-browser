// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Reader mode and reading list for Mercury Browser.
//!
//! - **Reader mode** tracks per-tab reader state and typography preferences, extracts clean
//!   article HTML through [`mercury_reader`], places the rendered document on the process-wide
//!   [`mercury_reader::reader_shelf`] served by `talaria-servo`'s `mercury-reader:` protocol
//!   handler, and toggles between the reader page and the original URL.
//! - **Reading list** persists saved articles in the profile's SQLite store
//!   (`places.sqlite`, via [`mercury_store::Store`]), falling back to a private JSON file
//!   (`reading-list.json`, mode 0600) or in-memory list when no profile database is available.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use mercury_reader::{
    Article, READER_SCHEME, ReaderFont, ReaderPage, ReaderStyle, ReaderTheme, extract,
    parse_reader_url, reader_shelf,
};
use mercury_settings::write_private_atomic;
use mercury_store::{NewReadingListEntry, ReadingListEntry, ReadingListFilter, Store};
use serde_json::{Value, json};
use talaria_core::TabId;

const READING_LIST_JSON_FILE: &str = "reading-list.json";
const READING_LIST_JSON_VERSION: u64 = 1;

/// An article extracted and rendered as a complete script-free reader HTML document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RenderedArticle {
    /// The original web page URL the article was extracted from.
    pub(crate) original_url: String,
    /// The `mercury-reader:<id>` URL served from the process-wide reader shelf.
    pub(crate) reader_url: String,
    /// The article's title.
    pub(crate) title: String,
    /// The author, when present.
    pub(crate) byline: Option<String>,
    /// The site name, when known.
    pub(crate) site_name: Option<String>,
    /// A short summary, when available.
    pub(crate) excerpt: Option<String>,
    /// Total words in the extracted article text.
    pub(crate) word_count: usize,
    /// Estimated reading time in minutes (at least 1).
    pub(crate) reading_minutes: usize,
    /// The complete sanitised HTML document placed on the reader shelf.
    pub(crate) html: String,
}

/// Snapshot of a tab's reader mode state and active typography preferences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabReaderState {
    pub(crate) active: bool,
    pub(crate) original_url: Option<String>,
    pub(crate) reader_url: Option<String>,
    pub(crate) style: ReaderStyle,
    pub(crate) pending_extraction: bool,
}

impl TabReaderState {
    fn inactive(style: ReaderStyle) -> Self {
        Self {
            active: false,
            original_url: None,
            reader_url: None,
            style,
            pending_extraction: false,
        }
    }
}

/// One saved reading list item, as shown in the Reading List panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReadingItemSummary {
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) excerpt: String,
    pub(crate) added_at_ms: i64,
    pub(crate) read: bool,
    pub(crate) has_offline_copy: bool,
}

impl From<ReadingListEntry> for ReadingItemSummary {
    fn from(entry: ReadingListEntry) -> Self {
        Self {
            url: entry.url,
            title: entry.title.unwrap_or_default(),
            excerpt: entry.excerpt.unwrap_or_default(),
            added_at_ms: entry.added_at,
            read: entry.read_at.is_some(),
            has_offline_copy: entry.content.is_some(),
        }
    }
}

#[derive(Clone, Debug)]
struct TabSlot {
    active: bool,
    original_url: Option<String>,
    reader_url: Option<String>,
    pending_extraction: bool,
    article: Option<Article>,
}

#[derive(Clone, Debug)]
struct FallbackItem {
    url: String,
    title: String,
    excerpt: String,
    content: Option<String>,
    added_at_ms: i64,
    read_at_ms: Option<i64>,
}

impl FallbackItem {
    fn to_summary(&self) -> ReadingItemSummary {
        ReadingItemSummary {
            url: self.url.clone(),
            title: self.title.clone(),
            excerpt: self.excerpt.clone(),
            added_at_ms: self.added_at_ms,
            read: self.read_at_ms.is_some(),
            has_offline_copy: self.content.is_some(),
        }
    }
}

enum ReadingBackend {
    Sqlite(Store),
    Fallback {
        items: Vec<FallbackItem>,
        json_path: Option<PathBuf>,
    },
}

impl Default for ReadingBackend {
    fn default() -> Self {
        Self::Fallback {
            items: Vec::new(),
            json_path: None,
        }
    }
}

struct State {
    tabs: HashMap<TabId, TabSlot>,
    style: ReaderStyle,
    backend: ReadingBackend,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tabs: HashMap::new(),
            style: ReaderStyle::new(),
            backend: ReadingBackend::default(),
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Initialises the reading list backend for `profile_root` (opening `places.sqlite` when a
/// profile directory is given, falling back to `reading-list.json` or an in-memory store
/// otherwise) and resets per-tab reader state for the run.
pub(crate) fn install(profile_root: Option<&Path>) {
    let backend = match profile_root {
        Some(root) => open_profile_backend(root),
        None => ReadingBackend::Fallback {
            items: Vec::new(),
            json_path: None,
        },
    };
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.tabs.clear();
        state.style = ReaderStyle::new();
        state.backend = backend;
    });
}

fn open_profile_backend(profile_root: &Path) -> ReadingBackend {
    let db_path = profile_root.join("places.sqlite");
    if let Err(error) = ensure_private_file(&db_path) {
        log::warn!(
            "reading list could not prepare {}: {error}; using JSON fallback",
            db_path.display()
        );
        return open_json_fallback(profile_root);
    }
    match Store::open(&db_path) {
        Ok(store) => ReadingBackend::Sqlite(store),
        Err(error) => {
            log::warn!(
                "reading list could not open {}: {error}; using JSON fallback",
                db_path.display()
            );
            open_json_fallback(profile_root)
        }
    }
}

fn open_json_fallback(profile_root: &Path) -> ReadingBackend {
    let json_path = profile_root.join(READING_LIST_JSON_FILE);
    let items = load_json_items(&json_path);
    ReadingBackend::Fallback {
        items,
        json_path: Some(json_path),
    }
}

#[cfg(unix)]
fn ensure_private_file(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};

    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    if file.metadata()?.permissions().mode() & 0o077 != 0 {
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_private_file(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

fn load_json_items(path: &Path) -> Vec<FallbackItem> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        log::warn!("reading-list.json is not valid JSON; starting empty");
        return Vec::new();
    };
    if value.get("format_version").and_then(Value::as_u64) != Some(READING_LIST_JSON_VERSION) {
        return Vec::new();
    }
    let Some(entries) = value.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let url = entry.get("url")?.as_str()?.trim();
            if url.is_empty() {
                return None;
            }
            Some(FallbackItem {
                url: url.to_owned(),
                title: entry
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                excerpt: entry
                    .get("excerpt")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                content: entry
                    .get("content")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                added_at_ms: entry
                    .get("added_at_ms")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
                read_at_ms: entry.get("read_at_ms").and_then(Value::as_i64),
            })
        })
        .collect()
}

fn save_json_items(path: &Path, items: &[FallbackItem]) -> Result<(), String> {
    let encoded_items = items
        .iter()
        .map(|item| {
            json!({
                "url": item.url,
                "title": item.title,
                "excerpt": item.excerpt,
                "content": item.content,
                "added_at_ms": item.added_at_ms,
                "read_at_ms": item.read_at_ms,
            })
        })
        .collect::<Vec<_>>();
    let document = json!({
        "format_version": READING_LIST_JSON_VERSION,
        "items": encoded_items,
    });
    let mut bytes = serde_json::to_vec_pretty(&document)
        .map_err(|error| format!("failed to serialise reading list: {error}"))?;
    bytes.push(b'\n');
    write_private_atomic(path, &bytes)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Whether `url` is a valid `mercury-reader:<id>` reader page address.
pub(crate) fn is_reader_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some((scheme, rest)) = trimmed.split_once(':') else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case(READER_SCHEME) {
        return false;
    }
    parse_reader_url(&format!("{READER_SCHEME}:{rest}")).is_some()
}

/// Extracts the main article from `html` (at `url`), renders a script-free reader page with the
/// current reader typography preferences, puts it on the process-wide reader shelf, and returns
/// the rendered article and its `mercury-reader:` URL.
pub(crate) fn extract_reader_html(url: &str, html: &str) -> Result<RenderedArticle, String> {
    let style = reader_style();
    extract_reader_html_with_style(url, html, style)
}

/// Like [`extract_reader_html`], using an explicit [`ReaderStyle`].
pub(crate) fn extract_reader_html_with_style(
    url: &str,
    html: &str,
    style: ReaderStyle,
) -> Result<RenderedArticle, String> {
    let (article, rendered) = extract_and_render(url, html, style)?;
    let _ = article;
    Ok(rendered)
}

fn extract_and_render(
    url: &str,
    html: &str,
    style: ReaderStyle,
) -> Result<(Article, RenderedArticle), String> {
    let trimmed_url = url.trim();
    let source_url = (!trimmed_url.is_empty()).then_some(trimmed_url);
    let article = extract(html, source_url)
        .ok_or_else(|| "no readable article found on this page".to_owned())?;
    let rendered = render_article_to_shelf(&article, style);
    Ok((article, rendered))
}

fn render_article_to_shelf(article: &Article, style: ReaderStyle) -> RenderedArticle {
    let page = ReaderPage::new(article).style(style);
    let reading_minutes = page.reading_minutes();
    let rendered_html = page.render();
    let reader_url = reader_shelf().insert(rendered_html.clone()).url();
    RenderedArticle {
        original_url: article.url.clone(),
        reader_url,
        title: article.title.clone(),
        byline: article.byline.clone(),
        site_name: article.site_name.clone(),
        excerpt: article.excerpt.clone(),
        word_count: article.word_count,
        reading_minutes,
        html: rendered_html,
    }
}

/// Toggles reader mode for `tab_id` currently showing `url`.
///
/// - When leaving reader mode (the tab is active in reader mode or `url` is a `mercury-reader:`
///   URL), marks reader mode inactive and returns `Some(original_url)` so the caller can navigate
///   back to the original page.
/// - When entering reader mode, marks extraction as pending for `tab_id` and returns `None` so
///   the caller can fetch the page HTML and call [`enter_reader_for_tab`].
pub(crate) fn toggle_reader_for_tab(tab_id: TabId, url: &str) -> Option<String> {
    let trimmed = url.trim();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let currently_in_reader =
            is_reader_url(trimmed) || state.tabs.get(&tab_id).is_some_and(|slot| slot.active);
        if currently_in_reader {
            if let Some(slot) = state.tabs.get_mut(&tab_id) {
                slot.active = false;
                slot.pending_extraction = false;
                return slot.original_url.clone();
            }
            return None;
        }
        if trimmed.is_empty() {
            return None;
        }
        let slot = state.tabs.entry(tab_id).or_insert_with(|| TabSlot {
            active: false,
            original_url: None,
            reader_url: None,
            pending_extraction: false,
            article: None,
        });
        slot.active = false;
        slot.original_url = Some(trimmed.to_owned());
        slot.pending_extraction = true;
        None
    })
}

/// Completes entering reader mode for `tab_id` using the extracted `html` of `url`.
pub(crate) fn enter_reader_for_tab(
    tab_id: TabId,
    url: &str,
    html: &str,
) -> Result<RenderedArticle, String> {
    let style = reader_style();
    match extract_and_render(url, html, style) {
        Ok((article, rendered)) => {
            STATE.with(|state| {
                let mut state = state.borrow_mut();
                state.tabs.insert(
                    tab_id,
                    TabSlot {
                        active: true,
                        original_url: Some(url.trim().to_owned()),
                        reader_url: Some(rendered.reader_url.clone()),
                        pending_extraction: false,
                        article: Some(article),
                    },
                );
            });
            Ok(rendered)
        }
        Err(error) => {
            STATE.with(|state| {
                if let Some(slot) = state.borrow_mut().tabs.get_mut(&tab_id) {
                    slot.pending_extraction = false;
                }
            });
            Err(error)
        }
    }
}

/// Leaves reader mode for `tab_id` if active, returning the original URL to restore.
#[allow(dead_code)]
pub(crate) fn exit_reader_for_tab(tab_id: TabId) -> Option<String> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let slot = state.tabs.get_mut(&tab_id)?;
        slot.pending_extraction = false;
        if !slot.active {
            return None;
        }
        slot.active = false;
        slot.original_url.clone()
    })
}

/// Drops per-tab reader state when a tab closes.
pub(crate) fn remove_tab(tab_id: TabId) {
    STATE.with(|state| {
        state.borrow_mut().tabs.remove(&tab_id);
    });
}

/// Returns the current reader state and style preferences for `tab_id`.
pub(crate) fn tab_reader_state(tab_id: TabId) -> TabReaderState {
    STATE.with(|state| {
        let state = state.borrow();
        let style = state.style;
        match state.tabs.get(&tab_id) {
            Some(slot) => TabReaderState {
                active: slot.active,
                original_url: slot.original_url.clone(),
                reader_url: slot.reader_url.clone(),
                style,
                pending_extraction: slot.pending_extraction,
            },
            None => TabReaderState::inactive(style),
        }
    })
}

/// Current reader typography preferences.
pub(crate) fn reader_style() -> ReaderStyle {
    STATE.with(|state| state.borrow().style)
}

/// Replaces the reader typography preferences (values are clamped to valid reader ranges).
#[allow(dead_code)]
pub(crate) fn set_reader_style(style: ReaderStyle) {
    let clamped = ReaderStyle {
        theme: style.theme,
        font: style.font,
        font_size_px: style.font_size(),
        line_height_tenths: style.line_height_tenths.clamp(12, 22),
        max_width_px: style.max_width(),
    };
    STATE.with(|state| {
        state.borrow_mut().style = clamped;
    });
}

/// Adjusts the reader font size by `delta` pixels (clamped to `12..=32`) and returns the new size.
pub(crate) fn adjust_font_size(delta: i8) -> u8 {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let current = i16::from(state.style.font_size());
        let next = (current + i16::from(delta)).clamp(12, 32) as u8;
        state.style.font_size_px = next;
        next
    })
}

/// Cycles the reader colour theme (`Auto` -> `Light` -> `Sepia` -> `Dark` -> `Auto`).
pub(crate) fn cycle_reader_theme() -> ReaderTheme {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let next = match state.style.theme {
            ReaderTheme::Auto => ReaderTheme::Light,
            ReaderTheme::Light => ReaderTheme::Sepia,
            ReaderTheme::Sepia => ReaderTheme::Dark,
            ReaderTheme::Dark => ReaderTheme::Auto,
        };
        state.style.theme = next;
        next
    })
}

/// Sets the reader colour theme.
#[allow(dead_code)]
pub(crate) fn set_reader_theme(theme: ReaderTheme) {
    STATE.with(|state| {
        state.borrow_mut().style.theme = theme;
    });
}

/// Sets the reader font family (`Serif` or `Sans`).
pub(crate) fn set_reader_font(font: ReaderFont) {
    STATE.with(|state| {
        state.borrow_mut().style.font = font;
    });
}

/// Sets the reader column max width in pixels (clamped to `400..=1200`).
pub(crate) fn set_reader_max_width(max_width_px: u16) {
    STATE.with(|state| {
        state.borrow_mut().style.max_width_px = max_width_px.clamp(400, 1200);
    });
}

/// Re-renders an active reader tab using the latest typography preferences, returning the new
/// `mercury-reader:` URL to reload if the tab is in reader mode with a cached article.
pub(crate) fn re_render_tab_reader(tab_id: TabId) -> Option<String> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let style = state.style;
        let slot = state.tabs.get_mut(&tab_id)?;
        if !slot.active {
            return None;
        }
        let article = slot.article.as_ref()?;
        let rendered = render_article_to_shelf(article, style);
        slot.reader_url = Some(rendered.reader_url.clone());
        Some(rendered.reader_url)
    })
}

/// Adds `url` with `title` to the reading list (replacing any existing copy for the same URL).
pub(crate) fn add_to_reading_list(url: &str, title: &str) -> Result<(), String> {
    add_reading_article(url, title, None, None)
}

/// Adds an article to the reading list with optional `excerpt` and offline `content_html`.
pub(crate) fn add_reading_article(
    url: &str,
    title: &str,
    excerpt: Option<&str>,
    content_html: Option<&str>,
) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("URL must not be empty".to_owned());
    }
    let clean_title = title.trim();
    let title_opt = (!clean_title.is_empty()).then(|| clean_title.to_owned());
    let excerpt_opt = excerpt
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    let content_opt = content_html.map(str::to_owned);
    let now = now_ms();

    STATE.with(|state| {
        let mut state = state.borrow_mut();
        match &mut state.backend {
            ReadingBackend::Sqlite(store) => {
                let entry = NewReadingListEntry {
                    url: url.to_owned(),
                    title: title_opt,
                    excerpt: excerpt_opt,
                    content: content_opt,
                };
                store
                    .add_reading_list_entry(&entry, now)
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            }
            ReadingBackend::Fallback { items, json_path } => {
                if let Some(existing) = items.iter_mut().find(|item| item.url == url) {
                    if let Some(new_title) = title_opt {
                        existing.title = new_title;
                    }
                    if let Some(new_excerpt) = excerpt_opt {
                        existing.excerpt = new_excerpt;
                    }
                    if let Some(new_content) = content_opt {
                        existing.content = Some(new_content);
                    }
                    existing.read_at_ms = None;
                } else {
                    items.push(FallbackItem {
                        url: url.to_owned(),
                        title: title_opt.unwrap_or_default(),
                        excerpt: excerpt_opt.unwrap_or_default(),
                        content: content_opt,
                        added_at_ms: now,
                        read_at_ms: None,
                    });
                }
                if let Some(path) = json_path {
                    save_json_items(path, items)?;
                }
                Ok(())
            }
        }
    })
}

/// Lists reading list items, newest first. When `unread_only` is `true`, read items are omitted.
pub(crate) fn list_reading_items(unread_only: bool) -> Vec<ReadingItemSummary> {
    STATE.with(|state| {
        let state = state.borrow();
        match &state.backend {
            ReadingBackend::Sqlite(store) => {
                let filter = if unread_only {
                    ReadingListFilter::Unread
                } else {
                    ReadingListFilter::All
                };
                match store.reading_list(filter) {
                    Ok(entries) => entries.into_iter().map(ReadingItemSummary::from).collect(),
                    Err(error) => {
                        log::warn!("failed to list reading items: {error}");
                        Vec::new()
                    }
                }
            }
            ReadingBackend::Fallback { items, .. } => {
                let mut rows: Vec<(usize, &FallbackItem)> = items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| !unread_only || item.read_at_ms.is_none())
                    .collect();
                rows.sort_by(|(idx_a, a), (idx_b, b)| {
                    b.added_at_ms
                        .cmp(&a.added_at_ms)
                        .then_with(|| idx_b.cmp(idx_a))
                });
                rows.into_iter()
                    .map(|(_, item)| item.to_summary())
                    .collect()
            }
        }
    })
}

/// Number of unread items currently in the reading list.
pub(crate) fn unread_count() -> usize {
    STATE.with(|state| {
        let state = state.borrow();
        match &state.backend {
            ReadingBackend::Sqlite(store) => store
                .unread_reading_list_count()
                .ok()
                .and_then(|count| usize::try_from(count).ok())
                .unwrap_or(0),
            ReadingBackend::Fallback { items, .. } => items
                .iter()
                .filter(|item| item.read_at_ms.is_none())
                .count(),
        }
    })
}

/// Marks the reading list entry matching `url` as read (`true`) or unread (`false`).
pub(crate) fn mark_read(url: &str, read: bool) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("URL must not be empty".to_owned());
    }
    let now = now_ms();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        match &mut state.backend {
            ReadingBackend::Sqlite(store) => {
                let id = find_sqlite_id(store, url)?;
                store
                    .set_reading_list_read(id, read, now)
                    .map_err(|error| error.to_string())?;
                Ok(())
            }
            ReadingBackend::Fallback { items, json_path } => {
                let Some(item) = items.iter_mut().find(|item| item.url == url) else {
                    return Err(format!("reading list item not found: {url}"));
                };
                item.read_at_ms = read.then_some(now);
                if let Some(path) = json_path {
                    save_json_items(path, items)?;
                }
                Ok(())
            }
        }
    })
}

/// Removes the reading list entry matching `url`.
pub(crate) fn remove_from_reading_list(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("URL must not be empty".to_owned());
    }
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        match &mut state.backend {
            ReadingBackend::Sqlite(store) => {
                let id = find_sqlite_id(store, url)?;
                store
                    .remove_reading_list_entry(id)
                    .map_err(|error| error.to_string())?;
                Ok(())
            }
            ReadingBackend::Fallback { items, json_path } => {
                let before = items.len();
                items.retain(|item| item.url != url);
                if items.len() == before {
                    return Err(format!("reading list item not found: {url}"));
                }
                if let Some(path) = json_path {
                    save_json_items(path, items)?;
                }
                Ok(())
            }
        }
    })
}

fn find_sqlite_id(store: &Store, url: &str) -> Result<mercury_store::ReadingListEntryId, String> {
    for filter in [ReadingListFilter::All, ReadingListFilter::Archived] {
        let entries = store
            .reading_list(filter)
            .map_err(|error| error.to_string())?;
        if let Some(entry) = entries.into_iter().find(|entry| entry.url == url) {
            return Ok(entry.id);
        }
    }
    Err(format!("reading list item not found: {url}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ARTICLE_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <title>Baking Sourdough at Home | Hearth Notes</title>
  <meta name="author" content="Ada Baker">
  <meta property="og:site_name" content="Hearth Notes">
</head>
<body>
  <nav><a href="/">Home</a> <a href="/about">About</a></nav>
  <main>
    <article>
      <h1>Baking Sourdough at Home</h1>
      <p>Sourdough bread begins with flour, water, salt, and patience. Mixing a vigorous starter into well-hydrated dough builds structure slowly over several hours.</p>
      <p>Gentle folds strengthen the gluten network without tearing the delicate crumb. Baking inside a preheated Dutch oven traps steam for a blistered crust.</p>
      <script>window.evil = true;</script>
    </article>
  </main>
  <footer>Copyright Hearth Notes</footer>
</body>
</html>"#;

    #[test]
    fn extracts_and_renders_article_onto_reader_shelf() {
        install(None);
        let rendered = extract_reader_html("https://hearth.example/sourdough", SAMPLE_ARTICLE_HTML)
            .expect("article extracts");

        assert_eq!(rendered.original_url, "https://hearth.example/sourdough");
        assert_eq!(rendered.title, "Baking Sourdough at Home");
        assert_eq!(rendered.byline.as_deref(), Some("Ada Baker"));
        assert_eq!(rendered.site_name.as_deref(), Some("Hearth Notes"));
        assert!(rendered.word_count >= 30);
        assert!(rendered.reading_minutes >= 1);
        assert!(is_reader_url(&rendered.reader_url));
        assert!(rendered.html.contains("Baking Sourdough at Home"));
        assert!(!rendered.html.contains("<script"));

        let page_id = parse_reader_url(&rendered.reader_url).expect("reader URL parses");
        let on_shelf = reader_shelf().get(page_id).expect("page stored on shelf");
        assert_eq!(on_shelf, rendered.html);
    }

    #[test]
    fn rejects_non_article_html() {
        install(None);
        let err = extract_reader_html(
            "https://example.com/",
            "<html><body><nav><a href='/a'>A</a></nav></body></html>",
        )
        .expect_err("short non-article page must not extract");
        assert!(err.contains("no readable article"));
    }

    #[test]
    fn reader_url_detection_and_tab_toggle_round_trip() {
        install(None);
        assert!(is_reader_url("mercury-reader:1"));
        assert!(is_reader_url("MERCURY-READER:42#heading"));
        assert!(!is_reader_url("mercury-reader:0"));
        assert!(!is_reader_url("mercury-reader:abc"));
        assert!(!is_reader_url("42"));
        assert!(!is_reader_url("https://example.com/1"));

        let tab = TabId::new(7);
        let url = "https://hearth.example/sourdough";
        // First toggle requests extraction and returns None.
        assert_eq!(toggle_reader_for_tab(tab, url), None);
        let pending = tab_reader_state(tab);
        assert!(!pending.active);
        assert!(pending.pending_extraction);
        assert_eq!(pending.original_url.as_deref(), Some(url));

        // Completing extraction activates reader mode.
        let rendered = enter_reader_for_tab(tab, url, SAMPLE_ARTICLE_HTML).expect("enters reader");
        let active = tab_reader_state(tab);
        assert!(active.active);
        assert!(!active.pending_extraction);
        assert_eq!(
            active.reader_url.as_deref(),
            Some(rendered.reader_url.as_str())
        );

        // Adjusting typography re-renders a fresh reader page on the shelf.
        assert_eq!(adjust_font_size(2), 20);
        assert_eq!(cycle_reader_theme(), ReaderTheme::Light);
        set_reader_font(ReaderFont::Sans);
        set_reader_max_width(800);
        let updated_url = re_render_tab_reader(tab).expect("re-rendered");
        assert_ne!(updated_url, rendered.reader_url);
        let updated_html = reader_shelf()
            .get(parse_reader_url(&updated_url).expect("parses"))
            .expect("on shelf");
        assert!(updated_html.contains("data-theme=\"light\""));
        assert!(updated_html.contains("--reader-font-size: 20px"));
        assert!(updated_html.contains("--reader-width: 800px"));

        // Second toggle exits reader mode and returns the original URL.
        assert_eq!(
            toggle_reader_for_tab(tab, &updated_url).as_deref(),
            Some(url)
        );
        assert!(!tab_reader_state(tab).active);

        remove_tab(tab);
        assert_eq!(tab_reader_state(tab).original_url, None);
    }

    #[test]
    fn reading_list_persists_in_profile_sqlite_store() {
        let dir = tempfile::tempdir().expect("temp profile");
        install(Some(dir.path()));

        add_to_reading_list("https://a.example/one", "Article One").expect("adds first");
        add_to_reading_list("https://b.example/two", "Article Two").expect("adds second");
        assert_eq!(list_reading_items(false).len(), 2);
        assert_eq!(unread_count(), 2);

        mark_read("https://a.example/one", true).expect("marks read");
        assert_eq!(unread_count(), 1);
        let unread = list_reading_items(true);
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0].url, "https://b.example/two");

        // Reinstall from the same profile directory to verify SQLite persistence.
        install(Some(dir.path()));
        let all = list_reading_items(false);
        assert_eq!(all.len(), 2);
        let first = all
            .iter()
            .find(|item| item.url == "https://a.example/one")
            .expect("first persisted");
        assert_eq!(first.title, "Article One");
        assert!(first.read);

        mark_read("https://a.example/one", false).expect("marks unread");
        assert_eq!(list_reading_items(true).len(), 2);

        remove_from_reading_list("https://b.example/two").expect("removes second");
        install(Some(dir.path()));
        let remaining = list_reading_items(false);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].url, "https://a.example/one");
    }

    #[test]
    fn reading_list_works_without_profile_and_rejects_missing_or_empty() {
        install(None);
        assert!(add_to_reading_list("   ", "Blank").is_err());
        assert!(mark_read("https://missing.example/", true).is_err());
        assert!(remove_from_reading_list("https://missing.example/").is_err());

        add_reading_article(
            "https://c.example/offline",
            "Offline Copy",
            Some("Short summary"),
            Some("<html><body>hi</body></html>"),
        )
        .expect("adds offline article");
        let items = list_reading_items(false);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Offline Copy");
        assert_eq!(items[0].excerpt, "Short summary");
        assert!(items[0].has_offline_copy);
        assert!(!items[0].read);

        mark_read("https://c.example/offline", true).expect("marks read");
        assert!(list_reading_items(true).is_empty());
        remove_from_reading_list("https://c.example/offline").expect("removes");
        assert!(list_reading_items(false).is_empty());
    }
}
