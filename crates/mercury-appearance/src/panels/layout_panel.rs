// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The Appearance section's pure half: what each control shows for the stored
//! [`AppearanceSettings`], and what a switch or a choice does to them (brief decisions D4 to D8).
//!
//! No Slint and no I/O. [`layout_panel`] turns the stored settings into [`LayoutPanel`], whose plain
//! fields the window copies into its controls; [`set_switch`] and [`set_choice`] are what the
//! window's reports do to the settings. Every value they can write is one
//! `Settings::validated` accepts without a repair (`tests/layout_panel.rs` walks them all).

use mercury_settings::{AppearanceSettings, DockStart};

use crate::resolve::Layout;

/// The note under the Tab bar switch while the Mercury layout is chosen (D5).
const MERCURY_DOCK_NOTE: &str = "A planet for each tab group, at the bottom of the page. It gets smaller while you scroll or type.";

/// The note under the Tab bar switch while the Classic layout is chosen (D5).
const CLASSIC_DOCK_NOTE: &str =
    "Optional in Classic, which has the tab strip. Off unless you turn it on.";

/// The two sizes the tab bar can start with, in the order the choice lists them.
const DOCK_STARTS: [DockStart; 2] = [DockStart::Open, DockStart::Shrunk];

/// The layout the stored id names; the default for an id this version does not know (settings
/// that went through `Settings::validated` never have one).
fn layout_of(settings: &AppearanceSettings) -> Layout {
    Layout::from_id(&settings.layout).unwrap_or_default()
}

/// A switch of the Appearance section. [`name`](Self::name) is the string the Slint side sends in
/// `AppearanceUi.toggled`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    /// "Tab bar": `dock` under the Mercury layout, `dock_in_classic` under Classic (D5).
    Dock,
    /// "Group keys (⌥ + letter)": `keys.enabled`.
    Keys,
}

impl Control {
    /// Every switch, in the order the section draws them.
    pub const ALL: [Self; 2] = [Self::Dock, Self::Keys];

    /// The switch the Slint side named, or `None` for a name this version does not know: "dock",
    /// "keys".
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|control| control.name() == name)
    }

    /// The name the Slint side uses for this switch.
    pub fn name(self) -> &'static str {
        match self {
            Self::Dock => "dock",
            Self::Keys => "keys",
        }
    }
}

/// A list choice of the Appearance section. [`name`](Self::name) is the string the Slint side
/// sends in `AppearanceUi.chosen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    /// The layout card: index 0 Mercury, 1 Classic.
    Layout,
    /// How the tab bar starts: 0 full size, 1 small.
    DockStarts,
    /// The palette card: an index into `palettes::selectable()`; writes both schemes.
    Palette,
}

impl Choice {
    /// Every choice, in the order the section draws them.
    pub const ALL: [Self; 3] = [Self::Layout, Self::DockStarts, Self::Palette];

    /// The choice the Slint side named, or `None`: "layout", "dock-starts", "palette".
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name() == name)
    }

    /// The name the Slint side uses for this choice.
    pub fn name(self) -> &'static str {
        match self {
            Self::Layout => "layout",
            Self::DockStarts => "dock-starts",
            Self::Palette => "palette",
        }
    }
}

/// What the user did in the Appearance section, as `mercury-ui` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceAction {
    /// A switch was turned on or off.
    Switch(Control, bool),
    /// An item of a list was chosen.
    Choice(Choice, usize),
}

/// What every control of the section shows. Plain fields, so the Slint side only copies them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutPanel {
    /// The chosen layout card: 0 Mercury, 1 Classic.
    pub layout_index: usize,
    /// The Tab bar switch, for the chosen layout (D5).
    pub dock: bool,
    /// The note under the Tab bar switch, which names the layout (D5).
    pub dock_note: String,
    /// How the tab bar starts: 0 full size, 1 small.
    pub dock_starts_index: usize,
    /// "Group keys (⌥ + letter)".
    pub keys: bool,
    /// The one note of D4: empty when the interface is live.
    pub note: String,
}

/// Applies a switch. `Dock` writes the field of the layout that is chosen (D5) and nothing else
/// changes.
pub fn set_switch(settings: &mut AppearanceSettings, control: Control, on: bool) {
    let layout = layout_of(settings);
    let groups = &mut settings.tab_groups;
    match control {
        Control::Dock => match layout {
            Layout::Mercury => groups.dock = on,
            Layout::Classic => groups.dock_in_classic = on,
        },
        Control::Keys => groups.keys.enabled = on,
    }
}

/// Applies a list choice. Returns `false`, and changes nothing, for an index outside the list.
pub fn set_choice(settings: &mut AppearanceSettings, choice: Choice, index: usize) -> bool {
    match choice {
        Choice::Layout => {
            let Some(layout) = Layout::ALL.get(index) else {
                return false;
            };
            layout.id().clone_into(&mut settings.layout);
        }
        Choice::DockStarts => {
            let Some(&start) = DOCK_STARTS.get(index) else {
                return false;
            };
            settings.tab_groups.dock_starts = start;
        }
        Choice::Palette => return super::palette_panel::set_palette(settings, index),
    }
    true
}

/// What the section shows for `settings`. `interface_live` is
/// `mercury_ui::settings_sections::TAB_GROUP_INTERFACE_LIVE` (D4): when it is `false`,
/// [`LayoutPanel::note`] holds the note of D4, otherwise it is empty.
pub fn layout_panel(settings: &AppearanceSettings, interface_live: bool) -> LayoutPanel {
    let layout = layout_of(settings);
    let groups = &settings.tab_groups;
    let (dock, dock_note) = match layout {
        Layout::Mercury => (groups.dock, MERCURY_DOCK_NOTE),
        Layout::Classic => (groups.dock_in_classic, CLASSIC_DOCK_NOTE),
    };
    LayoutPanel {
        layout_index: Layout::ALL
            .iter()
            .position(|&candidate| candidate == layout)
            .unwrap_or_default(),
        dock,
        dock_note: dock_note.to_owned(),
        dock_starts_index: DOCK_STARTS
            .iter()
            .position(|&start| start == groups.dock_starts)
            .unwrap_or_default(),
        keys: groups.keys.enabled,
        note: if interface_live {
            String::new()
        } else {
            super::INTERFACE_NOTE.to_owned()
        },
    }
}
