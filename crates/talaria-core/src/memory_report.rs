// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Mercury's own memory numbers, neutral of Servo (energy-2 lane, MA37/MJ04).
//!
//! The engine answers `create_memory_report` with per-process lists of path and size
//! measurements; `talaria-servo` maps that into this model. The hover card shows a tab's
//! memory, the Task Manager lists it per tab and process, and both refresh through
//! [`RefreshThrottle`]: at most one report every [`MEMORY_REPORT_REFRESH`], because a report
//! walks every allocation in every process.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::TabId;

/// At most one memory report per this interval (R13: refresh at most every 5 s).
pub const MEMORY_REPORT_REFRESH: Duration = Duration::from_secs(5);

/// What a measurement counts, as Servo's report says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemoryKind {
    /// An explicit allocation on the jemalloc heap.
    JemallocHeap,
    /// An explicit allocation on the system heap (C or C++ libraries).
    SystemHeap,
    /// An explicit allocation outside the heap (for example mmap).
    NonHeap,
    /// An explicit allocation whose location is unknown.
    UnknownLocation,
    /// A non-explicit measurement: resident and virtual sizes and cross-cutting groups.
    NonExplicit,
}

impl MemoryKind {
    /// Whether this is the memory Mercury actually allocated (not a resident or virtual size).
    pub const fn is_explicit(self) -> bool {
        match self {
            Self::NonExplicit => false,
            Self::JemallocHeap | Self::SystemHeap | Self::NonHeap | Self::UnknownLocation => true,
        }
    }
}

/// One measurement: where it comes from (`path`), what it counts and how many bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryEntry {
    /// The identifying path, for example `["webrender", "display-list"]`.
    pub path: Vec<String>,
    pub kind: MemoryKind,
    pub size: u64,
}

/// The measurements of one process.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcessMemory {
    pub pid: u32,
    pub is_main_process: bool,
    pub entries: Vec<MemoryEntry>,
}

impl ProcessMemory {
    /// Every measurement of the process, in bytes.
    ///
    /// A raw sum: it includes the virtual size and adds `pss`/`resident` to the explicit heap
    /// they already contain. The Task Manager may show it, but it is not a footprint: use
    /// [`Self::footprint`] for anything attributable to a tab.
    pub fn total(&self) -> u64 {
        self.entries
            .iter()
            .fold(0u64, |sum, entry| sum.saturating_add(entry.size))
    }

    /// Only the memory the process allocated (see [`MemoryKind::is_explicit`]).
    pub fn explicit(&self) -> u64 {
        self.entries
            .iter()
            .filter(|entry| entry.kind.is_explicit())
            .fold(0u64, |sum, entry| sum.saturating_add(entry.size))
    }

    /// The memory attributable to the process, in bytes: the proportional set size (`pss`)
    /// when the system reported it, else the resident size, else the explicit heap.
    ///
    /// Only one of them is counted: `pss` already counts every page once (shared pages
    /// proportionally), resident pages contain the heap, and the virtual size is address
    /// space, not memory use.
    pub fn footprint(&self) -> u64 {
        self.non_explicit("pss")
            .or_else(|| self.non_explicit("resident"))
            .unwrap_or_else(|| self.explicit())
    }

    /// The sum of the non-explicit measurements whose first path segment is `name`, if any.
    fn non_explicit(&self, name: &str) -> Option<u64> {
        let mut sum: Option<u64> = None;
        for entry in &self.entries {
            if entry.kind == MemoryKind::NonExplicit
                && entry.path.first().is_some_and(|part| part == name)
            {
                let total = sum.get_or_insert(0);
                *total = total.saturating_add(entry.size);
            }
        }
        sum
    }
}

/// The measurements of every Mercury process, the main process first by flag.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MemoryReport {
    pub processes: Vec<ProcessMemory>,
}

impl MemoryReport {
    fn entries(&self) -> impl Iterator<Item = &MemoryEntry> {
        self.processes
            .iter()
            .flat_map(|process| process.entries.iter())
    }

    /// Every measurement, in bytes.
    pub fn total(&self) -> u64 {
        self.processes
            .iter()
            .fold(0u64, |sum, process| sum.saturating_add(process.total()))
    }

    /// Only the memory Mercury allocated, in bytes.
    pub fn explicit(&self) -> u64 {
        self.processes
            .iter()
            .fold(0u64, |sum, process| sum.saturating_add(process.explicit()))
    }

    /// Bytes per kind, for a breakdown line in the Task Manager.
    pub fn by_kind(&self) -> BTreeMap<MemoryKind, u64> {
        let mut totals = BTreeMap::new();
        for entry in self.entries() {
            let total = totals.entry(entry.kind).or_insert(0u64);
            *total = total.saturating_add(entry.size);
        }
        totals
    }

