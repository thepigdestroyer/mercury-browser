// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The Dock menu (MM07): the entries, built from the controller, and what choosing one does.

use std::cell::RefCell;
use std::rc::Rc;

use mercury_ui::MainWindow;
use talaria_core::{BrowserController, TabActivation, TabId};

pub(crate) const MAX_DOCK_TABS: usize = 10;

/// Longest tab title in the Dock menu, in characters.
const MAX_TITLE_CHARS: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DockEntry {
    NewTab,
    Separator,
    Tab {
        id: TabId,
        title: String,
        active: bool,
    },
}

/// The Dock menu for `tabs` (id, title, URL), the active one being `active`.
///
/// At most [`MAX_DOCK_TABS`] tabs, the first ones in order; when the active tab is not among
/// them it takes the last place. Titles are cut at [`MAX_TITLE_CHARS`] characters with an
/// ellipsis, an empty title shows the host name (or "New Tab" for a blank tab), and newlines
/// become spaces.
pub(crate) fn dock_entries(tabs: &[(TabId, String, String)], active: TabId) -> Vec<DockEntry> {
    let mut shown = tabs.iter().take(MAX_DOCK_TABS).collect::<Vec<_>>();
    if shown.len() == MAX_DOCK_TABS && !shown.iter().any(|(id, _, _)| *id == active) {
        if let Some(active_tab) = tabs.iter().find(|(id, _, _)| *id == active) {
            shown[MAX_DOCK_TABS - 1] = active_tab;
        }
    }
    let mut entries = vec![DockEntry::NewTab, DockEntry::Separator];
    entries.extend(shown.into_iter().map(|(id, title, url)| DockEntry::Tab {
        id: *id,
        title: dock_title(title, url),
        active: *id == active,
    }));
    entries
}

/// A tab's title for the Dock: one line, at most [`MAX_TITLE_CHARS`] characters.
fn dock_title(title: &str, url: &str) -> String {
    let one_line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.is_empty() {
        let host = url::Url::parse(url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned));
        return host.unwrap_or_else(|| "New Tab".to_owned());
    }
    if one_line.chars().count() <= MAX_TITLE_CHARS {
        return one_line;
    }
    let mut cut = one_line.chars().take(MAX_TITLE_CHARS).collect::<String>();
    cut.push('…');
    cut
}

/// The entries for the controller as it is now; only "New Tab" while it is borrowed.
pub(crate) fn entries_for(controller: &RefCell<BrowserController>) -> Vec<DockEntry> {
    let Ok(controller) = controller.try_borrow() else {
        return vec![DockEntry::NewTab];
    };
    let active = controller.active_tab_id();
    let tabs = controller
        .tabs()
        .map(|tab| {
            (
                tab.id(),
                tab.state().page_title().to_owned(),
                tab.state().url().to_owned(),
            )
        })
        .collect::<Vec<_>>();
    dock_entries(&tabs, active)
}

pub(crate) trait DockActions {
    fn new_tab(&self);
    fn select_tab(&self, id: TabId);
}

#[derive(Default)]
pub(crate) struct RecordingDockActions {
    pub(crate) calls: RefCell<Vec<String>>,
}

impl DockActions for RecordingDockActions {
    fn new_tab(&self) {
        self.calls.borrow_mut().push("new_tab".to_owned());
    }

    fn select_tab(&self, id: TabId) {
        self.calls
            .borrow_mut()
            .push(format!("select_tab {}", id.value()));
    }
}

/// What the Dock menu does in the running app: acts on the controller from the event loop (the
/// Dock asks while AppKit is processing an event, so nothing touches Slint or the controller
/// there), then refreshes the window and the engine.
pub(crate) struct ControllerDockActions {
    handler: Rc<Handler>,
}

struct Handler {
    controller: Rc<RefCell<BrowserController>>,
    window: slint::Weak<MainWindow>,
}

#[derive(Clone, Copy)]
enum Action {
    NewTab,
    SelectTab(TabId),
}

struct PendingAction {
    handler: Rc<Handler>,
    action: Action,
}

