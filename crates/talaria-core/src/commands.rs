// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The command registry: every browser action's stable id, its title, its
//! default key bindings, and the user keymap over them.
//!
//! This is pure data and logic. It knows nothing of winit, Slint, the engine or
//! the settings file: keys are described by [`Key`] and [`Modifiers`], and a
//! command runs in the application, which matches on its [`CommandId`].
//!
//! # The pieces
//!
//! - [`Command`] and [`COMMANDS`]: the one table. The menus, `shortcuts.rs`,
//!   the command palette, the shortcut editor, mouse gestures and the
//!   address-bar actions all read it, so there is no second command list.
//! - [`Binding`]: a [`KeyChord`] plus the [`Platforms`] it applies to. macOS and
//!   other platforms differ (⌘ vs Ctrl), and one chord can be shared (⌃Tab).
//! - [`CommandRegistry`]: lookup by id or by chord, and [`Conflict`]
//!   detection over the table.
//! - [`Keymap`]: the user's overrides. Entries are overrides only, so a new
//!   default reaches every profile that never rebound that command; an id this
//!   version does not know is kept, not dropped.
//!
//! # Rules
//!
//! - **Ids are a contract.** They are persisted in the keymap, so a row is
//!   appended, never renamed or renumbered.
//! - **Shift is part of a chord.** ⇧⌘] and ⌘] are different chords; the
//!   application normalises the logical character a shifted key produces
//!   (`{` back to `[`) before it asks this module.
//! - **`PRIMARY` is ⌘ on macOS and Ctrl elsewhere**, but the table writes the
//!   real key explicitly: `CONTROL` is Ctrl on both platforms (⌃Tab is
//!   Control+Tab on macOS too), and non-macOS rows use `CONTROL`, never
//!   `PRIMARY`.
//! - **The registry never says whether a command is enabled.** That is browser
//!   state; the caller decides before it runs or lists one.

use std::fmt;
use std::ops::BitOr;

/// The most keymap entries the settings layer keeps.
pub const MAX_KEYMAP_ENTRIES: usize = 512;

/// The most chords one command may hold in the keymap.
pub const MAX_CHORDS_PER_COMMAND: usize = 8;

/// The longest command id the settings layer keeps, in bytes.
pub const MAX_COMMAND_ID_BYTES: usize = 64;

/// The platform a chord is read on. Two values are enough: the desktop already
/// branches on macOS versus everything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    MacOs,
    Other,
}

/// The modifiers held for a chord.
///
/// A small bitset: [`PRIMARY`](Modifiers::PRIMARY) is ⌘ on macOS and Ctrl
/// elsewhere, [`CONTROL`](Modifiers::CONTROL) is the real Ctrl key on both,
/// and Alt and Shift are themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Modifiers(u8);

impl Modifiers {
    /// No modifier.
    pub const NONE: Self = Self(0);
    /// ⌘ on macOS, Ctrl elsewhere.
    pub const PRIMARY: Self = Self(1);
    /// The Control key, on every platform.
    pub const CONTROL: Self = Self(2);
    /// The Option / Alt key.
    pub const ALT: Self = Self(4);
    /// Shift.
    pub const SHIFT: Self = Self(8);

    /// Whether every modifier of `other` is held.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The modifiers of both.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// The modifiers with the platform's aliases folded, matching
    /// [`KeyChord::label`]: on [`Platform::Other`] `PRIMARY` is Ctrl, so it
    /// becomes `CONTROL`. On macOS the two are different keys (⌘ and ⌃) and
    /// are left alone.
    ///
    /// Chord identity is compared through this, so `Ctrl+T` written as
    /// `PRIMARY` and as `CONTROL` is one press off macOS.
    pub const fn canonical(self, platform: Platform) -> Self {
        match platform {
            Platform::MacOs => self,
            Platform::Other => {
                if self.contains(Self::PRIMARY) {
                    Self((self.0 & !Self::PRIMARY.0) | Self::CONTROL.0)
                } else {
                    self
                }
            }
        }
    }
}

impl BitOr for Modifiers {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        self.union(other)
    }
}

/// A key, independent of the keyboard layout.
///
/// [`Character`](Key::Character) holds the lowercase, unshifted character of a
/// U.S. layout: the key labelled `[` is `Character('[')` even when Shift makes
/// it type `{`. The application translates the logical key it receives back to
/// this form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// A printable key: its lowercase, unshifted U.S. character.
    Character(char),
    Tab,
    Enter,
    Escape,
    Space,
    Backspace,
    Delete,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    PageUp,
    PageDown,
    Home,
    End,
    /// A function key, `Function(5)` is F5.
    Function(u8),
}

