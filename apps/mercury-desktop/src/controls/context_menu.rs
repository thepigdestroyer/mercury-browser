// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The page context menu: Servo's items with the browser's own link and image items.
//!
//! Servo builds the list (`document_embedder_controls.rs`, `show_context_menu`: link items,
//! image items, Cut/Copy/Paste/Select All, Back/Forward/Reload) and carries out each of its
//! actions itself. Its "Open … in New View" items would ask for a new web view
//! (`request_create_new`); here they become "Open … in new tab" through the browser's own new
//! tab path instead, and its copy items keep Servo's action under the browser's wording.

use std::cell::RefCell;

use mercury_ui::MainWindow;
use talaria_core::{BrowserController, ContextMenuAction, ContextMenuEntry, VideoAction};

/// Row heights in logical pixels; `ui/controls/context-menu.slint` uses the same values.
pub(crate) const ITEM_HEIGHT: f32 = 26.0;
pub(crate) const SEPARATOR_HEIGHT: f32 = 9.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuCommand {
    /// Answered to the engine, which carries the action out.
    Engine(ContextMenuAction),
    /// Opened by the browser in a background tab; the engine's menu is dismissed.
    OpenInNewTab(String),
    // passwords-ui
    /// "Fill login…": the menu becomes the list of saved logins for the page.
    ShowLogins,
    /// Fills saved login number `n` of that list; the engine's menu is dismissed.
    FillLogin(usize),
    // nav-basics
    /// An entry of `REGISTRY`: its id and the payload it was built with (the selection text,
    /// for the search). The engine's menu is dismissed; `run` decides what happens then.
    Registered { id: &'static str, payload: String },
    // media-extras
    /// Act on the tab's video element by script.
    Video(VideoAction),
    /// Capture the tab's current video frame and save it.
    SaveVideoFrame,
    // url-clean
    /// "Copy clean link": the link's address without its tracking parameters goes to the
    /// clipboard once the menu is dismissed (`link_cleaning.rs`).
    CopyCleanLink(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuRow {
    Item {
        label: String,
        enabled: bool,
        command: MenuCommand,
    },
    Separator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuKey {
    Up,
    Down,
    Home,
    End,
    Return,
    Escape,
}

/// What closing the menu does: `None` dismisses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuOutcome {
    Stay,
    Close(Option<MenuCommand>),
    // passwords-ui
    /// The rows were replaced (by the list of saved logins); show them again.
    Replaced,
}

// passwords-ui
/// Puts "Fill login…" first, above Servo's items, and keeps the chooser it opens: a heading
/// naming the site, then one row per saved login.
pub(crate) fn with_login_chooser(
    model: MenuModel,
    heading: &str,
    usernames: &[String],
) -> MenuModel {
    let mut rows = vec![
        MenuRow::Item {
            label: "Fill login…".to_owned(),
            enabled: true,
            command: MenuCommand::ShowLogins,
        },
        MenuRow::Separator,
    ];
    rows.extend(model.rows);
    if rows.last() == Some(&MenuRow::Separator) {
        rows.pop();
    }
    let mut chooser = vec![
        MenuRow::Item {
            label: heading.to_owned(),
            enabled: false,
            command: MenuCommand::ShowLogins,
        },
        MenuRow::Separator,
    ];
    chooser.extend(
        usernames
            .iter()
            .enumerate()
            .map(|(index, username)| MenuRow::Item {
                label: username.clone(),
                enabled: true,
                command: MenuCommand::FillLogin(index),
            }),
    );
    MenuModel {
        rows,
        highlighted: None,
        chooser: Some(chooser),
    }
}

// sh-pages / nav-basics
/// What the browser's own entries see of the page the menu belongs to.
pub(crate) struct ContextTarget<'a> {
    // Other lanes' entries read it (the page an entry acts on); this lane's two do not.
    #[allow(dead_code, reason = "read by the entries other lanes add to REGISTRY")]
    pub(crate) page_url: &'a str,
    pub(crate) link_url: Option<&'a str>,
    pub(crate) image_url: Option<&'a str>,
    /// Servo's Copy entry is enabled: there may be a selection (or editable text).
    pub(crate) has_selection: bool,
    /// The selection text, once the page has answered the read.
    pub(crate) selected_text: Option<&'a str>,
    /// The page has a source to view (`view_source::can_view_source`).
    pub(crate) viewable_source: bool,
}

/// What the browser's own entries may need from the settings.
pub(crate) struct ContextEnv<'a> {
    /// The engine address-bar searches go to, by the name the user sees.
    pub(crate) search_engine_name: &'a str,
}

/// Where an entry goes in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// Before every row.
    Top,
    /// Right after the editing group (Select all, or the rows before its separator).
    AfterEditGroup,
    /// Right after the Reload row (at the end when the menu has none).
    AfterReload,
    /// After every row.
    Bottom,
}

/// What running a registered entry may need besides its payload.
pub(crate) struct ContextRun<'a> {
    pub(crate) window: &'a MainWindow,
    pub(crate) controller: &'a RefCell<BrowserController>,
}

