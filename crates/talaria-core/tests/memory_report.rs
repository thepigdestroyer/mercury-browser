// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The neutral memory report behind the hover card and the Task Manager (energy-2 lane).

use std::time::{Duration, Instant};

use talaria_core::{
    MEMORY_REPORT_REFRESH, MemoryEntry, MemoryKind, MemoryReport, ProcessMemory, RefreshThrottle,
    TabId, TabMemory, TabMemoryInput,
};

fn entry(path: &[&str], kind: MemoryKind, size: u64) -> MemoryEntry {
    MemoryEntry {
        path: path.iter().map(|part| (*part).to_owned()).collect(),
        kind,
        size,
    }
}

fn process(pid: u32, is_main_process: bool, entries: Vec<MemoryEntry>) -> ProcessMemory {
    ProcessMemory {
        pid,
        is_main_process,
        entries,
    }
}

fn report(processes: Vec<ProcessMemory>) -> MemoryReport {
    MemoryReport { processes }
}

#[test]
fn a_process_totals_its_entries() {
    let process = process(
        7,
        true,
        vec![
            entry(&["script"], MemoryKind::JemallocHeap, 100),
            entry(&["layout"], MemoryKind::NonExplicit, 250),
        ],
    );

    assert_eq!(process.total(), 350);
    assert_eq!(process.explicit(), 100);
}

#[test]
fn explicit_leaves_out_non_explicit_measurements() {
    let process = process(
        7,
        true,
        vec![
            entry(&["a"], MemoryKind::JemallocHeap, 1),
            entry(&["b"], MemoryKind::SystemHeap, 10),
            entry(&["c"], MemoryKind::NonHeap, 100),
            entry(&["d"], MemoryKind::UnknownLocation, 1000),
            entry(&["e"], MemoryKind::NonExplicit, 10_000),
        ],
    );

    assert_eq!(process.explicit(), 1111);
    assert_eq!(process.total(), 11_111);
}

#[test]
fn by_kind_groups_every_measurement() {
    let report = report(vec![
        process(
            1,
            true,
            vec![
                entry(&["script"], MemoryKind::JemallocHeap, 10),
                entry(&["layout"], MemoryKind::JemallocHeap, 5),
            ],
        ),
        process(
            2,
            false,
            vec![entry(&["script"], MemoryKind::JemallocHeap, 1)],
        ),
    ]);

    let by_kind = report.by_kind();
    assert_eq!(by_kind.get(&MemoryKind::JemallocHeap), Some(&16));
    assert_eq!(by_kind.get(&MemoryKind::NonExplicit), None);
}

#[test]
fn by_category_groups_by_the_first_path_segment() {
    let report = report(vec![process(
        1,
        true,
        vec![
            entry(&["script", "dom"], MemoryKind::JemallocHeap, 10),
            entry(&["script", "layout"], MemoryKind::JemallocHeap, 5),
            entry(&["webrender"], MemoryKind::NonExplicit, 7),
            entry(&[], MemoryKind::JemallocHeap, 3),
        ],
    )]);

    let by_category = report.by_category();
    assert_eq!(by_category.get("script"), Some(&15));
    assert_eq!(by_category.get("webrender"), Some(&7));
    assert_eq!(by_category.get(""), Some(&3), "a path with no segment");
    assert_eq!(by_category.len(), 3);
}

#[test]
fn under_sums_one_path_prefix() {
    let report = report(vec![process(
        1,
        true,
        vec![
            entry(&["webrender"], MemoryKind::NonExplicit, 7),
            entry(&["webrender", "display-list"], MemoryKind::NonExplicit, 3),
            entry(&["script"], MemoryKind::JemallocHeap, 5),
        ],
    )]);

    assert_eq!(report.under(&["webrender"]), 10);
    assert_eq!(report.under(&["webrender", "display-list"]), 3);
    assert_eq!(report.under(&["script"]), 5);
    assert_eq!(report.under(&["layout"]), 0);
    assert_eq!(report.under(&[]), 15, "everything");
}

#[test]
fn an_empty_report_is_zero() {
    let empty = MemoryReport::default();

    assert_eq!(empty.total(), 0);
    assert_eq!(empty.explicit(), 0);
    assert!(empty.by_kind().is_empty());
    assert!(empty.by_category().is_empty());
    assert!(empty.process_totals().is_empty());
    assert_eq!(empty.under(&["script"]), 0);
}

#[test]
fn process_totals_lists_pid_main_flag_and_size() {
    let report = report(vec![
        process(
            9,
            false,
            vec![entry(&["script"], MemoryKind::JemallocHeap, 250)],
        ),
        process(
            4,
            true,
            vec![entry(&["script"], MemoryKind::JemallocHeap, 100)],
        ),
    ]);

    assert_eq!(report.process_totals(), [(4, true, 100), (9, false, 250)]);
}

#[test]
fn the_throttle_allows_one_report_per_five_seconds() {
    let now = Instant::now();
    let mut throttle = RefreshThrottle::default();

    assert!(throttle.due(now), "the first ask is always due");
    assert!(!throttle.due(now + Duration::from_millis(4999)));
    assert!(throttle.due(now + MEMORY_REPORT_REFRESH));
    assert_eq!(
        throttle.due_at(),
        Some(now + MEMORY_REPORT_REFRESH + MEMORY_REPORT_REFRESH)
    );
    assert_eq!(MEMORY_REPORT_REFRESH, Duration::from_secs(5));
}