impl Key {
    /// How the key is written in a label: `T`, `Tab`, `Page Down`, `F5`.
    pub fn label(self) -> String {
        match self {
            Self::Character(character) => character.to_ascii_uppercase().to_string(),
            Self::Tab => "Tab".to_owned(),
            Self::Enter => "Enter".to_owned(),
            Self::Escape => "Esc".to_owned(),
            Self::Space => "Space".to_owned(),
            Self::Backspace => "Backspace".to_owned(),
            Self::Delete => "Delete".to_owned(),
            Self::ArrowLeft => "←".to_owned(),
            Self::ArrowRight => "→".to_owned(),
            Self::ArrowUp => "↑".to_owned(),
            Self::ArrowDown => "↓".to_owned(),
            Self::PageUp => "Page Up".to_owned(),
            Self::PageDown => "Page Down".to_owned(),
            Self::Home => "Home".to_owned(),
            Self::End => "End".to_owned(),
            Self::Function(number) => format!("F{number}"),
        }
    }
}

/// One key press: a key and the modifiers held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyChord {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl KeyChord {
    pub const fn new(key: Key, modifiers: Modifiers) -> Self {
        Self { key, modifiers }
    }

    /// The chord with the platform's modifier aliases folded
    /// ([`Modifiers::canonical`]). Two chords are the same press when their
    /// canonical forms are equal, which is what the conflict detector uses.
    pub const fn canonical(self, platform: Platform) -> Self {
        Self {
            key: self.key,
            modifiers: self.modifiers.canonical(platform),
        }
    }

    /// How the chord is written for people: `⇧⌘P` on macOS, `Ctrl+Shift+P`
    /// elsewhere.
    pub fn label(self, platform: Platform) -> String {
        let mut label = String::new();
        match platform {
            Platform::MacOs => {
                for (held, symbol) in [
                    (self.modifiers.contains(Modifiers::CONTROL), '⌃'),
                    (self.modifiers.contains(Modifiers::ALT), '⌥'),
                    (self.modifiers.contains(Modifiers::SHIFT), '⇧'),
                    (self.modifiers.contains(Modifiers::PRIMARY), '⌘'),
                ] {
                    if held {
                        label.push(symbol);
                    }
                }
            }
            Platform::Other => {
                let control = self.modifiers.contains(Modifiers::CONTROL)
                    || self.modifiers.contains(Modifiers::PRIMARY);
                for (held, name) in [
                    (control, "Ctrl"),
                    (self.modifiers.contains(Modifiers::ALT), "Alt"),
                    (self.modifiers.contains(Modifiers::SHIFT), "Shift"),
                ] {
                    if held {
                        label.push_str(name);
                        label.push('+');
                    }
                }
            }
        }
        label.push_str(&self.key.label());
        label
    }
}

/// The platforms a binding applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platforms {
    Both,
    MacOs,
    Other,
}

impl Platforms {
    /// Whether this set includes `platform`.
    pub const fn includes(self, platform: Platform) -> bool {
        matches!(
            (self, platform),
            (Self::Both, _) | (Self::MacOs, Platform::MacOs) | (Self::Other, Platform::Other)
        )
    }
}

/// One default key binding of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub chord: KeyChord,
    pub platforms: Platforms,
}

impl Binding {
    /// The binding on every platform.
    pub const fn both(chord: KeyChord) -> Self {
        Self {
            chord,
            platforms: Platforms::Both,
        }
    }

    /// The binding on macOS only.
    pub const fn mac(chord: KeyChord) -> Self {
        Self {
            chord,
            platforms: Platforms::MacOs,
        }
    }

    /// The binding everywhere but macOS.
    pub const fn other(chord: KeyChord) -> Self {
        Self {
            chord,
            platforms: Platforms::Other,
        }
    }

    /// Whether the binding applies on `platform`.
    pub const fn includes(self, platform: Platform) -> bool {
        self.platforms.includes(platform)
    }
}

/// A command's stable id, such as `tab.new`.
///
/// It is persisted (the keymap), so it is a contract: append rows, never
/// rename one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommandId(&'static str);

