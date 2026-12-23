// SPDX-License-Identifier: MPL-2.0
//! The tab strip's model and its commands (tabs-plus lane): pinned tabs, dragging, the tab menu,
//! "close other tabs", tab search and the Cmd+W rule for pinned tabs. The rules live in
//! `talaria_core::BrowserController`; this module turns them into what the window shows.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mercury_ui::{
    BrowserMenuCommand, BrowserTab, MainWindow, TabMenuCommand, TabMenuState, TabSearchRow,
};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use talaria_core::{BrowserController, LoadState, PinnedCloseOutcome, TabId};

use crate::ui_sync::{slint_image_from_page_icon, sync_ui};

/// A tab id as the window carries it. Ids past `i32::MAX` never happen in practice (one per
/// opened tab); such a tab gets -1, which no command finds.
pub(crate) fn id_for_ui(tab_id: TabId) -> i32 {
    i32::try_from(tab_id.value()).unwrap_or(-1)
}

thread_local! {
    /// The real Command and Shift state, reported by winit (`keyboard.rs`) on every change:
    /// Slint swaps Command and Control on Apple platforms, so the strip cannot read them.
    static TAB_MODIFIERS: Cell<(bool, bool)> = const { Cell::new((false, false)) };
}

/// Records the modifier state the next tab click reads.
pub(crate) fn set_tab_modifiers(cmd: bool, shift: bool) {
    TAB_MODIFIERS.with(|state| state.set((cmd, shift)));
}

/// The Command and Shift state now.
fn tab_modifiers() -> (bool, bool) {
    TAB_MODIFIERS.with(Cell::get)
}

pub(crate) fn id_from_ui(id: i32) -> Option<TabId> {
    u64::try_from(id).ok().map(TabId::new)
}

/// The strip's rows, in strip order: the base row (the group fields are `tab_strip_groups`'s).
pub(crate) fn strip_rows(controller: &BrowserController) -> Vec<BrowserTab> {
    let active_tab_id = controller.active_tab_id();
    let strip = controller
        .tabs()
        .map(|tab| (tab.id(), tab.is_pinned(), tab.group()))
        .collect::<Vec<_>>();
    // One pass for every tab's menu flags, not a scan of the strip per tab.
    let actions = talaria_core::menu_actions_all(&strip);
    controller
        .tabs()
        .zip(actions)
        .map(|(tab, actions)| {
            let state = tab.state();
            let (icon, has_icon) = match state.page_icon() {
                Some(icon) => (slint_image_from_page_icon(icon), true),
                None => (Image::default(), false),
            };
            BrowserTab {
                title: crate::pdf::tab_title(tab.id(), state.page_title()).into(), // pdf-viewer lane
                icon,
                has_icon,
                active: tab.id() == active_tab_id,
                loading: matches!(state.load_state(), LoadState::Loading),
                id: id_for_ui(tab.id()),
                pinned: tab.is_pinned(),
                url: state.url().into(),
                // media-session lane: the speaker or muted mark on the tab
                audio: crate::media_session::tab_audio_state(state.audio_indicator()),
                // tab-organise-1
                selected: controller.selection().contains(tab.id()),
                duplicate: controller.tab_duplicate_of(tab.id()).is_some(),
                unloaded: tab.is_unloaded(),
                menu: TabMenuState {
                    close_left: actions.close_left,
                    close_right: actions.close_right,
                    move_left: actions.move_left,
                    move_right: actions.move_right,
                },
                // layout-switch: the group fields are filled by `tab_strip_groups` (this is the
                // base row every caller starts from).
                ..Default::default()
            }
        })
        .collect()
}

/// Updates the window's tabs in place by tab id, so the strip's tab items (and a drag in progress)
/// survive a sync, tabs opening and closing included.
pub(crate) fn sync(window: &MainWindow, controller: &BrowserController) {
    let rows = crate::tab_strip_groups::rows_for(window, controller);
    let model = window.get_tabs();
    match model.as_any().downcast_ref::<VecModel<BrowserTab>>() {
        // By tab id, never a reset: a drag in progress keeps its tab item.
        Some(tabs) => mercury_ui::update_tab_rows(tabs, rows),
        None => window.set_tabs(ModelRc::new(VecModel::from(rows))),
    }
    let active_tab_id = controller.active_tab_id();
    let active_index = controller
        .tabs()
        .position(|tab| tab.id() == active_tab_id)
        .unwrap_or(0);
    window.set_active_tab_index(i32::try_from(active_index).unwrap_or(i32::MAX));
    window.set_pinned_tab_count(i32::try_from(controller.pinned_tab_count()).unwrap_or(0));
    // tab-organise-1: the menu and the marks need the selection and the duplicates.
    window.set_selected_count(i32::try_from(controller.selection().len()).unwrap_or(i32::MAX));
    window.set_has_duplicates(
        controller
            .tabs()
            .any(|tab| controller.tab_duplicate_of(tab.id()).is_some()),
    );
    window.set_has_copyable_links(selected_links_text(controller).is_some());
    sync_browser_menu(window, controller);
    window.invoke_reveal_active_tab();
}