/// One browser-owned context-menu entry: another lane adds a line to `REGISTRY`.
pub(crate) struct ContextEntry {
    pub(crate) id: &'static str,
    pub(crate) place: Place,
    pub(crate) build: fn(&ContextTarget<'_>, &ContextEnv<'_>) -> Option<MenuRow>,
    /// Runs the entry; `Some(address)` is opened in a background tab (the menu is dismissed).
    pub(crate) run: fn(&str, &ContextRun<'_>) -> Option<String>,
}

// sh-pages
fn build_view_source(target: &ContextTarget<'_>, _env: &ContextEnv<'_>) -> Option<MenuRow> {
    (target.viewable_source && target.link_url.is_none() && target.image_url.is_none()).then(|| {
        MenuRow::Item {
            label: "View page source".to_owned(),
            enabled: true,
            command: MenuCommand::Registered {
                id: "view-source",
                payload: String::new(),
            },
        }
    })
}

// sh-pages
fn run_view_source(_payload: &str, run: &ContextRun<'_>) -> Option<String> {
    crate::view_source::open_source_of_active_tab(run.window, run.controller);
    None
}

// nav-basics
/// The selection searched is cut here (in characters); the row's label is cut shorter.
const SEARCH_SELECTION_MAX_CHARS: usize = 2_000;
/// The label shows at most this many characters of the selection.
const SEARCH_SELECTION_LABEL_CHARS: usize = 60;

fn search_selection_label(engine: &str, text: &str) -> String {
    let mut shown = text
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(SEARCH_SELECTION_LABEL_CHARS)
        .collect::<String>();
    if text.chars().count() > SEARCH_SELECTION_LABEL_CHARS {
        shown.push('…');
    }
    format!("Search {engine} for “{shown}”")
}

fn build_search_selection(target: &ContextTarget<'_>, env: &ContextEnv<'_>) -> Option<MenuRow> {
    if !target.has_selection {
        return None;
    }
    let text = target
        .selected_text
        .filter(|text| !text.trim().is_empty())?;
    let payload = text.chars().take(SEARCH_SELECTION_MAX_CHARS).collect();
    Some(MenuRow::Item {
        label: search_selection_label(env.search_engine_name, text),
        enabled: true,
        command: MenuCommand::Registered {
            id: "search-selection",
            payload,
        },
    })
}

fn run_search_selection(payload: &str, run: &ContextRun<'_>) -> Option<String> {
    match run.controller.borrow().resolve_address(payload) {
        Ok(url) => Some(url.to_string()),
        Err(error) => {
            log::info!("could not search the selection: {error}");
            None
        }
    }
}

/// The browser's own entries; other lanes add theirs here, one line each.
pub(crate) const REGISTRY: &[ContextEntry] = &[
    // sh-pages: after Reload, as before the registry existed
    ContextEntry {
        id: "view-source",
        place: Place::AfterReload,
        build: build_view_source,
        run: run_view_source,
    },
    // nav-basics: after Select all
    ContextEntry {
        id: "search-selection",
        place: Place::AfterEditGroup,
        build: build_search_selection,
        run: run_search_selection,
    },
];

/// Adds the registry's entries to a built menu.
pub(crate) fn with_registry(
    mut model: MenuModel,
    target: &ContextTarget<'_>,
    env: &ContextEnv<'_>,
) -> MenuModel {
    model.rows = with_entries(model.rows, REGISTRY, target, env);
    model
}

fn with_entries(
    rows: Vec<MenuRow>,
    entries: &[ContextEntry],
    target: &ContextTarget<'_>,
    env: &ContextEnv<'_>,
) -> Vec<MenuRow> {
    let mut rows = rows;
    for place in [
        Place::Top,
        Place::AfterEditGroup,
        Place::AfterReload,
        Place::Bottom,
    ] {
        let added = entries
            .iter()
            .filter(|entry| entry.place == place)
            .filter_map(|entry| (entry.build)(target, env))
            .collect::<Vec<_>>();
        if added.is_empty() {
            continue;
        }
        match place {
            Place::Top => {
                rows.splice(0..0, added);
            }
            Place::AfterEditGroup => {
                let at = after_edit_group(&rows);
                rows.splice(at..at, added);
            }
            Place::AfterReload => {
                let at = after_reload(&rows);
                rows.splice(at..at, added);
            }
            Place::Bottom => rows.extend(added),
        }
    }
    clean_separators(rows)
}

/// The index after the editing group: after Select all, else before the separator that ends
/// the editing rows, else at the end.
fn after_edit_group(rows: &[MenuRow]) -> usize {
    let is_select_all = |row: &MenuRow| {
        matches!(
            row,
            MenuRow::Item {
                command: MenuCommand::Engine(ContextMenuAction::SelectAll),
                ..
            }
        )
    };
    if let Some(index) = rows.iter().position(is_select_all) {
        return index + 1;
    }
    let is_edit = |row: &MenuRow| {
        matches!(
            row,
            MenuRow::Item {
                command: MenuCommand::Engine(
                    ContextMenuAction::Cut | ContextMenuAction::Copy | ContextMenuAction::Paste
                ),
                ..
            }
        )
    };
    if let Some(first) = rows.iter().position(is_edit) {
        let separator = rows[first..]
            .iter()
            .position(|row| *row == MenuRow::Separator)
            .map(|offset| first + offset);
        if let Some(separator) = separator {
            return separator;
        }
    }
    rows.len()
}

/// The index after the last Reload row, else the end.
fn after_reload(rows: &[MenuRow]) -> usize {
    rows.iter()
        .rposition(|row| {
            matches!(
                row,
                MenuRow::Item {
                    command: MenuCommand::Engine(ContextMenuAction::Reload),
                    ..
                }
            )
        })
        .map_or(rows.len(), |index| index + 1)
}

/// No separator leads, trails or repeats (as `build_menu` leaves them).
fn clean_separators(rows: Vec<MenuRow>) -> Vec<MenuRow> {
    let mut cleaned: Vec<MenuRow> = Vec::with_capacity(rows.len());
    for row in rows {
        let after_separator = matches!(cleaned.last(), None | Some(MenuRow::Separator));
        if row == MenuRow::Separator && after_separator {
            continue;
        }
        cleaned.push(row);
    }
    if cleaned.last() == Some(&MenuRow::Separator) {
        cleaned.pop();
    }
    cleaned
}

/// Runs a registered entry: what happens after the engine's menu is dismissed.
pub(crate) fn run_registered(id: &str, payload: &str, run: &ContextRun<'_>) -> Option<String> {
    let entry = REGISTRY.iter().find(|entry| entry.id == id)?;
    (entry.run)(payload, run)
}

// url-clean
/// Puts "Copy clean link" right after "Copy link address" when the link under the pointer has
/// tracking parameters (or a redirect or AMP wrapper) that `clean_copy` would remove. A link that
/// is not `http(s)`, or one with nothing to remove, is left as it is.
pub(crate) fn with_copy_clean_link(model: MenuModel, link_url: Option<&str>) -> MenuModel {
    let Some(clean) = link_url.and_then(crate::link_cleaning::clean_copy) else {
        return model;
    };
    let copy_link = model.rows.iter().position(|row| {
        matches!(
            row,
            MenuRow::Item {
                command: MenuCommand::Engine(ContextMenuAction::CopyLink),
                ..
            }
        )
    });
    let Some(copy_link) = copy_link else {
        return model;
    };
    let mut rows = model.rows;
    let clean_row = MenuRow::Item {
        label: "Copy clean link".to_owned(),
        enabled: true,
        command: MenuCommand::CopyCleanLink(clean),
    };
    if crate::private::rules().is_some_and(|rules| rules.clean_links) {
        rows[copy_link] = clean_row;
    } else {
        rows.insert(copy_link + 1, clean_row);
    }
    MenuModel { rows, ..model }
}

/// `page_url` is the address of the page the menu belongs to.
pub(crate) fn build_menu(
    entries: &[ContextMenuEntry],
    link_url: Option<&str>,
    image_url: Option<&str>,
    page_url: &str,
) -> Vec<MenuRow> {
    let link_url = link_url.map(|url| (url, url_use(url, page_url)));
    let image_url = image_url.map(|url| (url, url_use(url, page_url)));
    let mut rows = Vec::new();
    for entry in entries {
        let row = match entry {
            ContextMenuEntry::Separator => Some(MenuRow::Separator),
            ContextMenuEntry::Item {
                action, enabled, ..
            } => browser_item(*action, *enabled, link_url, image_url),
        };
        // Downloads: "Save link as…" goes right after "Copy link address" (the CopyLink row) and
        // "Save image as…" right after "Copy image address" (the CopyImageLink row).
        let Some(row) = row else {
            continue;
        };
        let after_separator = matches!(rows.last(), None | Some(MenuRow::Separator));
        if row == MenuRow::Separator && after_separator {
            continue;
        }
        rows.push(row);
    }
    if rows.last() == Some(&MenuRow::Separator) {
        rows.pop();
    }
    rows
}

/// What the browser may do with a link or image address from a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UrlUse {
    open: bool,
    copy: bool,
}