impl CommandId {
    pub const fn new(id: &'static str) -> Self {
        Self(id)
    }

    /// The id as a string.
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for CommandId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

/// The section of the browser a command belongs to: the shortcut editor groups
/// by it, and the palette can show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandGroup {
    App,
    Tabs,
    Navigation,
    View,
    History,
    Bookmarks,
    Media,
    Find,
    Session,
    Downloads,
}

impl CommandGroup {
    /// Every group, in display order.
    pub const ALL: &'static [Self] = &[
        Self::App,
        Self::Tabs,
        Self::Navigation,
        Self::View,
        Self::History,
        Self::Bookmarks,
        Self::Media,
        Self::Find,
        Self::Session,
        Self::Downloads,
    ];

    /// The group's heading.
    pub const fn title(self) -> &'static str {
        match self {
            Self::App => "Mercury Browser",
            Self::Tabs => "Tabs",
            Self::Navigation => "Navigation",
            Self::View => "View",
            Self::History => "History",
            Self::Bookmarks => "Bookmarks",
            Self::Media => "Media",
            Self::Find => "Find",
            Self::Session => "Session",
            Self::Downloads => "Downloads",
        }
    }
}

/// One row of the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// The stable id.
    pub id: CommandId,
    /// The menu-style label.
    pub title: &'static str,
    /// The section it belongs to.
    pub group: CommandGroup,
    /// Extra words a palette or the editor's search matches.
    pub keywords: &'static [&'static str],
    /// The default chords.
    pub bindings: &'static [Binding],
}

impl Command {
    pub const fn new(
        id: &'static str,
        title: &'static str,
        group: CommandGroup,
        keywords: &'static [&'static str],
        bindings: &'static [Binding],
    ) -> Self {
        Self {
            id: CommandId::new(id),
            title,
            group,
            keywords,
            bindings,
        }
    }

    /// The default chords that apply on `platform`, in table order.
    pub fn bindings_for(&self, platform: Platform) -> impl Iterator<Item = KeyChord> + '_ {
        self.bindings
            .iter()
            .filter(move |binding| binding.includes(platform))
            .map(|binding| binding.chord)
    }
}

/// A chord the system or the macOS menu bar owns, so a browser command bound to
/// it would never run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReservedChord {
    pub chord: KeyChord,
    pub platforms: Platforms,
    /// Who owns it, for the editor's message ("Spotlight uses ⌘Space").
    pub owner: &'static str,
}

impl ReservedChord {
    const fn mac(chord: KeyChord, owner: &'static str) -> Self {
        Self {
            chord,
            platforms: Platforms::MacOs,
            owner,
        }
    }

    const fn other(chord: KeyChord, owner: &'static str) -> Self {
        Self {
            chord,
            platforms: Platforms::Other,
            owner,
        }
    }
}

/// Chords a browser command must not take: the system or the AppKit menu
/// performs them first, so the browser would never see the key.
pub const RESERVED_CHORDS: &[ReservedChord] = &[
    ReservedChord::mac(
        KeyChord::new(Key::Tab, Modifiers::PRIMARY),
        "the application switcher",
    ),
    ReservedChord::mac(
        KeyChord::new(Key::Tab, Modifiers::PRIMARY.union(Modifiers::SHIFT)),
        "the application switcher",
    ),
    ReservedChord::mac(KeyChord::new(Key::Space, Modifiers::PRIMARY), "Spotlight"),
    ReservedChord::mac(
        KeyChord::new(Key::Space, Modifiers::CONTROL),
        "the input source",
    ),
    ReservedChord::mac(
        KeyChord::new(Key::ArrowUp, Modifiers::CONTROL),
        "Mission Control",
    ),
    ReservedChord::mac(
        KeyChord::new(Key::ArrowDown, Modifiers::CONTROL),
        "Mission Control",
    ),
    ReservedChord::mac(KeyChord::new(Key::ArrowLeft, Modifiers::CONTROL), "Spaces"),
    ReservedChord::mac(KeyChord::new(Key::ArrowRight, Modifiers::CONTROL), "Spaces"),
    ReservedChord::mac(
        KeyChord::new(Key::Character('h'), Modifiers::PRIMARY),
        "Hide",
    ),
    ReservedChord::mac(
        KeyChord::new(
            Key::Character('h'),
            Modifiers::PRIMARY.union(Modifiers::ALT),
        ),
        "Hide Others",
    ),
    ReservedChord::mac(
        KeyChord::new(Key::Character('m'), Modifiers::PRIMARY),
        "Minimize",
    ),
    ReservedChord::mac(
        KeyChord::new(Key::Escape, Modifiers::PRIMARY.union(Modifiers::ALT)),
        "Force Quit",
    ),
    ReservedChord::mac(
        KeyChord::new(
            Key::Character('3'),
            Modifiers::PRIMARY.union(Modifiers::SHIFT),
        ),
        "screenshots",
    ),
    ReservedChord::mac(
        KeyChord::new(
            Key::Character('4'),
            Modifiers::PRIMARY.union(Modifiers::SHIFT),
        ),
        "screenshots",
    ),
    ReservedChord::mac(
        KeyChord::new(
            Key::Character('5'),
            Modifiers::PRIMARY.union(Modifiers::SHIFT),
        ),
        "screenshots",
    ),
    ReservedChord::other(
        KeyChord::new(Key::Function(4), Modifiers::ALT),
        "the window manager",
    ),
];

