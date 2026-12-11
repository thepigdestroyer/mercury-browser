// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The JavaScript console (the Develop menu, MJ02): keeps the lines the pages wrote with
//! `console.*` or as uncaught errors, one list per tab, and shows the active tab's in a window
//! of its own. The engine reports a line as `BrowserEvent::ConsoleMessage`; the event pump
//! records it here before the controller sees it.
//!
//! What a tab keeps is bounded by lines *and* bytes: a page can log one enormous line, or a
//! thousand large ones, and neither may grow the browser without end (M1).

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use mercury_ui::{ConsoleLevel, ConsoleRow, ConsoleWindow};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use talaria_core::{BrowserController, TabId};

/// How many lines one tab keeps: beyond it, the oldest are dropped.
pub(crate) const MAX_LINES_PER_TAB: usize = 1000;

/// How many bytes of text one tab keeps: beyond it, the oldest lines are dropped.
pub(crate) const MAX_BYTES_PER_TAB: usize = 256 * 1024;

/// One line of a page's console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConsoleEntry {
    pub(crate) level: talaria_core::ConsoleLevel,
    pub(crate) text: String,
}

/// One tab's lines, oldest first, with what they cost and how many have gone.
#[derive(Debug, Default)]
struct TabLines {
    lines: VecDeque<ConsoleEntry>,
    /// The bytes of text the lines hold (their lengths, not their capacity).
    bytes: usize,
    /// How many lines were dropped from the front; what the window uses to append in place.
    dropped: u64,
}

/// The lines by tab, oldest first.
#[derive(Debug, Default)]
pub(crate) struct ConsoleLog {
    tabs: HashMap<TabId, TabLines>,
}

impl ConsoleLog {
    /// Keeps `entry` for `tab`, dropping the oldest lines beyond the line or byte bound.
    pub(crate) fn record(&mut self, tab: TabId, mut entry: ConsoleEntry) {
        // The engine already shortens a message; this is the second line of defence for any
        // other producer of console lines.
        entry.text = talaria_servo::truncate_message(entry.text);
        let lines = self.tabs.entry(tab).or_default();
        lines.bytes += entry.text.len();
        lines.lines.push_back(entry);
        while lines.lines.len() > MAX_LINES_PER_TAB || lines.bytes > MAX_BYTES_PER_TAB {
            let Some(oldest) = lines.lines.pop_front() else {
                break;
            };
            lines.bytes -= oldest.text.len();
            lines.dropped += 1;
        }
    }

    pub(crate) fn lines(&self, tab: TabId) -> impl Iterator<Item = &ConsoleEntry> {
        self.tabs
            .get(&tab)
            .into_iter()
            .flat_map(|lines| lines.lines.iter())
    }

    /// How many lines `tab` keeps.
    pub(crate) fn len(&self, tab: TabId) -> usize {
        self.tabs.get(&tab).map_or(0, |lines| lines.lines.len())
    }

    /// How many lines `tab` has dropped from the front.
    pub(crate) fn dropped(&self, tab: TabId) -> u64 {
        self.tabs.get(&tab).map_or(0, |lines| lines.dropped)
    }

    /// The bytes of text `tab` keeps (the tests check the bound through it).
    #[cfg(test)]
    pub(crate) fn bytes(&self, tab: TabId) -> usize {
        self.tabs.get(&tab).map_or(0, |lines| lines.bytes)
    }

    pub(crate) fn clear(&mut self, tab: TabId) {
        self.tabs.remove(&tab);
    }

    /// The tab closed: its lines go.
    pub(crate) fn forget(&mut self, tab: TabId) {
        self.tabs.remove(&tab);
    }

    /// How many of the tab's lines are errors.
    pub(crate) fn error_count(&self, tab: TabId) -> usize {
        self.lines(tab)
            .filter(|entry| entry.level.is_error())
            .count()
    }
}

/// What the window's rows hold: the tab, how many lines had been dropped, and how many shown.
type Shown = (TabId, u64, usize);

struct ConsoleWindowState {
    window: ConsoleWindow,
    /// The window's rows, as the `VecModel` it was given (Slint's `ModelRc` is the handle).
    rows: ModelRc<ConsoleRow>,
    shown: Option<Shown>,
}

