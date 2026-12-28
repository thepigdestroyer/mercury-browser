// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What the menus contain and who owns each key: the macOS menu bar and the browser menu are
//! both built from this table, and the tests check it against `shortcuts.rs`.

use std::borrow::Cow;

use slint::winit_030::winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::shortcuts::{Platform, ShortcutAction, shortcut_action};

/// Something a menu item does. Every item calls existing action code; an item whose action
/// does not exist yet is disabled (see `is_available`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuCommand {
    /// The same action as the keyboard shortcut, run by `shortcuts::run_shortcut`.
    Shortcut(ShortcutAction),
    About,
    Edit(EditCommand),
    OpenDocument(Document),
    /// Handled entirely by AppKit (standard selectors, macOS only).
    System(SystemAction),
    /// import-ui: File ▸ "Import…", the import window.
    ImportBrowserData,
    // Seams other lanes fill in (`seams.rs`); disabled until they do.
    /// An entry of the bookmarks bar's first level, by its stable id.
    OpenBookmark(super::seams::BookmarkId),
    // tabs-plus
    /// Pinning and "close other tabs" for the active tab (`tab_strip.rs`).
    TabStrip(crate::tab_strip::TabStripCommand),
    // sh-pages
    /// View ▸ "Block Images on This Site" (`block`) and "Show Images on This Site": images per
    /// site for the active tab's page (`site_images.rs`). One of the two is enabled at a time,
    /// like Pin Tab and Unpin Tab; neither is, on a page that is not a web page.
    SiteImages {
        block: bool,
    },
    // macos-1: Share and Look Up (`platform/`).
    Platform(crate::platform::PlatformCommand),
    // devtools
    /// Develop ▸ "Enable Remote Debugging" (`enable`) or "Disable Remote Debugging": the
    /// developer setting, which the engine reads at its next start.
    RemoteDebugging {
        enable: bool,
    },
    /// Develop ▸ "Clear Console": empties the active tab's console lines.
    ClearConsole,
    /// The browser menu's "Toggle Remote Debugging" (the macOS menu bar has the pair instead).
    ToggleRemoteDebugging,
    /// Opens Mercury Tools (`FeaturesWindow`) at the requested section index.
    OpenTools(i32),
    /// Toggles Reader Mode for the active tab.
    ToggleReaderMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    // omnibox-plus: opens the pasted address, or searches its text.
    PasteAndGo,
    SelectAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SystemAction {
    Hide,
    HideOthers,
    ShowAll,
    Minimize,
    Zoom,
    ToggleFullScreen,
    // nav-basics
    /// Edit ▸ "Emoji & Symbols" (Ctrl+Cmd+Space).
    EmojiAndSymbols,
    /// Edit ▸ "Start Dictation…".
    StartDictation,
}

/// Pages opened in a new tab from the Help menu and the About window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Document {
    Help,
    Licence,
    ThirdPartyNotices,
    /// The source of the MPL-2.0 parts as of this version: the repository at the tag `v<version>`
    /// (MPL-2.0 §3.2 asks for the source of the version that was distributed). The same address as
    /// the "Source code" section of the credits page, `source_code_url`.
    SourceCode,
}

/// The Mercury repository (the same as `REPOSITORY` in `mercury-credits`, checked by a test).
pub(crate) const REPOSITORY_URL: &str = "https://github.com/thepigdestroyer/mercury-browser";

/// The repository at the tag of `version`, where `release.yml` tags every release as `v<version>`:
/// the source of what the user has installed, not of the default branch, which moves on. A build
/// between releases, whose tag does not exist yet, opens GitHub's "not found" page until the
/// release is tagged; only released builds are distributed.
pub(crate) fn source_code_url(version: &str) -> String {
    format!("{REPOSITORY_URL}/tree/v{version}")
}

impl Document {
    /// The address the page opens at. Only the third-party notices depend on the installation:
    /// they open the page packaged with the program as a `file://` address, and the notices file
    /// on GitHub when there is none (see `about::third_party_notices_url`).
    pub(crate) fn url(self) -> Cow<'static, str> {
        match self {
            Self::Help => Cow::Borrowed("https://thepigdestroyer.github.io/mercury-browser/"),
            Self::Licence => Cow::Borrowed(
                "https://github.com/thepigdestroyer/mercury-browser/blob/master/LICENSE",
            ),
            Self::ThirdPartyNotices => crate::about::third_party_notices_url(),
            Self::SourceCode => Cow::Owned(source_code_url(env!("CARGO_PKG_VERSION"))),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Modifiers {
    pub(crate) command: bool,
    pub(crate) shift: bool,
    pub(crate) option: bool,
    pub(crate) control: bool,
}

impl Modifiers {
    pub(crate) fn state(self) -> ModifiersState {
        let mut state = ModifiersState::empty();
        state.set(ModifiersState::SUPER, self.command);
        state.set(ModifiersState::SHIFT, self.shift);
        state.set(ModifiersState::ALT, self.option);
        state.set(ModifiersState::CONTROL, self.control);
        state
    }
}

const CMD: Modifiers = Modifiers {
    command: true,
    shift: false,
    option: false,
    control: false,
};
const SHIFT_CMD: Modifiers = Modifiers { shift: true, ..CMD };
const OPTION_CMD: Modifiers = Modifiers {
    option: true,
    ..CMD
};
const CONTROL_CMD: Modifiers = Modifiers {
    control: true,
    ..CMD
};

/// The key a menu item shows, as AppKit's key equivalent: a lowercase character, or one of
/// AppKit's function-key characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeyEquivalent {
    pub(crate) key: char,
    pub(crate) modifiers: Modifiers,
}

/// AppKit's character for the Delete (backspace) key.
pub(crate) const DELETE_KEY: char = '\u{8}';

impl KeyEquivalent {
    const fn new(key: char, modifiers: Modifiers) -> Self {
        Self { key, modifiers }
    }

    /// How macOS writes it in a menu, for the browser menu: "⇧⌘T".
    pub(crate) fn mac_label(self) -> String {
        let Modifiers {
            command,
            shift,
            option,
            control,
        } = self.modifiers;
        let mut label = String::new();
        for (held, symbol) in [(control, '⌃'), (option, '⌥'), (shift, '⇧'), (command, '⌘')]
        {
            if held {
                label.push(symbol);
            }
        }
        match self.key {
            DELETE_KEY => label.push('⌫'),
            key => label.extend(key.to_uppercase()),
        }
        label
    }

    /// Who handles this key when the browser window has keyboard focus.
    #[cfg(test)]
    pub(crate) fn owner(self) -> KeyOwner {
        let key = match self.key {
            DELETE_KEY => Key::Named(NamedKey::Backspace),
            key => Key::Character(key.to_string().into()),
        };
        if window_owns_key(&key, self.modifiers) {
            KeyOwner::Window
        } else {
            KeyOwner::Menu
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyOwner {
    /// The window's key path: `shortcuts.rs`, or the focused text field or page for the Edit
    /// keys. The native menu shows the key but declines it.
    Window,
    /// The native menu performs it; the window never sees the press.
    Menu,
}

/// Whether a key press belongs to the window's own key handling, and must therefore be declined
/// by the native menu bar while the browser window has keyboard focus. This is the single
/// decision behind "runs once": `shortcuts.rs` keys, and the editing keys that the address bar
/// (Slint's `TextInput`) and the page (Servo) handle themselves.
pub(crate) fn window_owns_key(key: &Key, modifiers: Modifiers) -> bool {
    shortcut_action(key, modifiers.state(), Platform::MacOs).is_some()
        || is_editing_key(key, modifiers)
}

/// The key of an AppKit key-down event, from its `charactersIgnoringModifiers`, in the form
/// `shortcuts.rs` matches (winit's logical key). AppKit writes function keys as characters in
/// a private-use range.
pub(crate) fn key_from_appkit_characters(characters: &str) -> Key {
    let named = match characters.chars().next() {
        Some('\u{f700}') => NamedKey::ArrowUp,
        Some('\u{f701}') => NamedKey::ArrowDown,
        Some('\u{f702}') => NamedKey::ArrowLeft,
        Some('\u{f703}') => NamedKey::ArrowRight,
        Some('\u{f708}') => NamedKey::F5,
        Some('\u{f72c}') => NamedKey::PageUp,
        Some('\u{f72d}') => NamedKey::PageDown,
        // Shift+Tab arrives as a back-tab character.
        Some('\t' | '\u{19}') => NamedKey::Tab,
        Some('\u{1b}') => NamedKey::Escape,
        Some('\u{7f}' | DELETE_KEY) => NamedKey::Backspace,
        _ => return Key::Character(characters.into()),
    };
    Key::Named(named)
}

/// The menu item whose key equivalent a key press matches: the table's items and the Window
/// menu's tab items (Cmd+1 to Cmd+8, as many as there are tabs).
pub(crate) fn item_for_key(
    key: &Key,
    modifiers: Modifiers,
    tab_count: usize,
) -> Option<MenuCommand> {
    let matches = |equivalent: KeyEquivalent| {
        equivalent.modifiers == modifiers
            && match (equivalent.key, key) {
                (DELETE_KEY, Key::Named(NamedKey::Backspace)) => true,
                (character, Key::Character(text)) => {
                    let text = text.to_lowercase();
                    // With Shift held AppKit reports the shifted character of these keys.
                    text == character.to_string()
                        || matches!((character, text.as_str()), ('[', "{") | (']', "}"))
                }
                _ => false,
            }
    };
    let from_table = menu_bar()
        .iter()
        .flat_map(|menu| menu.items.iter())
        .find_map(|item| match *item {
            MenuItem::Action {
                key: Some(key),
                command,
                ..
            } if matches(key) => Some(command),
            _ => None,
        });
    from_table.or_else(|| {
        (0..tab_count.min(8))
            .find(|index| tab_key(*index).is_some_and(matches))
            .map(|index| MenuCommand::Shortcut(ShortcutAction::SelectTab(index)))
    })
}

/// Which window has keyboard focus, as the menu bar sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyWindow {
    /// The browser window.
    Browser,
    /// Another of Mercury's Slint windows (About, settings).
    OtherMercury,
    /// A window AppKit made: an open or save panel, a sheet, an alert.
    Native,
    None,
}

/// A menu item a key matched, and whether it is enabled right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MatchedItem {
    pub(crate) command: MenuCommand,
    pub(crate) enabled: bool,
}

/// What the main menu does with a key equivalent AppKit offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyDecision {
    /// Not the menu's: AppKit sends the key-down to the key window.
    Decline,
    /// Taken and dropped: an auto-repeat of an action that does not repeat.
    Swallow,
    /// Let `NSMenu` find and perform the item as usual.
    Perform,
}

/// The single decision behind "runs once": who handles a key equivalent.
pub(crate) fn decide_key_equivalent(
    key: &Key,
    modifiers: Modifiers,
    key_window: KeyWindow,
    is_repeat: bool,
    item: Option<MatchedItem>,
) -> KeyDecision {
    if key_window == KeyWindow::Browser && window_owns_key(key, modifiers) {
        return KeyDecision::Decline;
    }
    let Some(item) = item else {
        // AppKit's own items (Services, Emoji & Symbols), or nothing: AppKit as usual.
        return KeyDecision::Perform;
    };
    if uses_responder_chain(item.command, key_window)
        && matches!(item.command, MenuCommand::Edit(_))
    {
        // Standard editing in a native panel; AppKit validates it and repeats it like any app.
        return KeyDecision::Perform;
    }
    if !item.enabled {
        return KeyDecision::Decline;
    }
    let repeats = matches!(item.command, MenuCommand::Shortcut(action) if action.repeats());
    if is_repeat && !repeats {
        KeyDecision::Swallow
    } else {
        KeyDecision::Perform
    }
}

/// AppKit's standard action for the Edit items and Close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StandardAction {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    PerformClose,
}