/// A problem found in a registry or a keymap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// Two commands, or one command twice, on the same chord.
    DuplicateChord {
        chord: KeyChord,
        first: String,
        second: String,
    },
    /// A command on a chord the system owns.
    ReservedChord {
        chord: KeyChord,
        command: String,
        owner: &'static str,
    },
    /// A keymap entry for a command this version does not have. It is kept.
    UnknownCommand { command: String },
}

/// The commands, with lookup by id or chord and conflict detection.
#[derive(Clone, Copy, Debug)]
pub struct CommandRegistry {
    commands: &'static [Command],
}

impl CommandRegistry {
    pub const fn new(commands: &'static [Command]) -> Self {
        Self { commands }
    }

    /// Every command, in table order.
    pub const fn commands(&self) -> &'static [Command] {
        self.commands
    }

    /// The command with this id.
    pub fn command(&self, id: &str) -> Option<&'static Command> {
        self.commands
            .iter()
            .find(|command| command.id.as_str() == id)
    }

    /// The command a chord runs on `platform`, or none. On a conflict this is
    /// the first command in table order; [`conflicts`](Self::conflicts) says so.
    /// A reserved chord runs the system or the menu bar, so it has no browser
    /// owner: [`reserved_owner`](Self::reserved_owner) names who has it.
    pub fn chord_owner(&self, platform: Platform, chord: KeyChord) -> Option<&'static Command> {
        let chord = chord.canonical(platform);
        if reserved_chord(platform, chord).is_some() {
            return None;
        }
        self.commands.iter().find(|command| {
            command
                .bindings_for(platform)
                .any(|bound| bound.canonical(platform) == chord)
        })
    }

    /// The system or menu-bar owner of a chord on `platform`, if the browser
    /// would never see it. The shortcut editor refuses these with
    /// [`ReservedChord::owner`].
    pub fn reserved_owner(platform: Platform, chord: KeyChord) -> Option<&'static ReservedChord> {
        reserved_chord(platform, chord.canonical(platform))
    }

    /// Every conflict of the default table on `platform`, in table order.
    pub fn conflicts(&self, platform: Platform) -> Vec<Conflict> {
        let mut conflicts = Vec::new();
        let mut seen: Vec<(KeyChord, String)> = Vec::new();
        for command in self.commands {
            for binding in command.bindings {
                if !binding.includes(platform) {
                    continue;
                }
                record_binding(
                    binding.chord,
                    command.id.as_str(),
                    platform,
                    &mut seen,
                    &mut conflicts,
                );
            }
        }
        conflicts
    }
}

/// The reserved owner of a chord on `platform`.
fn reserved_chord(platform: Platform, chord: KeyChord) -> Option<&'static ReservedChord> {
    RESERVED_CHORDS
        .iter()
        .find(|reserved| reserved.platforms.includes(platform) && reserved.chord == chord)
}

/// Records one binding: a reserved chord and a duplicate are both reported.
fn record_binding(
    chord: KeyChord,
    command: &str,
    platform: Platform,
    seen: &mut Vec<(KeyChord, String)>,
    conflicts: &mut Vec<Conflict>,
) {
    let chord = chord.canonical(platform);
    if let Some(reserved) = reserved_chord(platform, chord) {
        conflicts.push(Conflict::ReservedChord {
            chord,
            command: command.to_owned(),
            owner: reserved.owner,
        });
    }
    if let Some((_, first)) = seen.iter().find(|(bound, _)| *bound == chord) {
        conflicts.push(Conflict::DuplicateChord {
            chord,
            first: first.clone(),
            second: command.to_owned(),
        });
    } else {
        seen.push((chord, command.to_owned()));
    }
}

