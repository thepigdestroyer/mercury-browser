// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The window's workspace set: creating, removing, switching, tab membership and the Essentials
//! invariant.

use mercury_workspaces::{
    MAX_WORKSPACE_ID, MAX_WORKSPACES, RestoredWorkspace, WindowWorkspaces, WorkspaceError,
    WorkspaceIcon, WorkspaceId,
};

fn ws(n: u64) -> WorkspaceId {
    WorkspaceId::new(n).expect("a workspace id")
}

fn ids(set: &WindowWorkspaces) -> Vec<u64> {
    set.workspaces().iter().map(|w| w.id().value()).collect()
}

#[test]
fn a_new_window_has_one_workspace() {
    let set = WindowWorkspaces::new();

    assert_eq!(set.len(), 1);
    assert!(!set.is_empty());
    assert_eq!(set.active(), ws(1));
    assert_eq!(set.active_workspace().name(), "Workspace 1");
    assert_eq!(set.active_workspace().icon(), WorkspaceIcon::Circle);
    assert!(set.active_workspace().is_empty());
    assert_eq!(set.active_workspace().active_tab(), None);
    assert!(set.essentials().is_empty());
    assert_eq!(set.next_id(), 2);
}

#[test]
fn creating_workspaces_numbers_default_names_and_does_not_switch() {
    let mut set = WindowWorkspaces::new();

    assert_eq!(set.create(None, None), Ok(ws(2)));
    assert_eq!(set.create(None, None), Ok(ws(3)));

    assert_eq!(set.active(), ws(1), "creating does not switch");
    assert_eq!(set.get(ws(2)).expect("there").name(), "Workspace 2");
    assert_eq!(set.get(ws(3)).expect("there").name(), "Workspace 3");

    let named = set
        .create(Some("  Work \t"), Some(WorkspaceIcon::Briefcase))
        .expect("created");
    assert_eq!(set.get(named).expect("there").name(), "Work");
    assert_eq!(
        set.get(named).expect("there").icon(),
        WorkspaceIcon::Briefcase
    );

    let unnamed = set.create(Some(" \u{7} "), None).expect("created");
    assert_eq!(set.get(unnamed).expect("there").name(), "Workspace 4");
}

#[test]
fn sixty_five_workspaces_are_refused() {
    let mut set = WindowWorkspaces::new();
    for _ in 1..MAX_WORKSPACES {
        set.create(None, None).expect("created");
    }

    assert_eq!(set.len(), MAX_WORKSPACES);
    assert_eq!(
        set.create(None, None),
        Err(WorkspaceError::TooManyWorkspaces)
    );
    assert_eq!(set.len(), MAX_WORKSPACES);
}

#[test]
fn removing_the_last_workspace_is_refused() {
    let mut set = WindowWorkspaces::new();

    assert_eq!(set.remove(ws(1)), Err(WorkspaceError::LastWorkspace));
    assert_eq!(set.len(), 1);
    assert_eq!(set.remove(ws(9)), Err(WorkspaceError::NotFound));
}

#[test]
fn removing_the_active_workspace_switches_to_its_neighbour() {
    let mut set = WindowWorkspaces::new();
    set.create(None, None).expect("created");
    set.create(None, None).expect("created");
    set.assign_tab(10, ws(2)).expect("assigned");
    set.switch(ws(2)).expect("switched");

    let removed = set.remove(ws(2)).expect("removed");

    assert_eq!(removed.tabs(), vec![10]);
    assert_eq!(set.active(), ws(3), "the next workspace when there is one");
    assert_eq!(set.workspace_of_tab(10), None, "its tabs leave with it");

    set.switch(ws(3)).expect("switched");
    set.remove(ws(3)).expect("removed");
    assert_eq!(
        set.active(),
        ws(1),
        "the previous workspace when it was last"
    );
}

#[test]
fn switching_keeps_each_workspaces_active_tab() {
    let mut set = WindowWorkspaces::new();
    set.create(None, None).expect("created");
    set.assign_tab(10, ws(1)).expect("assigned");
    set.assign_tab(20, ws(2)).expect("assigned");

    assert!(set.select_tab(10));
    assert!(set.select_tab(20));
    assert_eq!(set.active(), ws(2));

    set.switch(ws(1)).expect("switched");
    assert_eq!(set.active_workspace().active_tab(), Some(10));
    set.switch(ws(2)).expect("switched");
    assert_eq!(set.active_workspace().active_tab(), Some(20));
}

#[test]
fn assigning_a_tab_moves_it_between_workspaces() {
    let mut set = WindowWorkspaces::new();
    set.create(None, None).expect("created");

    set.assign_tab(7, ws(1)).expect("assigned");
    assert_eq!(set.workspace_of_tab(7), Some(ws(1)));
    set.assign_tab(7, ws(2)).expect("assigned");

    assert_eq!(set.workspace_of_tab(7), Some(ws(2)));
    assert!(!set.get(ws(1)).expect("there").contains(7));
    assert_eq!(set.get(ws(2)).expect("there").tabs(), vec![7]);
    assert_eq!(set.tab_ids().collect::<Vec<u64>>(), vec![7]);
    assert_eq!(set.assign_tab(7, ws(9)), Err(WorkspaceError::NotFound));
}

#[test]
fn inserting_a_tab_clamps_the_index() {
    let mut set = WindowWorkspaces::new();
    for tab in [1, 2, 3] {
        set.assign_tab(tab, ws(1)).expect("assigned");
    }

    set.insert_tab(99, ws(1), 99).expect("inserted");
    set.insert_tab(5, ws(1), 0).expect("inserted");

    assert_eq!(set.get(ws(1)).expect("there").tabs(), vec![5, 1, 2, 3, 99]);
    assert_eq!(
        set.get(ws(1)).expect("there").active_tab(),
        Some(1),
        "inserting does not steal the active tab"
    );
}