#[test]
fn a_clock_that_goes_backwards_does_not_refresh_early() {
    let now = Instant::now();
    let mut throttle = RefreshThrottle::default();

    assert!(throttle.due(now));
    assert!(!throttle.due(now - Duration::from_secs(10)));
}

#[test]
fn per_tab_divides_a_shared_process_between_its_tabs() {
    let report = report(vec![
        process(
            9,
            false,
            vec![entry(&["script"], MemoryKind::JemallocHeap, 100)],
        ),
        process(
            4,
            true,
            vec![entry(&["script"], MemoryKind::JemallocHeap, 30)],
        ),
    ]);
    let tabs = [
        TabMemoryInput {
            tab: TabId::new(1),
            pid: Some(9),
        },
        TabMemoryInput {
            tab: TabId::new(2),
            pid: Some(9),
        },
        TabMemoryInput {
            tab: TabId::new(3),
            pid: Some(4),
        },
        TabMemoryInput {
            tab: TabId::new(4),
            pid: None,
        },
    ];

    assert_eq!(
        report.per_tab(&tabs),
        [
            TabMemory {
                tab: TabId::new(1),
                bytes: 50,
                shared_by: 2,
            },
            TabMemory {
                tab: TabId::new(2),
                bytes: 50,
                shared_by: 2,
            },
            TabMemory {
                tab: TabId::new(3),
                bytes: 30,
                shared_by: 1,
            },
        ],
        "sorted by tab, a tab with no process left out"
    );
}

#[test]
fn per_tab_of_a_process_the_report_does_not_know_is_zero() {
    let report = MemoryReport::default();
    let tabs = [TabMemoryInput {
        tab: TabId::new(1),
        pid: Some(7),
    }];

    assert_eq!(
        report.per_tab(&tabs),
        [TabMemory {
            tab: TabId::new(1),
            bytes: 0,
            shared_by: 1,
        }]
    );
}

#[test]
fn a_process_footprint_prefers_pss_then_resident_then_explicit() {
    let measured = process(
        7,
        false,
        vec![
            entry(&["vsize"], MemoryKind::NonExplicit, 10_000),
            entry(&["resident"], MemoryKind::NonExplicit, 500),
            entry(&["pss"], MemoryKind::NonExplicit, 400),
            entry(&["script"], MemoryKind::JemallocHeap, 100),
        ],
    );
    assert_eq!(measured.total(), 11_000, "total() is still the raw sum");
    assert_eq!(
        measured.footprint(),
        400,
        "pss: not the virtual size, and the heap is not added again"
    );

    let no_pss = process(
        7,
        false,
        vec![
            entry(&["vsize"], MemoryKind::NonExplicit, 10_000),
            entry(&["resident"], MemoryKind::NonExplicit, 500),
        ],
    );
    assert_eq!(no_pss.footprint(), 500);

    let explicit_only = process(
        7,
        false,
        vec![entry(&["script"], MemoryKind::JemallocHeap, 100)],
    );
    assert_eq!(explicit_only.footprint(), 100);
}

#[test]
fn per_tab_divides_a_footprint_not_the_raw_total() {
    let report = report(vec![process(
        9,
        false,
        vec![
            entry(&["vsize"], MemoryKind::NonExplicit, 1_000_000),
            entry(&["pss"], MemoryKind::NonExplicit, 400),
        ],
    )]);
    let tabs = [
        TabMemoryInput {
            tab: TabId::new(1),
            pid: Some(9),
        },
        TabMemoryInput {
            tab: TabId::new(2),
            pid: Some(9),
        },
    ];

    assert_eq!(
        report.per_tab(&tabs),
        [
            TabMemory {
                tab: TabId::new(1),
                bytes: 200,
                shared_by: 2,
            },
            TabMemory {
                tab: TabId::new(2),
                bytes: 200,
                shared_by: 2,
            },
        ]
    );
}

#[test]
fn per_tab_hands_out_the_division_remainder() {
    let report = report(vec![process(
        9,
        false,
        vec![entry(&["script"], MemoryKind::JemallocHeap, 100)],
    )]);
    let tabs = [
        TabMemoryInput {
            tab: TabId::new(3),
            pid: Some(9),
        },
        TabMemoryInput {
            tab: TabId::new(1),
            pid: Some(9),
        },
        TabMemoryInput {
            tab: TabId::new(2),
            pid: Some(9),
        },
    ];
    let rows = report.per_tab(&tabs);

    assert_eq!(rows.iter().map(|row| row.bytes).sum::<u64>(), 100);
    assert_eq!(
        rows,
        [
            TabMemory {
                tab: TabId::new(1),
                bytes: 34,
                shared_by: 3,
            },
            TabMemory {
                tab: TabId::new(2),
                bytes: 33,
                shared_by: 3,
            },
            TabMemory {
                tab: TabId::new(3),
                bytes: 33,
                shared_by: 3,
            },
        ],
        "the first tab by id takes the extra byte"
    );
}