/// The browser menu's tab rows follow the active tab: "Pin Tab" or "Unpin Tab", and "Close Other
/// Tabs" only when there is another unpinned tab.
fn sync_browser_menu(window: &MainWindow, controller: &BrowserController) {
    let active_tab_id = controller.active_tab_id();
    let pinned = controller
        .tabs()
        .any(|tab| tab.id() == active_tab_id && tab.is_pinned());
    let can_close_others = controller
        .tabs()
        .any(|tab| tab.id() != active_tab_id && !tab.is_pinned());
    let entries = window.get_browser_menu_top_entries();
    for index in 0..entries.row_count() {
        let Some(mut entry) = entries.row_data(index) else {
            continue;
        };
        let before = entry.clone();
        match entry.command {
            BrowserMenuCommand::TogglePinTab => {
                entry.title = if pinned { "Unpin Tab" } else { "Pin Tab" }.into();
            }
            BrowserMenuCommand::CloseOtherTabs => entry.enabled = can_close_others,
            _ => continue,
        }
        if entry != before {
            entries.set_row_data(index, entry);
        }
    }
}

/// The rows tab search shows for `query`.
pub(crate) fn search_rows(controller: &BrowserController, query: &str) -> Vec<TabSearchRow> {
    let matching = controller.matching_tabs(query);
    let active_tab_id = controller.active_tab_id();
    controller
        .tabs()
        .filter(|tab| matching.contains(&tab.id()))
        .map(|tab| {
            let state = tab.state();
            let (icon, has_icon) = match state.page_icon() {
                Some(icon) => (slint_image_from_page_icon(icon), true),
                None => (Image::default(), false),
            };
            TabSearchRow {
                id: id_for_ui(tab.id()),
                title: state.page_title().into(),
                url: state.url().into(),
                icon,
                has_icon,
                pinned: tab.is_pinned(),
                active: tab.id() == active_tab_id,
            }
        })
        .collect()
}

/// What a tab menu command does to the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuOutcome {
    Changed,
    Unchanged,
    /// The tab was closed (or was the last tab): finish as any close.
    Closed(talaria_core::CloseTabOutcome),
    /// Duplicate the tab: the session lane opens the copy (`session::duplicate_tab`).
    Duplicate,
    /// Bookmark the tab's page: the bookmarks lane owns the flow.
    Bookmark,
    /// Write the selected tabs' links to the pasteboard.
    CopyLinks,
}

