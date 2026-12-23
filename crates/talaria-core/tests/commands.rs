// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The command registry's table, key labels, lookups, conflict detection and keymap.

use talaria_core::{
    Binding, COMMAND_REGISTRY, Command, CommandGroup, CommandRegistry, Conflict, Key, KeyChord,
    Keymap, MAX_CHORDS_PER_COMMAND, MAX_COMMAND_ID_BYTES, MAX_KEYMAP_ENTRIES, Modifiers, Platform,
    Platforms,
};

const fn chord(key: Key, modifiers: Modifiers) -> KeyChord {
    KeyChord::new(key, modifiers)
}

/// Commands that deliberately have no default chord.
const UNBOUND_BY_DESIGN: &[&str] = &[
    "tab.duplicate",
    "session.restore-previous",
    "view.exit-fullscreen",
];

/// Every `ShortcutAction` variant of `apps/mercury-desktop/src/shortcuts.rs` and the command ids
/// it expands to. `talaria-core` cannot depend on the desktop, so the variants are listed by
/// hand: when one is added, add it here (and its row in `COMMANDS`), or the surface test fails.
const SHORTCUT_SURFACE: &[(&str, &[&str])] = &[
    ("NewTab", &["tab.new"]),
    ("CloseTab", &["tab.close"]),
    ("NextTab", &["tab.next"]),
    ("PreviousTab", &["tab.previous"]),
    (
        "SelectTab",
        &[
            "tab.select.1",
            "tab.select.2",
            "tab.select.3",
            "tab.select.4",
            "tab.select.5",
            "tab.select.6",
            "tab.select.7",
            "tab.select.8",
        ],
    ),
    ("SelectLastTab", &["tab.select.last"]),
    ("Back", &["nav.back"]),
    ("Forward", &["nav.forward"]),
    ("Reload", &["nav.reload"]),
    ("FocusAddressBar", &["nav.focus-address"]),
    ("ZoomIn", &["view.zoom-in"]),
    ("ZoomOut", &["view.zoom-out"]),
    ("ZoomReset", &["view.zoom-reset"]),
    ("Quit", &["app.quit"]),
    ("ExitFullscreen", &["view.exit-fullscreen"]),
    ("SavePage", &["downloads.save-page"]),
    ("ShowDownloads", &["downloads.show"]),
    ("ShowSettings", &["app.settings"]),
    ("SearchTabs", &["tab.search"]),
    ("MoveTabLeft", &["tab.move-left"]),
    ("MoveTabRight", &["tab.move-right"]),
    ("ShowBrowserMenu", &["nav.browser-menu"]),
    ("ShowHistory", &["history.show"]),
    ("ClearBrowsingData", &["history.clear-data"]),
    ("BookmarkPage", &["bookmark.page"]),
    ("ToggleBookmarksBar", &["bookmark.toggle-bar"]),
    ("ShowBookmarksManager", &["bookmark.manager"]),
    ("ReopenClosedTab", &["tab.reopen-closed"]),
    ("DuplicateTab", &["tab.duplicate"]),
    ("RestorePreviousSession", &["session.restore-previous"]),
    ("ToggleMute", &["media.toggle-mute"]),
    ("Find", &["find.open"]),
    ("FindNext", &["find.next"]),
    ("FindPrevious", &["find.previous"]),
    ("ViewSource", &["view.source"]),
];