/// The default command table.
///
/// It covers every action `shortcuts.rs` had a key for on 2026-12-09, with the
/// same chords per platform. Later lanes append rows for menu-only actions,
/// layout actions, gestures and the tab cycler.
pub static COMMANDS: &[Command] = &[
    Command::new(
        "app.quit",
        "Quit Mercury Browser",
        CommandGroup::App,
        &["exit"],
        &[
            mac_primary(Key::Character('q')),
            other_control(Key::Character('q')),
        ],
    ),
    Command::new(
        "app.settings",
        "Settings…",
        CommandGroup::App,
        &["preferences"],
        &[
            mac_primary(Key::Character(',')),
            other_control(Key::Character(',')),
        ],
    ),
    Command::new(
        "tab.new",
        "New Tab",
        CommandGroup::Tabs,
        &["open"],
        &[
            mac_primary(Key::Character('t')),
            other_control(Key::Character('t')),
        ],
    ),
    Command::new(
        "tab.close",
        "Close Tab",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('w')),
            other_control(Key::Character('w')),
        ],
    ),
    Command::new(
        "tab.next",
        "Show Next Tab",
        CommandGroup::Tabs,
        &["cycle"],
        &[
            both_control(Key::Tab),
            mac_primary_shift(Key::Character(']')),
            other_control(Key::PageDown),
        ],
    ),
    Command::new(
        "tab.previous",
        "Show Previous Tab",
        CommandGroup::Tabs,
        &["cycle"],
        &[
            both_control_shift(Key::Tab),
            mac_primary_shift(Key::Character('[')),
            other_control(Key::PageUp),
        ],
    ),
    Command::new(
        "tab.select.1",
        "Select Tab 1",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('1')),
            other_control(Key::Character('1')),
        ],
    ),
    Command::new(
        "tab.select.2",
        "Select Tab 2",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('2')),
            other_control(Key::Character('2')),
        ],
    ),
    Command::new(
        "tab.select.3",
        "Select Tab 3",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('3')),
            other_control(Key::Character('3')),
        ],
    ),
    Command::new(
        "tab.select.4",
        "Select Tab 4",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('4')),
            other_control(Key::Character('4')),
        ],
    ),
    Command::new(
        "tab.select.5",
        "Select Tab 5",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('5')),
            other_control(Key::Character('5')),
        ],
    ),
    Command::new(
        "tab.select.6",
        "Select Tab 6",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('6')),
            other_control(Key::Character('6')),
        ],
    ),
    Command::new(
        "tab.select.7",
        "Select Tab 7",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('7')),
            other_control(Key::Character('7')),
        ],
    ),
    Command::new(
        "tab.select.8",
        "Select Tab 8",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('8')),
            other_control(Key::Character('8')),
        ],
    ),
    Command::new(
        "tab.select.last",
        "Select Last Tab",
        CommandGroup::Tabs,
        &[],
        &[
            mac_primary(Key::Character('9')),
            other_control(Key::Character('9')),
        ],
    ),
    Command::new(
        "tab.move-left",
        "Move Tab Left",
        CommandGroup::Tabs,
        &[],
        &[other_control_shift(Key::PageUp)],
    ),
    Command::new(
        "tab.move-right",
        "Move Tab Right",
        CommandGroup::Tabs,
        &[],
        &[other_control_shift(Key::PageDown)],
    ),
    Command::new(
        "tab.search",
        "Search Tabs…",
        CommandGroup::Tabs,
        &["find"],
        &[
            mac_primary_shift(Key::Character('a')),
            other_control_shift(Key::Character('a')),
        ],
    ),
    Command::new(
        "tab.duplicate",
        "Duplicate Tab",
        CommandGroup::Tabs,
        &[],
        &[],
    ),
    Command::new(
        "tab.reopen-closed",
        "Reopen Closed Tab",
        CommandGroup::Tabs,
        &["undo"],
        &[
            mac_primary_shift(Key::Character('t')),
            other_control_shift(Key::Character('t')),
        ],
    ),
    Command::new(
        "session.restore-previous",
        "Restore Previous Session",
        CommandGroup::Session,
        &[],
        &[],
    ),
    Command::new(
        "nav.back",
        "Back",
        CommandGroup::Navigation,
        &["history", "previous page"],
        &[
            mac_primary(Key::Character('[')),
            Binding::mac(KeyChord::new(Key::ArrowLeft, Modifiers::PRIMARY)),
            Binding::other(KeyChord::new(Key::ArrowLeft, Modifiers::ALT)),
        ],
    ),
    Command::new(
        "nav.forward",
        "Forward",
        CommandGroup::Navigation,
        &["history", "next page"],
        &[
            mac_primary(Key::Character(']')),
            Binding::mac(KeyChord::new(Key::ArrowRight, Modifiers::PRIMARY)),
            Binding::other(KeyChord::new(Key::ArrowRight, Modifiers::ALT)),
        ],
    ),
    Command::new(
        "nav.reload",
        "Reload Page",
        CommandGroup::Navigation,
        &["refresh"],
        &[
            mac_primary(Key::Character('r')),
            other_control(Key::Character('r')),
            Binding::other(KeyChord::new(Key::Function(5), Modifiers::NONE)),
        ],
    ),
    Command::new(
        "nav.focus-address",
        "Open Location…",
        CommandGroup::Navigation,
        &["url", "omnibox"],
        &[
            mac_primary(Key::Character('l')),
            other_control(Key::Character('l')),
            Binding::other(KeyChord::new(Key::Character('d'), Modifiers::ALT)),
        ],
    ),
    Command::new(
        "nav.browser-menu",
        "Show Browser Menu",
        CommandGroup::Navigation,
        &["menu"],
        &[
            Binding::other(KeyChord::new(Key::Character('f'), Modifiers::ALT)),
            Binding::other(KeyChord::new(Key::Character('e'), Modifiers::ALT)),
            Binding::other(KeyChord::new(Key::Function(10), Modifiers::NONE)),
        ],
    ),
    Command::new(
        "view.zoom-in",
        "Zoom In",
        CommandGroup::View,
        &["bigger"],
        &[
            mac_primary(Key::Character('=')),
            Binding::mac(KeyChord::new(
                Key::Character('='),
                Modifiers::PRIMARY.union(Modifiers::SHIFT),
            )),
            other_control(Key::Character('=')),
            Binding::other(KeyChord::new(
                Key::Character('='),
                Modifiers::CONTROL.union(Modifiers::SHIFT),
            )),
        ],
    ),
    Command::new(
        "view.zoom-out",
        "Zoom Out",
        CommandGroup::View,
        &["smaller"],
        &[
            mac_primary(Key::Character('-')),
            other_control(Key::Character('-')),
        ],
    ),
    Command::new(
        "view.zoom-reset",
        "Actual Size",
        CommandGroup::View,
        &["zoom", "100%"],
        &[
            mac_primary(Key::Character('0')),
            other_control(Key::Character('0')),
        ],
    ),
    Command::new(
        "view.source",
        "View Page Source",
        CommandGroup::View,
        &["html", "source"],
        &[
            mac_primary_alt(Key::Character('u')),
            other_control(Key::Character('u')),
        ],
    ),
    Command::new(
        "view.exit-fullscreen",
        "Exit Full Screen",
        CommandGroup::View,
        &["escape"],
        &[],
    ),
    Command::new(
        "history.show",
        "Show All History",
        CommandGroup::History,
        &[],
        &[
            mac_primary(Key::Character('y')),
            other_control(Key::Character('h')),
        ],
    ),
    Command::new(
        "history.clear-data",
        "Clear Browsing Data…",
        CommandGroup::History,
        &["delete", "privacy"],
        &[
            Binding::mac(KeyChord::new(
                Key::Backspace,
                Modifiers::PRIMARY.union(Modifiers::SHIFT),
            )),
            Binding::other(KeyChord::new(
                Key::Delete,
                Modifiers::CONTROL.union(Modifiers::SHIFT),
            )),
        ],
    ),
    Command::new(
        "bookmark.page",
        "Bookmark This Page…",
        CommandGroup::Bookmarks,
        &["star"],
        &[
            mac_primary(Key::Character('d')),
            other_control(Key::Character('d')),
        ],
    ),
    Command::new(
        "bookmark.toggle-bar",
        "Show Bookmarks Bar",
        CommandGroup::Bookmarks,
        &[],
        &[
            mac_primary_shift(Key::Character('b')),
            other_control_shift(Key::Character('b')),
        ],
    ),
    Command::new(
        "bookmark.manager",
        "Bookmarks Manager",
        CommandGroup::Bookmarks,
        &[],
        &[
            Binding::mac(KeyChord::new(
                Key::Character('b'),
                Modifiers::PRIMARY.union(Modifiers::ALT),
            )),
            other_control_shift(Key::Character('o')),
        ],
    ),
    Command::new(
        "media.toggle-mute",
        "Mute Tab",
        CommandGroup::Media,
        &["audio", "sound"],
        &[
            mac_primary_shift(Key::Character('m')),
            other_control(Key::Character('m')),
        ],
    ),
    Command::new(
        "find.open",
        "Find…",
        CommandGroup::Find,
        &["search"],
        &[
            mac_primary(Key::Character('f')),
            other_control(Key::Character('f')),
        ],
    ),
    Command::new(
        "find.next",
        "Find Next",
        CommandGroup::Find,
        &[],
        &[
            mac_primary(Key::Character('g')),
            other_control(Key::Character('g')),
            Binding::other(KeyChord::new(Key::Function(3), Modifiers::NONE)),
        ],
    ),
    Command::new(
        "find.previous",
        "Find Previous",
        CommandGroup::Find,
        &[],
        &[
            mac_primary_shift(Key::Character('g')),
            other_control_shift(Key::Character('g')),
            Binding::other(KeyChord::new(Key::Function(3), Modifiers::SHIFT)),
        ],
    ),
    Command::new(
        "downloads.save-page",
        "Save Page…",
        CommandGroup::Downloads,
        &[],
        &[
            mac_primary(Key::Character('s')),
            other_control(Key::Character('s')),
        ],
    ),
    Command::new(
        "downloads.show",
        "Show Downloads",
        CommandGroup::Downloads,
        &["files"],
        &[
            mac_primary_shift(Key::Character('j')),
            other_control(Key::Character('j')),
        ],
    ),
];