/// `javascript:` runs in whatever page it is used in and `blob:` means nothing outside its page,
/// so neither is opened or copied; `data:` may be copied but not opened. Other addresses open in
/// a new tab if they are `http(s)` or have the page's own scheme (a web page cannot open `file:`).
fn url_use(url: &str, page_url: &str) -> UrlUse {
    let scheme = |url: &str| {
        url.split_once(':')
            .map(|(scheme, _)| scheme.to_ascii_lowercase())
            .unwrap_or_default()
    };
    let link_scheme = scheme(url.trim_start());
    match link_scheme.as_str() {
        "javascript" | "blob" => UrlUse {
            open: false,
            copy: false,
        },
        "data" => UrlUse {
            open: false,
            copy: true,
        },
        "http" | "https" => UrlUse {
            open: true,
            copy: true,
        },
        other => UrlUse {
            open: !other.is_empty() && other == scheme(page_url),
            copy: true,
        },
    }
}

/// The browser's wording (sentence case) and handling for one of Servo's items; Servo's own
/// labels are in title case.
fn browser_item(
    action: ContextMenuAction,
    enabled: bool,
    link_url: Option<(&str, UrlUse)>,
    image_url: Option<(&str, UrlUse)>,
) -> Option<MenuRow> {
    let open_in_new_tab = |label: &str, url: Option<(&str, UrlUse)>| {
        url.filter(|(_, url_use)| url_use.open)
            .map(|(url, _)| MenuRow::Item {
                label: label.to_owned(),
                enabled,
                // url-clean: the tab opens the cleaned address, the same rules as a link click.
                command: MenuCommand::OpenInNewTab(crate::link_cleaning::for_opening(url)),
            })
    };
    let can_copy = |url: Option<(&str, UrlUse)>| url.is_none_or(|(_, url_use)| url_use.copy);
    let label = match action {
        ContextMenuAction::OpenLinkInNewView => {
            return open_in_new_tab("Open link in new tab", link_url);
        }
        ContextMenuAction::OpenImageInNewView => {
            return open_in_new_tab("Open image in new tab", image_url);
        }
        ContextMenuAction::CopyLink if !can_copy(link_url) => return None,
        ContextMenuAction::CopyImageLink if !can_copy(image_url) => return None,
        ContextMenuAction::CopyLink => "Copy link address",
        ContextMenuAction::CopyImageLink => "Copy image address",
        ContextMenuAction::Cut => "Cut",
        ContextMenuAction::Copy => "Copy",
        ContextMenuAction::Paste => "Paste",
        ContextMenuAction::SelectAll => "Select all",
        ContextMenuAction::GoBack => "Back",
        ContextMenuAction::GoForward => "Forward",
        ContextMenuAction::Reload => "Reload",
        ContextMenuAction::CopyImage => "Copy image",
        // txt-2 T6/T7 owns the media controls; until they are shown, no row.
        ContextMenuAction::Media(_) => return None,
    };
    Some(MenuRow::Item {
        label: label.to_owned(),
        enabled,
        command: MenuCommand::Engine(action),
    })
}

// nav-basics
/// Turns Forward off when the browser has no page to go forward to: the engine still counts the
/// page of a download that the tab went back from.
pub(crate) fn with_forward(mut model: MenuModel, forward: bool) -> MenuModel {
    for row in &mut model.rows {
        if let MenuRow::Item {
            enabled,
            command: MenuCommand::Engine(ContextMenuAction::GoForward),
            ..
        } = row
        {
            *enabled &= forward;
        }
    }
    model
}

// media-extras
/// Puts the video rows at the top of a page menu when the tab has a media session: `playing`
/// says whether its media plays, so the first row offers Pause or Play. The rows act on the
/// tab's video element by script; "Save video frame" hands the frame to the browser.
///
/// They are tab-level, not element-level: Servo's context-menu information says only whether
/// the element under the pointer is a link, an image, editable text or selected, so the browser
/// cannot know it is a `<video>` without a vendor patch. A tab with media gets the rows on any
/// right-click.
pub(crate) fn with_media_actions(model: MenuModel, playing: Option<bool>) -> MenuModel {
    let Some(playing) = playing else {
        return model;
    };
    let item = |label: &str, command: MenuCommand| MenuRow::Item {
        label: label.to_owned(),
        enabled: true,
        command,
    };
    let mut rows = vec![
        item(
            if playing { "Pause video" } else { "Play video" },
            MenuCommand::Video(VideoAction::PlayPause),
        ),
        item("Mute video", MenuCommand::Video(VideoAction::Mute)),
        item("Loop video", MenuCommand::Video(VideoAction::Loop)),
        item(
            "Show video controls",
            MenuCommand::Video(VideoAction::ShowControls),
        ),
        item("Save video frame", MenuCommand::SaveVideoFrame),
        MenuRow::Separator,
    ];
    rows.extend(model.rows);
    MenuModel { rows, ..model }
}

#[derive(Clone, Debug)]
pub(crate) struct MenuModel {
    rows: Vec<MenuRow>,
    highlighted: Option<usize>,
    // passwords-ui: the rows "Fill login…" shows.
    chooser: Option<Vec<MenuRow>>,
}