#[test]
fn the_table_has_unique_ids_and_complete_rows() {
    let mut ids: Vec<&str> = COMMAND_REGISTRY
        .commands()
        .iter()
        .map(|command| command.id.as_str())
        .collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count, "command ids are unique");

    for command in COMMAND_REGISTRY.commands() {
        let id = command.id.as_str();
        assert!(!command.title.is_empty(), "{id} has a title");
        assert_eq!(
            command.title,
            command.title.trim(),
            "{id}'s title has no stray space"
        );
        let mut title = command.title.chars();
        assert!(
            title.next().is_some_and(char::is_uppercase),
            "{id}'s title starts uppercase"
        );
        assert!(
            title.any(char::is_lowercase),
            "{id}'s title is sentence case"
        );
        assert!(
            !command.bindings.is_empty() || UNBOUND_BY_DESIGN.contains(&id),
            "{id} binds something or is deliberately unbound"
        );
        for binding in command.bindings {
            assert!(
                !binding.chord.label(Platform::MacOs).is_empty(),
                "{id} has a label"
            );
            match binding.platforms {
                Platforms::Both => assert!(
                    binding.platforms.includes(Platform::MacOs)
                        && binding.platforms.includes(Platform::Other),
                    "{id} binds both platforms"
                ),
                Platforms::MacOs => assert!(
                    binding.platforms.includes(Platform::MacOs)
                        && !binding.platforms.includes(Platform::Other),
                    "{id} binds macOS only"
                ),
                Platforms::Other => assert!(
                    binding.platforms.includes(Platform::Other)
                        && !binding.platforms.includes(Platform::MacOs),
                    "{id} binds other platforms only"
                ),
            }
            if let Key::Character(character) = binding.chord.key {
                assert_eq!(
                    character,
                    character.to_ascii_lowercase(),
                    "{id}'s character key is lowercase and unshifted"
                );
                assert!(
                    !character.is_whitespace(),
                    "{id}'s character key is not whitespace"
                );
            }
        }
    }
}

#[test]
fn the_commands_module_is_public() {
    // The plan's consumers import `talaria_core::commands::{…}`, not only the root re-exports.
    let registry: talaria_core::commands::CommandRegistry =
        talaria_core::commands::COMMAND_REGISTRY;
    assert!(registry.command("tab.new").is_some());
}

#[test]
fn the_current_shortcut_surface_is_in_the_table() {
    // One entry per ShortcutAction variant; SelectTab expands to eight rows.
    assert_eq!(SHORTCUT_SURFACE.len(), 35, "every action variant is listed");
    for (action, ids) in SHORTCUT_SURFACE {
        for id in *ids {
            assert!(
                COMMAND_REGISTRY.command(id).is_some(),
                "{action} -> {id} is missing"
            );
        }
    }
}