/// The default registry over [`COMMANDS`].
pub static COMMAND_REGISTRY: CommandRegistry = CommandRegistry::new(COMMANDS);

const fn mac_primary(key: Key) -> Binding {
    Binding::mac(KeyChord::new(key, Modifiers::PRIMARY))
}

const fn mac_primary_shift(key: Key) -> Binding {
    Binding::mac(KeyChord::new(
        key,
        Modifiers::PRIMARY.union(Modifiers::SHIFT),
    ))
}

const fn mac_primary_alt(key: Key) -> Binding {
    Binding::mac(KeyChord::new(key, Modifiers::PRIMARY.union(Modifiers::ALT)))
}

const fn other_control(key: Key) -> Binding {
    Binding::other(KeyChord::new(key, Modifiers::CONTROL))
}

const fn other_control_shift(key: Key) -> Binding {
    Binding::other(KeyChord::new(
        key,
        Modifiers::CONTROL.union(Modifiers::SHIFT),
    ))
}

const fn both_control(key: Key) -> Binding {
    Binding::both(KeyChord::new(key, Modifiers::CONTROL))
}

const fn both_control_shift(key: Key) -> Binding {
    Binding::both(KeyChord::new(
        key,
        Modifiers::CONTROL.union(Modifiers::SHIFT),
    ))
}