thread_local! {
    static LOG: RefCell<ConsoleLog> = RefCell::default();
    static WINDOW: RefCell<Option<ConsoleWindowState>> = const { RefCell::new(None) };
    /// A browser-level message (the devtools server started or failed), not a page's line.
    static NOTICE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Keeps a line the page of `tab` wrote. Called from the event pump before the controller.
/// Returns whether the console is on screen, and so whether the UI has to sync for it.
pub(crate) fn record(tab: TabId, level: talaria_core::ConsoleLevel, text: String) -> bool {
    LOG.with(|log| log.borrow_mut().record(tab, ConsoleEntry { level, text }));
    is_showing()
}

/// A tab closed: its lines go.
pub(crate) fn forget_tab(tab: TabId) {
    LOG.with(|log| log.borrow_mut().forget(tab));
}

fn level_to_ui(level: talaria_core::ConsoleLevel) -> ConsoleLevel {
    use talaria_core::ConsoleLevel as Core;
    match level {
        Core::Log => ConsoleLevel::Log,
        Core::Debug => ConsoleLevel::Debug,
        Core::Info => ConsoleLevel::Info,
        Core::Warn => ConsoleLevel::Warn,
        Core::Error => ConsoleLevel::Error,
        Core::Trace => ConsoleLevel::Trace,
        Core::Dir => ConsoleLevel::Dir,
        Core::Table => ConsoleLevel::Table,
    }
}

/// Whether `character` can make one console line look like another (a newline, an ANSI escape,
/// a right-to-left override), and so is shown as its escape instead of as itself (m8).
fn is_disguising(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

/// A page's line as the console shows it: control characters and bidi overrides escaped, so a
/// line cannot pretend to be another level or another line (m8).
pub(crate) fn sanitize(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\n' => shown.push_str("\\n"),
            '\r' => shown.push_str("\\r"),
            '\t' => shown.push_str("\\t"),
            character if is_disguising(character) => {
                shown.push_str(&format!("\\u{{{:04X}}}", u32::from(character)));
            }
            character => shown.push(character),
        }
    }
    shown
}

/// The `VecModel` behind a window's rows: `ModelRc` is the clonable handle, the model itself
/// is not clonable.
fn row_model(rows: &ModelRc<ConsoleRow>) -> &VecModel<ConsoleRow> {
    rows.as_any()
        .downcast_ref::<VecModel<ConsoleRow>>()
        .expect("the console's rows are a VecModel")
}

fn row(entry: &ConsoleEntry) -> ConsoleRow {
    ConsoleRow {
        level: level_to_ui(entry.level),
        text: sanitize(&entry.text).into(),
    }
}

fn rows(entries: impl Iterator<Item = ConsoleEntry>) -> Vec<ConsoleRow> {
    entries.map(|entry| row(&entry)).collect()
}

/// Where an append starts, if the window already shows a prefix of `tab`'s lines: the tab is
/// the same, no line was dropped since, and nothing was removed from the end (m6).
fn append_start(shown: Option<Shown>, tab: TabId, dropped: u64, len: usize) -> Option<usize> {
    shown
        .filter(|(shown_tab, shown_dropped, shown_len)| {
            *shown_tab == tab && *shown_dropped == dropped && *shown_len <= len
        })
        .map(|(_, _, shown_len)| shown_len)
}

fn is_showing() -> bool {
    WINDOW.with(|window| {
        window
            .borrow()
            .as_ref()
            .is_some_and(|state| state.window.window().is_visible())
    })
}

/// Sets a browser-level notice (the devtools server's address or failure) in the console
/// window, if it is open. It is not a page's line, so a page cannot have written it (m5).
pub(crate) fn notice(text: impl Into<String>) {
    let text = text.into();
    NOTICE.with(|notice| notice.replace(text.clone()));
    WINDOW.with(|window| {
        if let Some(state) = window.borrow().as_ref() {
            state.window.set_notice(text.into());
        }
    });
}

/// Updates the open console window from `controller` (the active tab's lines). Does nothing
/// while the window has never been opened.
pub(crate) fn sync(controller: &BrowserController) {
    let Some(window) = WINDOW.with(|window| {
        window
            .borrow()
            .as_ref()
            .map(|state| state.window.clone_strong())
    }) else {
        return;
    };
    let tab = controller.active_tab_id();
    let (title, errors, dropped, len, appended) = LOG.with(|log| {
        let log = log.borrow();
        let shown = WINDOW.with(|window| window.borrow().as_ref().and_then(|state| state.shown));
        (
            controller.active_state().page_title().to_owned(),
            i32::try_from(log.error_count(tab)).unwrap_or(i32::MAX),
            log.dropped(tab),
            log.len(tab),
            append_start(shown, tab, log.dropped(tab), log.len(tab)),
        )
    });
    window.set_tab_title(title.into());
    window.set_error_count(errors);
    // Read the lines before borrowing the window: the log and the window are never borrowed in
    // both orders on one thread.
    let (append, new_rows) = match appended {
        // Only new lines since the last sync: push them instead of rebuilding every row.
        Some(start) => (
            true,
            LOG.with(|log| log.borrow().lines(tab).skip(start).map(row).collect()),
        ),
        None => (
            false,
            LOG.with(|log| rows(log.borrow().lines(tab).cloned())),
        ),
    };
    WINDOW.with(|window| {
        let mut window = window.borrow_mut();
        let Some(state) = window.as_mut() else {
            return;
        };
        let rows = row_model(&state.rows);
        if append {
            for row in new_rows {
                rows.push(row);
            }
        } else {
            rows.set_vec(new_rows);
        }
        state.shown = Some((tab, dropped, len));
    });
}