pub(crate) fn run_menu_command(
    controller: &mut BrowserController,
    tab_id: TabId,
    command: TabMenuCommand,
) -> MenuOutcome {
    let changed = |changed: bool| {
        if changed {
            MenuOutcome::Changed
        } else {
            MenuOutcome::Unchanged
        }
    };
    // tab-organise-1: the strip order and the tab's place, for moves and sides.
    let strip = controller.tabs().map(|tab| tab.id()).collect::<Vec<_>>();
    let index = strip.iter().position(|id| *id == tab_id);
    let pinned = controller
        .tabs()
        .any(|tab| tab.id() == tab_id && tab.is_pinned());
    // The menu acts on every selected tab when its tab is part of a multi-selection (R13 MA31).
    let selection = controller.selection().ids().to_vec();
    let bulk = selection.len() > 1 && selection.contains(&tab_id);
    match command {
        TabMenuCommand::Pin | TabMenuCommand::Unpin => {
            let pin = command == TabMenuCommand::Pin;
            let targets = if bulk {
                selection.clone()
            } else {
                vec![tab_id]
            };
            let mut any = false;
            for id in targets {
                any |= controller.set_tab_pinned(id, pin);
            }
            changed(any)
        }
        // The menu closes a pinned tab too: it is the explicit way to.
        TabMenuCommand::Close if bulk => changed(
            controller
                .close_tabs(&selection)
                .iter()
                .any(|(_, outcome)| *outcome == talaria_core::CloseTabOutcome::Closed),
        ),
        TabMenuCommand::Close => MenuOutcome::Closed(controller.close_tab(tab_id)),
        TabMenuCommand::CloseOthers => changed(controller.close_other_tabs(tab_id) > 0),
        TabMenuCommand::Duplicate => MenuOutcome::Duplicate,
        TabMenuCommand::Reload => {
            changed(controller.queue_command_for(tab_id, talaria_core::BrowserCommand::Reload))
        }
        TabMenuCommand::Bookmark => {
            // The bookmark flow reads the active page: select the menu's tab first, as
            // Duplicate does.
            controller.select_tab(tab_id);
            MenuOutcome::Bookmark
        }
        TabMenuCommand::Mute | TabMenuCommand::Unmute => {
            let mute = command == TabMenuCommand::Mute;
            let targets = if bulk {
                selection.clone()
            } else {
                vec![tab_id]
            };
            let mut any = false;
            for id in targets {
                let muted = controller
                    .tabs()
                    .any(|tab| tab.id() == id && tab.state().is_audio_muted());
                if muted != mute {
                    any |= controller.toggle_audio_muted(id);
                }
            }
            changed(any)
        }
        TabMenuCommand::Unload => changed(if bulk {
            controller.unload_tabs(&selection) > 0
        } else {
            controller.unload_tab(tab_id)
        }),
        TabMenuCommand::MoveLeft => match index {
            Some(index) if index > 0 => changed(controller.move_tab(tab_id, index - 1, pinned)),
            _ => MenuOutcome::Unchanged,
        },
        TabMenuCommand::MoveRight => match index {
            Some(index) if index + 1 < strip.len() => {
                changed(controller.move_tab(tab_id, index + 1, pinned))
            }
            _ => MenuOutcome::Unchanged,
        },
        TabMenuCommand::CloseLeft => changed(
            !controller
                .close_side(tab_id, talaria_core::CloseSide::Left)
                .is_empty(),
        ),
        TabMenuCommand::CloseRight => changed(
            !controller
                .close_side(tab_id, talaria_core::CloseSide::Right)
                .is_empty(),
        ),
        TabMenuCommand::CloseDuplicates => changed(!controller.close_duplicates().is_empty()),
        TabMenuCommand::CopyLinks => MenuOutcome::CopyLinks,
        TabMenuCommand::SelectAll => {
            // Cmd+A selects every unpinned tab (pinned ones are the user's anchors).
            let unpinned = controller
                .tabs()
                .filter(|tab| !tab.is_pinned())
                .map(|tab| tab.id())
                .collect::<Vec<_>>();
            let mut selection = controller.selection().clone();
            selection.select_all(&unpinned);
            let any = !selection.is_empty();
            controller.set_selection(selection);
            changed(any)
        }
    }
}

/// The text "Copy links" writes: the selected tabs' addresses, one per line, http(s) only and
/// capped (R13 W2-4: 200 tabs, 64 KiB). `None` when nothing selected can be copied.
pub(crate) fn selected_links_text(controller: &BrowserController) -> Option<String> {
    const MAX_TABS: usize = 200;
    const MAX_BYTES: usize = 64 * 1024;
    let mut text = String::new();
    let selected = controller.selection();
    for tab in controller
        .tabs()
        .filter(|tab| selected.contains(tab.id()))
        .take(MAX_TABS)
    {
        let url = tab.state().url();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        if text.len() + url.len() > MAX_BYTES {
            break;
        }
        text.push_str(url);
    }
    (!text.is_empty()).then_some(text)
}

/// Writes copied links to the system pasteboard; a machine without one just logs.
fn write_links_to_pasteboard(text: &str) {
    match arboard::Clipboard::new() {
        Ok(mut clipboard) => {
            if let Err(error) = clipboard.set_text(text) {
                log::debug!("could not copy the links: {error}");
            }
        }
        Err(error) => log::debug!("the system clipboard is not available: {error}"),
    }
}

