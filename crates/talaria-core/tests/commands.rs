// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The command registry's table, key labels, lookups, conflict detection and keymap.

use talaria_core::{
    Binding, COMMAND_REGISTRY, Command, CommandGroup, CommandRegistry, Conflict, Key, KeyChord,
    Keymap, Modifiers, Platform,
};

const fn chord(key: Key, modifiers: Modifiers) -> KeyChord {
    KeyChord::new(key, modifiers)
}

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
        assert!(
            !command.title.is_empty(),
            "{} has a title",
            command.id.as_str()
        );
        for binding in command.bindings {
            assert!(!binding.chord.label(Platform::MacOs).is_empty());
            assert!(
                binding.platforms.includes(Platform::MacOs)
                    || binding.platforms.includes(Platform::Other),
                "{} binds something",
                command.id.as_str()
            );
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
    let expected = [
        "app.quit",
        "app.settings",
        "tab.new",
        "tab.close",
        "tab.next",
        "tab.previous",
        "tab.select.1",
        "tab.select.2",
        "tab.select.3",
        "tab.select.4",
        "tab.select.5",
        "tab.select.6",
        "tab.select.7",
        "tab.select.8",
        "tab.select.last",
        "tab.move-left",
        "tab.move-right",
        "tab.search",
        "tab.duplicate",
        "tab.reopen-closed",
        "session.restore-previous",
        "nav.back",
        "nav.forward",
        "nav.reload",
        "nav.focus-address",
        "nav.browser-menu",
        "view.zoom-in",
        "view.zoom-out",
        "view.zoom-reset",
        "view.exit-fullscreen",
        "history.show",
        "history.clear-data",
        "bookmark.page",
        "bookmark.toggle-bar",
        "bookmark.manager",
        "media.toggle-mute",
        "find.open",
        "find.next",
        "find.previous",
        "downloads.save-page",
        "downloads.show",
    ];
    for id in expected {
        assert!(COMMAND_REGISTRY.command(id).is_some(), "{id} is missing");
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
    let mac_only = chord(Key::Character('t'), Modifiers::PRIMARY);
    let both = chord(Key::Tab, Modifiers::CONTROL);
    assert_eq!(
        COMMAND_REGISTRY
            .chord_owner(Platform::MacOs, mac_only)
            .map(|command| command.id.as_str()),
        Some("tab.new")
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
