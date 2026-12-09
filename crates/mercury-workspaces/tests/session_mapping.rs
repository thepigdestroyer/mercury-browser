// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The session-to-workspace mapping: a saved window in, a restore plan out, the live model
//! back, and the section again.

use mercury_settings::{TabSnapshot, WindowSnapshot};
use mercury_workspaces::{
    EssentialId, EssentialSnapshot, MAX_WORKSPACE_ID, PlannedWindow, PlannedWorkspace,
    RestoredWorkspace, WindowWorkspaces, WorkspaceIcon, WorkspaceSnapshot, WorkspacesSection,
    plan_window, restore_window, section_for,
};

fn tab(n: usize) -> TabSnapshot {
    TabSnapshot {
        url: format!("https://site{n}.example/"),
        title: format!("site {n}"),
        ..TabSnapshot::default()
    }
}

fn window(count: usize, active: usize) -> WindowSnapshot {
    WindowSnapshot {
        tabs: (0..count).map(tab).collect(),
        active_tab: active,
        ..WindowSnapshot::default()
    }
}

fn workspace(id: u64, name: &str, active_tab: Option<usize>) -> WorkspaceSnapshot {
    WorkspaceSnapshot {
        id,
        name: name.to_owned(),
        icon: "circle".to_owned(),
        active_tab,
    }
}

fn section(
    workspaces: Vec<WorkspaceSnapshot>,
    tab_workspaces: Vec<u64>,
    active: u64,
) -> WorkspacesSection {
    WorkspacesSection {
        workspaces,
        tab_workspaces,
        active,
        next_workspace_id: 1,
        next_essential_id: 1,
        ..WorkspacesSection::default()
    }
}

fn tabs_of(planned: &PlannedWorkspace) -> Vec<usize> {
    planned.tabs.clone()
}

#[test]
fn a_legacy_window_plans_one_workspace() {
    let planned = plan_window(&window(3, 1), None);

    assert_eq!(planned.workspaces.len(), 1);
    let only = &planned.workspaces[0];
    assert_eq!(only.id, 1);
    assert_eq!(only.name, "Workspace 1");
    assert_eq!(only.icon, WorkspaceIcon::Circle);
    assert_eq!(only.tabs, vec![0, 1, 2]);
    assert_eq!(only.active_tab, Some(1));
    assert_eq!(planned.active_workspace, 0);
    assert_eq!(planned.next_workspace_id, 1);
    assert_eq!(planned.next_essential_id, 1);
    assert!(planned.essentials.is_empty());
}

#[test]
fn an_empty_legacy_window_plans_no_active_tab() {
    let planned = plan_window(&window(0, 0), None);

    assert_eq!(planned.workspaces.len(), 1);
    assert!(planned.workspaces[0].tabs.is_empty());
    assert_eq!(planned.workspaces[0].active_tab, None);
}

#[test]
fn workspace_tabs_map_by_id_in_strip_order() {
    let saved = section(
        vec![workspace(1, "One", None), workspace(2, "Two", None)],
        vec![1, 2, 1],
        1,
    );

    let planned = plan_window(&window(3, 0), Some(&saved));

    assert_eq!(tabs_of(&planned.workspaces[0]), vec![0, 2]);
    assert_eq!(tabs_of(&planned.workspaces[1]), vec![1]);
    assert_eq!(planned.workspaces[0].name, "One");
}

#[test]
fn a_tab_naming_nothing_goes_to_the_first_workspace() {
    let two = vec![workspace(1, "One", None), workspace(2, "Two", None)];

    let short = plan_window(&window(2, 0), Some(&section(two.clone(), vec![2], 1)));
    assert_eq!(tabs_of(&short.workspaces[0]), vec![1], "a missing entry");
    assert_eq!(tabs_of(&short.workspaces[1]), vec![0]);

    let unknown = plan_window(&window(2, 0), Some(&section(two, vec![99, 99], 1)));
    assert_eq!(tabs_of(&unknown.workspaces[0]), vec![0, 1], "an unknown id");
    assert!(unknown.workspaces[1].tabs.is_empty());
}

#[test]
fn the_active_workspace_and_its_active_tab_are_planned() {
    let saved = section(
        vec![workspace(1, "One", None), workspace(2, "Two", Some(2))],
        vec![1, 2, 2],
        2,
    );

    let planned = plan_window(&window(3, 0), Some(&saved));

    assert_eq!(planned.active_workspace, 1);
    assert_eq!(planned.workspaces[1].active_tab, Some(2));
}

#[test]
fn the_windows_active_tab_wins_when_it_is_in_the_active_workspace() {
    let saved = section(
        vec![workspace(1, "One", None), workspace(2, "Two", Some(2))],
        vec![1, 2, 2],
        2,
    );

    let planned = plan_window(&window(3, 1), Some(&saved));

    assert_eq!(planned.active_workspace, 1);
    assert_eq!(planned.workspaces[1].active_tab, Some(1));
}