/// Cmd+W (and File > Close Tab) on a pinned tab: selects the first unpinned tab, or opens a new
/// tab when every tab is pinned. Returns false for an unpinned tab, which closes as usual.
pub(crate) fn step_off_pinned_tab(
    window: &MainWindow,
    controller: &RefCell<BrowserController>,
    web_view_focused: &Cell<bool>,
    tab_id: TabId,
) -> bool {
    let outcome = controller.borrow_mut().step_off_pinned_tab(tab_id);
    match outcome {
        PinnedCloseOutcome::NotPinned => return false,
        PinnedCloseOutcome::SelectedUnpinned => sync_ui(window, &controller.borrow()),
        PinnedCloseOutcome::OpenedTab => {
            crate::shortcuts::unfocus_web_view(controller, web_view_focused);
            sync_ui(window, &controller.borrow());
            window.invoke_focus_address_bar();
        }
    }
    true
}

/// The menu bar's commands for the active tab (the keyboard path to the tab menu's items).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabStripCommand {
    PinTab,
    UnpinTab,
    /// Pins the active tab, or unpins it (the browser menu's one row).
    TogglePinTab,
    CloseOtherTabs,
}

impl TabStripCommand {
    const fn tab_menu_command(self, active_tab_pinned: bool) -> TabMenuCommand {
        match self {
            Self::PinTab => TabMenuCommand::Pin,
            Self::UnpinTab => TabMenuCommand::Unpin,
            Self::TogglePinTab if active_tab_pinned => TabMenuCommand::Unpin,
            Self::TogglePinTab => TabMenuCommand::Pin,
            Self::CloseOtherTabs => TabMenuCommand::CloseOthers,
        }
    }
}

pub(crate) fn run_strip_command(
    window: &MainWindow,
    controller: &RefCell<BrowserController>,
    command: TabStripCommand,
) {
    let active_tab_id = controller.borrow().active_tab_id();
    let active_tab_pinned = controller
        .borrow()
        .tabs()
        .any(|tab| tab.id() == active_tab_id && tab.is_pinned());
    let outcome = run_menu_command(
        &mut controller.borrow_mut(),
        active_tab_id,
        command.tab_menu_command(active_tab_pinned),
    );
    if outcome == MenuOutcome::Changed {
        sync_ui(window, &controller.borrow());
        window.window().request_redraw();
    }
}

/// Opens tab search (Shift+Cmd+A, Window > Search Tabs…, the strip's "all tabs" button).
pub(crate) fn show_tab_search(window: &MainWindow) {
    window.invoke_show_tab_search();
}