/// One command's entry in a [`Keymap`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeymapEntry {
    /// The command id; opaque to the keymap, which keeps ids it does not know.
    pub command: String,
    /// The chords that replace the command's defaults; empty unbinds it.
    pub chords: Vec<KeyChord>,
    /// When this entry was last set. A larger number is a later set, and the
    /// later chord wins; [`Keymap::entries_in_set_order`] exposes the order.
    sequence: u64,
}

impl KeymapEntry {
    /// The order this entry was last set in: a larger number wins.
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
}

/// The user's keymap: overrides only, kept sorted by command id.
///
/// An entry replaces a command's defaults; a command with no entry keeps them,
/// so a new default reaches every profile that never rebound it.
///
/// # Precedence
///
/// The last chord set wins. The effective map is the defaults in table order,
/// then the overrides in the order they were set ([`entries_in_set_order`]),
/// so an override always beats a default and a later override beats an earlier
/// one. [`conflicts`](Self::conflicts) walks the map in that same order: the
/// last command named by a `DuplicateChord` is the one that runs.
///
/// # Limits
///
/// [`set`](Self::set) enforces [`MAX_KEYMAP_ENTRIES`],
/// [`MAX_CHORDS_PER_COMMAND`] and [`MAX_COMMAND_ID_BYTES`]: extra chords are
/// dropped, and an over-long id or an entry past the limit is not stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keymap {
    entries: Vec<KeymapEntry>,
    next_sequence: u64,
}

