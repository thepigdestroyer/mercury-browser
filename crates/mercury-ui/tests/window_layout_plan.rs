// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `window_layout::plan`: what a window shows for the stored settings, the window's own session
//! values, whether the interface is live and the platform (layout-switch plan, task 2).

use mercury_settings::{AppearanceSettings, DockStart, TabGroupSettings};
use mercury_ui::window_layout::{ChromePlan, Layout, Platform, WindowChrome, plan};

fn appearance(layout: &str, tab_groups: TabGroupSettings) -> AppearanceSettings {
    AppearanceSettings {
        layout: layout.to_owned(),
        tab_groups,
        ..AppearanceSettings::default()
    }
}

fn live(appearance: &AppearanceSettings) -> ChromePlan {
    plan(appearance, &WindowChrome::default(), true, Platform::MacOs)
}

fn groups(f: impl FnOnce(&mut TabGroupSettings)) -> TabGroupSettings {
    let mut groups = TabGroupSettings::default();
    f(&mut groups);
    groups
}

#[test]
fn defaults_give_the_mercury_layout_with_the_tab_pill() {
    let plan = live(&AppearanceSettings::default());
    assert_eq!(plan.layout, Layout::Mercury);
    assert!(!plan.show_tab_row);
    assert!(plan.show_pill);
    assert!(!plan.pill_small);
    assert!(plan.integrated_title_bar);
}

#[test]
fn classic_has_a_tab_row_and_no_pill_by_default() {
    let plan = live(&appearance("classic", TabGroupSettings::default()));
    assert_eq!(plan.layout, Layout::Classic);
    assert!(plan.show_tab_row);
    assert!(!plan.show_pill, "the pill in Classic is optional and off");
}

#[test]
fn classic_can_have_the_pill_as_well_as_its_tab_row() {
    let plan = live(&appearance("classic", groups(|g| g.dock_in_classic = true)));
    assert!(plan.show_pill);
    assert!(plan.show_tab_row);
}

#[test]
fn the_pill_setting_of_the_other_layout_does_not_leak() {
    let mercury = live(&appearance(
        "mercury",
        groups(|g| {
            g.dock = false;
            g.dock_in_classic = true;
        }),
    ));
    assert!(
        !mercury.show_pill,
        "Mercury follows `dock`, not `dock_in_classic`"
    );
    let classic = live(&appearance(
        "classic",
        groups(|g| {
            g.dock = true;
            g.dock_in_classic = false;
        }),
    ));
    assert!(
        !classic.show_pill,
        "Classic follows `dock_in_classic`, not `dock`"
    );
}

#[test]
fn mercury_without_the_pill_shows_the_tab_row() {
    let plan = live(&appearance("mercury", groups(|g| g.dock = false)));
    assert_eq!(plan.layout, Layout::Mercury);
    assert!(plan.show_tab_row);
    assert!(!plan.show_pill);
}

#[test]
fn an_unknown_layout_id_is_mercury() {
    for id in ["", "sidebar", "Classic", "orbit"] {
        let plan = live(&appearance(id, TabGroupSettings::default()));
        assert_eq!(plan.layout, Layout::Mercury, "{id:?}");
    }
    assert_eq!(Layout::from_id("classic"), Layout::Classic);
    assert_eq!(Layout::from_id("mercury"), Layout::Mercury);
}

#[test]
fn layout_ids_round_trip() {
    for layout in [Layout::Mercury, Layout::Classic] {
        assert_eq!(Layout::from_id(layout.id()), layout);
    }
}

#[test]
fn layouts_map_to_the_slint_enum() {
    use mercury_ui::WindowLayout;
    assert_eq!(Layout::Mercury.to_slint(), WindowLayout::Mercury);
    assert_eq!(Layout::Classic.to_slint(), WindowLayout::Classic);
}

#[test]
fn not_live_is_todays_window() {
    // Whatever the settings and session say, a window whose interface is not live is today's.
    let everything_on = appearance("mercury", TabGroupSettings::default());
    let session = WindowChrome {
        pill_small: Some(true),
    };
    for platform in [Platform::MacOs, Platform::Other] {
        let plan = plan(&everything_on, &session, false, platform);
        assert_eq!(plan.layout, Layout::Classic);
        assert!(plan.show_tab_row);
        assert!(!plan.show_pill);
        assert!(!plan.pill_small);
        assert!(!plan.integrated_title_bar);
        assert_eq!(plan, ChromePlan::todays_window());
    }
}

#[test]
fn the_windows_own_pill_size_beats_the_setting() {
    for starts in [DockStart::Open, DockStart::Shrunk] {
        let settings = appearance("mercury", groups(|g| g.dock_starts = starts));
        let with = |pill_small: Option<bool>| {
            plan(
                &settings,
                &WindowChrome { pill_small },
                true,
                Platform::MacOs,
            )
            .pill_small
        };
        assert!(with(Some(true)), "{starts:?}: the user made it small");
        assert!(!with(Some(false)), "{starts:?}: the user enlarged it");
        assert_eq!(
            with(None),
            starts == DockStart::Shrunk,
            "{starts:?}: follows the setting"
        );
    }
}

#[test]
fn no_title_bar_integration_off_macos() {
    let settings = AppearanceSettings::default();
    let chrome = WindowChrome::default();
    assert!(plan(&settings, &chrome, true, Platform::MacOs).integrated_title_bar);
    assert!(!plan(&settings, &chrome, true, Platform::Other).integrated_title_bar);
}

#[test]
fn every_combination_always_has_a_way_to_see_tabs() {
    let bools = [false, true];
    for layout in ["mercury", "classic", "unknown"] {
        for dock in bools {
            for dock_in_classic in bools {
                for interface_live in bools {
                    let settings = appearance(
                        layout,
                        groups(|g| {
                            g.dock = dock;
                            g.dock_in_classic = dock_in_classic;
                        }),
                    );
                    let plan = plan(
                        &settings,
                        &WindowChrome::default(),
                        interface_live,
                        Platform::MacOs,
                    );
                    assert!(
                        plan.show_tab_row || plan.show_pill,
                        "{layout} dock={dock} dock_in_classic={dock_in_classic} \
                         live={interface_live}: no way to see the tabs"
                    );
                    if !interface_live {
                        assert!(plan.show_tab_row, "a window that is not live has the row");
                    }
                }
            }
        }
    }
}
