// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The saved workspace section: serde, bounds, settled names and icons, references, Essentials
//! and counters.

use mercury_workspaces::{
    EssentialSnapshot, MAX_ESSENTIALS, MAX_WORKSPACE_ICON_BYTES, MAX_WORKSPACE_ID, MAX_WORKSPACES,
    WorkspaceSnapshot, WorkspacesSection,
};

fn workspace(id: u64, name: &str) -> WorkspaceSnapshot {
    WorkspaceSnapshot {
        id,
        name: name.to_owned(),
        icon: "circle".to_owned(),
        active_tab: None,
    }
}

fn essential(id: u64, url: &str, title: &str) -> EssentialSnapshot {
    EssentialSnapshot {
        id,
        home_url: url.to_owned(),
        title: title.to_owned(),
    }
}

/// A section with tab `i` in workspace `tab_workspaces[i]`.
fn section(workspaces: Vec<WorkspaceSnapshot>, tab_workspaces: Vec<u64>) -> WorkspacesSection {
    WorkspacesSection {
        active: workspaces.first().map_or(0, |workspace| workspace.id),
        next_workspace_id: workspaces.iter().map(|w| w.id).max().map_or(1, |id| id + 1),
        workspaces,
        tab_workspaces,
        ..WorkspacesSection::default()
    }
}

fn settled(section: &WorkspacesSection, tab_count: usize) -> WorkspacesSection {
    section.sanitized(tab_count)
}

#[test]
fn an_empty_section_is_empty() {
    assert!(WorkspacesSection::default().is_empty());
    assert_eq!(
        settled(&WorkspacesSection::default(), 0),
        WorkspacesSection::default()
    );

    let one = section(vec![workspace(1, "One")], vec![1]);
    assert!(!one.is_empty());
    let clean = settled(&one, 1);
    assert_eq!(clean.workspaces[0].active_tab, Some(0));
    assert_eq!(settled(&clean, 1), clean, "a clean section is unchanged");
}

#[test]
fn a_section_survives_a_serde_round_trip() {
    let original = WorkspacesSection {
        workspaces: vec![
            WorkspaceSnapshot {
                id: 3,
                name: "Work \u{1f4bc}".to_owned(),
                icon: "briefcase".to_owned(),
                active_tab: Some(2),
            },
            workspace(9, "Play"),
        ],
        essentials: vec![essential(4, "https://example.com/", "Example")],
        tab_workspaces: vec![3, 9, 3],
        active: 9,
        next_workspace_id: 10,
        next_essential_id: 5,
    };

    let json = serde_json::to_string(&original).expect("serialise");
    let back: WorkspacesSection = serde_json::from_str(&json).expect("deserialise");

    assert_eq!(back, original);
}

#[test]
fn a_repeated_workspace_id_keeps_the_first() {
    let dirty = section(
        vec![
            workspace(7, "First"),
            workspace(7, "Second"),
            workspace(8, "Third"),
        ],
        vec![7, 7, 8],
    );

    let clean = settled(&dirty, 3);

    let names: Vec<&str> = clean.workspaces.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names, vec!["First", "Third"]);
    assert_eq!(clean.tab_workspaces, vec![7, 7, 8]);
}

#[test]
fn duplicates_are_deduped_before_the_cut() {
    let mut workspaces = vec![workspace(1, "first"), workspace(1, "again")];
    workspaces.extend((2..=(MAX_WORKSPACES as u64)).map(|id| workspace(id, &format!("w{id}"))));

    let clean = settled(&section(workspaces, Vec::new()), 0);

    assert_eq!(clean.workspaces.len(), MAX_WORKSPACES);
    assert_eq!(
        clean.workspaces.last().map(|workspace| workspace.id),
        Some(MAX_WORKSPACES as u64),
        "a duplicate early on does not cost a later workspace"
    );
}

#[test]
fn a_workspace_id_out_of_range_is_dropped() {
    let dirty = section(
        vec![
            workspace(1, "One"),
            workspace(MAX_WORKSPACE_ID + 1, "Too big"),
            workspace(MAX_WORKSPACE_ID, "Last"),
        ],
        vec![1, MAX_WORKSPACE_ID + 1, MAX_WORKSPACE_ID],
    );

    let clean = settled(&dirty, 3);

    let ids: Vec<u64> = clean.workspaces.iter().map(|w| w.id).collect();
    assert_eq!(ids, vec![1, MAX_WORKSPACE_ID]);
    assert_eq!(clean.tab_workspaces, vec![1, 1, MAX_WORKSPACE_ID]);
    assert_eq!(clean.next_workspace_id, MAX_WORKSPACE_ID);
}