impl MenuModel {
    pub(crate) fn new(rows: Vec<MenuRow>) -> Self {
        Self {
            rows,
            highlighted: None,
            chooser: None,
        }
    }

    pub(crate) fn rows(&self) -> &[MenuRow] {
        &self.rows
    }

    pub(crate) fn highlighted(&self) -> Option<usize> {
        self.highlighted
    }

    /// The command of the highlighted row, to find that row again after the rows change.
    pub(crate) fn highlighted_command(&self) -> Option<&MenuCommand> {
        match self.rows.get(self.highlighted?)? {
            MenuRow::Item { command, .. } => Some(command),
            MenuRow::Separator => None,
        }
    }

    /// Highlights the enabled row running `command`, if it is still there.
    pub(crate) fn highlight_matching(&mut self, command: Option<&MenuCommand>) {
        let Some(command) = command else {
            return;
        };
        self.highlighted = self.rows.iter().position(|row| {
            matches!(row, MenuRow::Item { enabled: true, command: row_command, .. } if row_command == command)
        });
    }

    pub(crate) fn key(&mut self, key: MenuKey) -> MenuOutcome {
        let enabled = (0..self.rows.len())
            .filter(|&row| self.is_enabled(row))
            .collect::<Vec<_>>();
        match key {
            MenuKey::Down => {
                self.highlighted = match self.highlighted {
                    Some(current) => enabled
                        .iter()
                        .copied()
                        .find(|&row| row > current)
                        .or(Some(current)),
                    None => enabled.first().copied(),
                };
            }
            MenuKey::Up => {
                self.highlighted = match self.highlighted {
                    Some(current) => enabled
                        .iter()
                        .rev()
                        .copied()
                        .find(|&row| row < current)
                        .or(Some(current)),
                    None => enabled.last().copied(),
                };
            }
            MenuKey::Home => self.highlighted = enabled.first().copied(),
            MenuKey::End => self.highlighted = enabled.last().copied(),
            MenuKey::Return => {
                if let Some(row) = self.highlighted {
                    return self.click(row);
                }
            }
            MenuKey::Escape => return MenuOutcome::Close(None),
        }
        MenuOutcome::Stay
    }

    pub(crate) fn click(&mut self, row: usize) -> MenuOutcome {
        match self.rows.get(row) {
            // passwords-ui
            Some(MenuRow::Item {
                enabled: true,
                command: MenuCommand::ShowLogins,
                ..
            }) => match self.chooser.take() {
                Some(chooser) => {
                    self.rows = chooser;
                    self.highlighted = (0..self.rows.len()).find(|&row| self.is_enabled(row));
                    MenuOutcome::Replaced
                }
                None => MenuOutcome::Stay,
            },
            Some(MenuRow::Item {
                enabled: true,
                command,
                ..
            }) => MenuOutcome::Close(Some(command.clone())),
            _ => MenuOutcome::Stay,
        }
    }

    pub(crate) fn hover(&mut self, row: usize) {
        self.highlighted = self.is_enabled(row).then_some(row);
    }

    pub(crate) fn row_height(&self, row: usize) -> f32 {
        match self.rows.get(row) {
            Some(MenuRow::Separator) => SEPARATOR_HEIGHT,
            Some(MenuRow::Item { .. }) => ITEM_HEIGHT,
            None => 0.0,
        }
    }

    pub(crate) fn content_height(&self) -> f32 {
        (0..self.rows.len()).map(|row| self.row_height(row)).sum()
    }

    fn is_enabled(&self, row: usize) -> bool {
        matches!(
            self.rows.get(row),
            Some(MenuRow::Item { enabled: true, .. })
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://a.test/here";

    fn item(label: &str, action: ContextMenuAction, enabled: bool) -> ContextMenuEntry {
        ContextMenuEntry::Item {
            label: label.to_owned(),
            action,
            enabled,
        }
    }

    /// Servo's list for an `<img>` inside an `<a>`, with nothing selected, on a page with history.
    fn servo_items_for_linked_image() -> Vec<ContextMenuEntry> {
        vec![
            item(
                "Open Link in New View",
                ContextMenuAction::OpenLinkInNewView,
                true,
            ),
            item("Copy Link", ContextMenuAction::CopyLink, true),
            ContextMenuEntry::Separator,
            item(
                "Open Image in New View",
                ContextMenuAction::OpenImageInNewView,
                true,
            ),
            item("Copy Image Link", ContextMenuAction::CopyImageLink, true),
            ContextMenuEntry::Separator,
            item("Cut", ContextMenuAction::Cut, false),
            item("Copy", ContextMenuAction::Copy, false),
            item("Paste", ContextMenuAction::Paste, false),
            item("Select All", ContextMenuAction::SelectAll, true),
            ContextMenuEntry::Separator,
            item("Back", ContextMenuAction::GoBack, true),
            item("Forward", ContextMenuAction::GoForward, false),
            item("Reload", ContextMenuAction::Reload, true),
        ]
    }

    fn labels(rows: &[MenuRow]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                MenuRow::Item { label, .. } => label.clone(),
                MenuRow::Separator => "—".to_owned(),
            })
            .collect()
    }

    fn engine(label: &str, action: ContextMenuAction, enabled: bool) -> MenuRow {
        MenuRow::Item {
            label: label.to_owned(),
            enabled,
            command: MenuCommand::Engine(action),
        }
    }

    #[test]
    fn a_link_gets_the_browsers_link_items() {
        let entries = vec![
            item(
                "Open Link in New View",
                ContextMenuAction::OpenLinkInNewView,
                true,
            ),
            item("Copy Link", ContextMenuAction::CopyLink, true),
            ContextMenuEntry::Separator,
            item("Reload", ContextMenuAction::Reload, true),
        ];

        let rows = build_menu(&entries, Some("https://a.test/next"), None, PAGE);

        assert_eq!(
            rows,
            vec![
                MenuRow::Item {
                    label: "Open link in new tab".to_owned(),
                    enabled: true,
                    command: MenuCommand::OpenInNewTab("https://a.test/next".to_owned()),
                },
                engine("Copy link address", ContextMenuAction::CopyLink, true),
                MenuRow::Separator,
                engine("Reload", ContextMenuAction::Reload, true),
            ]
        );
    }