pub(crate) const fn standard_action(command: MenuCommand) -> Option<StandardAction> {
    match command {
        MenuCommand::Edit(EditCommand::Undo) => Some(StandardAction::Undo),
        MenuCommand::Edit(EditCommand::Redo) => Some(StandardAction::Redo),
        MenuCommand::Edit(EditCommand::Cut) => Some(StandardAction::Cut),
        MenuCommand::Edit(EditCommand::Copy) => Some(StandardAction::Copy),
        MenuCommand::Edit(EditCommand::Paste) => Some(StandardAction::Paste),
        MenuCommand::Edit(EditCommand::SelectAll) => Some(StandardAction::SelectAll),
        MenuCommand::Shortcut(ShortcutAction::CloseTab) => Some(StandardAction::PerformClose),
        _ => None,
    }
}

/// While a native panel or sheet has keyboard focus, the Edit items and Close are AppKit's
/// standard items: sent to the first responder and validated along the responder chain.
pub(crate) fn uses_responder_chain(command: MenuCommand, key_window: KeyWindow) -> bool {
    key_window == KeyWindow::Native && standard_action(command).is_some()
}

/// Cmd+Z, Shift+Cmd+Z, Cmd+X, Cmd+C, Cmd+V and Cmd+A.
fn is_editing_key(key: &Key, modifiers: Modifiers) -> bool {
    let Key::Character(character) = key else {
        return false;
    };
    if !modifiers.command || modifiers.option || modifiers.control {
        return false;
    }
    match character.to_lowercase().as_str() {
        "z" => true,
        "x" | "c" | "v" | "a" => !modifiers.shift,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuItem {
    Action {
        title: &'static str,
        key: Option<KeyEquivalent>,
        command: MenuCommand,
    },
    Separator,
    /// AppKit's Services submenu.
    Services,
    /// The open tabs, one item each (built when the Window menu opens).
    TabList,
    /// The first level of the bookmarks bar folder (built when the Bookmarks menu opens, from
    /// what the bookmarks lane provides through `seams::bookmarks_bar_items`).
    BookmarksBarFolder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Menu {
    pub(crate) title: &'static str,
    pub(crate) items: Vec<MenuItem>,
}

const fn action(title: &'static str, key: Option<KeyEquivalent>, command: MenuCommand) -> MenuItem {
    MenuItem::Action {
        title,
        key,
        command,
    }
}

const fn key(key: char, modifiers: Modifiers) -> Option<KeyEquivalent> {
    Some(KeyEquivalent::new(key, modifiers))
}

/// The macOS menu bar, top to bottom. The first menu is the application menu.
pub(crate) fn menu_bar() -> Vec<Menu> {
    use crate::platform::PlatformCommand;
    use crate::tab_strip::TabStripCommand;
    use MenuCommand::*;
    use MenuItem::{BookmarksBarFolder, Separator, Services, TabList};
    use ShortcutAction as A;

    vec![
        Menu {
            title: "Mercury Browser",
            items: vec![
                action("About Mercury Browser", None, About),
                Separator,
                action("Settings…", key(',', CMD), Shortcut(A::ShowSettings)),
                Separator,
                Services,
                Separator,
                action(
                    "Hide Mercury Browser",
                    key('h', CMD),
                    System(SystemAction::Hide),
                ),
                action(
                    "Hide Others",
                    key('h', OPTION_CMD),
                    System(SystemAction::HideOthers),
                ),
                action("Show All", None, System(SystemAction::ShowAll)),
                Separator,
                action("Quit Mercury Browser", key('q', CMD), Shortcut(A::Quit)),
            ],
        },
        Menu {
            title: "File",
            items: vec![
                action("New Tab", key('t', CMD), Shortcut(A::NewTab)),
                // private-windows: a second process with a temporary profile.
                action(
                    "New Private Window",
                    key('n', SHIFT_CMD),
                    Shortcut(A::NewPrivateWindow),
                ),
                // tabs-plus: the session lane's duplicate
                action("Duplicate Tab", None, Shortcut(A::DuplicateTab)),
                action(
                    "Open Location…",
                    key('l', CMD),
                    Shortcut(A::FocusAddressBar),
                ),
                // macos-1: the system share sheet.
                action("Share…", None, Platform(PlatformCommand::SharePage)),
                // nav-basics
                action("Open File…", key('o', CMD), Shortcut(A::OpenFile)),
                Separator,
                action("Close Tab", key('w', CMD), Shortcut(A::CloseTab)),
                // tabs-plus
                action(
                    "Close Other Tabs",
                    key('w', OPTION_CMD),
                    TabStrip(TabStripCommand::CloseOtherTabs),
                ),
                // Session lane.
                action(
                    "Reopen Closed Tab",
                    key('t', SHIFT_CMD),
                    Shortcut(A::ReopenClosedTab),
                ),
                Separator,
                // import-ui: other browsers' bookmarks and history.
                action("Import…", None, ImportBrowserData),
                // print: the Print window, and the whole page as a PNG.
                action("Print…", key('p', CMD), Shortcut(A::Print)),
                action(
                    "Save Full-Page Screenshot…",
                    None,
                    Shortcut(A::SaveFullPageScreenshot),
                ),
            ],
        },
        Menu {
            title: "Edit",
            items: vec![
                action("Undo", key('z', CMD), Edit(EditCommand::Undo)),
                action("Redo", key('z', SHIFT_CMD), Edit(EditCommand::Redo)),
                Separator,
                action("Cut", key('x', CMD), Edit(EditCommand::Cut)),
                action("Copy", key('c', CMD), Edit(EditCommand::Copy)),
                action("Paste", key('v', CMD), Edit(EditCommand::Paste)),
                // omnibox-plus: the address bar's Paste and Go (no context menu of its own).
                action("Paste and Go", None, Edit(EditCommand::PasteAndGo)),
                action("Select All", key('a', CMD), Edit(EditCommand::SelectAll)),
                Separator,
                // macos-1: the dictionary popover for the selection.
                action(
                    "Look Up Selection",
                    key('d', CONTROL_CMD),
                    Platform(PlatformCommand::LookUp),
                ),
                Separator,
                // find: the find bar (find in page runs as a script in the page).
                action("Find…", key('f', CMD), Shortcut(A::Find)),
                action("Find Next", key('g', CMD), Shortcut(A::FindNext)),
                action(
                    "Find Previous",
                    key('g', SHIFT_CMD),
                    Shortcut(A::FindPrevious),
                ),
                Separator,
                // nav-basics: AppKit's own picker and dictation, sent down the responder chain.
                // Its automatic pair is switched off (macos.rs), so they appear once.
                action(
                    "Emoji & Symbols",
                    key(' ', CONTROL_CMD),
                    System(SystemAction::EmojiAndSymbols),
                ),
                action(
                    "Start Dictation…",
                    None,
                    System(SystemAction::StartDictation),
                ),
            ],
        },
        Menu {
            title: "View",
            items: vec![
                action("Reload Page", key('r', CMD), Shortcut(A::Reload)),
                // nav-basics: the stop button's action; enabled only while the page loads
                action("Stop", key('.', CMD), Shortcut(A::Stop)),
                action(
                    "Reload Without Cache",
                    key('r', SHIFT_CMD),
                    Shortcut(A::ReloadBypassingCache),
                ),
                Separator,
                action("Actual Size", key('0', CMD), Shortcut(A::ZoomReset)),
                action("Zoom In", key('=', CMD), Shortcut(A::ZoomIn)),
                action("Zoom Out", key('-', CMD), Shortcut(A::ZoomOut)),
                Separator,
                // sh-pages: the page's source in a new tab, and images per site
                action("View Source", key('u', OPTION_CMD), Shortcut(A::ViewSource)),
                action(
                    "Block Images on This Site",
                    None,
                    SiteImages { block: true },
                ),
                action(
                    "Show Images on This Site",
                    None,
                    SiteImages { block: false },
                ),
                // site-data: what the browser knows about this page, and its site's data
                action("Page Info", key('i', CMD), Shortcut(A::PageInfo)),
                Separator,
                // layout-switch: the tab ring, the dock ("Show Dock" while it is shrunk, see
                // `dynamic_title`) and the corner dial
                action("Show Tab Ring", None, Shortcut(A::ShowTabRing)),
                action("Orbit", key('e', OPTION_CMD), Shortcut(A::ToggleOrbit)),
                action(
                    SHRINK_DOCK_TITLE,
                    key('b', CONTROL_CMD),
                    Shortcut(A::ToggleDock),
                ),
                action(
                    "Show Tab Dial",
                    key('e', SHIFT_CMD),
                    Shortcut(A::ToggleDial),
                ),
                Separator,
                // AppKit retitles it "Exit Full Screen" while the window is full screen.
                action(
                    "Enter Full Screen",
                    key('f', CONTROL_CMD),
                    System(SystemAction::ToggleFullScreen),
                ),
            ],
        },
        Menu {
            title: "History",
            items: vec![
                action("Back", key('[', CMD), Shortcut(A::Back)),
                action("Forward", key(']', CMD), Shortcut(A::Forward)),
                // nav-basics: the same popups as a long press on the buttons
                action("Back History", None, Shortcut(A::ShowBackList)),
                action("Forward History", None, Shortcut(A::ShowForwardList)),
                Separator,
                action("Home", key('h', SHIFT_CMD), Shortcut(A::Home)),
                Separator,
                // History lane: its window and its dialog, through its shortcuts.
                action("Show All History", key('y', CMD), Shortcut(A::ShowHistory)),
                action(
                    "Clear Browsing Data…",
                    key(DELETE_KEY, SHIFT_CMD),
                    Shortcut(A::ClearBrowsingData),
                ),
                Separator,
                // Session lane.
                action(
                    "Restore Previous Session",
                    None,
                    Shortcut(A::RestorePreviousSession),
                ),
            ],
        },
        Menu {
            title: "Bookmarks",
            items: vec![
                // Bookmarks lane: its actions, through its shortcuts; the bar's entries through
                // `seams.rs`.
                action(
                    "Bookmark This Page…",
                    key('d', CMD),
                    Shortcut(A::BookmarkPage),
                ),
                action(
                    "Show Bookmarks Bar",
                    key('b', SHIFT_CMD),
                    Shortcut(A::ToggleBookmarksBar),
                ),
                action(
                    "Bookmarks Manager",
                    key('b', OPTION_CMD),
                    Shortcut(A::ShowBookmarksManager),
                ),
                Separator,
                BookmarksBarFolder,
            ],
        },
        Menu {
            title: "Window",
            items: vec![
                action("Minimize", key('m', CMD), System(SystemAction::Minimize)),
                action("Zoom", None, System(SystemAction::Zoom)),
                Separator,
                action("Show Next Tab", key(']', SHIFT_CMD), Shortcut(A::NextTab)),
                action(
                    "Show Previous Tab",
                    key('[', SHIFT_CMD),
                    Shortcut(A::PreviousTab),
                ),
                // tabs-plus
                action("Search Tabs…", key('a', SHIFT_CMD), Shortcut(A::SearchTabs)),
                action("Move Tab Left", None, Shortcut(A::MoveTabLeft)),
                action("Move Tab Right", None, Shortcut(A::MoveTabRight)),
                action("Pin Tab", None, TabStrip(TabStripCommand::PinTab)),
                action("Unpin Tab", None, TabStrip(TabStripCommand::UnpinTab)),
                Separator,
                TabList,
            ],
        },
        // devtools: remote debugging (one row enabled at a time, like Pin/Unpin Tab) and the
        // page's JavaScript console.
        Menu {
            title: "Develop",
            items: vec![
                action(
                    "Enable Remote Debugging",
                    None,
                    RemoteDebugging { enable: true },
                ),
                action(
                    "Disable Remote Debugging",
                    None,
                    RemoteDebugging { enable: false },
                ),
                Separator,
                action(
                    "Show JavaScript Console",
                    key('j', OPTION_CMD),
                    Shortcut(A::ShowConsole),
                ),
                action("Clear Console", None, ClearConsole),
            ],
        },
        Menu {
            title: "Tools",
            items: vec![
                action(
                    "Workspaces & Containers…",
                    None,
                    OpenTools(crate::features_ui::section::WORKSPACES),
                ),
                action(
                    "Reading List & Reader…",
                    None,
                    OpenTools(crate::features_ui::section::READING_LIST),
                ),
                action("Toggle Reader Mode", None, ToggleReaderMode),
                Separator,
                action(
                    "Boosts, Notes & Watches…",
                    None,
                    OpenTools(crate::features_ui::section::BOOSTS_EXTRAS),
                ),
                action(
                    "Autofill Profiles…",
                    None,
                    OpenTools(crate::features_ui::section::AUTOFILL),
                ),
                Separator,
                action(
                    "Backup, Profiles & Web Apps…",
                    None,
                    OpenTools(crate::features_ui::section::BACKUP_PROFILES),
                ),
                action(
                    "Passkeys, Extensions & Spotlight…",
                    None,
                    OpenTools(crate::features_ui::section::PASSKEYS_EXTENSIONS),
                ),
                action(
                    "Security & Services…",
                    None,
                    OpenTools(crate::features_ui::section::SECURITY_SERVICES),
                ),
            ],
        },
        Menu {
            title: "Help",
            items: vec![action(
                "Mercury Browser Help",
                None,
                OpenDocument(Document::Help),
            )],
        },
    ]
}

/// The key shown next to a tab in the Window menu: Cmd+1 to Cmd+8 select the first eight tabs.
pub(crate) fn tab_key(index: usize) -> Option<KeyEquivalent> {
    let digit = char::from_digit(u32::try_from(index + 1).ok()?, 10)?;
    (index < 8).then(|| KeyEquivalent::new(digit, CMD))
}

/// Whether the action behind a command exists in this build.
pub(crate) const fn is_available(command: MenuCommand) -> bool {
    use MenuCommand::*;
    match command {
        Shortcut(_) | About | Edit(_) | OpenDocument(_) | System(_) | ImportBrowserData => true,
        OpenBookmark(_) => super::seams::BOOKMARKS_AVAILABLE,
        // tabs-plus
        TabStrip(_) => true,
        // sh-pages
        SiteImages { .. } => true,
        // macos-1
        Platform(_) => true,
        // devtools
        RemoteDebugging { .. } | ClearConsole | ToggleRemoteDebugging => true,
        OpenTools(_) | ToggleReaderMode => true,
    }
}

/// Where an Edit menu click goes, decided the way the keys go today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditTarget {
    /// The address bar's `TextInput`: Slint's own undo, redo, cut, copy, paste, select all.
    AddressBar,
    /// The page: Servo's clipboard editing (no engine API for undo, redo or select all).
    Page,
    /// Nothing that a menu click can reach (another window, the new-tab search field, nothing).
    None,
}

pub(crate) const fn edit_target(
    browser_window_focused: bool,
    address_bar_focused: bool,
    web_view_focused: bool,
) -> EditTarget {
    if !browser_window_focused {
        EditTarget::None
    } else if address_bar_focused {
        EditTarget::AddressBar
    } else if web_view_focused {
        EditTarget::Page
    } else {
        EditTarget::None
    }
}

/// What the menus show about the browser, copied from the controller whenever the UI syncs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MenuSnapshot {
    pub(crate) can_go_back: bool,
    pub(crate) can_go_forward: bool,
    /// nav-basics: the active tab is loading, so Stop is enabled.
    pub(crate) loading: bool,
    pub(crate) tab_titles: Vec<String>,
    pub(crate) active_tab_index: usize,
    /// The bookmarks bar's first level, in order: each entry's stable id and title (bookmarks
    /// lane).
    pub(crate) bookmarks_bar: Vec<(super::seams::BookmarkId, String)>,
    // tabs-plus
    pub(crate) active_tab_pinned: bool,
    /// Another unpinned tab exists, which "Close Other Tabs" would close.
    pub(crate) can_close_other_tabs: bool,
    // session
    /// A closed tab can be reopened.
    pub(crate) can_reopen_closed_tab: bool,
    /// The last run's session was kept and not yet restored.
    pub(crate) can_restore_previous_session: bool,
    // sh-pages
    /// The active tab shows a page whose source can be viewed (`view_source::can_view_source`).
    pub(crate) can_view_source: bool,
    /// The active tab shows a web page, whose images can be turned off or on
    /// (`site_images::can_set_site_images`).
    pub(crate) can_set_site_images: bool,
    /// Images are off for the active tab's site (`site_images::active_site_blocks_images`).
    pub(crate) active_site_blocks_images: bool,
    /// The active tab shows a page the share sheet may be given.
    pub(crate) can_share_page: bool,
    /// The developer setting is on (it applies at the engine's next start).
    pub(crate) remote_debugging: bool,
    // layout-switch (`layout_switch::menu_state`)
    /// The hub button is on screen: View ▸ "Show Tab Ring" has a ring to open.
    pub(crate) ring_available: bool,
    /// Orbit is on in this window: View ▸ "Orbit" (⌥⌘E) can open it.
    pub(crate) orbit_enabled: bool,
    /// The dock is on screen: View ▸ "Shrink Dock" has a band to change.
    pub(crate) dock_available: bool,
    /// The dock is shrunk: the item reads "Show Dock".
    pub(crate) dock_shrunk: bool,
    /// The corner dial is on in this window: View ▸ "Show Tab Dial" has a dial to open.
    pub(crate) dial_enabled: bool,
}

impl MenuSnapshot {
    /// This snapshot with what the window's layout offers (`layout_switch::menu_state`).
    pub(crate) fn with_layout(self, layout: crate::layout_switch::LayoutMenuState) -> Self {
        Self {
            ring_available: layout.ring_available,
            orbit_enabled: layout.orbit_enabled,
            dock_available: layout.dock_available,
            dock_shrunk: layout.dock_shrunk,
            dial_enabled: layout.dial_enabled,
            ..self
        }
    }
}

/// View ▸ the dock item's title while the dock is open, and while it is shrunk.
pub(crate) const SHRINK_DOCK_TITLE: &str = "Shrink Dock";
pub(crate) const SHOW_DOCK_TITLE: &str = "Show Dock";

/// The title a command's item has right now, for the items whose title follows the browser's
/// state (the table holds the title they start with); `None` for the others.
pub(crate) fn dynamic_title(command: MenuCommand, snapshot: &MenuSnapshot) -> Option<&'static str> {
    match command {
        MenuCommand::Shortcut(ShortcutAction::ToggleDock) => Some(if snapshot.dock_shrunk {
            SHOW_DOCK_TITLE
        } else {
            SHRINK_DOCK_TITLE
        }),
        _ => None,
    }
}