/// Shows the active tab's console, opening its window the first time.
pub(crate) fn show(controller: &BrowserController) {
    if WINDOW.with(|window| window.borrow().is_none()) {
        match create() {
            Ok(state) => {
                WINDOW.with(|window| window.replace(Some(state)));
            }
            Err(error) => {
                log::warn!("could not open the console window: {error}");
                return;
            }
        }
    }
    let notice = NOTICE.with(|notice| notice.borrow().clone());
    WINDOW.with(|window| {
        if let Some(state) = window.borrow().as_ref() {
            state.window.set_notice(notice.into());
        }
    });
    sync(controller);
    let shown = WINDOW.with(|window| {
        window
            .borrow()
            .as_ref()
            .map(|state| state.window.clone_strong())
    });
    if let Some(window) = shown
        && let Err(error) = window.show()
    {
        log::warn!("could not show the console window: {error}");
    }
}

pub(crate) fn hide() {
    WINDOW.with(|window| {
        if let Some(state) = window.borrow().as_ref()
            && let Err(error) = state.window.hide()
        {
            log::warn!("could not close the console window: {error}");
        }
    });
}

fn shown_tab() -> Option<TabId> {
    WINDOW.with(|window| {
        window
            .borrow()
            .as_ref()
            .and_then(|state| state.shown)
            .map(|(tab, _, _)| tab)
    })
}

/// Empties `tab`'s lines and the window if it shows them. Works whether or not the console
/// window was ever opened (m9).
pub(crate) fn clear_tab(tab: TabId) {
    LOG.with(|log| log.borrow_mut().clear(tab));
    WINDOW.with(|window| {
        let mut window = window.borrow_mut();
        let Some(state) = window.as_mut() else {
            return;
        };
        if state.shown.map(|(shown, _, _)| shown) == Some(tab) {
            row_model(&state.rows).set_vec(Vec::new());
            state.window.set_error_count(0);
            state.shown = Some((tab, 0, 0));
        }
    });
}

/// The console window's own Clear button: empties the tab it shows.
fn clear_shown() {
    if let Some(tab) = shown_tab() {
        clear_tab(tab);
    }
}

fn create() -> Result<ConsoleWindowState, slint::PlatformError> {
    let window = ConsoleWindow::new()?;
    crate::settings::apply_chrome_theme(&window);
    let rows = ModelRc::new(VecModel::<ConsoleRow>::default());
    window.set_rows(rows.clone());
    window.on_clear_requested(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        clear_shown();
    });
    window.on_close_requested(hide);
    Ok(ConsoleWindowState {
        window,
        rows,
        shown: None,
    })
}

/// Drops the window before the engine goes away. Called from the end of the run.
pub(crate) fn release() {
    WINDOW.with(|window| window.take());
}

#[cfg(test)]
mod tests {
    use talaria_core::ConsoleLevel as Core;

    use super::*;

    fn entry(level: Core, text: &str) -> ConsoleEntry {
        ConsoleEntry {
            level,
            text: text.to_owned(),
        }
    }

    #[test]
    fn lines_keep_their_order_and_level() {
        let mut log = ConsoleLog::default();
        let tab = TabId::new(1);
        log.record(tab, entry(Core::Log, "one"));
        log.record(tab, entry(Core::Error, "two"));

        assert_eq!(
            log.lines(tab).cloned().collect::<Vec<_>>(),
            [entry(Core::Log, "one"), entry(Core::Error, "two")]
        );
    }

    #[test]
    fn the_oldest_lines_are_dropped_beyond_the_bound() {
        let mut log = ConsoleLog::default();
        let tab = TabId::new(1);
        for index in 0..MAX_LINES_PER_TAB + 5 {
            log.record(tab, entry(Core::Log, &index.to_string()));
        }

        let lines = log.lines(tab).cloned().collect::<Vec<_>>();
        assert_eq!(lines.len(), MAX_LINES_PER_TAB);
        assert_eq!(lines[0].text, "5");
        assert_eq!(
            lines[MAX_LINES_PER_TAB - 1].text,
            (MAX_LINES_PER_TAB + 4).to_string()
        );
        assert_eq!(log.dropped(tab), 5);
    }