impl Keymap {
    pub fn new() -> Self {
        Self::default()
    }

    /// The overrides, in command-id order.
    pub fn entries(&self) -> &[KeymapEntry] {
        &self.entries
    }

    /// The overrides in the order they were set: the last one wins a conflict.
    pub fn entries_in_set_order(&self) -> Vec<&KeymapEntry> {
        let mut entries: Vec<&KeymapEntry> = self.entries.iter().collect();
        entries.sort_by_key(|entry| entry.sequence);
        entries
    }

    /// Replaces a command's chords (an empty list unbinds it), keeping the
    /// entries sorted. Re-setting an entry makes it the latest, so its chords
    /// win a conflict.
    pub fn set(&mut self, command: impl Into<String>, mut chords: Vec<KeyChord>) {
        let command = command.into();
        if command.len() > MAX_COMMAND_ID_BYTES {
            return;
        }
        chords.truncate(MAX_CHORDS_PER_COMMAND);
        let sequence = self.next_sequence;
        match self
            .entries
            .binary_search_by(|entry| entry.command.cmp(&command))
        {
            Ok(index) => {
                self.entries[index].chords = chords;
                self.entries[index].sequence = sequence;
            }
            Err(index) => {
                if self.entries.len() >= MAX_KEYMAP_ENTRIES {
                    return;
                }
                self.entries.insert(
                    index,
                    KeymapEntry {
                        command,
                        chords,
                        sequence,
                    },
                );
            }
        }
        self.next_sequence += 1;
    }

    /// Drops a command's override: it goes back to its defaults.
    pub fn remove(&mut self, command: &str) {
        if let Ok(index) = self
            .entries
            .binary_search_by(|entry| entry.command.as_str().cmp(command))
        {
            self.entries.remove(index);
        }
    }

    /// Drops every override.
    pub fn reset(&mut self) {
        self.entries.clear();
        self.next_sequence = 0;
    }

    /// The chords that run a command: the override if there is one, else the
    /// registry defaults for `platform`.
    pub fn chords(
        &self,
        registry: &CommandRegistry,
        command: &str,
        platform: Platform,
    ) -> Vec<KeyChord> {
        if let Ok(index) = self
            .entries
            .binary_search_by(|entry| entry.command.as_str().cmp(command))
        {
            return self.entries[index].chords.clone();
        }
        registry
            .command(command)
            .map(|command| command.bindings_for(platform).collect())
            .unwrap_or_default()
    }

    /// Every problem of the effective keymap on `platform`: unknown ids
    /// first, then duplicates and reserved chords in precedence order (the
    /// defaults in table order, then the overrides in set order, so the last
    /// name in a duplicate is the chord that wins).
    pub fn conflicts(&self, registry: &CommandRegistry, platform: Platform) -> Vec<Conflict> {
        let mut conflicts = Vec::new();
        for entry in &self.entries {
            if registry.command(&entry.command).is_none() {
                conflicts.push(Conflict::UnknownCommand {
                    command: entry.command.clone(),
                });
            }
        }

        let mut seen: Vec<(KeyChord, String)> = Vec::new();
        // The defaults first, in table order, for commands the keymap does not
        // override.
        for command in registry.commands() {
            let overridden = self
                .entries
                .binary_search_by(|entry| entry.command.as_str().cmp(command.id.as_str()))
                .is_ok();
            if overridden {
                continue;
            }
            for chord in command.bindings_for(platform) {
                record_binding(
                    chord,
                    command.id.as_str(),
                    platform,
                    &mut seen,
                    &mut conflicts,
                );
            }
        }
        // Then the overrides, in the order they were set: the last one wins.
        // Unknown ids are included, so their chords are checked too.
        for entry in self.entries_in_set_order() {
            for chord in &entry.chords {
                record_binding(*chord, &entry.command, platform, &mut seen, &mut conflicts);
            }
        }
        conflicts
    }
}