/// The exact default chords of every row, so a changed or dropped chord fails. This is the
/// old `shortcuts.rs` table as data; keep it in step with `COMMANDS` deliberately, never by
/// copying a failure.
#[test]
fn real_rows_keep_their_default_chords() {
    const EXPECTED: &[(&str, &[Binding])] = &[
        (
            "app.quit",
            &[
                Binding::mac(chord(Key::Character('q'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('q'), Modifiers::CONTROL)),
            ],
        ),
        (
            "app.settings",
            &[
                Binding::mac(chord(Key::Character(','), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character(','), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.new",
            &[
                Binding::mac(chord(Key::Character('t'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('t'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.close",
            &[
                Binding::mac(chord(Key::Character('w'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('w'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.next",
            &[
                Binding::both(chord(Key::Tab, Modifiers::CONTROL)),
                Binding::mac(chord(
                    Key::Character(']'),
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(Key::PageDown, Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.previous",
            &[
                Binding::both(chord(Key::Tab, Modifiers::CONTROL.union(Modifiers::SHIFT))),
                Binding::mac(chord(
                    Key::Character('['),
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(Key::PageUp, Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.select.1",
            &[
                Binding::mac(chord(Key::Character('1'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('1'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.select.2",
            &[
                Binding::mac(chord(Key::Character('2'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('2'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.select.3",
            &[
                Binding::mac(chord(Key::Character('3'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('3'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.select.4",
            &[
                Binding::mac(chord(Key::Character('4'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('4'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.select.5",
            &[
                Binding::mac(chord(Key::Character('5'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('5'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.select.6",
            &[
                Binding::mac(chord(Key::Character('6'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('6'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.select.7",
            &[
                Binding::mac(chord(Key::Character('7'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('7'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.select.8",
            &[
                Binding::mac(chord(Key::Character('8'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('8'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.select.last",
            &[
                Binding::mac(chord(Key::Character('9'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('9'), Modifiers::CONTROL)),
            ],
        ),
        (
            "tab.move-left",
            &[Binding::other(chord(
                Key::PageUp,
                Modifiers::CONTROL.union(Modifiers::SHIFT),
            ))],
        ),
        (
            "tab.move-right",
            &[Binding::other(chord(
                Key::PageDown,
                Modifiers::CONTROL.union(Modifiers::SHIFT),
            ))],
        ),
        (
            "tab.search",
            &[
                Binding::mac(chord(
                    Key::Character('a'),
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(
                    Key::Character('a'),
                    Modifiers::CONTROL.union(Modifiers::SHIFT),
                )),
            ],
        ),
        ("tab.duplicate", &[]),
        (
            "tab.reopen-closed",
            &[
                Binding::mac(chord(
                    Key::Character('t'),
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(
                    Key::Character('t'),
                    Modifiers::CONTROL.union(Modifiers::SHIFT),
                )),
            ],
        ),
        ("session.restore-previous", &[]),
        (
            "nav.back",
            &[
                Binding::mac(chord(Key::Character('['), Modifiers::PRIMARY)),
                Binding::mac(chord(Key::ArrowLeft, Modifiers::PRIMARY)),
                Binding::other(chord(Key::ArrowLeft, Modifiers::ALT)),
            ],
        ),
        (
            "nav.forward",
            &[
                Binding::mac(chord(Key::Character(']'), Modifiers::PRIMARY)),
                Binding::mac(chord(Key::ArrowRight, Modifiers::PRIMARY)),
                Binding::other(chord(Key::ArrowRight, Modifiers::ALT)),
            ],
        ),
        (
            "nav.reload",
            &[
                Binding::mac(chord(Key::Character('r'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('r'), Modifiers::CONTROL)),
                Binding::other(chord(Key::Function(5), Modifiers::NONE)),
            ],
        ),
        (
            "nav.focus-address",
            &[
                Binding::mac(chord(Key::Character('l'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('l'), Modifiers::CONTROL)),
                Binding::other(chord(Key::Character('d'), Modifiers::ALT)),
            ],
        ),
        (
            "nav.browser-menu",
            &[
                Binding::other(chord(Key::Character('f'), Modifiers::ALT)),
                Binding::other(chord(Key::Character('e'), Modifiers::ALT)),
                Binding::other(chord(Key::Function(10), Modifiers::NONE)),
            ],
        ),
        (
            "view.zoom-in",
            &[
                Binding::mac(chord(Key::Character('='), Modifiers::PRIMARY)),
                Binding::mac(chord(
                    Key::Character('='),
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(Key::Character('='), Modifiers::CONTROL)),
                Binding::other(chord(
                    Key::Character('='),
                    Modifiers::CONTROL.union(Modifiers::SHIFT),
                )),
            ],
        ),
        (
            "view.zoom-out",
            &[
                Binding::mac(chord(Key::Character('-'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('-'), Modifiers::CONTROL)),
            ],
        ),
        (
            "view.zoom-reset",
            &[
                Binding::mac(chord(Key::Character('0'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('0'), Modifiers::CONTROL)),
            ],
        ),
        (
            "view.source",
            &[
                Binding::mac(chord(
                    Key::Character('u'),
                    Modifiers::PRIMARY.union(Modifiers::ALT),
                )),
                Binding::other(chord(Key::Character('u'), Modifiers::CONTROL)),
            ],
        ),
        ("view.exit-fullscreen", &[]),
        (
            "history.show",
            &[
                Binding::mac(chord(Key::Character('y'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('h'), Modifiers::CONTROL)),
            ],
        ),
        (
            "history.clear-data",
            &[
                Binding::mac(chord(
                    Key::Backspace,
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(
                    Key::Delete,
                    Modifiers::CONTROL.union(Modifiers::SHIFT),
                )),
            ],
        ),
        (
            "bookmark.page",
            &[
                Binding::mac(chord(Key::Character('d'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('d'), Modifiers::CONTROL)),
            ],
        ),
        (
            "bookmark.toggle-bar",
            &[
                Binding::mac(chord(
                    Key::Character('b'),
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(
                    Key::Character('b'),
                    Modifiers::CONTROL.union(Modifiers::SHIFT),
                )),
            ],
        ),
        (
            "bookmark.manager",
            &[
                Binding::mac(chord(
                    Key::Character('b'),
                    Modifiers::PRIMARY.union(Modifiers::ALT),
                )),
                Binding::other(chord(
                    Key::Character('o'),
                    Modifiers::CONTROL.union(Modifiers::SHIFT),
                )),
            ],
        ),
        (
            "media.toggle-mute",
            &[
                Binding::mac(chord(
                    Key::Character('m'),
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(Key::Character('m'), Modifiers::CONTROL)),
            ],
        ),
        (
            "find.open",
            &[
                Binding::mac(chord(Key::Character('f'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('f'), Modifiers::CONTROL)),
            ],
        ),
        (
            "find.next",
            &[
                Binding::mac(chord(Key::Character('g'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('g'), Modifiers::CONTROL)),
                Binding::other(chord(Key::Function(3), Modifiers::NONE)),
            ],
        ),
        (
            "find.previous",
            &[
                Binding::mac(chord(
                    Key::Character('g'),
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(
                    Key::Character('g'),
                    Modifiers::CONTROL.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(Key::Function(3), Modifiers::SHIFT)),
            ],
        ),
        (
            "downloads.save-page",
            &[
                Binding::mac(chord(Key::Character('s'), Modifiers::PRIMARY)),
                Binding::other(chord(Key::Character('s'), Modifiers::CONTROL)),
            ],
        ),
        (
            "downloads.show",
            &[
                Binding::mac(chord(
                    Key::Character('j'),
                    Modifiers::PRIMARY.union(Modifiers::SHIFT),
                )),
                Binding::other(chord(Key::Character('j'), Modifiers::CONTROL)),
            ],
        ),
    ];

    assert_eq!(
        EXPECTED.len(),
        COMMAND_REGISTRY.commands().len(),
        "every row is pinned"
    );
    for &(id, bindings) in EXPECTED {
        let command = COMMAND_REGISTRY
            .command(id)
            .unwrap_or_else(|| panic!("{id} is missing"));
        assert_eq!(command.bindings, bindings, "{id} keeps its default chords");
    }
}

#[test]
fn every_row_is_found_by_id() {
    for command in COMMAND_REGISTRY.commands() {
        assert_eq!(COMMAND_REGISTRY.command(command.id.as_str()), Some(command));
    }
    assert_eq!(COMMAND_REGISTRY.command("no.such.command"), None);
}

#[test]
fn platform_filtering_decides_who_owns_a_chord() {
    // PRIMARY means Ctrl off macOS, so a macOS-only chord is probed with one that has no
    // Ctrl counterpart: ⌘Y is history.show, and nothing on Other is Ctrl+Y.
    let mac_only = chord(Key::Character('y'), Modifiers::PRIMARY);
    let both = chord(Key::Tab, Modifiers::CONTROL);
    assert_eq!(
        COMMAND_REGISTRY
            .chord_owner(Platform::MacOs, mac_only)
            .map(|command| command.id.as_str()),
        Some("history.show")
    );
    assert_eq!(
        COMMAND_REGISTRY.chord_owner(Platform::Other, mac_only),
        None
    );
    assert_eq!(
        COMMAND_REGISTRY
            .chord_owner(Platform::MacOs, both)
            .map(|command| command.id.as_str()),
        Some("tab.next")
    );
    assert_eq!(
        COMMAND_REGISTRY
            .chord_owner(Platform::Other, both)
            .map(|command| command.id.as_str()),
        Some("tab.next")
    );
}

#[test]
fn labels_use_mac_symbols_or_words() {
    let palette = KeyChord::new(
        Key::Character('p'),
        Modifiers::PRIMARY.union(Modifiers::SHIFT),
    );
    assert_eq!(palette.label(Platform::MacOs), "⇧⌘P");
    assert_eq!(palette.label(Platform::Other), "Ctrl+Shift+P");

    let tab = KeyChord::new(Key::Tab, Modifiers::CONTROL);
    assert_eq!(tab.label(Platform::MacOs), "⌃Tab");
    assert_eq!(tab.label(Platform::Other), "Ctrl+Tab");

    assert_eq!(Key::PageDown.label(), "Page Down");
    assert_eq!(
        KeyChord::new(Key::Function(5), Modifiers::NONE).label(Platform::MacOs),
        "F5"
    );
}

#[test]
fn primary_and_control_are_the_same_key_off_macos() {
    let primary_t = chord(Key::Character('t'), Modifiers::PRIMARY);
    let control_t = chord(Key::Character('t'), Modifiers::CONTROL);
    assert_eq!(
        primary_t.label(Platform::Other),
        control_t.label(Platform::Other),
        "the label folds the alias"
    );
    assert_ne!(
        primary_t.label(Platform::MacOs),
        control_t.label(Platform::MacOs),
        "⌘ and ⌃ are different keys on macOS"
    );

    static COMMANDS: &[Command] = &[
        Command::new(
            "a.control",
            "Control",
            CommandGroup::Tabs,
            &[],
            &[Binding::other(chord(
                Key::Character('t'),
                Modifiers::CONTROL,
            ))],
        ),
        Command::new(
            "a.primary",
            "Primary",
            CommandGroup::Tabs,
            &[],
            &[Binding::other(chord(
                Key::Character('t'),
                Modifiers::PRIMARY,
            ))],
        ),
    ];
    let registry = CommandRegistry::new(COMMANDS);
    assert_eq!(registry.conflicts(Platform::MacOs), Vec::new());
    assert_eq!(
        registry.conflicts(Platform::Other),
        vec![Conflict::DuplicateChord {
            chord: control_t,
            first: "a.control".to_owned(),
            second: "a.primary".to_owned(),
        }]
    );
    assert_eq!(
        registry
            .chord_owner(Platform::Other, primary_t)
            .map(|command| command.id.as_str()),
        Some("a.control")
    );
}

#[test]
fn a_duplicate_chord_between_two_commands_is_a_conflict() {
    static COMMANDS: &[Command] = &[
        Command::new(
            "a.one",
            "One",
            CommandGroup::Tabs,
            &[],
            &[Binding::both(chord(
                Key::Character('k'),
                Modifiers::PRIMARY,
            ))],
        ),
        Command::new(
            "a.two",
            "Two",
            CommandGroup::Tabs,
            &[],
            &[Binding::both(chord(
                Key::Character('k'),
                Modifiers::PRIMARY,
            ))],
        ),
    ];
    let registry = CommandRegistry::new(COMMANDS);
    assert_eq!(
        registry.conflicts(Platform::MacOs),
        vec![Conflict::DuplicateChord {
            chord: chord(Key::Character('k'), Modifiers::PRIMARY),
            first: "a.one".to_owned(),
            second: "a.two".to_owned(),
        }]
    );
}

#[test]
fn a_duplicate_within_one_command_is_a_conflict() {
    static COMMANDS: &[Command] = &[Command::new(
        "a.one",
        "One",
        CommandGroup::Tabs,
        &[],
        &[
            Binding::mac(chord(Key::Character('k'), Modifiers::PRIMARY)),
            Binding::mac(chord(Key::Character('k'), Modifiers::PRIMARY)),
        ],
    )];
    let registry = CommandRegistry::new(COMMANDS);
    assert_eq!(
        registry.conflicts(Platform::MacOs),
        vec![Conflict::DuplicateChord {
            chord: chord(Key::Character('k'), Modifiers::PRIMARY),
            first: "a.one".to_owned(),
            second: "a.one".to_owned(),
        }]
    );
}

#[test]
fn a_reserved_chord_is_reported_with_its_owner() {
    static COMMANDS: &[Command] = &[Command::new(
        "a.spotlight",
        "Spotlight",
        CommandGroup::App,
        &[],
        &[Binding::mac(chord(Key::Space, Modifiers::PRIMARY))],
    )];
    let registry = CommandRegistry::new(COMMANDS);
    assert_eq!(
        registry.conflicts(Platform::MacOs),
        vec![Conflict::ReservedChord {
            chord: chord(Key::Space, Modifiers::PRIMARY),
            command: "a.spotlight".to_owned(),
            owner: "Spotlight",
        }]
    );
    assert!(registry.conflicts(Platform::Other).is_empty());
}

#[test]
fn a_reserved_chord_has_no_command_owner() {
    static COMMANDS: &[Command] = &[Command::new(
        "a.spotlight",
        "Spotlight",
        CommandGroup::App,
        &[],
        &[Binding::mac(chord(Key::Space, Modifiers::PRIMARY))],
    )];
    let registry = CommandRegistry::new(COMMANDS);
    let spotlight = chord(Key::Space, Modifiers::PRIMARY);
    assert_eq!(registry.chord_owner(Platform::MacOs, spotlight), None);
    assert_eq!(
        CommandRegistry::reserved_owner(Platform::MacOs, spotlight).map(|reserved| reserved.owner),
        Some("Spotlight")
    );
    assert_eq!(
        CommandRegistry::reserved_owner(Platform::Other, spotlight),
        None
    );
}

#[test]
fn the_real_table_has_no_conflicts_on_either_platform() {
    assert_eq!(COMMAND_REGISTRY.conflicts(Platform::MacOs), Vec::new());
    assert_eq!(COMMAND_REGISTRY.conflicts(Platform::Other), Vec::new());
}

#[test]
fn a_keymap_override_conflicts_with_a_default() {
    let mut keymap = Keymap::new();
    keymap.set(
        "tab.close",
        vec![chord(Key::Character('t'), Modifiers::PRIMARY)],
    );
    let conflicts = keymap.conflicts(&COMMAND_REGISTRY, Platform::MacOs);
    assert!(
        conflicts.contains(&Conflict::DuplicateChord {
            chord: chord(Key::Character('t'), Modifiers::PRIMARY),
            first: "tab.new".to_owned(),
            second: "tab.close".to_owned(),
        }),
        "{conflicts:?}"
    );
}

#[test]
fn two_overrides_on_one_chord_conflict() {
    let mut keymap = Keymap::new();
    let key = chord(Key::Character('k'), Modifiers::PRIMARY);
    keymap.set("tab.new", vec![key]);
    keymap.set("tab.close", vec![key]);
    let conflicts = keymap.conflicts(&COMMAND_REGISTRY, Platform::MacOs);
    assert!(
        conflicts.contains(&Conflict::DuplicateChord {
            chord: key,
            first: "tab.new".to_owned(),
            second: "tab.close".to_owned(),
        }),
        "{conflicts:?}"
    );
}

#[test]
fn a_later_override_wins_and_is_reported_last() {
    let mut keymap = Keymap::new();
    let key = chord(Key::Character('k'), Modifiers::PRIMARY);
    keymap.set("tab.close", vec![key]);
    keymap.set("tab.new", vec![key]);

    let order: Vec<&str> = keymap
        .entries_in_set_order()
        .into_iter()
        .map(|entry| entry.command.as_str())
        .collect();
    assert_eq!(order, ["tab.close", "tab.new"], "set order is kept");

    let conflicts = keymap.conflicts(&COMMAND_REGISTRY, Platform::MacOs);
    assert_eq!(
        conflicts.last(),
        Some(&Conflict::DuplicateChord {
            chord: key,
            first: "tab.close".to_owned(),
            second: "tab.new".to_owned(),
        }),
        "the last set chord is the winner, not the first row"
    );
}

#[test]
fn an_override_is_later_than_every_default() {
    let mut keymap = Keymap::new();
    let close = chord(Key::Character('w'), Modifiers::PRIMARY);
    // tab.new is the first row; give it the chord of the later tab.close default.
    keymap.set("tab.new", vec![close]);
    let conflicts = keymap.conflicts(&COMMAND_REGISTRY, Platform::MacOs);
    assert!(
        conflicts.contains(&Conflict::DuplicateChord {
            chord: close,
            first: "tab.close".to_owned(),
            second: "tab.new".to_owned(),
        }),
        "the override is applied after the defaults: {conflicts:?}"
    );
}

#[test]
fn the_keymap_enforces_its_limits() {
    let key = chord(Key::Character('k'), Modifiers::PRIMARY);
    let mut keymap = Keymap::new();
    keymap.set("tab.new", vec![key; MAX_CHORDS_PER_COMMAND + 1]);
    assert_eq!(
        keymap
            .chords(&COMMAND_REGISTRY, "tab.new", Platform::MacOs)
            .len(),
        MAX_CHORDS_PER_COMMAND
    );

    let long_id = "x".repeat(MAX_COMMAND_ID_BYTES + 1);
    keymap.set(long_id.clone(), vec![key]);
    assert!(
        keymap
            .entries()
            .iter()
            .all(|entry| entry.command != long_id)
    );

    for index in 0..=MAX_KEYMAP_ENTRIES {
        keymap.set(format!("future.{index:04}"), Vec::new());
    }
    assert_eq!(keymap.entries().len(), MAX_KEYMAP_ENTRIES);
}

#[test]
fn an_unknown_keymap_entry_still_conflicts_on_its_chord() {
    let mut keymap = Keymap::new();
    let key = chord(Key::Character('t'), Modifiers::PRIMARY);
    keymap.set("from.the.future", vec![key]);
    let conflicts = keymap.conflicts(&COMMAND_REGISTRY, Platform::MacOs);
    assert!(conflicts.contains(&Conflict::UnknownCommand {
        command: "from.the.future".to_owned(),
    }));
    assert!(
        conflicts.contains(&Conflict::DuplicateChord {
            chord: key,
            first: "tab.new".to_owned(),
            second: "from.the.future".to_owned(),
        }),
        "{conflicts:?}"
    );

    let mut keymap = Keymap::new();
    keymap.set(
        "from.the.future",
        vec![chord(Key::Space, Modifiers::PRIMARY)],
    );
    let conflicts = keymap.conflicts(&COMMAND_REGISTRY, Platform::MacOs);
    assert!(
        conflicts.contains(&Conflict::ReservedChord {
            chord: chord(Key::Space, Modifiers::PRIMARY),
            command: "from.the.future".to_owned(),
            owner: "Spotlight",
        }),
        "{conflicts:?}"
    );
}

#[test]
fn a_keymap_override_replaces_then_restores_the_defaults() {
    let mut keymap = Keymap::new();
    let default = keymap.chords(&COMMAND_REGISTRY, "tab.new", Platform::MacOs);
    assert_eq!(
        default,
        vec![chord(Key::Character('t'), Modifiers::PRIMARY)]
    );

    let rebound = chord(Key::Character('n'), Modifiers::PRIMARY);
    keymap.set("tab.new", vec![rebound]);
    assert_eq!(
        keymap.chords(&COMMAND_REGISTRY, "tab.new", Platform::MacOs),
        vec![rebound]
    );

    keymap.remove("tab.new");
    assert_eq!(
        keymap.chords(&COMMAND_REGISTRY, "tab.new", Platform::MacOs),
        default
    );
}

#[test]
fn a_keymap_entry_can_unbind_a_command() {
    let mut keymap = Keymap::new();
    keymap.set("tab.new", Vec::new());
    assert_eq!(
        keymap.chords(&COMMAND_REGISTRY, "tab.new", Platform::MacOs),
        Vec::new()
    );
    assert!(
        keymap
            .conflicts(&COMMAND_REGISTRY, Platform::MacOs)
            .is_empty()
    );
    keymap.reset();
    assert!(keymap.entries().is_empty());
}

#[test]
fn an_unknown_command_in_the_keymap_is_kept_and_reported() {
    let mut keymap = Keymap::new();
    keymap.set(
        "from.the.future",
        vec![chord(Key::Character('k'), Modifiers::PRIMARY)],
    );
    assert_eq!(keymap.entries()[0].command, "from.the.future");
    assert!(
        keymap
            .conflicts(&COMMAND_REGISTRY, Platform::MacOs)
            .contains(&Conflict::UnknownCommand {
                command: "from.the.future".to_owned(),
            })
    );
}