    /// Bytes per top-level path segment (`"script"`, `"webrender"`, ...), sorted by name.
    /// An entry with an empty path goes under the empty name.
    pub fn by_category(&self) -> BTreeMap<String, u64> {
        let mut totals = BTreeMap::new();
        for entry in self.entries() {
            let category = entry.path.first().cloned().unwrap_or_default();
            let total = totals.entry(category).or_insert(0u64);
            *total = total.saturating_add(entry.size);
        }
        totals
    }

    /// Bytes whose path starts with `prefix` (every entry for an empty prefix).
    pub fn under(&self, prefix: &[&str]) -> u64 {
        self.entries()
            .filter(|entry| {
                entry.path.len() >= prefix.len()
                    && entry
                        .path
                        .iter()
                        .zip(prefix)
                        .all(|(part, wanted)| part == wanted)
            })
            .fold(0u64, |sum, entry| sum.saturating_add(entry.size))
    }

    /// One `(pid, is_main_process, bytes)` row per process, sorted by pid.
    pub fn process_totals(&self) -> Vec<(u32, bool, u64)> {
        let mut totals = self
            .processes
            .iter()
            .map(|process| (process.pid, process.is_main_process, process.total()))
            .collect::<Vec<_>>();
        totals.sort_by_key(|(pid, _, _)| *pid);
        totals
    }

    /// Estimates per-tab memory from the process each tab's page runs in: a process's
    /// [`footprint`](ProcessMemory::footprint) is divided between the tabs in it, with the
    /// remainder handed out one byte at a time in tab order so the rows add up exactly. Pages
    /// share content processes, so a tab's own number does not exist.
    ///
    /// Tabs without a process are left out, and a tab whose process is not in the report gets
    /// 0. The caller must pass every tab sharing a process: `shared_by` counts the slice, so a
    /// missing tab overstates each of the others. Duplicate rows are the caller's too.
    /// Sorted by tab.
    pub fn per_tab(&self, tabs: &[TabMemoryInput]) -> Vec<TabMemory> {
        let mut tabs_per_process = BTreeMap::<u32, Vec<TabId>>::new();
        for input in tabs {
            if let Some(pid) = input.pid {
                tabs_per_process.entry(pid).or_default().push(input.tab);
            }
        }
        for ids in tabs_per_process.values_mut() {
            ids.sort_by_key(|tab| tab.value());
        }
        let footprints = self
            .processes
            .iter()
            .map(|process| (process.pid, process.footprint()))
            .collect::<BTreeMap<_, _>>();
        let mut rows = tabs
            .iter()
            .filter_map(|input| {
                let pid = input.pid?;
                let ids = tabs_per_process.get(&pid)?;
                let shared_by = ids.len().max(1);
                let footprint = footprints.get(&pid).copied().unwrap_or(0);
                let divisor = u64::try_from(shared_by).unwrap_or(1);
                let rank = ids
                    .iter()
                    .position(|tab| *tab == input.tab)
                    .and_then(|rank| u64::try_from(rank).ok())
                    .unwrap_or(0);
                Some(TabMemory {
                    tab: input.tab,
                    // The first `remainder` tabs take one more byte: nothing is truncated.
                    bytes: footprint / divisor
                        + if rank < footprint % divisor { 1 } else { 0 },
                    shared_by,
                })
            })
            .collect::<Vec<_>>();
        rows.sort_by_key(|row| row.tab.value());
        rows
    }
}

/// A tab and the process its page runs in, as the engine knows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabMemoryInput {
    pub tab: TabId,
    pub pid: Option<u32>,
}

/// A tab's estimated memory, for the hover card and the Task Manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabMemory {
    pub tab: TabId,
    pub bytes: u64,
    /// How many tabs share the process: 1 means `bytes` is the tab's own.
    pub shared_by: usize,
}

/// At most one memory report per [`MEMORY_REPORT_REFRESH`].
#[derive(Debug, Default)]
pub struct RefreshThrottle {
    last: Option<Instant>,
}

impl RefreshThrottle {
    /// Whether a report may be asked for now; records the ask when it says yes. Ask only when
    /// you mean it: a refused ask does not move the window, an accepted one does.
    pub fn due(&mut self, now: Instant) -> bool {
        if let Some(last) = self.last
            && now.saturating_duration_since(last) < MEMORY_REPORT_REFRESH
        {
            return false;
        }
        self.last = Some(now);
        true
    }

    /// When [`Self::due`] next says yes, if it ever asked.
    pub fn due_at(&self) -> Option<Instant> {
        self.last.map(|last| last + MEMORY_REPORT_REFRESH)
    }
}