#[test]
fn empty_workspaces_are_planned_empty() {
    let saved = section(
        vec![workspace(1, "One", None), workspace(2, "Empty", None)],
        vec![1],
        1,
    );

    let planned = plan_window(&window(1, 0), Some(&saved));

    assert_eq!(planned.workspaces.len(), 2);
    assert!(planned.workspaces[1].tabs.is_empty());
    assert_eq!(planned.workspaces[1].active_tab, None);
}

#[test]
fn essentials_are_planned_with_their_hints() {
    let saved = WorkspacesSection {
        workspaces: vec![workspace(1, "One", None)],
        essentials: vec![
            EssentialSnapshot {
                id: 4,
                home_url: "https://a.example/".to_owned(),
                title: "A".to_owned(),
            },
            EssentialSnapshot {
                id: 6,
                home_url: "https://b.example/".to_owned(),
                title: "B".to_owned(),
            },
        ],
        tab_workspaces: vec![1],
        active: 1,
        ..WorkspacesSection::default()
    };

    let planned = plan_window(&window(1, 0), Some(&saved));

    assert_eq!(planned.essentials.len(), 2);
    assert_eq!(planned.essentials[0].id_hint, Some(4));
    assert_eq!(planned.essentials[0].home_url, "https://a.example/");
    assert_eq!(planned.essentials[1].id_hint, Some(6));
    assert_eq!(planned.essentials[1].title, "B");
}

#[test]
fn a_bad_essential_url_is_skipped() {
    let saved = WorkspacesSection {
        workspaces: vec![workspace(1, "One", None)],
        essentials: vec![EssentialSnapshot {
            id: 1,
            home_url: "javascript:alert(1)".to_owned(),
            title: String::new(),
        }],
        tab_workspaces: vec![1],
        active: 1,
        ..WorkspacesSection::default()
    };

    let planned = plan_window(&window(1, 0), Some(&saved));

    assert!(planned.essentials.is_empty());
}

#[test]
fn restoring_with_opened_ids_builds_the_model() {
    let saved = WorkspacesSection {
        workspaces: vec![workspace(1, "One", None), workspace(2, "Two", Some(2))],
        essentials: vec![EssentialSnapshot {
            id: 7,
            home_url: "https://pin.example/".to_owned(),
            title: "Pin".to_owned(),
        }],
        tab_workspaces: vec![1, 2, 2],
        active: 2,
        ..WorkspacesSection::default()
    };
    let planned = plan_window(&window(3, 0), Some(&saved));
    assert_eq!(planned.workspaces[1].active_tab, Some(2));

    let opened = [Some(100), Some(101), None];
    let opened_essentials = [Some(900)];
    let model = restore_window(&planned, &opened, &opened_essentials);

    assert_eq!(model.active(), model.workspaces()[1].id());
    assert_eq!(model.workspaces()[0].tabs(), vec![100]);
    assert_eq!(
        model.workspaces()[1].tabs(),
        vec![101],
        "the tab that did not open is skipped"
    );
    assert_eq!(
        model.workspaces()[1].active_tab(),
        Some(101),
        "the planned active tab did not open, so the opened one is active"
    );
    assert_eq!(
        model.essentials().essential_of_tab(900),
        Some(EssentialId::new(7))
    );
    assert_eq!(model.workspace_of_tab(900), None, "a pin is shared");
}

#[test]
fn the_round_trip_gives_the_sanitized_section_back() {
    let saved = WorkspacesSection {
        workspaces: vec![workspace(3, "Work", None), workspace(9, "Play", None)],
        essentials: vec![EssentialSnapshot {
            id: 4,
            home_url: "https://pin.example/".to_owned(),
            title: "Pin".to_owned(),
        }],
        tab_workspaces: vec![3, 9, 3, 9],
        active: 9,
        next_workspace_id: 10,
        next_essential_id: 5,
    };
    let expected = saved.sanitized(4);

    let planned = plan_window(&window(4, 2), Some(&saved));
    let opened: Vec<Option<u64>> = (0..4).map(|index| Some(100 + index as u64)).collect();
    let model = restore_window(&planned, &opened, &[Some(900)]);
    let tabs: Vec<u64> = opened.iter().flatten().copied().collect();

    assert_eq!(section_for(&model, &tabs), expected);
}