    #[test]
    fn opening_a_tracked_link_in_a_new_tab_cleans_it() {
        let entries = vec![item(
            "Open Link in New View",
            ContextMenuAction::OpenLinkInNewView,
            true,
        )];

        let rows = build_menu(
            &entries,
            Some("https://a.test/p?utm_source=x&id=7"),
            None,
            PAGE,
        );

        assert_eq!(
            rows,
            vec![MenuRow::Item {
                label: "Open link in new tab".to_owned(),
                enabled: true,
                command: MenuCommand::OpenInNewTab("https://a.test/p?id=7".to_owned()),
            }]
        );
    }

    #[test]
    fn an_image_in_a_link_gets_link_and_image_items_then_servos_items() {
        let rows = build_menu(
            &servo_items_for_linked_image(),
            Some("https://a.test/page"),
            Some("https://a.test/i.png"),
            PAGE,
        );

        assert_eq!(
            labels(&rows),
            vec![
                "Open link in new tab",
                "Copy link address",
                "—",
                "Open image in new tab",
                "Copy image address",
                "—",
                "Cut",
                "Copy",
                "Paste",
                "Select all",
                "—",
                "Back",
                "Forward",
                "Reload",
            ]
        );
        assert_eq!(
            rows[3],
            MenuRow::Item {
                label: "Open image in new tab".to_owned(),
                enabled: true,
                command: MenuCommand::OpenInNewTab("https://a.test/i.png".to_owned()),
            }
        );
        assert_eq!(
            rows[4],
            engine("Copy image address", ContextMenuAction::CopyImageLink, true)
        );
        assert_eq!(rows[6], engine("Cut", ContextMenuAction::Cut, false));
        assert_eq!(
            rows[12],
            engine("Forward", ContextMenuAction::GoForward, false)
        );
    }

    #[test]
    fn opening_in_a_new_tab_is_left_out_without_a_url() {
        let entries = vec![
            item(
                "Open Link in New View",
                ContextMenuAction::OpenLinkInNewView,
                true,
            ),
            item("Copy Link", ContextMenuAction::CopyLink, true),
            ContextMenuEntry::Separator,
            item("Reload", ContextMenuAction::Reload, true),
        ];

        assert_eq!(
            labels(&build_menu(&entries, None, None, PAGE)),
            vec!["Copy link address", "—", "Reload"]
        );
    }

    #[test]
    fn separators_never_lead_trail_or_repeat() {
        let entries = vec![
            ContextMenuEntry::Separator,
            item(
                "Open Image in New View",
                ContextMenuAction::OpenImageInNewView,
                true,
            ),
            ContextMenuEntry::Separator,
            ContextMenuEntry::Separator,
            item("Reload", ContextMenuAction::Reload, true),
            ContextMenuEntry::Separator,
        ];

        assert_eq!(
            labels(&build_menu(&entries, None, None, PAGE)),
            vec!["Reload"]
        );
    }

    fn link_and_image_items() -> Vec<ContextMenuEntry> {
        servo_items_for_linked_image()[..6].to_vec()
    }

    #[test]
    fn script_links_get_no_open_or_copy_items() {
        let rows = build_menu(
            &link_and_image_items(),
            Some("javascript:alert(1)"),
            Some("https://a.test/i.png"),
            PAGE,
        );

        assert_eq!(
            labels(&rows),
            vec!["Open image in new tab", "Copy image address"]
        );
    }

    #[test]
    fn data_images_can_be_copied_but_not_opened_and_blob_images_neither() {
        let data = build_menu(
            &link_and_image_items(),
            None,
            Some("data:image/png;base64,AAAA"),
            PAGE,
        );
        let blob = build_menu(
            &link_and_image_items(),
            None,
            Some("blob:https://a.test/0b1c"),
            PAGE,
        );

        assert_eq!(
            labels(&data),
            vec!["Copy link address", "—", "Copy image address"]
        );
        assert_eq!(labels(&blob), vec!["Copy link address"]);
    }

    #[test]
    fn file_links_open_only_from_file_pages() {
        let from_web = build_menu(
            &link_and_image_items()[..2],
            Some("file:///etc/hosts"),
            None,
            PAGE,
        );
        let from_file = build_menu(
            &link_and_image_items()[..2],
            Some("file:///etc/hosts"),
            None,
            "file:///Users/me/index.html",
        );
        let web_from_file = build_menu(
            &link_and_image_items()[..2],
            Some("http://a.test/"),
            None,
            "file:///Users/me/index.html",
        );

        assert_eq!(labels(&from_web), vec!["Copy link address"]);
        assert_eq!(
            labels(&from_file),
            vec!["Open link in new tab", "Copy link address"]
        );
        assert_eq!(
            labels(&web_from_file),
            vec!["Open link in new tab", "Copy link address"]
        );
    }

    fn menu() -> MenuModel {
        MenuModel::new(build_menu(
            &servo_items_for_linked_image(),
            Some("https://a.test/page"),
            Some("https://a.test/i.png"),
            PAGE,
        ))
    }

    #[test]
    fn the_keyboard_moves_over_enabled_items_only() {
        let mut model = menu();
        assert_eq!(model.highlighted(), None);

        model.key(MenuKey::Down);
        assert_eq!(model.highlighted(), Some(0));
        model.key(MenuKey::Down);
        model.key(MenuKey::Down);
        assert_eq!(model.highlighted(), Some(3), "the separator is skipped");
        model.key(MenuKey::End);
        assert_eq!(model.highlighted(), Some(13));
        model.key(MenuKey::Up);
        assert_eq!(model.highlighted(), Some(11), "Forward is disabled");
        model.key(MenuKey::Home);
        assert_eq!(model.highlighted(), Some(0));
        model.key(MenuKey::Up);
        assert_eq!(model.highlighted(), Some(0));
    }

    #[test]
    fn up_from_nothing_highlights_the_last_item() {
        let mut model = menu();

        model.key(MenuKey::Up);

        assert_eq!(model.highlighted(), Some(13));
    }

    #[test]
    fn return_runs_the_highlighted_item_and_escape_dismisses() {
        let mut model = menu();
        assert_eq!(model.key(MenuKey::Return), MenuOutcome::Stay);
        model.key(MenuKey::End);

        assert_eq!(
            model.key(MenuKey::Return),
            MenuOutcome::Close(Some(MenuCommand::Engine(ContextMenuAction::Reload)))
        );
        assert_eq!(model.key(MenuKey::Escape), MenuOutcome::Close(None));
    }