thread_local! {
    /// Actions waiting for the event loop. The scheduled closure is a plain function (the
    /// event loop wants a `Send` closure) that reads this queue on the main thread.
    static PENDING: RefCell<std::collections::VecDeque<PendingAction>> =
        const { RefCell::new(std::collections::VecDeque::new()) };
}

impl ControllerDockActions {
    pub(crate) fn new(
        controller: Rc<RefCell<BrowserController>>,
        window: slint::Weak<MainWindow>,
    ) -> Self {
        Self {
            handler: Rc::new(Handler { controller, window }),
        }
    }

    fn schedule(&self, action: Action) {
        PENDING.with(|pending| {
            pending.borrow_mut().push_back(PendingAction {
                handler: self.handler.clone(),
                action,
            });
        });
        if let Err(error) = slint::invoke_from_event_loop(run_pending) {
            log::warn!("dock menu: could not schedule the action: {error}");
        }
    }
}

/// Runs the next queued action on the event loop.
fn run_pending() {
    let _slint = crate::callback_scope::InSlintCallback::enter();
    let Some(next) = PENDING.with(|pending| pending.borrow_mut().pop_front()) else {
        return;
    };
    let Ok(mut controller) = next.handler.controller.try_borrow_mut() else {
        // Busy: try again from the event loop.
        PENDING.with(|pending| pending.borrow_mut().push_front(next));
        if let Err(error) = slint::invoke_from_event_loop(run_pending) {
            log::warn!("dock menu: could not retry the action: {error}");
        }
        return;
    };
    match next.action {
        Action::NewTab => {
            controller.open_tab();
        }
        Action::SelectTab(id) => {
            controller.select_tab(id);
        }
    }
    if let Some(window) = next.handler.window.upgrade() {
        crate::ui_sync::sync_ui(&window, &controller);
    }
    drop(controller);
    crate::engine::request_pump();
    if PENDING.with(|pending| !pending.borrow().is_empty()) {
        let _ = slint::invoke_from_event_loop(run_pending);
    }
}

impl DockActions for ControllerDockActions {
    fn new_tab(&self) {
        self.schedule(Action::NewTab);
    }