    #[test]
    fn the_oldest_lines_are_dropped_beyond_the_byte_bound() {
        let mut log = ConsoleLog::default();
        let tab = TabId::new(1);
        // Each line is 1000 bytes: 1000 of them would be ~1 MB, four times the byte bound.
        for index in 0..MAX_LINES_PER_TAB {
            log.record(tab, entry(Core::Log, &format!("{index:0>1000}")));
        }

        assert!(log.bytes(tab) <= MAX_BYTES_PER_TAB, "{}", log.bytes(tab));
        assert!(
            log.len(tab) < MAX_LINES_PER_TAB,
            "the byte bound dropped lines"
        );
        // The lines that are kept are the newest ones.
        assert_eq!(
            log.lines(tab).last().unwrap().text,
            format!("{:0>1000}", MAX_LINES_PER_TAB - 1)
        );
    }

    #[test]
    fn one_huge_line_is_shortened() {
        let mut log = ConsoleLog::default();
        let tab = TabId::new(1);
        log.record(tab, entry(Core::Log, &"x".repeat(10_000_000)));

        let kept = &log.lines(tab).next().unwrap().text;
        assert_eq!(kept.len(), talaria_servo::MAX_MESSAGE_BYTES);
        assert!(kept.ends_with("(truncated)"));
        assert!(log.bytes(tab) <= MAX_BYTES_PER_TAB);
    }

    #[test]
    fn each_tab_has_its_own_lines() {
        let mut log = ConsoleLog::default();
        let (one, two) = (TabId::new(1), TabId::new(2));
        log.record(one, entry(Core::Log, "from one"));
        log.record(two, entry(Core::Warn, "from two"));

        assert_eq!(
            log.lines(one).cloned().collect::<Vec<_>>(),
            [entry(Core::Log, "from one")]
        );
        assert_eq!(
            log.lines(two).cloned().collect::<Vec<_>>(),
            [entry(Core::Warn, "from two")]
        );

        log.clear(one);
        assert_eq!(log.lines(one).count(), 0);
        assert_eq!(log.len(two), 1, "clearing one tab keeps the other");
    }

    #[test]
    fn only_errors_count_as_errors() {
        let mut log = ConsoleLog::default();
        let tab = TabId::new(1);
        assert_eq!(log.error_count(tab), 0);
        log.record(tab, entry(Core::Log, "a"));
        log.record(tab, entry(Core::Warn, "b"));
        log.record(tab, entry(Core::Error, "c"));
        log.record(tab, entry(Core::Error, "d"));

        assert_eq!(log.error_count(tab), 2);
    }

    #[test]
    fn every_level_has_a_ui_level() {
        let levels = [
            Core::Log,
            Core::Debug,
            Core::Info,
            Core::Warn,
            Core::Error,
            Core::Trace,
            Core::Dir,
            Core::Table,
        ];
        let mapped = levels.map(level_to_ui).map(|level| level as i32);
        let mut unique = mapped.to_vec();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), levels.len(), "levels map one to one");
    }

    #[test]
    fn control_characters_and_bidi_overrides_are_escaped() {
        assert_eq!(sanitize("plain text"), "plain text");
        assert_eq!(sanitize("a\nb\tc\rd"), "a\\nb\\tc\\rd");
        assert_eq!(sanitize("ERROR\u{202E} LOG"), "ERROR\\u{202E} LOG");
        assert_eq!(sanitize("\u{1B}[31mred"), "\\u{001B}[31mred");
        assert_eq!(
            sanitize("\u{2066}isolate\u{2069}"),
            "\\u{2066}isolate\\u{2069}"
        );
    }

    #[test]
    fn clearing_a_tab_works_before_the_window_is_shown() {
        let tab = TabId::new(1);
        LOG.with(|log| log.borrow_mut().record(tab, entry(Core::Log, "one")));
        clear_tab(tab);
        assert_eq!(
            LOG.with(|log| log.borrow().lines(tab).count()),
            0,
            "the lines go even with no window"
        );
    }

    #[test]
    fn only_appended_lines_are_pushed_when_the_prefix_is_intact() {
        let tab = TabId::new(1);
        // Nothing shown yet: a full build.
        assert_eq!(append_start(None, tab, 0, 3), None);
        // Same tab, nothing dropped, more lines: append from what was shown.
        assert_eq!(append_start(Some((tab, 0, 2)), tab, 0, 5), Some(2));
        // A line was dropped: the front moved, so rebuild.
        assert_eq!(append_start(Some((tab, 0, 2)), tab, 1, 5), None);
        // Another tab: rebuild.
        assert_eq!(append_start(Some((tab, 0, 2)), TabId::new(2), 0, 5), None);
        // Cleared (fewer lines than shown): rebuild.
        assert_eq!(append_start(Some((tab, 0, 5)), tab, 0, 0), None);
    }
}