pub(crate) fn is_enabled(command: MenuCommand, snapshot: &MenuSnapshot, edit: EditTarget) -> bool {
    use MenuCommand::*;
    if !is_available(command) {
        return false;
    }
    match command {
        Shortcut(ShortcutAction::Back) => snapshot.can_go_back,
        Shortcut(ShortcutAction::Forward) => snapshot.can_go_forward,
        // nav-basics
        Shortcut(ShortcutAction::Stop) => snapshot.loading,
        Shortcut(ShortcutAction::ShowBackList) => snapshot.can_go_back,
        Shortcut(ShortcutAction::ShowForwardList) => snapshot.can_go_forward,
        Shortcut(ShortcutAction::NextTab | ShortcutAction::PreviousTab) => {
            snapshot.tab_titles.len() > 1
        }
        // tabs-plus
        TabStrip(crate::tab_strip::TabStripCommand::PinTab) => !snapshot.active_tab_pinned,
        TabStrip(crate::tab_strip::TabStripCommand::UnpinTab) => snapshot.active_tab_pinned,
        TabStrip(crate::tab_strip::TabStripCommand::CloseOtherTabs) => {
            snapshot.can_close_other_tabs
        }
        // session
        Shortcut(ShortcutAction::ReopenClosedTab) => snapshot.can_reopen_closed_tab,
        Shortcut(ShortcutAction::RestorePreviousSession) => snapshot.can_restore_previous_session,
        // sh-pages: the source of a web page; images on or off for its site, one row at a time
        Shortcut(ShortcutAction::ViewSource) => snapshot.can_view_source,
        // layout-switch: disabled, not hidden, while the window has nothing for them to act on
        Shortcut(ShortcutAction::ShowTabRing) => snapshot.ring_available,
        Shortcut(ShortcutAction::ToggleOrbit) => snapshot.orbit_enabled,
        Shortcut(ShortcutAction::ToggleDock) => snapshot.dock_available,
        Shortcut(ShortcutAction::ToggleDial) => snapshot.dial_enabled,
        SiteImages { block: true } => {
            snapshot.can_set_site_images && !snapshot.active_site_blocks_images
        }
        SiteImages { block: false } => {
            snapshot.can_set_site_images && snapshot.active_site_blocks_images
        }
        // macos-1: the page (or a PDF) has the selection; the address bar has its own Look Up.
        Platform(crate::platform::PlatformCommand::SharePage) => snapshot.can_share_page,
        Platform(crate::platform::PlatformCommand::LookUp) => edit == EditTarget::Page,
        // devtools: one of the pair, by the setting (which applies at the next start)
        RemoteDebugging { enable: true } => !crate::private::is_on() && !snapshot.remote_debugging,
        RemoteDebugging { enable: false } => snapshot.remote_debugging,
        Edit(command) => match edit {
            EditTarget::AddressBar => true,
            EditTarget::Page => {
                matches!(
                    command,
                    EditCommand::Cut | EditCommand::Copy | EditCommand::Paste
                )
            }
            EditTarget::None => false,
        },
        _ => true,
    }
}