#[test]
fn removing_a_tab_falls_back_to_the_next_then_previous() {
    let mut set = WindowWorkspaces::new();
    for tab in [1, 2, 3] {
        set.assign_tab(tab, ws(1)).expect("assigned");
    }
    assert!(set.select_tab(2));

    assert_eq!(set.remove_tab(2), Some(ws(1)));
    assert_eq!(set.active_workspace().active_tab(), Some(3), "the next one");
    assert_eq!(set.remove_tab(3), Some(ws(1)));
    assert_eq!(
        set.active_workspace().active_tab(),
        Some(1),
        "the previous one"
    );
    assert_eq!(set.remove_tab(1), Some(ws(1)));
    assert_eq!(set.active_workspace().active_tab(), None);
    assert_eq!(set.remove_tab(1), None);
}

#[test]
fn a_tab_of_an_essential_cannot_join_a_workspace() {
    let mut set = WindowWorkspaces::new();
    let pin = set
        .essentials_mut()
        .add("https://example.com/", "")
        .expect("added");
    set.essentials_mut().attach_tab(pin, 9).expect("attached");

    assert_eq!(
        set.assign_tab(9, ws(1)),
        Err(WorkspaceError::TabAlreadyPinned)
    );
    assert_eq!(set.workspace_of_tab(9), None);
    assert_eq!(set.essential_of_tab(9), Some(pin));
    assert_eq!(set.remove_tab(9), None, "only the pin held it");
    assert_eq!(set.essential_of_tab(9), None, "and it is detached");
}

#[test]
fn selecting_a_tab_switches_its_workspace() {
    let mut set = WindowWorkspaces::new();
    set.create(None, None).expect("created");
    set.assign_tab(20, ws(2)).expect("assigned");

    assert!(set.select_tab(20));

    assert_eq!(set.active(), ws(2));
    assert_eq!(set.active_workspace().active_tab(), Some(20));
    assert!(!set.select_tab(999));
}

#[test]
fn restoring_honours_id_hints_and_keeps_the_counter_above_them() {
    let mut set = WindowWorkspaces::new();
    let restored = |hint: u64| RestoredWorkspace {
        id_hint: Some(hint),
        name: None,
        icon: None,
    };

    assert_eq!(set.restore(restored(9)), Ok(ws(9)));
    assert_eq!(set.next_id(), 10);
    assert_eq!(set.restore(restored(9)), Ok(ws(10)));
    assert_eq!(set.restore(restored(0)), Ok(ws(11)));
    assert_eq!(set.restore(restored(u64::MAX)), Ok(ws(12)));
    assert_eq!(
        set.restore(RestoredWorkspace {
            id_hint: None,
            name: Some("  Saved \t".to_owned()),
            icon: Some(WorkspaceIcon::Star),
        }),
        Ok(ws(13))
    );
    assert_eq!(set.get(ws(13)).expect("there").name(), "Saved");
    assert_eq!(set.get(ws(13)).expect("there").icon(), WorkspaceIcon::Star);
}

#[test]
fn the_next_id_is_free_after_the_counter_is_clamped() {
    let mut set = WindowWorkspaces::new();
    set.restore(RestoredWorkspace {
        id_hint: Some(MAX_WORKSPACE_ID),
        name: None,
        icon: None,
    })
    .expect("restored");
    set.raise_next_id(MAX_WORKSPACE_ID);

    let next = set.next_id();
    assert!(
        set.get(ws(next)).is_none(),
        "the next id {next} is already taken"
    );
    let created = set.create(None, None).expect("created");
    assert_ne!(created.value(), MAX_WORKSPACE_ID);

    let mut ids: Vec<u64> = ids(&set);
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count, "every workspace id is unique");
}

#[test]
fn an_essential_cannot_take_a_tab_that_is_in_a_workspace() {
    let mut set = WindowWorkspaces::new();
    let pin = set
        .essentials_mut()
        .add("https://example.com/", "")
        .expect("added");
    let workspace = set.active();
    set.assign_tab(9, workspace).expect("assigned");

    assert_eq!(
        set.essentials_mut().attach_tab(pin, 9),
        Err(WorkspaceError::TabInWorkspace),
        "a pin may not hold a workspace tab"
    );

    assert_eq!(set.essentials().get(pin).expect("there").tab(), None);
    assert_eq!(set.workspace_of_tab(9), Some(workspace));
}

#[test]
fn renaming_and_reordering() {
    let mut set = WindowWorkspaces::new();
    set.create(None, None).expect("created");
    set.create(None, None).expect("created");

    set.rename(ws(2), "  A \t").expect("renamed");
    assert_eq!(set.get(ws(2)).expect("there").name(), "A");
    assert_eq!(set.rename(ws(2), " \u{7} "), Err(WorkspaceError::EmptyName));
    assert_eq!(set.rename(ws(9), "x"), Err(WorkspaceError::NotFound));
    set.set_icon(ws(2), WorkspaceIcon::Music).expect("set");
    assert_eq!(set.get(ws(2)).expect("there").icon(), WorkspaceIcon::Music);

    set.reorder_to_match(&[ws(3), ws(1), ws(3), ws(99)]);

    assert_eq!(ids(&set), vec![3, 1, 2]);
    assert_eq!(set.active(), ws(1), "reordering does not switch");
}