#[test]
fn a_zero_tab_workspace_stays_unassigned() {
    let clean = settled(&section(vec![workspace(1, "One")], vec![0, 1]), 2);

    assert_eq!(clean.tab_workspaces, vec![0, 1]);
}

#[test]
fn sixty_five_workspaces_are_cut_to_sixty_four() {
    let workspaces: Vec<WorkspaceSnapshot> = (1..=65)
        .map(|id| workspace(id, &format!("w{id}")))
        .collect();

    let clean = settled(&section(workspaces, Vec::new()), 0);

    assert_eq!(clean.workspaces.len(), MAX_WORKSPACES);
    assert_eq!(clean.workspaces[63].id, 64);
}

#[test]
fn names_are_settled_and_empty_ones_are_numbered() {
    let dirty = section(
        vec![
            workspace(1, "  Work \t "),
            workspace(2, ""),
            workspace(3, "   "),
            workspace(4, "\u{7}\n"),
            workspace(5, &"a".repeat(70)),
        ],
        Vec::new(),
    );

    let clean = settled(&dirty, 0);

    let names: Vec<&str> = clean.workspaces.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names[0], "Work");
    assert_eq!(names[1], "Workspace 2");
    assert_eq!(names[2], "Workspace 3");
    assert_eq!(names[3], "Workspace 4");
    assert_eq!(names[4], "a".repeat(64));
}

#[test]
fn icons_keep_lower_case_names_and_hyphens_only() {
    let icon = |raw: &str| {
        settled(
            &section(
                vec![WorkspaceSnapshot {
                    icon: raw.to_owned(),
                    ..workspace(1, "g")
                }],
                Vec::new(),
            ),
            0,
        )
        .workspaces[0]
            .icon
            .clone()
    };

    for (raw, expected) in [
        ("briefcase", "briefcase"),
        ("Briefcase", "briefcase"),
        ("BRIEFCASE", "briefcase"),
        ("a-b", "a-b"),
        ("-", "-"),
        ("", ""),
        ("a_b", ""),
        ("a b", ""),
        ("circle ", ""),
        ("circlé", ""),
    ] {
        assert_eq!(icon(raw), expected, "{raw:?}");
    }
    assert_eq!(icon(&"a".repeat(MAX_WORKSPACE_ICON_BYTES)), "a".repeat(16));
    assert_eq!(icon(&"a".repeat(MAX_WORKSPACE_ICON_BYTES + 1)), "");
}

#[test]
fn the_active_tab_must_belong_to_its_workspace() {
    let dirty = WorkspacesSection {
        workspaces: vec![
            WorkspaceSnapshot {
                active_tab: Some(1),
                ..workspace(1, "One")
            },
            WorkspaceSnapshot {
                active_tab: Some(1),
                ..workspace(2, "Two")
            },
            WorkspaceSnapshot {
                active_tab: Some(9),
                ..workspace(3, "Three")
            },
        ],
        tab_workspaces: vec![1, 2],
        ..WorkspacesSection::default()
    };

    let clean = settled(&dirty, 2);

    assert_eq!(
        clean.workspaces[0].active_tab,
        Some(0),
        "tab 0 is its first tab"
    );
    assert_eq!(clean.workspaces[1].active_tab, Some(1));
    assert_eq!(clean.workspaces[2].active_tab, None, "it has no tab");
}

#[test]
fn tab_workspaces_are_cut_to_the_tabs_and_point_at_a_kept_workspace() {
    let clean = settled(
        &section(
            vec![workspace(1, "One"), workspace(2, "Two")],
            vec![1, 99, 2, 2],
        ),
        3,
    );

    assert_eq!(clean.tab_workspaces, vec![1, 1, 2]);
    assert_eq!(clean.active, 1);
}

#[test]
fn a_section_without_workspaces_drops_its_tab_ids() {
    let clean = settled(
        &WorkspacesSection {
            tab_workspaces: vec![3, 3],
            active: 3,
            next_workspace_id: 4,
            ..WorkspacesSection::default()
        },
        2,
    );

    assert!(clean.tab_workspaces.is_empty());
    assert_eq!(clean.active, 0);
    assert_eq!(clean.next_workspace_id, 4, "the counter is kept");
}

#[test]
fn a_bad_essential_url_drops_the_pin() {
    let dirty = WorkspacesSection {
        essentials: vec![
            essential(1, "https://example.com/x", ""),
            essential(2, "javascript:alert(1)", ""),
            essential(3, "about:blank", ""),
            essential(4, "ftp://example.com/", ""),
            essential(5, "file:///tmp/a.html", ""),
        ],
        ..WorkspacesSection::default()
    };

    let clean = settled(&dirty, 0);

    let ids: Vec<u64> = clean.essentials.iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![1, 5]);
}

