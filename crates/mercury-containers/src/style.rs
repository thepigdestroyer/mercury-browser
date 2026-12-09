// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The colour and icon identity of a container, and the hand-out order.
//!
//! Only preset names are stored (`"blue"`, `"briefcase"`), exactly like tab
//! groups: what the names look like is palette data in the UI. [`ContainerColor::ALL`]
//! and [`ContainerIcon::ALL`] are the hand-out order and a contract -- new
//! containers take the least-used preset, ties going to the earlier one, so a
//! reorder is a migration (see the spec, D3/D4).

/// A container's colour preset. The name is what `settings.json` stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ContainerColor {
    Blue,
    Amber,
    Rose,
    Green,
    Orchid,
    Mint,
    Teal,
    Plum,
    Lime,
    Slate,
}

impl ContainerColor {
    /// Every colour, in the order a new container takes them.
    pub const ALL: [Self; 10] = [
        Self::Blue,
        Self::Amber,
        Self::Rose,
        Self::Green,
        Self::Orchid,
        Self::Mint,
        Self::Teal,
        Self::Plum,
        Self::Lime,
        Self::Slate,
    ];

    /// The stored name: lower case, for example `"blue"`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Amber => "amber",
            Self::Rose => "rose",
            Self::Green => "green",
            Self::Orchid => "orchid",
            Self::Mint => "mint",
            Self::Teal => "teal",
            Self::Plum => "plum",
            Self::Lime => "lime",
            Self::Slate => "slate",
        }
    }

    /// The colour stored as `name`: exactly the lower-case name. `None` for an
    /// unknown name, so the caller decides the fallback (the spec's D7).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }

    /// Position in [`Self::ALL`].
    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|preset| *preset == self)
            .unwrap_or(0)
    }
}

/// A container's icon preset. The name is what `settings.json` stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ContainerIcon {
    Fingerprint,
    Briefcase,
    Cart,
    Bank,
    Globe,
    Code,
    Shield,
    Heart,
    Book,
    Key,
}

impl ContainerIcon {
    /// Every icon, in the order a new container takes them.
    pub const ALL: [Self; 10] = [
        Self::Fingerprint,
        Self::Briefcase,
        Self::Cart,
        Self::Bank,
        Self::Globe,
        Self::Code,
        Self::Shield,
        Self::Heart,
        Self::Book,
        Self::Key,
    ];

    /// The stored name: lower case, for example `"briefcase"`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fingerprint => "fingerprint",
            Self::Briefcase => "briefcase",
            Self::Cart => "cart",
            Self::Bank => "bank",
            Self::Globe => "globe",
            Self::Code => "code",
            Self::Shield => "shield",
            Self::Heart => "heart",
            Self::Book => "book",
            Self::Key => "key",
        }
    }

    /// The icon stored as `name`: exactly the lower-case name. `None` for an
    /// unknown name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }

    /// Position in [`Self::ALL`].
    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|preset| *preset == self)
            .unwrap_or(0)
    }
}

/// One container's colour and icon together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Style {
    color: ContainerColor,
    icon: ContainerIcon,
}

impl Style {
    /// A style from an explicit colour and icon.
    pub const fn new(color: ContainerColor, icon: ContainerIcon) -> Self {
        Self { color, icon }
    }

    /// The colour.
    pub const fn color(self) -> ContainerColor {
        self.color
    }

    /// The icon.
    pub const fn icon(self) -> ContainerIcon {
        self.icon
    }
}

/// The least-used colour and the least-used icon among `used`.
///
/// Ties go to the earlier preset in [`ContainerColor::ALL`] /
/// [`ContainerIcon::ALL`], so the hand-out is deterministic; with nothing used
/// it is the first of each. Colours and icons are counted independently.
pub fn next_style(used: impl IntoIterator<Item = Style>) -> Style {
    let mut colors = [0usize; ContainerColor::ALL.len()];
    let mut icons = [0usize; ContainerIcon::ALL.len()];
    for style in used {
        colors[style.color().index()] += 1;
        icons[style.icon().index()] += 1;
    }
    Style::new(
        ContainerColor::ALL[least_used(&colors)],
        ContainerIcon::ALL[least_used(&icons)],
    )
}

/// The index of the smallest count; the first one on a tie.
fn least_used(counts: &[usize]) -> usize {
    let mut best = 0;
    for (index, count) in counts.iter().enumerate() {
        if *count < counts[best] {
            best = index;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_names_round_trip_and_lists_are_the_contract() {
        for color in ContainerColor::ALL {
            assert_eq!(ContainerColor::from_name(color.name()), Some(color));
        }
        for icon in ContainerIcon::ALL {
            assert_eq!(ContainerIcon::from_name(icon.name()), Some(icon));
        }
        assert_eq!(ContainerColor::from_name("Blue"), None);
        assert_eq!(ContainerIcon::from_name("nope"), None);
        assert_eq!(ContainerColor::ALL.len(), ContainerIcon::ALL.len());
    }

    #[test]
    fn the_first_style_is_the_first_preset() {
        assert_eq!(
            next_style([]),
            Style::new(ContainerColor::Blue, ContainerIcon::Fingerprint)
        );
    }

    #[test]
    fn the_least_used_preset_wins_and_ties_go_earliest() {
        let used = [
            Style::new(ContainerColor::Blue, ContainerIcon::Fingerprint),
            Style::new(ContainerColor::Blue, ContainerIcon::Briefcase),
            Style::new(ContainerColor::Amber, ContainerIcon::Briefcase),
        ];
        assert_eq!(
            next_style(used),
            Style::new(ContainerColor::Rose, ContainerIcon::Cart)
        );
    }

    #[test]
    fn colours_and_icons_cycle_independently() {
        let mut used = Vec::new();
        for _ in 0..ContainerColor::ALL.len() {
            let style = next_style(used.clone());
            used.push(style);
        }
        let eleventh = next_style(used);
        assert_eq!(eleventh.color(), ContainerColor::ALL[0]);
        assert_eq!(eleventh.icon(), ContainerIcon::ALL[0]);
    }
}