    #[test]
    fn clicking_runs_enabled_items_only() {
        let mut model = menu();

        assert_eq!(model.click(2), MenuOutcome::Stay);
        assert_eq!(model.click(6), MenuOutcome::Stay);
        assert_eq!(
            model.click(0),
            MenuOutcome::Close(Some(MenuCommand::OpenInNewTab(
                "https://a.test/page".to_owned()
            )))
        );
    }

    #[test]
    fn hovering_highlights_enabled_items_and_clears_on_others() {
        let mut model = menu();

        model.hover(4);
        assert_eq!(model.highlighted(), Some(4));
        model.hover(6);
        assert_eq!(model.highlighted(), None);
    }

    // passwords-ui
    fn password_field_menu() -> MenuModel {
        let entries = vec![
            item("Cut", ContextMenuAction::Cut, false),
            item("Paste", ContextMenuAction::Paste, true),
        ];
        with_login_chooser(
            MenuModel::new(build_menu(&entries, None, None, PAGE)),
            "Fill a login for a.test",
            &["alice".to_owned(), "bob".to_owned()],
        )
    }

    #[test]
    fn fill_login_comes_first_and_opens_the_list_of_logins() {
        let mut model = password_field_menu();
        assert_eq!(
            labels(model.rows()),
            vec!["Fill login…", "—", "Cut", "Paste"]
        );

        assert_eq!(model.click(0), MenuOutcome::Replaced);

        assert_eq!(
            labels(model.rows()),
            vec!["Fill a login for a.test", "—", "alice", "bob"]
        );
        assert_eq!(model.highlighted(), Some(2), "the first login");
        assert_eq!(
            model.click(0),
            MenuOutcome::Stay,
            "the heading does nothing"
        );
        assert_eq!(
            model.click(3),
            MenuOutcome::Close(Some(MenuCommand::FillLogin(1)))
        );
    }

    #[test]
    fn the_keyboard_reaches_the_logins_too() {
        let mut model = password_field_menu();

        model.key(MenuKey::Down);
        assert_eq!(model.key(MenuKey::Return), MenuOutcome::Replaced);
        model.key(MenuKey::Down);

        assert_eq!(
            model.key(MenuKey::Return),
            MenuOutcome::Close(Some(MenuCommand::FillLogin(1)))
        );
    }

    #[test]
    fn the_height_adds_up_items_and_separators() {
        assert_eq!(
            menu().content_height(),
            11.0 * ITEM_HEIGHT + 3.0 * SEPARATOR_HEIGHT
        );
    }

    // nav-basics
    #[test]
    fn forward_is_off_without_a_page_to_go_forward_to() {
        let menu = |enabled| {
            MenuModel::new(vec![
                engine("Back", ContextMenuAction::GoBack, true),
                engine("Forward", ContextMenuAction::GoForward, enabled),
            ])
        };

        assert_eq!(with_forward(menu(true), false).rows(), menu(false).rows());
        assert_eq!(with_forward(menu(true), true).rows(), menu(true).rows());
        assert_eq!(with_forward(menu(false), true).rows(), menu(false).rows());
    }

    // media-extras
    #[test]
    fn a_page_with_media_gets_the_video_rows_first() {
        let menu = page_menu();
        assert_eq!(with_media_actions(menu, None).rows(), page_menu().rows());

        let model = with_media_actions(page_menu(), Some(true));
        let media = &model.rows()[..6];
        assert_eq!(
            media
                .iter()
                .map(|row| match row {
                    MenuRow::Item { label, .. } => label.clone(),
                    MenuRow::Separator => "—".to_owned(),
                })
                .collect::<Vec<_>>(),
            vec![
                "Pause video",
                "Mute video",
                "Loop video",
                "Show video controls",
                "Save video frame",
                "—",
            ]
        );
        assert!(matches!(
            &media[0],
            MenuRow::Item {
                command: MenuCommand::Video(VideoAction::PlayPause),
                enabled: true,
                ..
            }
        ));
        // Servo's own rows follow, unchanged.
        assert_eq!(&model.rows()[6..], page_menu().rows());

        let paused = with_media_actions(page_menu(), Some(false));
        assert_eq!(
            match &paused.rows()[0] {
                MenuRow::Item { label, .. } => label.as_str(),
                MenuRow::Separator => "",
            },
            "Play video"
        );
    }

    #[test]
    fn the_video_rows_run_from_the_mouse_and_the_keyboard() {
        let mut model = with_media_actions(page_menu(), Some(true));
        assert_eq!(
            model.click(4),
            MenuOutcome::Close(Some(MenuCommand::SaveVideoFrame))
        );

        let mut model = with_media_actions(page_menu(), Some(true));
        model.key(MenuKey::Down); // Pause video
        model.key(MenuKey::Down); // Mute video
        assert_eq!(
            model.key(MenuKey::Return),
            MenuOutcome::Close(Some(MenuCommand::Video(VideoAction::Mute)))
        );
    }

    // sh-pages
    /// Servo's list for a click on the page itself (no link, no image): editing items, then
    /// Back, Forward and Reload.
    fn servo_items_for_the_page() -> Vec<ContextMenuEntry> {
        servo_items_for_linked_image()[6..].to_vec()
    }

    fn page_menu() -> MenuModel {
        MenuModel::new(build_menu(&servo_items_for_the_page(), None, None, PAGE))
    }

