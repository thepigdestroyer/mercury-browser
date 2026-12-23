// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The eight profile colours. The id is what the registry stores; it never changes.

use serde::{Deserialize, Serialize};

/// A profile's colour, from a fixed palette of eight.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub enum ProfileColour {
    /// Red.
    Red,
    /// Orange.
    Orange,
    /// Yellow.
    Yellow,
    /// Green.
    Green,
    /// Blue, the default.
    #[default]
    Blue,
    /// Purple.
    Purple,
    /// Pink.
    Pink,
    /// Graphite, the guest window's colour.
    Graphite,
}

/// Why a string is not a colour id.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("no profile colour is called {0:?}")]
pub struct ColourError(pub String);

impl ProfileColour {
    /// Every colour, in the picker's order.
    pub const ALL: [Self; 8] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Graphite,
    ];

    /// The stable id stored in the registry.
    pub fn id(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Graphite => "graphite",
        }
    }

    /// The user-facing name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::Graphite => "Graphite",
        }
    }

    /// The colour with this id, if any.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|colour| colour.id() == id)
    }

    /// The first colour not in `used`, for a new profile; blue when all eight are taken.
    pub fn first_unused(used: impl IntoIterator<Item = Self>) -> Self {
        let used = used.into_iter().collect::<Vec<_>>();
        Self::ALL
            .into_iter()
            .find(|colour| !used.contains(colour))
            .unwrap_or(Self::Blue)
    }
}

impl std::fmt::Display for ProfileColour {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.id())
    }
}

impl TryFrom<String> for ProfileColour {
    type Error = ColourError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::from_id(&value).ok_or(ColourError(value))
    }
}

impl From<ProfileColour> for String {
    fn from(colour: ProfileColour) -> Self {
        colour.id().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_colour_round_trips_through_its_id() {
        for colour in ProfileColour::ALL {
            assert_eq!(ProfileColour::from_id(colour.id()), Some(colour));
        }
    }

    #[test]
    fn the_first_unused_colour_is_taken_from_the_palette_order() {
        assert_eq!(ProfileColour::first_unused([]), ProfileColour::Red);
        assert_eq!(
            ProfileColour::first_unused([ProfileColour::Red, ProfileColour::Orange]),
            ProfileColour::Yellow
        );
        assert_eq!(
            ProfileColour::first_unused(ProfileColour::ALL),
            ProfileColour::Blue
        );
    }

    #[test]
    fn an_unknown_id_is_refused() {
        assert_eq!(
            ProfileColour::try_from("chartreuse".to_owned()),
            Err(ColourError("chartreuse".to_owned()))
        );
    }
}