pub(crate) fn connect(window: &MainWindow, controller: Rc<RefCell<BrowserController>>) {
    // layout-switch: the chip width of the Classic group labels and the drop index they shift.
    crate::tab_strip_groups::push_chip_width(window);
    crate::tab_strip_groups::connect_drop_index(window);
    let move_controller = Rc::clone(&controller);
    let move_window = window.as_weak();
    window.on_move_tab(move |id, index, pinned| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(tab_id), Ok(index)) = (id_from_ui(id), usize::try_from(index)) else {
            return;
        };
        let moved = move_controller.borrow_mut().move_tab(tab_id, index, pinned);
        if let Some(window) = move_window.upgrade() {
            // Even unmoved: the dragged tab goes back to its place.
            if moved {
                sync_ui(&window, &move_controller.borrow());
            }
            window.window().request_redraw();
        }
    });

    let menu_controller = Rc::clone(&controller);
    let menu_window = window.as_weak();
    window.on_tab_menu_activated(move |id, command| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(tab_id) = id_from_ui(id) else {
            return;
        };
        let outcome = run_menu_command(&mut menu_controller.borrow_mut(), tab_id, command);
        let Some(window) = menu_window.upgrade() else {
            return;
        };
        match outcome {
            MenuOutcome::Changed => sync_ui(&window, &menu_controller.borrow()),
            MenuOutcome::Unchanged => {}
            MenuOutcome::Duplicate => {
                // The copy follows the tab the menu belongs to; the session lane opens it.
                if menu_controller.borrow_mut().select_tab(tab_id) {
                    crate::session::duplicate_tab(&window, &menu_controller);
                }
            }
            MenuOutcome::Bookmark => {
                // The star follows the active tab: sync after the selection above.
                crate::ui_sync::sync_ui(&window, &menu_controller.borrow());
                crate::bookmarks::bookmark_this_page();
            }
            MenuOutcome::CopyLinks => {
                if let Some(text) = selected_links_text(&menu_controller.borrow()) {
                    write_links_to_pasteboard(&text);
                }
            }
            MenuOutcome::Closed(outcome) => {
                crate::tab_close::finish_closing_tab(&window, &menu_controller.borrow(), outcome);
            }
        }
        window.window().request_redraw();
    });

    // tab-organise-1: a left press with modifiers changes the selection only; a plain press
    // also activates (the strip's select-tab). The modifiers come from winit (see keyboard.rs),
    // because Slint swaps Command and Control on Apple platforms.
    let multi_controller = Rc::clone(&controller);
    let multi_window = window.as_weak();
    window.on_tab_modifiers_held(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (cmd, shift) = tab_modifiers();
        let Ok(mut controller) = multi_controller.try_borrow_mut() else {
            return true;
        };
        let strip = controller.tabs().map(|tab| tab.id()).collect::<Vec<_>>();
        let Ok(index) = usize::try_from(index) else {
            return true;
        };
        let Some(&tab_id) = strip.get(index) else {
            return true;
        };
        let mut selection = controller.selection().clone();
        selection.click(tab_id, cmd, shift, &strip);
        controller.set_selection(selection);
        drop(controller);
        if let Some(window) = multi_window.upgrade() {
            sync_ui(&window, &multi_controller.borrow());
            window.window().request_redraw();
        }
        // The strip activates the tab only when no modifier is held; the selection above
        // already took the click.
        cmd || shift
    });

    // tab-organise-1: a right-click outside the multi-selection selects that tab only, so the
    // menu's bulk rows describe the tab the user pointed at (R13 MA31).
    let menu_controller = Rc::clone(&controller);
    let menu_window = window.as_weak();
    window.on_tab_menu_opened(move |index| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Ok(mut controller) = menu_controller.try_borrow_mut() else {
            return;
        };
        let strip = controller.tabs().map(|tab| tab.id()).collect::<Vec<_>>();
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let Some(&tab_id) = strip.get(index) else {
            return;
        };
        if controller.selection().contains(tab_id) {
            return;
        }
        let mut selection = controller.selection().clone();
        selection.clear();
        selection.click(tab_id, false, false, &strip);
        controller.set_selection(selection);
        drop(controller);
        if let Some(window) = menu_window.upgrade() {
            sync_ui(&window, &menu_controller.borrow());
            window.window().request_redraw();
        }
    });

    let search_controller = Rc::clone(&controller);
    let search_window = window.as_weak();
    window.on_tab_search_edited(move |query| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = search_window.upgrade() {
            let rows = search_rows(&search_controller.borrow(), &query);
            window.set_tab_search_rows(ModelRc::new(VecModel::from(rows)));
        }
    });

    let chosen_controller = controller;
    let chosen_window = window.as_weak();
    window.on_tab_search_chosen(move |id| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Some(tab_id) = id_from_ui(id) else {
            return;
        };
        if chosen_controller.borrow_mut().select_tab(tab_id)
            && let Some(window) = chosen_window.upgrade()
        {
            sync_ui(&window, &chosen_controller.borrow());
            window.window().request_redraw();
        }
    });
}

#[cfg(test)]
mod tests {
    use talaria_core::{
        BrowserEvent, CloseTabOutcome, MediaPlaybackState, MediaProbe, TabActivation,
    };

    use super::*;

    fn controller_with_tabs(count: usize) -> (BrowserController, Vec<TabId>) {
        let mut controller = BrowserController::default();
        let mut ids = vec![controller.active_tab_id()];
        for _ in 1..count {
            ids.push(
                controller
                    .open_tab_with(None, TabActivation::Background)
                    .expect("a blank tab opens"),
            );
        }
        (controller, ids)
    }

    #[test]
    fn tab_ids_survive_the_trip_through_the_window() {
        let tab_id = TabId::new(41);
        assert_eq!(id_from_ui(id_for_ui(tab_id)), Some(tab_id));
        assert_eq!(id_from_ui(-1), None);
        assert_eq!(id_for_ui(TabId::new(u64::MAX)), -1);
    }

    // tab-organise-1
    #[test]
    fn copy_links_takes_the_selected_http_links_only() {
        let (mut controller, ids) = controller_with_tabs(3);
        for (id, url) in [
            (ids[0], "https://a.test/"),
            (ids[1], "about:newtab"),
            (ids[2], "http://b.test/page#frag"),
        ] {
            assert!(controller.handle_event(id, BrowserEvent::AddressChanged { url: url.into() }));
        }
        assert_eq!(selected_links_text(&controller), None);
        let strip = controller.tabs().map(|tab| tab.id()).collect::<Vec<_>>();
        let mut selection = talaria_core::TabSelection::new();
        for id in ids.iter().copied() {
            selection.click(id, true, false, &strip);
        }
        controller.set_selection(selection);
        assert_eq!(
            selected_links_text(&controller),
            Some("https://a.test/\nhttp://b.test/page#frag".to_owned())
        );
    }