/// The browser menu's commands, matching `BrowserMenuCommand` in `browser-menu.slint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowserMenuItem {
    NewTab,
    NewPrivateWindow,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Find,
    Settings,
    About,
    Help,
    Quit,
    // tabs-plus
    SearchTabs,
    DuplicateTab,
    TogglePinTab,
    CloseOtherTabs,
    // devtools: the Develop rows, reachable on every platform (the macOS menu bar has its own)
    RemoteDebugging,
    ShowConsole,
    ClearConsole,
}

impl BrowserMenuItem {
    pub(crate) const fn command(self) -> MenuCommand {
        match self {
            Self::NewTab => MenuCommand::Shortcut(ShortcutAction::NewTab),
            Self::NewPrivateWindow => MenuCommand::Shortcut(ShortcutAction::NewPrivateWindow),
            Self::ZoomIn => MenuCommand::Shortcut(ShortcutAction::ZoomIn),
            Self::ZoomOut => MenuCommand::Shortcut(ShortcutAction::ZoomOut),
            Self::ZoomReset => MenuCommand::Shortcut(ShortcutAction::ZoomReset),
            Self::Find => MenuCommand::Shortcut(ShortcutAction::Find),
            Self::Settings => MenuCommand::Shortcut(ShortcutAction::ShowSettings),
            Self::About => MenuCommand::About,
            Self::Help => MenuCommand::OpenDocument(Document::Help),
            Self::Quit => MenuCommand::Shortcut(ShortcutAction::Quit),
            // tabs-plus
            Self::SearchTabs => MenuCommand::Shortcut(ShortcutAction::SearchTabs),
            Self::DuplicateTab => MenuCommand::Shortcut(ShortcutAction::DuplicateTab),
            Self::TogglePinTab => {
                MenuCommand::TabStrip(crate::tab_strip::TabStripCommand::TogglePinTab)
            }
            Self::CloseOtherTabs => {
                MenuCommand::TabStrip(crate::tab_strip::TabStripCommand::CloseOtherTabs)
            }
            // devtools
            Self::RemoteDebugging => MenuCommand::ToggleRemoteDebugging,
            Self::ShowConsole => MenuCommand::Shortcut(ShortcutAction::ShowConsole),
            Self::ClearConsole => MenuCommand::ClearConsole,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BrowserMenuRow {
    pub(crate) title: &'static str,
    pub(crate) shortcut: String,
    pub(crate) enabled: bool,
    pub(crate) item: BrowserMenuItem,
    pub(crate) separator_before: bool,
}

/// The browser menu's rows above and below its zoom row.
pub(crate) fn browser_menu(platform: Platform) -> (Vec<BrowserMenuRow>, Vec<BrowserMenuRow>) {
    let row = |title, item: BrowserMenuItem, separator_before| BrowserMenuRow {
        title,
        shortcut: shortcut_label(item.command(), platform),
        enabled: is_available(item.command()),
        item,
        separator_before,
    };
    (
        vec![
            row("New Tab", BrowserMenuItem::NewTab, false),
            // private-windows: ⇧⌘N is also in the File menu.
            row(
                "New Private Window",
                BrowserMenuItem::NewPrivateWindow,
                false,
            ),
            // tabs-plus: the active tab's commands, so they have a keyboard path everywhere
            row("Search Tabs…", BrowserMenuItem::SearchTabs, false),
            row("Duplicate Tab", BrowserMenuItem::DuplicateTab, false),
            // Retitled "Unpin Tab" while the active tab is pinned (`tab_strip::sync`).
            row("Pin Tab", BrowserMenuItem::TogglePinTab, false),
            row("Close Other Tabs", BrowserMenuItem::CloseOtherTabs, false),
            // devtools: the Develop rows on every platform, not only where the menu bar is.
            row(
                "Toggle Remote Debugging",
                BrowserMenuItem::RemoteDebugging,
                true,
            ),
            row("JavaScript Console", BrowserMenuItem::ShowConsole, false),
            row("Clear Console", BrowserMenuItem::ClearConsole, false),
        ],
        vec![
            row("Find…", BrowserMenuItem::Find, false),
            row("Settings…", BrowserMenuItem::Settings, true),
            row("About Mercury Browser", BrowserMenuItem::About, false),
            row("Mercury Browser Help", BrowserMenuItem::Help, false),
            row("Quit Mercury Browser", BrowserMenuItem::Quit, true),
        ],
    )
}

/// The key for a command as the browser menu shows it: only keys that actually run the
/// command on this platform. On macOS that is the menu bar's key equivalent while the action
/// exists; elsewhere it is a `shortcuts.rs` key with Ctrl, written "Ctrl+T".
pub(crate) fn shortcut_label(command: MenuCommand, platform: Platform) -> String {
    if !is_available(command) {
        return String::new();
    }
    let Some(key) = menu_bar()
        .iter()
        .flat_map(|menu| menu.items.iter())
        .find_map(|item| match *item {
            MenuItem::Action {
                command: item_command,
                key,
                ..
            } if item_command == command => key,
            _ => None,
        })
    else {
        return String::new();
    };

    match platform {
        Platform::MacOs => key.mac_label(),
        Platform::Other => {
            let MenuCommand::Shortcut(action) = command else {
                return String::new();
            };
            // The console's key is Chrome's on each platform, and it differs by more than
            // Cmd→Ctrl: ⌥⌘J here, Ctrl+Shift+J elsewhere (`shortcuts.rs`).
            if action == ShortcutAction::ShowConsole {
                return "Ctrl+Shift+J".to_owned();
            }
            let character = key.key.to_string();
            let modifiers = Modifiers {
                command: false,
                control: true,
                ..key.modifiers
            };
            if shortcut_action(
                &Key::Character(character.as_str().into()),
                modifiers.state(),
                platform,
            ) != Some(action)
            {
                return String::new();
            }
            let mut label = String::from("Ctrl+");
            if modifiers.option {
                label.push_str("Alt+");
            }
            if modifiers.shift {
                label.push_str("Shift+");
            }
            label.extend(key.key.to_uppercase());
            label
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions() -> Vec<(&'static str, Option<KeyEquivalent>, MenuCommand)> {
        menu_bar()
            .into_iter()
            .flat_map(|menu| menu.items)
            .filter_map(|item| match item {
                MenuItem::Action {
                    title,
                    key,
                    command,
                } => Some((title, key, command)),
                _ => None,
            })
            .collect()
    }

    fn winit_key(key: KeyEquivalent) -> Key {
        match key.key {
            DELETE_KEY => Key::Named(NamedKey::Backspace),
            character => Key::Character(character.to_string().into()),
        }
    }

    /// The table test: every item that shows a key runs the action that key runs.
    #[test]
    fn every_shortcut_item_shows_the_key_that_runs_its_action() {
        for (title, key, command) in actions() {
            let Some(key) = key else { continue };
            let from_keyboard =
                shortcut_action(&winit_key(key), key.modifiers.state(), Platform::MacOs);
            match command {
                MenuCommand::Shortcut(action) => {
                    assert_eq!(from_keyboard, Some(action), "{title}");
                    assert_eq!(key.owner(), KeyOwner::Window, "{title}");
                }
                MenuCommand::Edit(_) => {
                    // The address bar and the page handle these keys themselves.
                    assert_eq!(from_keyboard, None, "{title}");
                    assert_eq!(key.owner(), KeyOwner::Window, "{title}");
                }
                _ => {
                    // Nothing on the window's key path handles the key: the menu does.
                    assert_eq!(from_keyboard, None, "{title}");
                    assert_eq!(key.owner(), KeyOwner::Menu, "{title}");
                }
            }
        }
    }

    /// Runs once: a key is either declined by the menu and run by the window, or run by the
    /// menu and unknown to the window, never both.
    #[test]
    fn each_key_has_exactly_one_owner() {
        for (title, key, _) in actions() {
            let Some(key) = key else { continue };
            let window_runs_it = window_owns_key(&winit_key(key), key.modifiers);
            let menu_runs_it = key.owner() == KeyOwner::Menu;
            assert!(window_runs_it != menu_runs_it, "{title}");
        }
        for index in 0..8 {
            let key = tab_key(index).expect("the first eight tabs have keys");
            assert_eq!(
                shortcut_action(&winit_key(key), key.modifiers.state(), Platform::MacOs),
                Some(ShortcutAction::SelectTab(index))
            );
            assert_eq!(key.owner(), KeyOwner::Window);
        }
        assert_eq!(tab_key(8), None);
    }

    #[test]
    fn no_two_items_share_a_key() {
        let keys = actions()
            .into_iter()
            .filter_map(|(_, key, _)| key)
            .collect::<Vec<_>>();
        for (index, key) in keys.iter().enumerate() {
            assert!(!keys[index + 1..].contains(key), "{key:?}");
        }
    }

    #[test]
    fn the_editing_keys_belong_to_the_window() {
        let key = |text: &str| Key::Character(text.into());
        assert!(window_owns_key(&key("c"), CMD));
        assert!(window_owns_key(&key("x"), CMD));
        assert!(window_owns_key(&key("v"), CMD));
        assert!(window_owns_key(&key("a"), CMD));
        assert!(window_owns_key(&key("z"), CMD));
        assert!(window_owns_key(&key("Z"), SHIFT_CMD));
        assert!(!window_owns_key(&key("c"), CONTROL_CMD));
        assert!(!window_owns_key(&key("v"), SHIFT_CMD));
        assert!(!window_owns_key(&key("c"), Modifiers::default()));
    }

    #[test]
    fn keys_only_the_menu_handles() {
        let menu_keys = actions()
            .into_iter()
            .filter_map(|(title, key, _)| {
                key.filter(|key| key.owner() == KeyOwner::Menu)
                    .map(|key| (title, key.mac_label()))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            menu_keys,
            vec![
                ("Hide Mercury Browser", "⌘H".to_owned()),
                ("Hide Others", "⌥⌘H".to_owned()),
                ("Close Other Tabs", "⌥⌘W".to_owned()),
                ("Look Up Selection", "⌃⌘D".to_owned()),
                // nav-basics: our own Emoji & Symbols item, AppKit's being switched off
                ("Emoji & Symbols", "⌃⌘ ".to_owned()),
                ("Enter Full Screen", "⌃⌘F".to_owned()),
                ("Minimize", "⌘M".to_owned()),
            ]
        );
    }

    // find
    #[test]
    fn the_edit_menu_finds_in_the_page_with_the_browsers_own_keys() {
        let edit = menu_bar()
            .into_iter()
            .find(|menu| menu.title == "Edit")
            .expect("an Edit menu");
        let find_items = edit
            .items
            .iter()
            .filter_map(|item| match *item {
                MenuItem::Action {
                    title,
                    key,
                    command,
                    ..
                } if title.starts_with("Find") => {
                    Some((title, key.map(|key| key.mac_label()), command))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            find_items,
            vec![
                (
                    "Find…",
                    Some("⌘F".to_owned()),
                    MenuCommand::Shortcut(ShortcutAction::Find)
                ),
                (
                    "Find Next",
                    Some("⌘G".to_owned()),
                    MenuCommand::Shortcut(ShortcutAction::FindNext)
                ),
                (
                    "Find Previous",
                    Some("⇧⌘G".to_owned()),
                    MenuCommand::Shortcut(ShortcutAction::FindPrevious)
                ),
            ]
        );
        let snapshot = MenuSnapshot::default();
        for (_, _, command) in find_items {
            assert!(
                is_enabled(command, &snapshot, EditTarget::None),
                "{command:?}"
            );
        }
    }

    #[test]
    fn every_menu_has_the_expected_title_and_the_app_menu_comes_first() {
        let titles = menu_bar().iter().map(|menu| menu.title).collect::<Vec<_>>();
        assert_eq!(
            titles,
            [
                "Mercury Browser",
                "File",
                "Edit",
                "View",
                "History",
                "Bookmarks",
                "Window",
                "Develop",
                "Tools",
                "Help"
            ]
        );
    }

    #[test]
    fn the_session_items_run_the_session_shortcuts_and_follow_what_they_can_do() {
        let items = menu_bar()
            .into_iter()
            .flat_map(|menu| menu.items)
            .filter_map(|item| match item {
                MenuItem::Action { title, command, .. } => Some((title, command)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let reopen = MenuCommand::Shortcut(ShortcutAction::ReopenClosedTab);
        let restore = MenuCommand::Shortcut(ShortcutAction::RestorePreviousSession);
        assert!(items.contains(&("Reopen Closed Tab", reopen)));
        assert!(items.contains(&("Restore Previous Session", restore)));

        let nothing = MenuSnapshot::default();
        assert!(!is_enabled(reopen, &nothing, EditTarget::None));
        assert!(!is_enabled(restore, &nothing, EditTarget::None));
        let something = MenuSnapshot {
            can_reopen_closed_tab: true,
            can_restore_previous_session: true,
            ..MenuSnapshot::default()
        };
        assert!(is_enabled(reopen, &something, EditTarget::None));
        assert!(is_enabled(restore, &something, EditTarget::None));
    }

    // macos-1
    #[test]
    fn share_is_enabled_only_for_a_sharable_page() {
        use crate::platform::PlatformCommand::SharePage;
        let share = MenuCommand::Platform(SharePage);
        let file = menu_bar()
            .into_iter()
            .find(|menu| menu.title == "File")
            .expect("a File menu");
        assert!(file.items.iter().any(|item| matches!(
            item,
            MenuItem::Action { title: "Share…", key: None, command } if *command == share
        )));
        assert!(!is_enabled(
            share,
            &MenuSnapshot::default(),
            EditTarget::None
        ));
        let sharable = MenuSnapshot {
            can_share_page: true,
            ..MenuSnapshot::default()
        };
        assert!(is_enabled(share, &sharable, EditTarget::None));
    }

    #[test]
    fn look_up_is_enabled_only_while_the_page_has_focus() {
        use crate::platform::PlatformCommand::LookUp;
        let look_up = MenuCommand::Platform(LookUp);
        let edit = menu_bar()
            .into_iter()
            .find(|menu| menu.title == "Edit")
            .expect("an Edit menu");
        let item = edit.items.iter().find_map(|item| match *item {
            MenuItem::Action {
                title,
                key,
                command,
            } if command == look_up => Some((title, key)),
            _ => None,
        });
        let (title, key) = item.expect("a Look Up item in the Edit menu");
        assert_eq!(title, "Look Up Selection");
        assert_eq!(key.map(|key| key.mac_label()).as_deref(), Some("⌃⌘D"));
        let snapshot = MenuSnapshot::default();
        assert!(is_enabled(look_up, &snapshot, EditTarget::Page));
        assert!(!is_enabled(look_up, &snapshot, EditTarget::AddressBar));
        assert!(!is_enabled(look_up, &snapshot, EditTarget::None));
    }

    #[test]
    fn the_file_menu_opens_the_import_window() {
        let file = menu_bar()
            .into_iter()
            .find(|menu| menu.title == "File")
            .expect("a File menu");
        let import = file.items.into_iter().find_map(|item| match item {
            MenuItem::Action {
                title: "Import…",
                key,
                command,
            } => Some((key, command)),
            _ => None,
        });
        assert_eq!(import, Some((None, MenuCommand::ImportBrowserData)));
        assert!(is_enabled(
            MenuCommand::ImportBrowserData,
            &MenuSnapshot::default(),
            EditTarget::None
        ));
    }

    #[test]
    fn every_menu_item_has_an_action() {
        // nav-basics: Stop was the last item without one; it stops the page now.
        let snapshot = MenuSnapshot::default();
        for (title, _, command) in actions() {
            assert!(is_available(command), "{title}");
        }
        assert!(is_enabled(
            MenuCommand::Shortcut(ShortcutAction::NewTab),
            &snapshot,
            EditTarget::None
        ));
    }

    #[test]
    fn the_bookmarks_bar_entries_are_enabled() {
        assert!(is_enabled(
            MenuCommand::OpenBookmark(crate::menus::seams::BookmarkId(7)),
            &MenuSnapshot::default(),
            EditTarget::None
        ));
    }

    #[test]
    fn history_and_tab_items_follow_the_browser_state() {
        let mut snapshot = MenuSnapshot {
            tab_titles: vec!["A".to_owned()],
            ..MenuSnapshot::default()
        };
        let enabled = |snapshot: &MenuSnapshot, action| {
            is_enabled(MenuCommand::Shortcut(action), snapshot, EditTarget::None)
        };
        assert!(!enabled(&snapshot, ShortcutAction::Back));
        assert!(!enabled(&snapshot, ShortcutAction::Forward));
        assert!(!enabled(&snapshot, ShortcutAction::NextTab));

        snapshot.can_go_back = true;
        snapshot.can_go_forward = true;
        snapshot.tab_titles.push("B".to_owned());
        assert!(enabled(&snapshot, ShortcutAction::Back));
        assert!(enabled(&snapshot, ShortcutAction::Forward));
        assert!(enabled(&snapshot, ShortcutAction::NextTab));
        assert!(enabled(&snapshot, ShortcutAction::PreviousTab));
    }

    #[test]
    fn edit_items_are_enabled_where_a_click_can_reach() {
        let snapshot = MenuSnapshot::default();
        let all = [
            EditCommand::Undo,
            EditCommand::Redo,
            EditCommand::Cut,
            EditCommand::Copy,
            EditCommand::Paste,
            EditCommand::PasteAndGo,
            EditCommand::SelectAll,
        ];
        let enabled = |target| {
            all.into_iter()
                .filter(|command| is_enabled(MenuCommand::Edit(*command), &snapshot, target))
                .collect::<Vec<_>>()
        };
        assert_eq!(enabled(EditTarget::AddressBar), all);
        assert_eq!(
            enabled(EditTarget::Page),
            [EditCommand::Cut, EditCommand::Copy, EditCommand::Paste]
        );
        assert_eq!(enabled(EditTarget::None), []);
    }

    #[test]
    fn the_edit_target_follows_keyboard_focus() {
        assert_eq!(edit_target(true, true, false), EditTarget::AddressBar);
        assert_eq!(edit_target(true, false, true), EditTarget::Page);
        assert_eq!(edit_target(true, false, false), EditTarget::None);
        assert_eq!(edit_target(false, true, true), EditTarget::None);
    }

    #[test]
    fn browser_menu_items_run_the_same_commands_as_the_menu_bar() {
        let bar = actions();
        let (top, bottom) = browser_menu(Platform::MacOs);
        for row in top.iter().chain(&bottom) {
            // tabs-plus: one browser-menu row toggles; the menu bar has "Pin Tab" and "Unpin Tab".
            let commands = match row.item.command() {
                MenuCommand::TabStrip(crate::tab_strip::TabStripCommand::TogglePinTab) => vec![
                    MenuCommand::TabStrip(crate::tab_strip::TabStripCommand::PinTab),
                    MenuCommand::TabStrip(crate::tab_strip::TabStripCommand::UnpinTab),
                ],
                // devtools: one browser-menu row toggles; the menu bar has "Enable" and "Disable".
                MenuCommand::ToggleRemoteDebugging => vec![
                    MenuCommand::RemoteDebugging { enable: true },
                    MenuCommand::RemoteDebugging { enable: false },
                ],
                command => vec![command],
            };
            assert!(
                commands
                    .iter()
                    .all(|wanted| bar.iter().any(|(_, _, command)| command == wanted)),
                "{:?}",
                row.item
            );
            assert_eq!(
                row.enabled,
                is_available(row.item.command()),
                "{:?}",
                row.item
            );
        }
        for item in [
            BrowserMenuItem::ZoomIn,
            BrowserMenuItem::ZoomOut,
            BrowserMenuItem::ZoomReset,
        ] {
            assert!(bar.iter().any(|(_, _, command)| *command == item.command()));
        }
    }

    #[test]
    fn browser_menu_labels_are_the_keys_that_run_the_command() {
        let labels = |platform| {
            let (top, bottom) = browser_menu(platform);
            top.into_iter()
                .chain(bottom)
                .map(|row| (row.title, row.shortcut))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(Platform::MacOs),
            vec![
                ("New Tab", "⌘T".to_owned()),
                ("New Private Window", "⇧⌘N".to_owned()),
                ("Search Tabs…", "⇧⌘A".to_owned()),
                ("Duplicate Tab", String::new()),
                ("Pin Tab", String::new()),
                ("Close Other Tabs", "⌥⌘W".to_owned()),
                ("Toggle Remote Debugging", String::new()),
                ("JavaScript Console", "⌥⌘J".to_owned()),
                ("Clear Console", String::new()),
                ("Find…", "⌘F".to_owned()),
                ("Settings…", "⌘,".to_owned()),
                ("About Mercury Browser", String::new()),
                ("Mercury Browser Help", String::new()),
                ("Quit Mercury Browser", "⌘Q".to_owned()),
            ]
        );
        assert_eq!(
            labels(Platform::Other),
            vec![
                ("New Tab", "Ctrl+T".to_owned()),
                ("New Private Window", "Ctrl+Shift+N".to_owned()),
                ("Search Tabs…", "Ctrl+Shift+A".to_owned()),
                ("Duplicate Tab", String::new()),
                ("Pin Tab", String::new()),
                ("Close Other Tabs", String::new()),
                ("Toggle Remote Debugging", String::new()),
                ("JavaScript Console", "Ctrl+Shift+J".to_owned()),
                ("Clear Console", String::new()),
                ("Find…", "Ctrl+F".to_owned()),
                ("Settings…", "Ctrl+,".to_owned()),
                ("About Mercury Browser", String::new()),
                ("Mercury Browser Help", String::new()),
                ("Quit Mercury Browser", "Ctrl+Q".to_owned()),
            ]
        );
    }

    #[test]
    fn appkit_characters_become_the_keys_shortcuts_rs_matches() {
        assert_eq!(
            key_from_appkit_characters("\u{f702}"),
            Key::Named(NamedKey::ArrowLeft)
        );
        assert_eq!(key_from_appkit_characters("\t"), Key::Named(NamedKey::Tab));
        assert_eq!(
            key_from_appkit_characters("\u{19}"),
            Key::Named(NamedKey::Tab)
        );
        assert_eq!(
            key_from_appkit_characters("\u{7f}"),
            Key::Named(NamedKey::Backspace)
        );
        assert_eq!(key_from_appkit_characters("{"), Key::Character("{".into()));
        // Shift+Cmd+] reaches AppKit as "}" and is still Next Tab.
        assert!(window_owns_key(&key_from_appkit_characters("}"), SHIFT_CMD));
        assert!(window_owns_key(
            &key_from_appkit_characters("\t"),
            Modifiers {
                control: true,
                ..Modifiers::default()
            }
        ));
        assert!(window_owns_key(
            &key_from_appkit_characters("\u{f702}"),
            CMD
        ));
    }

    #[test]
    fn a_key_finds_the_item_that_shows_it() {
        use MenuCommand::*;
        let character = |text: &str| Key::Character(text.into());
        assert_eq!(
            item_for_key(&character("t"), CMD, 1),
            Some(Shortcut(ShortcutAction::NewTab))
        );
        assert_eq!(
            item_for_key(&character("H"), OPTION_CMD, 1),
            Some(System(SystemAction::HideOthers))
        );
        assert_eq!(
            item_for_key(&key_from_appkit_characters("\u{7f}"), SHIFT_CMD, 1),
            Some(Shortcut(ShortcutAction::ClearBrowsingData))
        );
        // AppKit reports Shift+Cmd+] as "}".
        assert_eq!(
            item_for_key(&character("}"), SHIFT_CMD, 1),
            Some(Shortcut(ShortcutAction::NextTab))
        );
        assert_eq!(
            item_for_key(&character("2"), CMD, 3),
            Some(Shortcut(ShortcutAction::SelectTab(1)))
        );
        assert_eq!(item_for_key(&character("5"), CMD, 3), None);
        assert_eq!(item_for_key(&character("k"), CMD, 1), None);
        // nav-basics: Shift+Cmd+H is History ▸ Home now.
        assert_eq!(
            item_for_key(&character("h"), SHIFT_CMD, 1),
            Some(Shortcut(ShortcutAction::Home))
        );
    }

    fn matched(command: MenuCommand, enabled: bool) -> Option<MatchedItem> {
        Some(MatchedItem { command, enabled })
    }

    /// The whole key-equivalent decision, as a table: (key, modifiers, key window, repeat,
    /// matched item) → decision.
    #[test]
    fn key_equivalent_decisions() {
        use KeyDecision::*;
        use KeyWindow::*;
        use MenuCommand::*;
        let character = |text: &str| Key::Character(text.into());
        let new_tab = matched(Shortcut(ShortcutAction::NewTab), true);
        let zoom_in = matched(Shortcut(ShortcutAction::ZoomIn), true);
        let quit = matched(Shortcut(ShortcutAction::Quit), true);
        let close = matched(Shortcut(ShortcutAction::CloseTab), true);
        let hide = matched(System(SystemAction::Hide), true);
        // nav-basics: Stop is a real item now, enabled while the page loads.
        let stop = matched(Shortcut(ShortcutAction::Stop), false);
        let copy_disabled = matched(Edit(EditCommand::Copy), false);
        let undo_disabled = matched(Edit(EditCommand::Undo), false);

        let cases = [
            // The browser window owns its shortcuts and the editing keys, repeats included.
            ("t", CMD, Browser, false, new_tab, Decline),
            ("t", CMD, Browser, true, new_tab, Decline),
            ("c", CMD, Browser, false, copy_disabled, Decline),
            // Keys only the menu has: performed once, repeats swallowed.
            ("h", CMD, Browser, false, hide, Perform),
            ("h", CMD, Browser, true, hide, Swallow),
            // A disabled item: press, repeats and release all reach the window, as before.
            (".", CMD, Browser, false, stop, Decline),
            (".", CMD, Browser, true, stop, Decline),
            // Another Mercury window (About, settings): the menu performs the item once.
            ("t", CMD, OtherMercury, false, new_tab, Perform),
            ("t", CMD, OtherMercury, true, new_tab, Swallow),
            ("q", CMD, OtherMercury, true, quit, Swallow),
            ("w", CMD, OtherMercury, true, close, Swallow),
            // ... except actions that repeat on purpose.
            ("=", CMD, OtherMercury, true, zoom_in, Perform),
            // A native panel or sheet: the Edit items are AppKit's standard ones, repeats too.
            ("c", CMD, Native, false, copy_disabled, Perform),
            ("z", CMD, Native, true, undo_disabled, Perform),
            ("w", CMD, Native, false, close, Perform),
            ("w", CMD, Native, true, close, Swallow),
            ("t", CMD, Native, true, new_tab, Swallow),
            // No item of ours: AppKit's own items (Services) or nothing.
            ("k", CMD, Browser, false, Option::None, Perform),
            ("k", CMD, Browser, true, Option::None, Perform),
            ("t", CMD, KeyWindow::None, false, new_tab, Perform),
            // A disabled Edit item with the About window key: the key goes to that window.
            ("c", CMD, OtherMercury, false, copy_disabled, Decline),
            // A disabled item that is not an Edit item stays disabled in a native panel.
            (".", CMD, Native, false, stop, Decline),
            // Repeats of keys no item of ours shows: AppKit as usual.
            ("k", CMD, Native, true, Option::None, Perform),
            ("k", CMD, OtherMercury, true, Option::None, Perform),
        ];
        for (text, modifiers, key_window, repeat, item, expected) in cases {
            assert_eq!(
                decide_key_equivalent(&character(text), modifiers, key_window, repeat, item),
                expected,
                "{text} {modifiers:?} {key_window:?} repeat={repeat} {item:?}"
            );
        }
    }

    #[test]
    fn edit_and_close_items_become_standard_in_native_panels() {
        use MenuCommand::*;
        for key_window in [KeyWindow::Browser, KeyWindow::OtherMercury, KeyWindow::None] {
            assert!(!uses_responder_chain(Edit(EditCommand::Copy), key_window));
            assert!(!uses_responder_chain(
                Shortcut(ShortcutAction::CloseTab),
                key_window
            ));
        }
        let native = |command| {
            uses_responder_chain(command, KeyWindow::Native).then(|| standard_action(command))
        };
        assert_eq!(
            native(Edit(EditCommand::Undo)),
            Some(Some(StandardAction::Undo))
        );
        assert_eq!(
            native(Edit(EditCommand::SelectAll)),
            Some(Some(StandardAction::SelectAll))
        );
        assert_eq!(
            native(Shortcut(ShortcutAction::CloseTab)),
            Some(Some(StandardAction::PerformClose))
        );
        assert_eq!(native(Shortcut(ShortcutAction::NewTab)), None);
        assert_eq!(native(About), None);
    }

    #[test]
    fn mac_labels_use_apples_modifier_order() {
        assert_eq!(KeyEquivalent::new('f', CONTROL_CMD).mac_label(), "⌃⌘F");
        assert_eq!(KeyEquivalent::new('t', SHIFT_CMD).mac_label(), "⇧⌘T");
        assert_eq!(KeyEquivalent::new(DELETE_KEY, SHIFT_CMD).mac_label(), "⇧⌘⌫");
    }

    const DOCUMENTS: [Document; 4] = [
        Document::Help,
        Document::Licence,
        Document::ThirdPartyNotices,
        Document::SourceCode,
    ];

    #[test]
    fn documents_open_the_pages_they_name() {
        assert_eq!(
            Document::Help.url(),
            "https://thepigdestroyer.github.io/mercury-browser/"
        );
        assert_eq!(
            Document::Licence.url(),
            "https://github.com/thepigdestroyer/mercury-browser/blob/master/LICENSE"
        );
        assert_eq!(
            Document::SourceCode.url(),
            format!(
                "https://github.com/thepigdestroyer/mercury-browser/tree/v{}",
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[test]
    fn the_source_code_link_is_the_tag_of_this_version() {
        assert_eq!(
            source_code_url("1.2.3"),
            "https://github.com/thepigdestroyer/mercury-browser/tree/v1.2.3"
        );
        assert_eq!(
            source_code_url("1.2.3-rc.1+build.5"),
            "https://github.com/thepigdestroyer/mercury-browser/tree/v1.2.3-rc.1+build.5"
        );
        // `release.yml` refuses a tag other than `v<workspace version>`, and this crate takes the
        // workspace's version (`version.workspace`).
        let url = Document::SourceCode.url();
        assert!(
            url.ends_with(&format!("/tree/v{}", env!("CARGO_PKG_VERSION"))),
            "{url}"
        );
    }

    #[test]
    fn the_source_code_link_is_the_one_on_the_credits_page() {
        // `mercury-credits` is a tool, not a dependency of the browser, so the two addresses are
        // tied by their text: the same repository, and the page links `<repository>/tree/v<version>`.
        let page = include_str!("../../../../crates/mercury-credits/src/page.rs");
        assert!(
            page.contains(&format!(
                "pub const REPOSITORY: &str = \"{REPOSITORY_URL}\";"
            )),
            "the credits page names another repository"
        );
        assert!(
            page.contains(r#"&format!("{REPOSITORY}/tree/v{}", url_segment(version))"#),
            "the credits page no longer links the tag of the version"
        );
    }

    #[test]
    fn the_third_party_notices_are_the_bundled_page_or_the_page_on_github() {
        // The test program is in `target/<profile>/deps`, with no page beside it, so GitHub is
        // what it gets; a packaged program gets the `file://` address of its own page.
        let url = Document::ThirdPartyNotices.url();
        let bundled = url.starts_with("file:///") && url.ends_with("/credits/credits.html");
        assert!(
            bundled || url == crate::about::THIRD_PARTY_NOTICES_ONLINE_URL,
            "{url}"
        );
    }

    #[test]
    fn every_document_is_an_address_the_browser_resolves_in_a_new_tab() {
        for document in DOCUMENTS {
            let url = document.url();
            let parsed = url::Url::parse(&url).expect("the address parses");
            match document {
                // `file:` is for the page of the installed program; the rest are web pages.
                Document::ThirdPartyNotices => {
                    assert!(matches!(parsed.scheme(), "https" | "file"), "{url}");
                }
                _ => assert_eq!(parsed.scheme(), "https", "{document:?}"),
            }
            // `open_tab_with` resolves it like a typed address, and keeps it as it is.
            let target = talaria_core::classify_address(&url).expect("the address resolves");
            assert_eq!(target, talaria_core::NavigationTarget::Url(parsed));
        }
    }

    #[test]
    fn a_document_is_a_command_that_is_always_available() {
        for document in DOCUMENTS {
            assert!(is_available(MenuCommand::OpenDocument(document)));
        }
    }

    // tabs-plus
    #[test]
    fn pin_unpin_and_close_others_follow_the_active_tab() {
        use crate::tab_strip::TabStripCommand::{CloseOtherTabs, PinTab, UnpinTab};
        let enabled = |snapshot: &MenuSnapshot, command| {
            is_enabled(MenuCommand::TabStrip(command), snapshot, EditTarget::None)
        };
        let mut snapshot = MenuSnapshot::default();
        assert!(enabled(&snapshot, PinTab));
        assert!(!enabled(&snapshot, UnpinTab));
        assert!(!enabled(&snapshot, CloseOtherTabs));

        snapshot.active_tab_pinned = true;
        snapshot.can_close_other_tabs = true;
        assert!(!enabled(&snapshot, PinTab));
        assert!(enabled(&snapshot, UnpinTab));
        assert!(enabled(&snapshot, CloseOtherTabs));
    }

    // sh-pages
    fn view_menu_actions() -> Vec<(&'static str, Option<KeyEquivalent>, MenuCommand)> {
        let view = menu_bar()
            .into_iter()
            .find(|menu| menu.title == "View")
            .expect("a View menu");
        view.items
            .into_iter()
            .filter_map(|item| match item {
                MenuItem::Action {
                    title,
                    key,
                    command,
                } => Some((title, key, command)),
                _ => None,
            })
            .collect()
    }

    // site-data
    #[test]
    fn page_info_is_in_the_view_menu_with_its_key() {
        let command = MenuCommand::Shortcut(ShortcutAction::PageInfo);
        let shown = KeyEquivalent::new('i', CMD);
        assert!(
            view_menu_actions().contains(&("Page Info", Some(shown), command)),
            "the View menu has Page Info with Command+I"
        );
        assert_eq!(shown.mac_label(), "⌘I");
        assert_eq!(shortcut_label(command, Platform::MacOs), "⌘I");
        assert_eq!(shown.owner(), KeyOwner::Window);
        assert_eq!(
            item_for_key(&Key::Character("i".into()), CMD, 1),
            Some(command)
        );
        assert!(is_enabled(
            command,
            &MenuSnapshot::default(),
            EditTarget::None
        ));
    }

    // sh-pages
    #[test]
    fn view_source_is_in_the_view_menu_with_its_key_and_follows_the_page() {
        let command = MenuCommand::Shortcut(ShortcutAction::ViewSource);
        let shown = KeyEquivalent::new('u', OPTION_CMD);
        assert!(
            view_menu_actions().contains(&("View Source", Some(shown), command)),
            "the View menu has View Source with Option+Command+U"
        );
        assert_eq!(shown.mac_label(), "⌥⌘U");
        assert_eq!(shortcut_label(command, Platform::MacOs), "⌥⌘U");
        // The window's key path runs it (`shortcuts.rs`); the menu shows the key and declines it.
        assert_eq!(shown.owner(), KeyOwner::Window);
        assert_eq!(
            item_for_key(&Key::Character("u".into()), OPTION_CMD, 1),
            Some(command)
        );
        assert_eq!(item_for_key(&Key::Character("u".into()), CMD, 1), None);

        // Enabled only for a page that has a source.
        let mut snapshot = MenuSnapshot::default();
        assert!(is_available(command));
        assert!(!is_enabled(command, &snapshot, EditTarget::None));
        snapshot.can_view_source = true;
        assert!(is_enabled(command, &snapshot, EditTarget::None));
        // Not through the edit target or any other part of the snapshot.
        assert!(!is_enabled(
            command,
            &MenuSnapshot {
                can_set_site_images: true,
                ..MenuSnapshot::default()
            },
            EditTarget::Page
        ));
    }

    // sh-pages
    #[test]
    fn the_images_rows_are_a_pair_and_one_is_enabled_at_a_time() {
        let block = MenuCommand::SiteImages { block: true };
        let show = MenuCommand::SiteImages { block: false };
        let images_rows = view_menu_actions()
            .into_iter()
            .filter(|(_, _, command)| matches!(command, MenuCommand::SiteImages { .. }))
            .collect::<Vec<_>>();
        // In the View menu, no key, Block first (the Pin Tab / Unpin Tab pattern).
        assert_eq!(
            images_rows,
            vec![
                ("Block Images on This Site", None, block),
                ("Show Images on This Site", None, show),
            ]
        );
        assert!(is_available(block) && is_available(show));
        assert_eq!(shortcut_label(block, Platform::MacOs), "");
        assert_eq!(shortcut_label(show, Platform::Other), "");

        let enabled = |snapshot: &MenuSnapshot| {
            (
                is_enabled(block, snapshot, EditTarget::None),
                is_enabled(show, snapshot, EditTarget::None),
            )
        };
        // Not a web page (a new tab, an internal page, a source page): neither, whatever the
        // flag about images says.
        assert_eq!(enabled(&MenuSnapshot::default()), (false, false));
        assert_eq!(
            enabled(&MenuSnapshot {
                active_site_blocks_images: true,
                ..MenuSnapshot::default()
            }),
            (false, false)
        );
        // A web page whose images are shown: "Block" only.
        let web = MenuSnapshot {
            can_set_site_images: true,
            ..MenuSnapshot::default()
        };
        assert_eq!(enabled(&web), (true, false));
        // The same page with images off: "Show" only.
        let blocked = MenuSnapshot {
            active_site_blocks_images: true,
            ..web
        };
        assert_eq!(enabled(&blocked), (false, true));
    }

    // layout-switch
    const RING: MenuCommand = MenuCommand::Shortcut(ShortcutAction::ShowTabRing);
    const ORBIT: MenuCommand = MenuCommand::Shortcut(ShortcutAction::ToggleOrbit);
    const DOCK: MenuCommand = MenuCommand::Shortcut(ShortcutAction::ToggleDock);
    const DIAL: MenuCommand = MenuCommand::Shortcut(ShortcutAction::ToggleDial);

    mod menu_table {
        use super::*;

        fn view_items() -> Vec<MenuItem> {
            menu_bar()
                .into_iter()
                .find(|menu| menu.title == "View")
                .expect("a View menu")
                .items
        }

        #[test]
        fn view_menu_has_the_tab_group_items_in_order() {
            let items = view_items();
            let position = |wanted: MenuItem| {
                items
                    .iter()
                    .position(|item| *item == wanted)
                    .expect("the View menu has the item")
            };
            let titled = |wanted: &str| {
                items
                    .iter()
                    .position(
                        |item| matches!(item, MenuItem::Action { title, .. } if *title == wanted),
                    )
                    .expect("the View menu has the title")
            };

            let ring = MenuItem::Action {
                title: "Show Tab Ring",
                key: None,
                command: RING,
            };
            let orbit = MenuItem::Action {
                title: "Orbit",
                key: Some(KeyEquivalent::new('e', OPTION_CMD)),
                command: ORBIT,
            };
            let dock = MenuItem::Action {
                title: "Shrink Dock",
                key: Some(KeyEquivalent::new('b', CONTROL_CMD)),
                command: DOCK,
            };
            let dial = MenuItem::Action {
                title: "Show Tab Dial",
                key: Some(KeyEquivalent::new('e', SHIFT_CMD)),
                command: DIAL,
            };

            // One section, in this order, after the zoom items and before Enter Full Screen,
            // set off from both sides by a separator.
            let first = position(ring);
            assert_eq!(position(orbit), first + 1);
            assert_eq!(position(dock), first + 2);
            assert_eq!(position(dial), first + 3);
            assert!(titled("Zoom Out") < first, "after the zoom items");
            assert_eq!(items[first - 1], MenuItem::Separator);
            assert_eq!(items[first + 4], MenuItem::Separator);
            assert_eq!(first + 5, titled("Enter Full Screen"));
        }

        #[test]
        fn the_new_keys_show_as_apple_writes_them_and_belong_to_the_window() {
            for (title, shown, key) in [
                ("Orbit", "⌥⌘E", Key::Character("e".into())),
                ("Shrink Dock", "⌃⌘B", Key::Character("b".into())),
                ("Show Tab Dial", "⇧⌘E", Key::Character("e".into())),
            ] {
                let (equivalent, command) = view_menu_actions()
                    .into_iter()
                    .find_map(|(item_title, key, command)| {
                        (item_title == title).then_some((key, command))
                    })
                    .expect("the View menu has the item");
                let equivalent = equivalent.expect("the item shows a key");
                assert_eq!(equivalent.mac_label(), shown, "{title}");
                // The window's key path runs it (`shortcuts.rs`); the menu shows it and declines.
                assert_eq!(equivalent.owner(), KeyOwner::Window, "{title}");
                assert_eq!(
                    item_for_key(&key, equivalent.modifiers, 1),
                    Some(command),
                    "{title}"
                );
            }
            // The ring has no key.
            assert_eq!(shortcut_label(RING, Platform::MacOs), "");
            assert_eq!(shortcut_label(RING, Platform::Other), "");
            assert_eq!(shortcut_label(ORBIT, Platform::MacOs), "⌥⌘E");
            assert_eq!(shortcut_label(ORBIT, Platform::Other), "Ctrl+Alt+E");
            assert_eq!(shortcut_label(DOCK, Platform::MacOs), "⌃⌘B");
            assert_eq!(shortcut_label(DIAL, Platform::MacOs), "⇧⌘E");
        }
    }

    mod enabled {
        use super::*;

        fn states(snapshot: &MenuSnapshot) -> (bool, bool, bool, bool) {
            (
                is_enabled(RING, snapshot, EditTarget::None),
                is_enabled(ORBIT, snapshot, EditTarget::None),
                is_enabled(DOCK, snapshot, EditTarget::None),
                is_enabled(DIAL, snapshot, EditTarget::None),
            )
        }

        #[test]
        fn dock_item_follows_availability() {
            let nothing = MenuSnapshot::default();
            assert!(
                is_available(RING)
                    && is_available(ORBIT)
                    && is_available(DOCK)
                    && is_available(DIAL)
            );
            // A window that offers none of them: all three are disabled (shown, not hidden).
            assert_eq!(states(&nothing), (false, false, false, false));

            let dock_only = MenuSnapshot {
                dock_available: true,
                ..MenuSnapshot::default()
            };
            assert_eq!(states(&dock_only), (false, false, true, false));
            // Shrunk or not, the dock item stays enabled while the dock is there...
            let shrunk = MenuSnapshot {
                dock_shrunk: true,
                ..dock_only.clone()
            };
            assert_eq!(states(&shrunk), (false, false, true, false));
            // ...and a shrunk state without a dock does not enable it.
            let stale = MenuSnapshot {
                dock_shrunk: true,
                ..MenuSnapshot::default()
            };
            assert_eq!(states(&stale), (false, false, false, false));
        }

        #[test]
        fn the_ring_and_the_dial_items_follow_their_own_availability() {
            let ring = MenuSnapshot {
                ring_available: true,
                ..MenuSnapshot::default()
            };
            assert_eq!(states(&ring), (true, false, false, false));
            let dial = MenuSnapshot {
                dial_enabled: true,
                ..MenuSnapshot::default()
            };
            assert_eq!(states(&dial), (false, false, false, true));
            let all = MenuSnapshot {
                ring_available: true,
                orbit_enabled: true,
                dock_available: true,
                dial_enabled: true,
                ..MenuSnapshot::default()
            };
            assert_eq!(states(&all), (true, true, true, true));
            // Nothing else in the snapshot, nor the edit target, switches them on.
            let unrelated = MenuSnapshot {
                can_go_back: true,
                can_view_source: true,
                tab_titles: vec!["A".to_owned(), "B".to_owned()],
                ..MenuSnapshot::default()
            };
            assert_eq!(states(&unrelated), (false, false, false, false));
            assert!(!is_enabled(
                DOCK,
                &MenuSnapshot::default(),
                EditTarget::AddressBar
            ));
        }

        #[test]
        fn the_layout_state_fills_the_five_fields_and_nothing_else() {
            use crate::layout_switch::LayoutMenuState;
            let before = MenuSnapshot {
                tab_titles: vec!["A".to_owned()],
                can_go_back: true,
                ..MenuSnapshot::default()
            };
            let layout = LayoutMenuState {
                ring_available: true,
                orbit_enabled: true,
                dock_available: true,
                dock_shrunk: true,
                dial_enabled: false,
            };
            let after = before.clone().with_layout(layout);
            assert_eq!(
                after,
                MenuSnapshot {
                    ring_available: true,
                    orbit_enabled: true,
                    dock_available: true,
                    dock_shrunk: true,
                    dial_enabled: false,
                    ..before.clone()
                }
            );
            // A later state replaces the earlier one in full.
            assert_eq!(after.with_layout(LayoutMenuState::default()), before);
        }
    }

    mod title {
        use super::*;

        #[test]
        fn shrink_dock_becomes_show_dock_when_shrunk() {
            let open = MenuSnapshot {
                dock_available: true,
                ..MenuSnapshot::default()
            };
            let shrunk = MenuSnapshot {
                dock_shrunk: true,
                ..open.clone()
            };
            assert_eq!(dynamic_title(DOCK, &open), Some("Shrink Dock"));
            assert_eq!(dynamic_title(DOCK, &shrunk), Some("Show Dock"));

            // The table starts the item with the open dock's title.
            let table_title = view_menu_actions()
                .into_iter()
                .find_map(|(title, _, command)| (command == DOCK).then_some(title));
            assert_eq!(table_title, dynamic_title(DOCK, &MenuSnapshot::default()));

            // Only that item is retitled; the ring and the dial keep their own titles.
            for command in [RING, DIAL, MenuCommand::Shortcut(ShortcutAction::NewTab)] {
                assert_eq!(dynamic_title(command, &shrunk), None, "{command:?}");
            }
        }
    }
    // devtools
    fn develop_menu_actions() -> Vec<(&'static str, Option<KeyEquivalent>, MenuCommand)> {
        let develop = menu_bar()
            .into_iter()
            .find(|menu| menu.title == "Develop")
            .expect("a Develop menu");
        develop
            .items
            .into_iter()
            .filter_map(|item| match item {
                MenuItem::Action {
                    title,
                    key,
                    command,
                } => Some((title, key, command)),
                _ => None,
            })
            .collect()
    }

    // devtools
    #[test]
    fn the_develop_menu_has_the_remote_debugging_pair_and_the_console() {
        let enable = MenuCommand::RemoteDebugging { enable: true };
        let disable = MenuCommand::RemoteDebugging { enable: false };
        assert_eq!(
            develop_menu_actions(),
            vec![
                ("Enable Remote Debugging", None, enable),
                ("Disable Remote Debugging", None, disable),
                (
                    "Show JavaScript Console",
                    Some(KeyEquivalent::new('j', OPTION_CMD)),
                    MenuCommand::Shortcut(ShortcutAction::ShowConsole),
                ),
                ("Clear Console", None, MenuCommand::ClearConsole),
            ]
        );
        // Chrome's key: ⌥⌘J on macOS (the window runs it, the menu shows it).
        let console = MenuCommand::Shortcut(ShortcutAction::ShowConsole);
        assert_eq!(KeyEquivalent::new('j', OPTION_CMD).mac_label(), "⌥⌘J");
        assert_eq!(shortcut_label(console, Platform::MacOs), "⌥⌘J");
        assert_eq!(
            item_for_key(&Key::Character("j".into()), OPTION_CMD, 1),
            Some(console)
        );
        assert_eq!(item_for_key(&Key::Character("j".into()), CMD, 1), None);
    }

    // devtools
    #[test]
    fn one_remote_debugging_row_is_enabled_at_a_time() {
        let enabled = |snapshot: &MenuSnapshot| {
            (
                is_enabled(
                    MenuCommand::RemoteDebugging { enable: true },
                    snapshot,
                    EditTarget::None,
                ),
                is_enabled(
                    MenuCommand::RemoteDebugging { enable: false },
                    snapshot,
                    EditTarget::None,
                ),
            )
        };
        // Off: only Enable.
        assert_eq!(enabled(&MenuSnapshot::default()), (true, false));
        // On (the setting): only Disable.
        assert_eq!(
            enabled(&MenuSnapshot {
                remote_debugging: true,
                ..MenuSnapshot::default()
            }),
            (false, true)
        );
        // Clearing the console is always possible.
        assert!(is_available(MenuCommand::ClearConsole));
        assert!(is_enabled(
            MenuCommand::ClearConsole,
            &MenuSnapshot::default(),
            EditTarget::None
        ));
    }
}