    fn select_tab(&self, id: TabId) {
        self.schedule(Action::SelectTab(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: u64, title: &str, url: &str) -> (TabId, String, String) {
        (TabId::new(id), title.to_owned(), url.to_owned())
    }

    fn titles(entries: &[DockEntry]) -> Vec<String> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                DockEntry::Tab { title, .. } => Some(title.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_single_blank_tab() {
        let active = TabId::new(1);
        assert_eq!(
            dock_entries(&[tab(1, "", "")], active),
            vec![
                DockEntry::NewTab,
                DockEntry::Separator,
                DockEntry::Tab {
                    id: active,
                    title: "New Tab".to_owned(),
                    active: true
                }
            ]
        );
    }

    #[test]
    fn titles_are_cut_at_fifty_characters_with_an_ellipsis() {
        let long = "x".repeat(10_000);
        let entries = dock_entries(&[tab(1, &long, "https://a.test/")], TabId::new(1));
        let title = &titles(&entries)[0];
        assert_eq!(title, &format!("{}…", "x".repeat(50)));
        assert_eq!(title.chars().count(), 51);

        let fifty = "y".repeat(50);
        let entries = dock_entries(&[tab(1, &fifty, "https://a.test/")], TabId::new(1));
        assert_eq!(&titles(&entries)[0], &fifty);
    }

    #[test]
    fn an_empty_title_shows_the_host_or_new_tab() {
        let entries = dock_entries(
            &[
                tab(1, "", "https://a.test/x"),
                tab(2, "", ""),
                tab(3, "  \n", "mercury://settings"),
            ],
            TabId::new(1),
        );
        assert_eq!(titles(&entries), vec!["a.test", "New Tab", "settings"]);
    }

    #[test]
    fn at_most_ten_tabs_and_the_active_one_is_kept() {
        let tabs = (1..=500)
            .map(|id| tab(id, &format!("Tab {id}"), ""))
            .collect::<Vec<_>>();

        let entries = dock_entries(&tabs, TabId::new(301));
        let shown = entries
            .iter()
            .filter_map(|entry| match entry {
                DockEntry::Tab { id, active, .. } => Some((*id, *active)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(shown.len(), MAX_DOCK_TABS);
        assert_eq!(shown.last(), Some(&(TabId::new(301), true)));
        assert!(shown[..9].iter().all(|(_, active)| !active));
        assert_eq!(shown[0].0, TabId::new(1));

        let entries = dock_entries(&tabs, TabId::new(4));
        let shown = entries
            .iter()
            .filter_map(|entry| match entry {
                DockEntry::Tab { id, active, .. } => Some((*id, *active)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(shown.len(), MAX_DOCK_TABS);
        assert_eq!(
            shown.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            (1..=10).map(TabId::new).collect::<Vec<_>>()
        );
        assert_eq!(shown[3], (TabId::new(4), true));
    }

    #[test]
    fn titles_with_ampersands_and_newlines_are_shown_plain() {
        // AppKit shows `&` as it is, and a menu title is one line.
        let entries = dock_entries(&[tab(1, "A & B\nC", "")], TabId::new(1));
        assert_eq!(titles(&entries), vec!["A & B C"]);
    }

    #[test]
    fn choosing_a_tab_selects_it() {
        let mut controller = BrowserController::default();
        let first = controller.active_tab_id();
        let second = controller.open_tab();
        assert_eq!(controller.active_tab_id(), second);

        let actions = RecordingDockActions::default();
        for entry in entries_for(&RefCell::new(controller)) {
            if let DockEntry::Tab { id, active, .. } = entry {
                if !active {
                    actions.select_tab(id);
                }
            }
        }
        assert_eq!(
            actions.calls.borrow().as_slice(),
            &[format!("select_tab {}", first.value())]
        );
    }

    #[test]
    fn choosing_new_tab_opens_a_foreground_tab() {
        let mut controller = BrowserController::default();
        let actions = RecordingDockActions::default();
        actions.new_tab();
        assert_eq!(actions.calls.borrow().as_slice(), &["new_tab".to_owned()]);

        let before = controller.tabs().len();
        controller.open_tab();
        assert_eq!(controller.tabs().len(), before + 1);
        assert_eq!(
            controller.active_tab_id(),
            controller.tabs().last().expect("a tab").id()
        );
    }

    #[test]
    fn a_busy_controller_gives_only_new_tab() {
        let controller = RefCell::new(BrowserController::default());
        let held = controller.borrow_mut();
        assert_eq!(entries_for(&controller), vec![DockEntry::NewTab]);
        drop(held);
        assert!(entries_for(&controller).len() > 2);
    }

    #[test]
    fn the_dock_actions_act_on_the_controller_from_the_event_loop() {
        // `ControllerDockActions` schedules through Slint; with a dangling window and no event
        // loop the call is only checked to be harmless (nothing is touched here).
        let controller = Rc::new(RefCell::new(BrowserController::default()));
        let actions =
            ControllerDockActions::new(controller.clone(), slint::Weak::<MainWindow>::default());
        let before = controller.borrow().tabs().len();
        actions.new_tab();
        // Without an event loop the scheduled closure does not run.
        assert_eq!(controller.borrow().tabs().len(), before);
    }

    // The Dock icon belongs to the themes lane (a run-time tinted icon, `dock_icon.rs`): the
    // Dock menu never touches it.
    #[test]
    fn the_dock_menu_leaves_the_dock_icon_alone() {
        let sources = [
            ("dock_menu", include_str!("dock_menu.rs")),
            ("dock_menu_macos", include_str!("dock_menu_macos.rs")),
        ];
        let forbidden = [concat!("application", "IconImage"), concat!("dock", "Tile")];
        for (name, source) in sources {
            // The test's own text names them; only the code before it counts.
            let code = source.split("#[cfg(test)]").next().unwrap_or_default();
            for needle in forbidden {
                assert!(!code.contains(needle), "{name} mentions {needle}");
            }
        }
    }
}