    fn env() -> ContextEnv<'static> {
        ContextEnv {
            search_engine_name: "DuckDuckGo",
        }
    }

    fn target(page_url: &str) -> ContextTarget<'_> {
        ContextTarget {
            page_url,
            link_url: None,
            image_url: None,
            has_selection: false,
            selected_text: None,
            viewable_source: false,
        }
    }

    fn viewable() -> ContextTarget<'static> {
        ContextTarget {
            viewable_source: true,
            ..target(PAGE)
        }
    }

    fn view_source_row() -> MenuRow {
        MenuRow::Item {
            label: "View page source".to_owned(),
            enabled: true,
            command: MenuCommand::Registered {
                id: "view-source",
                payload: String::new(),
            },
        }
    }

    // sh-pages
    #[test]
    fn a_page_level_menu_gets_view_page_source_after_reload() {
        let plain = page_menu();
        assert_eq!(
            labels(plain.rows()),
            vec![
                "Cut",
                "Copy",
                "Paste",
                "Select all",
                "—",
                "Back",
                "Forward",
                "Reload"
            ],
            "build_menu itself adds nothing"
        );

        let model = with_registry(page_menu(), &viewable(), &env());

        assert_eq!(
            labels(model.rows()),
            vec![
                "Cut",
                "Copy",
                "Paste",
                "Select all",
                "—",
                "Back",
                "Forward",
                "Reload",
                "View page source",
            ]
        );
        assert_eq!(model.rows()[8], view_source_row());
        // Servo's own rows are as they were.
        assert_eq!(&model.rows()[..8], plain.rows());
        assert_eq!(model.content_height(), plain.content_height() + ITEM_HEIGHT);
    }

    // sh-pages
    #[test]
    fn view_page_source_stays_right_after_reload_when_a_row_follows_it() {
        let mut rows = page_menu().rows().to_vec();
        rows.push(MenuRow::Item {
            label: "Inspect".to_owned(),
            enabled: true,
            command: MenuCommand::Registered {
                id: "inspect",
                payload: String::new(),
            },
        });

        let model = with_registry(MenuModel::new(rows), &viewable(), &env());

        let shown = labels(model.rows());
        let tail = &shown[shown.len() - 3..];
        assert_eq!(tail, ["Reload", "View page source", "Inspect"]);
    }

    // sh-pages
    #[test]
    fn view_page_source_is_left_out_of_link_and_image_menus_and_of_pages_without_a_source() {
        let link = Some("https://a.test/next");
        let image = Some("https://a.test/i.png");
        let items = servo_items_for_linked_image();
        let menu_for =
            |link_url, image_url| MenuModel::new(build_menu(&items, link_url, image_url, PAGE));
        for (link_url, image_url) in [(link, None), (None, image), (link, image)] {
            let before = labels(menu_for(link_url, image_url).rows());
            let target = ContextTarget {
                link_url,
                image_url,
                viewable_source: true,
                ..target(PAGE)
            };
            let after = with_registry(menu_for(link_url, image_url), &target, &env());
            assert_eq!(labels(after.rows()), before, "{link_url:?} {image_url:?}");
        }

        // Not viewable: an error page, a source page, a page that is not a web page.
        let before = labels(page_menu().rows());
        let after = with_registry(page_menu(), &target(PAGE), &env());
        assert_eq!(labels(after.rows()), before);
    }

    // sh-pages
    #[test]
    fn view_page_source_runs_from_the_mouse_and_the_keyboard() {
        let mut model = with_registry(page_menu(), &viewable(), &env());
        assert_eq!(
            model.click(8),
            MenuOutcome::Close(Some(MenuCommand::Registered {
                id: "view-source",
                payload: String::new(),
            }))
        );

        let mut model = with_registry(page_menu(), &viewable(), &env());
        model.key(MenuKey::End);
        assert_eq!(model.highlighted(), Some(8));
        assert_eq!(
            model.key(MenuKey::Return),
            MenuOutcome::Close(Some(MenuCommand::Registered {
                id: "view-source",
                payload: String::new(),
            }))
        );

        // Hovering it highlights it like any enabled row.
        let mut model = with_registry(page_menu(), &viewable(), &env());
        model.hover(8);
        assert_eq!(model.highlighted(), Some(8));
    }

    // sh-pages
    #[test]
    fn view_page_source_goes_with_the_login_chooser() {
        // A password field's menu on a web page: "Fill login…" first, the rest as before.
        let model = with_login_chooser(
            with_registry(page_menu(), &viewable(), &env()),
            "Fill a login for a.test",
            &["alice".to_owned()],
        );

        let shown = labels(model.rows());
        assert_eq!(shown[0], "Fill login…");
        assert_eq!(shown.last().map(String::as_str), Some("View page source"));
    }

    // nav-basics
    fn fixture_entry(
        id: &'static str,
        place: Place,
        build: fn(&ContextTarget<'_>, &ContextEnv<'_>) -> Option<MenuRow>,
    ) -> ContextEntry {
        ContextEntry {
            id,
            place,
            build,
            run: |_, _| None,
        }
    }

    fn fixture_row(label: &str) -> MenuRow {
        MenuRow::Item {
            label: label.to_owned(),
            enabled: true,
            command: MenuCommand::Registered {
                id: "fixture",
                payload: String::new(),
            },
        }
    }

    fn always(label: &'static str) -> fn(&ContextTarget<'_>, &ContextEnv<'_>) -> Option<MenuRow> {
        // The label is baked in by a closure-like trick: one function per label.
        match label {
            "top" => |_, _| Some(fixture_row("top")),
            "middle" => |_, _| Some(fixture_row("middle")),
            "after-reload" => |_, _| Some(fixture_row("after-reload")),
            "bottom" => |_, _| Some(fixture_row("bottom")),
            _ => |_, _| None,
        }
    }

    #[test]
    fn the_registry_places_entries_and_keeps_their_order() {
        let entries = [
            fixture_entry("bottom", Place::Bottom, always("bottom")),
            fixture_entry("after-reload", Place::AfterReload, always("after-reload")),
            fixture_entry("middle", Place::AfterEditGroup, always("middle")),
            fixture_entry("top", Place::Top, always("top")),
        ];
        let rows = with_entries(page_menu().rows().to_vec(), &entries, &target(PAGE), &env());
        assert_eq!(
            labels(&rows),
            vec![
                "top",
                "Cut",
                "Copy",
                "Paste",
                "Select all",
                "middle",
                "—",
                "Back",
                "Forward",
                "Reload",
                "after-reload",
                "bottom",
            ]
        );

        // Two entries in one place keep REGISTRY order.
        let entries = [
            fixture_entry("first", Place::Top, always("top")),
            fixture_entry("second", Place::Top, always("middle")),
        ];
        let rows = with_entries(page_menu().rows().to_vec(), &entries, &target(PAGE), &env());
        assert_eq!(labels(&rows)[..2], ["top", "middle"]);
    }

    #[test]
    fn an_entry_whose_build_returns_none_is_left_out() {
        let entries = [fixture_entry("nothing", Place::Top, |_, _| None)];
        let rows = with_entries(page_menu().rows().to_vec(), &entries, &target(PAGE), &env());
        assert_eq!(rows, page_menu().rows());
    }

    #[test]
    fn a_second_lanes_entry_is_one_added_line() {
        // The registry is one table: this lane's two entries, in order.
        assert_eq!(
            REGISTRY.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            ["view-source", "search-selection"]
        );
    }

    // nav-basics
    fn selection_target(selected_text: Option<&str>) -> ContextTarget<'_> {
        ContextTarget {
            has_selection: true,
            selected_text,
            ..target(PAGE)
        }
    }

    #[test]
    fn the_selection_is_offered_to_the_search_after_select_all() {
        let model = with_registry(page_menu(), &selection_target(Some("rust lang")), &env());
        assert_eq!(
            labels(model.rows()),
            vec![
                "Cut",
                "Copy",
                "Paste",
                "Select all",
                "Search DuckDuckGo for “rust lang”",
                "—",
                "Back",
                "Forward",
                "Reload",
            ]
        );
        assert_eq!(
            model.rows()[4],
            MenuRow::Item {
                label: "Search DuckDuckGo for “rust lang”".to_owned(),
                enabled: true,
                command: MenuCommand::Registered {
                    id: "search-selection",
                    payload: "rust lang".to_owned(),
                },
            }
        );
    }

    #[test]
    fn a_long_selection_is_cut_in_the_label_but_kept_for_the_search() {
        let long = "x".repeat(3_000);
        let model = with_registry(page_menu(), &selection_target(Some(&long)), &env());
        let MenuRow::Item { label, command, .. } = &model.rows()[4] else {
            panic!("the search row");
        };
        assert!(label.contains('…'), "{label}");
        assert!(label.ends_with('”'), "{label}");
        assert!(
            label.chars().filter(|&c| c == 'x').count() <= SEARCH_SELECTION_LABEL_CHARS,
            "{}",
            label.len()
        );
        let MenuCommand::Registered { payload, .. } = command else {
            panic!("registered");
        };
        assert_eq!(
            payload.chars().count(),
            SEARCH_SELECTION_MAX_CHARS,
            "the payload is cut at 2,000 characters"
        );
    }

    #[test]
    fn no_search_row_without_selection_text_or_for_whitespace() {
        let without_text = with_registry(page_menu(), &selection_target(None), &env());
        assert_eq!(without_text.rows(), page_menu().rows());
        let whitespace = with_registry(page_menu(), &selection_target(Some(" \n ")), &env());
        assert_eq!(whitespace.rows(), page_menu().rows());
        // No selection at all (Servo's Copy disabled): no row, whatever text is held.
        let no_selection = ContextTarget {
            has_selection: false,
            ..selection_target(Some("old text"))
        };
        let model = with_registry(page_menu(), &no_selection, &env());
        assert_eq!(model.rows(), page_menu().rows());
    }

    #[test]
    fn a_password_fields_menu_gets_no_search_row() {
        let entries = vec![
            item("Cut", ContextMenuAction::Cut, false),
            item("Paste", ContextMenuAction::Paste, true),
        ];
        let base = MenuModel::new(build_menu(&entries, None, None, PAGE));
        let password = ContextTarget {
            has_selection: false,
            ..target(PAGE)
        };
        // The chooser replaces the rows, so the registry goes first.
        let model = with_login_chooser(
            with_registry(base, &password, &env()),
            "Fill a login for a.test",
            &["alice".to_owned()],
        );
        assert!(
            !labels(model.rows())
                .iter()
                .any(|label| label.starts_with("Search ")),
            "{:?}",
            labels(model.rows())
        );
    }

    #[test]
    fn running_the_search_returns_the_address_to_open() {
        crate::settings::tests::init_slint();
        let controller = RefCell::new(BrowserController::default());
        controller
            .borrow_mut()
            .set_search_url_builder(talaria_core::SearchUrlBuilder::new(|query| {
                url::Url::parse(&format!("https://search.test/?q={query}"))
                    .map_err(|error| error.to_string())
            }));
        let model = with_registry(page_menu(), &selection_target(Some("rust lang")), &env());
        let MenuRow::Item {
            command: MenuCommand::Registered { id, payload },
            ..
        } = &model.rows()[4]
        else {
            panic!("the search row");
        };
        let run = ContextRun {
            window: &MainWindow::new().expect("the testing backend"),
            controller: &controller,
        };
        assert_eq!(
            run_registered(id, payload, &run),
            Some("https://search.test/?q=rust%20lang".to_owned())
        );
        // An id the registry does not have runs nothing.
        assert_eq!(run_registered("unknown", "", &run), None);
    }
    // url-clean
    fn link_menu(link_url: Option<&str>) -> MenuModel {
        let rows = build_menu(&servo_items_for_linked_image(), link_url, None, PAGE);
        with_copy_clean_link(MenuModel::new(rows), link_url)
    }

    #[test]
    fn a_link_with_tracking_gets_copy_clean_link_after_copy_link_address() {
        let model = link_menu(Some("https://a.test/p?utm_source=x&id=7"));
        let shown = labels(model.rows());
        let copy = shown
            .iter()
            .position(|label| label == "Copy link address")
            .expect("the engine's row");
        assert_eq!(shown[copy + 1], "Copy clean link");
        assert_eq!(
            model.rows()[copy + 1],
            MenuRow::Item {
                label: "Copy clean link".to_owned(),
                enabled: true,
                command: MenuCommand::CopyCleanLink("https://a.test/p?id=7".to_owned()),
            }
        );
    }

    #[test]
    fn a_private_link_menu_never_offers_to_copy_a_tracking_url() {
        crate::private::start(true);
        let model = link_menu(Some("https://a.test/p?utm_source=x&id=7"));
        crate::private::start(false);
        assert!(model.rows().iter().any(|row| matches!(row, MenuRow::Item {
            command: MenuCommand::CopyCleanLink(url), ..
        } if url == "https://a.test/p?id=7")));
        assert!(!model.rows().iter().any(|row| matches!(
            row,
            MenuRow::Item {
                command: MenuCommand::Engine(ContextMenuAction::CopyLink),
                ..
            }
        )));
    }

    #[test]
    fn a_link_with_nothing_to_remove_gets_no_copy_clean_row() {
        let shown = labels(link_menu(Some("https://a.test/page")).rows());
        assert!(!shown.iter().any(|label| label == "Copy clean link"));
    }

    #[test]
    fn a_script_or_data_link_gets_no_copy_clean_row() {
        for link in [
            "javascript:void(0)?utm_source=x",
            "blob:https://a.test/1?utm_source=x",
            "data:text/html,hi?utm_source=x",
        ] {
            let shown = labels(link_menu(Some(link)).rows());
            assert!(
                !shown.iter().any(|label| label == "Copy clean link"),
                "{link}"
            );
        }
    }

    #[test]
    fn a_menu_without_a_link_gets_no_copy_clean_row() {
        let shown = labels(page_menu().rows());
        assert!(!shown.iter().any(|label| label == "Copy clean link"));
    }
}