#[test]
fn thirty_three_essentials_are_cut_to_thirty_two() {
    let essentials: Vec<EssentialSnapshot> = (1..=33)
        .map(|id| essential(id, "https://example.com/", ""))
        .collect();

    let clean = settled(
        &WorkspacesSection {
            essentials,
            ..WorkspacesSection::default()
        },
        0,
    );

    assert_eq!(clean.essentials.len(), MAX_ESSENTIALS);
    assert_eq!(clean.essentials[31].id, 32);
}

#[test]
fn essential_titles_are_cut_and_default_to_the_host() {
    let clean = settled(
        &WorkspacesSection {
            essentials: vec![
                essential(1, "https://example.com/a", ""),
                essential(2, "https://example.com/a", "  My \t pin "),
                essential(3, "https://example.com/a", &"t".repeat(2000)),
                essential(4, "file:///tmp/a.html", ""),
            ],
            ..WorkspacesSection::default()
        },
        0,
    );

    assert_eq!(clean.essentials[0].title, "example.com");
    assert_eq!(clean.essentials[1].title, "My  pin");
    assert_eq!(clean.essentials[2].title.len(), 1024);
    assert_eq!(clean.essentials[3].title, "file:///tmp/a.html");
}

#[test]
fn the_counters_stay_above_every_id_and_at_i32_max() {
    let counter = |workspaces: Vec<WorkspaceSnapshot>, next: u64| {
        settled(
            &WorkspacesSection {
                workspaces,
                next_workspace_id: next,
                ..WorkspacesSection::default()
            },
            0,
        )
        .next_workspace_id
    };

    assert_eq!(counter(Vec::new(), 0), 0, "no workspaces: left alone");
    assert_eq!(counter(Vec::new(), 5), 5);
    assert_eq!(counter(vec![workspace(3, ""), workspace(9, "")], 4), 10);
    assert_eq!(counter(vec![workspace(3, "")], 20), 20);
    assert_eq!(
        counter(vec![workspace(MAX_WORKSPACE_ID, "")], 0),
        MAX_WORKSPACE_ID
    );
    assert_eq!(
        counter(vec![workspace(u64::MAX, "")], 5),
        5,
        "an out-of-range id is dropped, so it raises nothing"
    );
    assert_eq!(counter(Vec::new(), u64::MAX), MAX_WORKSPACE_ID);

    let essentials = settled(
        &WorkspacesSection {
            essentials: vec![essential(4, "https://a.example/", "")],
            next_essential_id: 2,
            ..WorkspacesSection::default()
        },
        0,
    );
    assert_eq!(essentials.next_essential_id, 5);
}

#[test]
fn sanitizing_twice_changes_nothing() {
    let messy = WorkspacesSection {
        workspaces: vec![
            WorkspaceSnapshot {
                id: 1,
                name: format!("{} z", "a".repeat(63)),
                icon: "Briefcase".to_owned(),
                active_tab: Some(3),
            },
            workspace(1, "duplicate"),
            workspace(0, "zero"),
            workspace(u64::MAX, "\u{7}"),
        ],
        essentials: vec![
            EssentialSnapshot {
                id: 5,
                home_url: "https://user:pass@example.com/x".to_owned(),
                title: "t".repeat(2000),
            },
            essential(5, "https://second.example/", "duplicate"),
            essential(0, "https://zero.example/", ""),
            essential(6, "javascript:alert(1)", ""),
        ],
        tab_workspaces: vec![1, 77, 1],
        active: 77,
        next_workspace_id: 2,
        next_essential_id: 0,
    };

    let once = messy.sanitized(3);

    assert_eq!(once.clone().sanitized(3), once);
    assert_eq!(once.workspaces[0].name, "a".repeat(63));
    assert_eq!(once.workspaces[0].icon, "briefcase");
    assert_eq!(once.active, 1);
    assert_eq!(once.essentials.len(), 1);
    assert_eq!(once.essentials[0].home_url, "https://example.com/x");
    assert_eq!(once.next_workspace_id, 2);
    assert_eq!(once.next_essential_id, 6);
}

#[test]
fn ten_thousand_workspaces_are_read_as_sixty_four() {
    let workspaces: Vec<WorkspaceSnapshot> = (1..=10_000)
        .map(|id| workspace(id, &format!("w{id}")))
        .collect();

    let clean = settled(&section(workspaces, Vec::new()), 0);

    assert_eq!(clean.workspaces.len(), MAX_WORKSPACES);
}