    #[test]
    fn the_menu_closes_a_side_and_unloads() {
        let (mut controller, ids) = controller_with_tabs(3);
        // Unload the middle tab from its menu.
        assert_eq!(
            run_menu_command(&mut controller, ids[1], TabMenuCommand::Unload),
            MenuOutcome::Changed
        );
        assert!(controller.is_tab_unloaded(ids[1]));
        // Close to the right of the first tab: the two others go.
        assert_eq!(
            run_menu_command(&mut controller, ids[0], TabMenuCommand::CloseRight),
            MenuOutcome::Changed
        );
        assert_eq!(
            controller.tabs().map(|tab| tab.id()).collect::<Vec<_>>(),
            [ids[0]]
        );
    }

    #[test]
    fn strip_rows_carry_the_pinned_flag_the_id_and_the_address() {
        let (mut controller, ids) = controller_with_tabs(2);
        assert!(controller.handle_event(
            ids[1],
            BrowserEvent::AddressChanged {
                url: "https://a.test/".into()
            }
        ));
        assert!(controller.set_tab_pinned(ids[1], true));

        let rows = strip_rows(&controller);

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, id_for_ui(ids[1]));
        assert!(rows[0].pinned);
        assert_eq!(rows[0].url, "https://a.test/");
        assert!(!rows[1].pinned);
        assert!(rows[1].active);
    }

    // media-session lane
    #[test]
    fn strip_rows_carry_the_audio_state_with_the_pinned_flag_the_id_and_the_address() {
        use mercury_ui::TabAudioState::{Muted, Playing, Silent};

        let (mut controller, ids) = controller_with_tabs(3);
        for (tab_id, url) in
            ids.iter()
                .zip(["https://a.test/", "https://b.test/", "https://c.test/"])
        {
            assert!(
                controller.handle_event(*tab_id, BrowserEvent::AddressChanged { url: url.into() })
            );
        }
        // The first tab plays, the second is muted and pinned (so it moves to the front).
        for event in [
            BrowserEvent::MediaPlaybackChanged {
                state: MediaPlaybackState::Playing,
            },
            BrowserEvent::MediaProbed {
                probe: MediaProbe {
                    playing: 1,
                    audible: 1,
                    unseen: false,
                    fullscreen_video: false,
                },
            },
        ] {
            assert!(controller.handle_event(ids[0], event));
        }
        assert!(controller.toggle_audio_muted(ids[1]));
        assert!(controller.set_tab_pinned(ids[1], true));

        let rows = strip_rows(&controller)
            .into_iter()
            .map(|row| (row.id, row.audio, row.pinned, row.url.to_string()))
            .collect::<Vec<_>>();

        assert_eq!(
            rows,
            [
                (id_for_ui(ids[1]), Muted, true, "https://b.test/".to_owned()),
                (
                    id_for_ui(ids[0]),
                    Playing,
                    false,
                    "https://a.test/".to_owned()
                ),
                (
                    id_for_ui(ids[2]),
                    Silent,
                    false,
                    "https://c.test/".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn tab_search_lists_the_matching_tabs() {
        let (mut controller, ids) = controller_with_tabs(3);
        assert!(controller.handle_event(
            ids[2],
            BrowserEvent::PageTitleChanged {
                title: Some("Servo".into())
            }
        ));

        let rows = search_rows(&controller, "servo");

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, id_for_ui(ids[2]));
        assert_eq!(search_rows(&controller, "").len(), 3);
    }

    #[test]
    fn the_window_gets_the_pinned_count_and_rows_by_id() {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        let (mut controller, ids) = controller_with_tabs(3);
        assert!(controller.set_tab_pinned(ids[2], true));

        sync(&window, &controller);

        assert_eq!(window.get_pinned_tab_count(), 1);
        let rows = window.get_tabs();
        let pinned = rows.iter().filter(|row| row.pinned).count();
        assert_eq!(pinned, 1);
        assert_eq!(
            rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            [ids[2], ids[0], ids[1]].map(id_for_ui)
        );

        // A tab closes and another opens: the model is the same one, updated.
        let before = rows.clone();
        assert_eq!(controller.close_tab(ids[0]), CloseTabOutcome::Closed);
        controller.open_tab();
        sync(&window, &controller);
        assert!(before == window.get_tabs(), "the same model, not a new one");
        assert_eq!(window.get_tabs().row_count(), 3);
    }

    // media-session lane
    /// Everything a row shows but its icon and its sound. (`BrowserTab` cannot be compared as a
    /// whole: Slint's `Image` with no picture is never equal to another one, so a row with no
    /// icon never equals even its own copy.)
    fn look(row: &BrowserTab) -> (i32, String, String, bool, bool, bool, bool) {
        (
            row.id,
            row.title.to_string(),
            row.url.to_string(),
            row.pinned,
            row.active,
            row.loading,
            row.has_icon,
        )
    }

    /// Muting changes the tab's row where it stands: the same model, the same rows in the same
    /// order (the pinned one first), and only the sound of the muted tab's row differs, so the
    /// strip's tab items (a drag in progress, a hover) live on.
    #[test]
    fn a_mute_changes_its_row_in_place_a_pinned_tab_included() {
        use mercury_ui::TabAudioState::{Muted, Silent};

        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        let (mut controller, ids) = controller_with_tabs(3);
        assert!(controller.set_tab_pinned(ids[2], true));
        sync(&window, &controller);
        let model = window.get_tabs();
        let before = model.iter().collect::<Vec<_>>();
        assert_eq!(
            before.iter().map(|row| row.id).collect::<Vec<_>>(),
            [ids[2], ids[0], ids[1]].map(id_for_ui)
        );
        assert!(before.iter().all(|row| row.audio == Silent));

        // The pinned tab, then an unpinned one.
        for (index, tab_id) in [(0, ids[2]), (2, ids[1])] {
            assert!(controller.toggle_audio_muted(tab_id));
            sync(&window, &controller);

            assert!(model == window.get_tabs(), "the same model, not a new one");
            let after = window.get_tabs().iter().collect::<Vec<_>>();
            assert_eq!(after.len(), 3);
            assert_eq!(window.get_pinned_tab_count(), 1);
            assert_eq!(after[index].pinned, index == 0);
            // The muted tab's row says so and shows nothing else differently; no other row
            // changed at all.
            for (row, (new, old)) in after.iter().zip(&before).enumerate() {
                assert_eq!(look(new), look(old), "row {row}");
                let want = if row == index { Muted } else { Silent };
                assert_eq!(new.audio, want, "row {row}");
            }

            // Unmuted again: the rows are what they were at the start.
            assert!(controller.toggle_audio_muted(tab_id));
            sync(&window, &controller);
            assert!(model == window.get_tabs());
            let again = window.get_tabs().iter().collect::<Vec<_>>();
            assert_eq!(again.len(), 3);
            for (row, (new, old)) in again.iter().zip(&before).enumerate() {
                assert_eq!(look(new), look(old), "row {row}");
                assert_eq!(new.audio, Silent, "row {row}");
            }
        }
    }

    #[test]
    fn the_browser_menu_says_unpin_for_a_pinned_tab() {
        crate::settings::tests::init_slint();
        let window = MainWindow::new().expect("the main window can be created");
        let row = |command| mercury_ui::BrowserMenuEntry {
            title: "Pin Tab".into(),
            enabled: true,
            command,
            ..Default::default()
        };
        window.set_browser_menu_top_entries(ModelRc::new(VecModel::from(vec![
            row(BrowserMenuCommand::TogglePinTab),
            row(BrowserMenuCommand::CloseOtherTabs),
        ])));
        let (mut controller, ids) = controller_with_tabs(2);
        assert!(controller.set_tab_pinned(ids[1], true));
        assert!(controller.select_tab(ids[1]));

        sync(&window, &controller);

        let entries = window.get_browser_menu_top_entries();
        assert_eq!(
            entries.row_data(0).map(|entry| entry.title),
            Some("Unpin Tab".into())
        );
        assert_eq!(entries.row_data(1).map(|entry| entry.enabled), Some(true));

        assert!(controller.set_tab_pinned(ids[1], false));
        assert_eq!(controller.close_other_tabs(ids[1]), 1);
        sync(&window, &controller);
        let entries = window.get_browser_menu_top_entries();
        assert_eq!(
            entries.row_data(0).map(|entry| entry.title),
            Some("Pin Tab".into())
        );
        assert_eq!(entries.row_data(1).map(|entry| entry.enabled), Some(false));
    }

    #[test]
    fn the_menu_bookmarks_the_tab_it_opened_on() {
        let (mut controller, ids) = controller_with_tabs(3);
        assert_eq!(controller.active_tab_id(), ids[0]);
        assert_eq!(
            run_menu_command(&mut controller, ids[2], TabMenuCommand::Bookmark),
            MenuOutcome::Bookmark
        );
        // The bookmark flow reads the active page, so the menu's tab is the active one now.
        assert_eq!(controller.active_tab_id(), ids[2]);
    }

    #[test]
    fn strip_rows_carry_what_the_tab_menu_can_do() {
        let (mut controller, ids) = controller_with_tabs(4);
        assert!(controller.set_tab_pinned(ids[0], true));
        controller
            .create_group(&[ids[1], ids[2]], None, None, std::time::SystemTime::now())
            .expect("a group is made");

        let rows = strip_rows(&controller);
        let row = |id| {
            rows.iter()
                .find(|row| row.id == id_for_ui(id))
                .expect("every tab has a row")
        };

        // The pinned tab closes nothing (its run never closes) and moves among pinned tabs
        // only; it is the only pinned tab, so neither move is possible.
        let pinned = row(ids[0]).menu.clone();
        assert!(!pinned.close_left && !pinned.close_right);
        assert!(!pinned.move_left && !pinned.move_right);

        // The first tab of the group: no close-left (its run is right of it), no move-left
        // (the pinned region is another run), both on the right.
        let first = row(ids[1]).menu.clone();
        assert!(!first.close_left && first.close_right);
        assert!(!first.move_left && first.move_right);

        // The last tab of the group: the reverse, plus close-left.
        let last = row(ids[2]).menu.clone();
        assert!(last.close_left && !last.close_right);
        assert!(last.move_left && !last.move_right);

        // The loose last tab: no close-left (no loose tab before it), no move-right.
        let loose = row(ids[3]).menu.clone();
        assert!(!loose.close_left && !loose.close_right);
        assert!(loose.move_left && !loose.move_right);
    }

    #[test]
    fn strip_rows_move_a_pinned_tab_only_among_pinned_tabs() {
        let (mut controller, ids) = controller_with_tabs(3);
        assert!(controller.set_tab_pinned(ids[0], true));
        assert!(controller.set_tab_pinned(ids[1], true));

        let rows = strip_rows(&controller);
        let menu = |id| {
            rows.iter()
                .find(|row| row.id == id_for_ui(id))
                .expect("every tab has a row")
                .menu
                .clone()
        };

        // Two pinned tabs: the left one moves right, the right one moves left, and the right
        // one does not step into the unpinned tab after it.
        let left = menu(ids[0]);
        assert!(!left.move_left && left.move_right);
        let right = menu(ids[1]);
        assert!(right.move_left && !right.move_right);
        // A pinned tab closes nothing on either side, however many pinned tabs there are.
        for pinned in [left, right] {
            assert!(!pinned.close_left && !pinned.close_right);
        }
    }

    #[test]
    fn the_tab_menu_pins_unpins_and_closes() {
        let (mut controller, ids) = controller_with_tabs(3);

        assert_eq!(
            run_menu_command(&mut controller, ids[2], TabMenuCommand::Pin),
            MenuOutcome::Changed
        );
        assert_eq!(
            run_menu_command(&mut controller, ids[2], TabMenuCommand::Pin),
            MenuOutcome::Unchanged
        );
        assert_eq!(
            run_menu_command(&mut controller, ids[1], TabMenuCommand::Duplicate),
            MenuOutcome::Duplicate
        );
        assert_eq!(
            run_menu_command(&mut controller, ids[0], TabMenuCommand::CloseOthers),
            MenuOutcome::Changed
        );
        assert_eq!(controller.tabs().len(), 2);
        // The menu closes a pinned tab, which the shortcut never does.
        assert_eq!(
            run_menu_command(&mut controller, ids[2], TabMenuCommand::Close),
            MenuOutcome::Closed(CloseTabOutcome::Closed)
        );
        assert_eq!(
            run_menu_command(&mut controller, ids[0], TabMenuCommand::Close),
            MenuOutcome::Closed(CloseTabOutcome::LastTab)
        );
    }
}