#[test]
fn section_for_keeps_the_active_tab_of_each_workspace() {
    let mut model = WindowWorkspaces::new();
    let active = model.active();
    let second = model.create(None, None).expect("created");
    model.assign_tab(10, active).expect("assigned");
    model.assign_tab(20, second).expect("assigned");
    assert!(model.select_tab(20));

    let saved = section_for(&model, &[10, 20]);

    assert_eq!(saved.workspaces[0].active_tab, Some(0));
    assert_eq!(saved.workspaces[1].active_tab, Some(1));
    assert_eq!(saved.active, second.value());
    assert_eq!(saved.tab_workspaces, vec![1, 2]);
}

#[test]
fn a_tab_in_no_workspace_is_not_saved_in_the_first() {
    let mut model = WindowWorkspaces::new();
    let active = model.active();
    model.assign_tab(10, active).expect("assigned");

    let saved = section_for(&model, &[10, 99]);

    assert_eq!(saved.tab_workspaces, vec![1, 0]);
}

#[test]
fn a_pin_tab_is_not_saved_in_the_first_workspace() {
    let mut model = WindowWorkspaces::new();
    let active = model.active();
    model.assign_tab(10, active).expect("assigned");
    let pin = model
        .essentials_mut()
        .add("https://pin.example/", "")
        .expect("added");
    model
        .essentials_mut()
        .attach_tab(pin, 20)
        .expect("attached");

    let saved = section_for(&model, &[10, 20]);

    assert_eq!(saved.tab_workspaces, vec![active.value(), 0]);
}

#[test]
fn section_for_bounds_the_next_workspace_id() {
    let mut model = WindowWorkspaces::new();
    model
        .restore(RestoredWorkspace {
            id_hint: Some(MAX_WORKSPACE_ID),
            name: None,
            icon: None,
        })
        .expect("restored");

    let saved = section_for(&model, &[]);

    assert!(saved.next_workspace_id <= MAX_WORKSPACE_ID);
    assert!(saved.workspaces.iter().all(|w| w.id <= MAX_WORKSPACE_ID));
}

#[test]
fn restoring_skips_a_live_tab_that_is_already_in_a_workspace() {
    let saved = section(
        vec![workspace(1, "One", None), workspace(2, "Two", None)],
        vec![1, 2],
        1,
    );
    let planned = plan_window(&window(2, 0), Some(&saved));

    let model = restore_window(&planned, &[Some(100), Some(100)], &[]);

    assert_eq!(model.workspaces()[0].tabs(), vec![100]);
    assert!(model.workspaces()[1].tabs().is_empty());
}

#[test]
fn restoring_keeps_a_pins_tab_out_of_a_workspace() {
    let saved = WorkspacesSection {
        workspaces: vec![workspace(1, "One", None)],
        essentials: vec![EssentialSnapshot {
            id: 7,
            home_url: "https://pin.example/".to_owned(),
            title: "Pin".to_owned(),
        }],
        tab_workspaces: vec![1, 1],
        active: 1,
        ..WorkspacesSection::default()
    };
    let planned = plan_window(&window(2, 0), Some(&saved));

    let model = restore_window(&planned, &[Some(100), Some(900)], &[Some(900)]);

    assert_eq!(model.workspaces()[0].tabs(), vec![100]);
    assert_eq!(model.essential_of_tab(900), Some(EssentialId::new(7)));
    assert_eq!(model.workspace_of_tab(900), None);
}

#[test]
fn restoring_remaps_an_out_of_range_workspace_id() {
    let planned = PlannedWindow {
        essentials: Vec::new(),
        workspaces: vec![PlannedWorkspace {
            id: MAX_WORKSPACE_ID + 1,
            name: "Too big".to_owned(),
            icon: WorkspaceIcon::Circle,
            tabs: Vec::new(),
            active_tab: None,
        }],
        active_workspace: 0,
        next_workspace_id: MAX_WORKSPACE_ID + 1,
        next_essential_id: 1,
    };

    let model = restore_window(&planned, &[], &[]);

    let id = model.workspaces()[0].id().value();
    assert!(
        (1..=MAX_WORKSPACE_ID).contains(&id),
        "id {id} is out of range"
    );
    assert!(model.next_id() <= MAX_WORKSPACE_ID);
}

#[test]
fn an_empty_workspace_list_keeps_the_essentials() {
    let saved = WorkspacesSection {
        workspaces: Vec::new(),
        essentials: vec![EssentialSnapshot {
            id: 4,
            home_url: "https://pin.example/".to_owned(),
            title: "Pin".to_owned(),
        }],
        next_essential_id: 5,
        ..WorkspacesSection::default()
    };

    let planned = plan_window(&window(2, 0), Some(&saved));

    assert_eq!(planned.workspaces.len(), 1);
    assert_eq!(planned.essentials.len(), 1);
    assert_eq!(planned.essentials[0].id_hint, Some(4));
    assert_eq!(planned.next_essential_id, 5);
}
