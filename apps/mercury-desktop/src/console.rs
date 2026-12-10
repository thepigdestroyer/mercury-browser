// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The JavaScript console (the Develop menu, MJ02): keeps the lines the pages wrote with
//! `console.*` or as uncaught errors, one list per tab, and shows the active tab's in a window
//! of its own. The engine reports a line as `BrowserEvent::ConsoleMessage`; the event pump
//! records it here before the controller sees it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use mercury_ui::{ConsoleLevel, ConsoleRow, ConsoleWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use talaria_core::{BrowserController, TabId};

/// How many lines one tab keeps: beyond it, the oldest are dropped.
pub(crate) const MAX_LINES_PER_TAB: usize = 1000;

/// One line of a page's console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConsoleEntry {
    pub(crate) level: talaria_core::ConsoleLevel,
    pub(crate) text: String,
}

thread_local! {
    static LOG: RefCell<ConsoleLog> = RefCell::default();
    static WINDOW: RefCell<Option<ConsoleWindow>> = const { RefCell::new(None) };
    /// The tab the window showed at the last sync: what "Clear" empties.
    static SHOWN_TAB: Cell<Option<TabId>> = const { Cell::new(None) };
}

/// The lines by tab, oldest first.
#[derive(Debug, Default)]
pub(crate) struct ConsoleLog {
    tabs: HashMap<TabId, Vec<ConsoleEntry>>,
}

impl ConsoleLog {
    /// Keeps `entry` for `tab`, dropping the oldest line beyond the bound.
    pub(crate) fn record(&mut self, tab: TabId, entry: ConsoleEntry) {
        let lines = self.tabs.entry(tab).or_default();
        lines.push(entry);
        if lines.len() > MAX_LINES_PER_TAB {
            let excess = lines.len() - MAX_LINES_PER_TAB;
            lines.drain(..excess);
        }
    }

    pub(crate) fn lines(&self, tab: TabId) -> &[ConsoleEntry] {
        self.tabs.get(&tab).map_or(&[], Vec::as_slice)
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
            .iter()
            .filter(|entry| entry.level.is_error())
            .count()
    }
}

/// Keeps a line the page of `tab` wrote. Called from the event pump before the controller.
pub(crate) fn record(tab: TabId, level: talaria_core::ConsoleLevel, text: String) {
    LOG.with(|log| log.borrow_mut().record(tab, ConsoleEntry { level, text }));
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

/// The window's rows for `entries`.
fn rows(entries: &[ConsoleEntry]) -> ModelRc<ConsoleRow> {
    ModelRc::new(VecModel::from(
        entries
            .iter()
            .map(|entry| ConsoleRow {
                level: level_to_ui(entry.level),
                text: entry.text.as_str().into(),
            })
            .collect::<Vec<_>>(),
    ))
}

fn window() -> Option<ConsoleWindow> {
    WINDOW.with(|window| window.borrow().as_ref().map(ComponentHandle::clone_strong))
}

/// Updates the open console window from `controller` (the active tab's lines). Does nothing
/// while the window has never been opened.
pub(crate) fn sync(controller: &BrowserController) {
    let Some(window) = window() else {
        return;
    };
    let tab = controller.active_tab_id();
    SHOWN_TAB.with(|shown| shown.set(Some(tab)));
    let (title, rows, errors) = LOG.with(|log| {
        let log = log.borrow();
        (
            controller.active_state().page_title().to_owned(),
            rows(log.lines(tab)),
            i32::try_from(log.error_count(tab)).unwrap_or(i32::MAX),
        )
    });
    window.set_tab_title(title.into());
    window.set_rows(rows);
    window.set_error_count(errors);
}

/// Shows the active tab's console, opening its window the first time.
pub(crate) fn show(controller: &BrowserController) {
    let window = match window() {
        Some(window) => window,
        None => match create() {
            Ok(window) => {
                WINDOW.with(|stored| stored.replace(Some(window.clone_strong())));
                window
            }
            Err(error) => {
                log::warn!("could not open the console window: {error}");
                return;
            }
        },
    };
    sync(controller);
    if let Err(error) = window.show() {
        log::warn!("could not show the console window: {error}");
    }
}

pub(crate) fn hide() {
    if let Some(window) = window()
        && let Err(error) = window.hide()
    {
        log::warn!("could not close the console window: {error}");
    }
}

/// Empties the lines of the tab the window showed last, and the window with them.
pub(crate) fn clear_shown() {
    if let Some(tab) = SHOWN_TAB.with(Cell::get) {
        LOG.with(|log| log.borrow_mut().clear(tab));
    }
    if let Some(window) = window() {
        window.set_rows(ModelRc::new(VecModel::default()));
        window.set_error_count(0);
    }
}

fn create() -> Result<ConsoleWindow, slint::PlatformError> {
    let window = ConsoleWindow::new()?;
    crate::settings::apply_chrome_theme(&window);
    window.on_clear_requested(|| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        clear_shown();
    });
    window.on_close_requested(hide);
    Ok(window)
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
            log.lines(tab),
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

        let lines = log.lines(tab);
        assert_eq!(lines.len(), MAX_LINES_PER_TAB);
        assert_eq!(lines[0].text, "5");
        assert_eq!(
            lines[MAX_LINES_PER_TAB - 1].text,
            (MAX_LINES_PER_TAB + 4).to_string()
        );
    }

    #[test]
    fn each_tab_has_its_own_lines() {
        let mut log = ConsoleLog::default();
        let (one, two) = (TabId::new(1), TabId::new(2));
        log.record(one, entry(Core::Log, "from one"));
        log.record(two, entry(Core::Warn, "from two"));

        assert_eq!(log.lines(one), [entry(Core::Log, "from one")]);
        assert_eq!(log.lines(two), [entry(Core::Warn, "from two")]);

        log.clear(one);
        assert!(log.lines(one).is_empty());
        assert_eq!(log.lines(two).len(), 1, "clearing one tab keeps the other");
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
}
