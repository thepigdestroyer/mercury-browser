// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Container identity: the reserved default, the book of containers and its limits.
//!
//! [`ContainerId::DEFAULT`] (0) is the container every existing tab is in: it
//! maps to the engine's default storage partition ([`ContainerId::storage_key`]
//! is `None`), so shipping containers never loses a login (spec D1). Every other
//! id maps to its own partition key. Ids are never reused and are bounded by
//! [`MAX_CONTAINER_ID`] because Slint carries them as `int`.
//!
//! The book keeps containers in creation order, the default first. It stores
//! names and preset names only; files and JSON belong to the desktop layer.

use std::fmt;

use crate::style::{ContainerColor, ContainerIcon, Style, next_style};

/// The most containers one profile holds, the default included.
pub const MAX_CONTAINERS: usize = 64;
/// The longest container name, in bytes (UTF-8).
pub const MAX_NAME_BYTES: usize = 64;
/// The largest container id; Slint's `int` carries ids.
pub const MAX_CONTAINER_ID: u64 = i32::MAX as u64;
/// The prefix of a non-default container's storage partition key.
pub const STORAGE_KEY_PREFIX: &str = "mercury-container-";

/// Names a container for the life of a profile.
///
/// Ids are never reused: the next id is saved with the profile, and a removed
/// container's id is burnt. [`Self::DEFAULT`] is the reserved default container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContainerId(u64);

impl ContainerId {
    /// The default container: the engine's default storage partition.
    pub const DEFAULT: Self = Self(0);

    /// An id from its stored number.
    ///
    /// This does not validate: it is for constants such as [`Self::DEFAULT`]
    /// and for callers that already checked the number. Stored or untrusted ids
    /// (a corrupt session) go through [`Self::try_new`], so D7's fallback is
    /// decided against a validated id rather than a raw number.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Whether `value` can be a container id (at most [`MAX_CONTAINER_ID`]).
    pub const fn is_valid(value: u64) -> bool {
        value <= MAX_CONTAINER_ID
    }

    /// An id from its stored number, or `None` when it is out of range.
    pub const fn try_new(value: u64) -> Option<Self> {
        if Self::is_valid(value) {
            Some(Self(value))
        } else {
            None
        }
    }

    /// The stored number.
    pub const fn value(self) -> u64 {
        self.0
    }

    /// Whether this is [`Self::DEFAULT`].
    pub const fn is_default(self) -> bool {
        self.0 == 0
    }

    /// The storage partition key of this container.
    ///
    /// `None` means the engine's default partition: the default container is
    /// where every existing cookie already lives (spec D1). Any other container
    /// gets `mercury-container-<id>`.
    pub fn storage_key(self) -> Option<String> {
        if self.is_default() {
            None
        } else {
            Some(format!("{STORAGE_KEY_PREFIX}{}", self.0))
        }
    }
}

impl fmt::Display for ContainerId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// What a container is for. Only the name is stored; unknown names read as
/// [`ContainerKind::Custom`], so a newer profile never fails to load (spec D7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerKind {
    Personal,
    Work,
    Shopping,
    Banking,
    Custom,
}

impl ContainerKind {
    /// The stored name: lower case, for example `"work"`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Personal => "personal",
            Self::Work => "work",
            Self::Shopping => "shopping",
            Self::Banking => "banking",
            Self::Custom => "custom",
        }
    }

    /// The kind stored as `name`; anything unknown is [`Self::Custom`].
    pub fn from_name(name: &str) -> Self {
        match name {
            "personal" => Self::Personal,
            "work" => Self::Work,
            "shopping" => Self::Shopping,
            "banking" => Self::Banking,
            _ => Self::Custom,
        }
    }
}

/// One container: its stable id, its display name, its kind, its style and
/// whether it is temporary (removed with its last tab).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    id: ContainerId,
    name: String,
    kind: ContainerKind,
    style: Style,
    temporary: bool,
}

impl Container {
    fn new(id: ContainerId, name: &str, kind: ContainerKind, style: Style) -> Self {
        Self {
            id,
            name: name.to_owned(),
            kind,
            style,
            temporary: false,
        }
    }

    /// Rebuilds one container from saved values (the persistence round-trip).
    ///
    /// The id must be a valid [`ContainerId`], the name is trimmed and checked
    /// like a new one, and the default cannot be temporary. The book checks
    /// uniqueness across containers in [`ContainerBook::restore`].
    pub fn restore(
        id: ContainerId,
        name: &str,
        kind: ContainerKind,
        style: Style,
        temporary: bool,
    ) -> Result<Self, ContainerError> {
        if !ContainerId::is_valid(id.value()) {
            return Err(ContainerError::InvalidContainerId);
        }
        if id.is_default() && temporary {
            return Err(ContainerError::ReservedContainer);
        }
        let name = validate_name(name)?;
        Ok(Self {
            id,
            name: name.to_owned(),
            kind,
            style,
            temporary,
        })
    }

    /// The stable id.
    pub fn id(&self) -> ContainerId {
        self.id
    }

    /// The display name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What the container is for.
    pub fn kind(&self) -> ContainerKind {
        self.kind
    }

    /// The colour and icon.
    pub fn style(&self) -> Style {
        self.style
    }

    /// Whether this is a throwaway container, removed with its last tab.
    pub fn is_temporary(&self) -> bool {
        self.temporary
    }

    /// Whether this is the reserved default container.
    pub fn is_default(&self) -> bool {
        self.id.is_default()
    }
}

/// Why a container change was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerError {
    /// No container has this id.
    UnknownContainer,
    /// The default container cannot be removed, renamed or made temporary.
    ReservedContainer,
    /// Another container already has this name (case-insensitive).
    DuplicateName,
    /// The name is empty after trimming.
    EmptyName,
    /// The name is longer than [`MAX_NAME_BYTES`] bytes.
    NameTooLong,
    /// The profile already holds [`MAX_CONTAINERS`] containers.
    TooManyContainers,
    /// All ids up to [`MAX_CONTAINER_ID`] have been handed out.
    NoMoreIds,
    /// The id is above [`MAX_CONTAINER_ID`] and cannot come from a valid profile.
    InvalidContainerId,
    /// Two saved containers have the same id.
    DuplicateContainerId,
    /// A saved book has no default container.
    MissingDefault,
}

impl fmt::Display for ContainerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::UnknownContainer => "no such container",
            Self::ReservedContainer => "the default container is reserved",
            Self::DuplicateName => "a container with that name already exists",
            Self::EmptyName => "a container name cannot be empty",
            Self::NameTooLong => "the container name is too long",
            Self::TooManyContainers => "there are too many containers",
            Self::NoMoreIds => "there are no container ids left",
            Self::InvalidContainerId => "the container id is out of range",
            Self::DuplicateContainerId => "two containers have the same id",
            Self::MissingDefault => "a container book needs the default container",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for ContainerError {}

/// Every container of one profile, in creation order with the default first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerBook {
    next_id: u64,
    containers: Vec<Container>,
}

impl Default for ContainerBook {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl ContainerBook {
    /// The four starting containers: Personal (the default), Work, Shopping and
    /// Banking, each with its own colour and icon.
    pub fn with_defaults() -> Self {
        let containers = vec![
            Container::new(
                ContainerId::DEFAULT,
                "Personal",
                ContainerKind::Personal,
                Style::new(ContainerColor::Blue, ContainerIcon::Fingerprint),
            ),
            Container::new(
                ContainerId::new(1),
                "Work",
                ContainerKind::Work,
                Style::new(ContainerColor::Amber, ContainerIcon::Briefcase),
            ),
            Container::new(
                ContainerId::new(2),
                "Shopping",
                ContainerKind::Shopping,
                Style::new(ContainerColor::Rose, ContainerIcon::Cart),
            ),
            Container::new(
                ContainerId::new(3),
                "Banking",
                ContainerKind::Banking,
                Style::new(ContainerColor::Green, ContainerIcon::Bank),
            ),
        ];
        Self {
            next_id: 4,
            containers,
        }
    }

    /// Rebuilds a saved book from its containers and saved next id.
    ///
    /// The default is moved first, ids and names must be unique, and the book
    /// is bounded like a live one. The next id is never below `max(id) + 1`, so
    /// a stale or corrupt saved counter cannot reissue an id after a restart
    /// (spec D2); it is capped at `MAX_CONTAINER_ID + 1` (no ids left).
    pub fn restore(
        containers: impl IntoIterator<Item = Container>,
        next_id: u64,
    ) -> Result<Self, ContainerError> {
        let mut validated: Vec<Container> = Vec::new();
        for container in containers {
            if validated.len() >= MAX_CONTAINERS {
                return Err(ContainerError::TooManyContainers);
            }
            if validated
                .iter()
                .any(|saved| saved.id == container.id)
            {
                return Err(ContainerError::DuplicateContainerId);
            }
            if validated
                .iter()
                .any(|saved| names_equal(&saved.name, &container.name))
            {
                return Err(ContainerError::DuplicateName);
            }
            validated.push(container);
        }
        let default_index = validated
            .iter()
            .position(Container::is_default)
            .ok_or(ContainerError::MissingDefault)?;
        let default = validated.remove(default_index);
        validated.insert(0, default);
        let max_id = validated
            .iter()
            .map(|container| container.id.value())
            .max()
            .unwrap_or(0);
        let next_id = next_id.max(max_id + 1).min(MAX_CONTAINER_ID + 1);
        Ok(Self {
            next_id,
            containers: validated,
        })
    }

    /// The container with this id.
    pub fn get(&self, id: ContainerId) -> Option<&Container> {
        self.containers.iter().find(|container| container.id == id)
    }

    /// Whether a container with this id exists.
    pub fn contains(&self, id: ContainerId) -> bool {
        self.get(id).is_some()
    }

    /// How many containers there are; always at least one.
    pub fn len(&self) -> usize {
        self.containers.len()
    }

    /// Whether there are no containers. A book always holds the default, so
    /// this is `false`; it exists because clippy asks for it beside [`Self::len`].
    pub fn is_empty(&self) -> bool {
        self.containers.is_empty()
    }

    /// Every container, in creation order with the default first.
    pub fn iter(&self) -> impl Iterator<Item = &Container> {
        self.containers.iter()
    }

    /// The id the next added container gets.
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Adds a container with the least-used colour and icon.
    pub fn add(&mut self, name: &str, kind: ContainerKind) -> Result<ContainerId, ContainerError> {
        let style = next_style(self.containers.iter().map(Container::style));
        self.add_with_style(name, kind, style)
    }

    /// Adds a container with an explicit style (a user pick may duplicate one).
    pub fn add_with_style(
        &mut self,
        name: &str,
        kind: ContainerKind,
        style: Style,
    ) -> Result<ContainerId, ContainerError> {
        if self.containers.len() >= MAX_CONTAINERS {
            return Err(ContainerError::TooManyContainers);
        }
        if self.next_id > MAX_CONTAINER_ID {
            return Err(ContainerError::NoMoreIds);
        }
        let name = self.clean_name(name, None)?;
        let id = ContainerId::new(self.next_id);
        self.next_id += 1;
        self.containers.push(Container {
            id,
            name,
            kind,
            style,
            temporary: false,
        });
        Ok(id)
    }

    /// Removes a container and returns it. The default is reserved; the caller
    /// must have moved the container's tabs first (spec D6).
    pub fn remove(&mut self, id: ContainerId) -> Result<Container, ContainerError> {
        if id.is_default() {
            return Err(ContainerError::ReservedContainer);
        }
        let index = self
            .containers
            .iter()
            .position(|container| container.id == id)
            .ok_or(ContainerError::UnknownContainer)?;
        Ok(self.containers.remove(index))
    }

    /// Renames a container; the name is trimmed and must be unique
    /// case-insensitively. The default is reserved.
    pub fn rename(&mut self, id: ContainerId, name: &str) -> Result<(), ContainerError> {
        if !self.contains(id) {
            return Err(ContainerError::UnknownContainer);
        }
        if id.is_default() {
            return Err(ContainerError::ReservedContainer);
        }
        let name = self.clean_name(name, Some(id))?;
        if let Some(container) = self
            .containers
            .iter_mut()
            .find(|container| container.id == id)
        {
            container.name = name;
        }
        Ok(())
    }

    /// Sets a container's colour and icon. Allowed on the default too.
    pub fn set_style(&mut self, id: ContainerId, style: Style) -> Result<(), ContainerError> {
        let container = self
            .containers
            .iter_mut()
            .find(|container| container.id == id)
            .ok_or(ContainerError::UnknownContainer)?;
        container.style = style;
        Ok(())
    }

    /// Marks a container temporary (removed with its last tab) or not. The
    /// default cannot become temporary; clearing the flag on it is a no-op.
    pub fn set_temporary(
        &mut self,
        id: ContainerId,
        temporary: bool,
    ) -> Result<(), ContainerError> {
        if id.is_default() && temporary {
            return Err(ContainerError::ReservedContainer);
        }
        let container = self
            .containers
            .iter_mut()
            .find(|container| container.id == id)
            .ok_or(ContainerError::UnknownContainer)?;
        container.temporary = temporary;
        Ok(())
    }

    /// Trims and checks a name, ignoring `except` for the uniqueness check.
    fn clean_name(
        &self,
        name: &str,
        except: Option<ContainerId>,
    ) -> Result<String, ContainerError> {
        let name = validate_name(name)?;
        let duplicate = self.containers.iter().any(|container| {
            Some(container.id) != except && names_equal(&container.name, name)
        });
        if duplicate {
            return Err(ContainerError::DuplicateName);
        }
        Ok(name.to_owned())
    }

    /// Test-only: start the id counter at a chosen value (the id-space limit).
    #[cfg(test)]
    fn set_next_id(&mut self, next_id: u64) {
        self.next_id = next_id;
    }
}

/// Trims a name and checks its shape (non-empty, byte-bounded).
fn validate_name(name: &str) -> Result<&str, ContainerError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ContainerError::EmptyName);
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(ContainerError::NameTooLong);
    }
    Ok(name)
}

/// Whether two names are the same for uniqueness (case-insensitively).
///
/// No-dependency Unicode case folding: equal after lower-casing *or* after
/// upper-casing catches both the common folds (`"Work"`/`"work"`) and the
/// multi-character ones (`"ß"`/`"SS"`, `"ﬁ"`/`"fi"`). It can over-fold a few
/// pairs (`"ı"`/`"I"`); over-folding only refuses a name, never lets a duplicate
/// through.
fn names_equal(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase() || left.to_uppercase() == right.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_personal_work_shopping_banking() {
        let book = ContainerBook::with_defaults();
        let names: Vec<_> = book.iter().map(|container| container.name()).collect();
        assert_eq!(names, ["Personal", "Work", "Shopping", "Banking"]);
        let default = book.get(ContainerId::DEFAULT).unwrap();
        assert_eq!(default.kind(), ContainerKind::Personal);
        assert!(default.is_default());
        assert_eq!(book.len(), 4);
        assert!(!book.is_empty());
    }

    #[test]
    fn ids_start_after_the_defaults_and_are_never_reused() {
        let mut book = ContainerBook::with_defaults();
        let id = book.add("Research", ContainerKind::Custom).unwrap();
        assert_eq!(id.value(), 4);
        assert_eq!(book.next_id(), 5);
        book.remove(id).unwrap();
        let next = book.add("Research", ContainerKind::Custom).unwrap();
        assert_eq!(next.value(), 5);
    }

    #[test]
    fn the_default_cannot_be_removed_renamed_or_made_temporary() {
        let mut book = ContainerBook::with_defaults();
        assert_eq!(
            book.remove(ContainerId::DEFAULT),
            Err(ContainerError::ReservedContainer)
        );
        assert_eq!(
            book.rename(ContainerId::DEFAULT, "x"),
            Err(ContainerError::ReservedContainer)
        );
        assert_eq!(
            book.set_temporary(ContainerId::DEFAULT, true),
            Err(ContainerError::ReservedContainer)
        );
        // Clearing a flag the default can never have is harmless.
        assert!(book.set_temporary(ContainerId::DEFAULT, false).is_ok());
        let style = Style::new(ContainerColor::Mint, ContainerIcon::Globe);
        assert!(book.set_style(ContainerId::DEFAULT, style).is_ok());
        assert_eq!(book.get(ContainerId::DEFAULT).unwrap().style(), style);
        assert_eq!(
            book.set_style(ContainerId::new(999), style),
            Err(ContainerError::UnknownContainer)
        );
        assert_eq!(
            book.set_temporary(ContainerId::new(999), true),
            Err(ContainerError::UnknownContainer)
        );
    }

    #[test]
    fn names_are_trimmed_unique_case_insensitively_and_bounded() {
        let mut book = ContainerBook::with_defaults();
        assert_eq!(
            book.add("  ", ContainerKind::Custom),
            Err(ContainerError::EmptyName)
        );
        assert_eq!(
            book.add("work", ContainerKind::Custom),
            Err(ContainerError::DuplicateName)
        );
        assert_eq!(
            book.add(&"x".repeat(MAX_NAME_BYTES + 1), ContainerKind::Custom),
            Err(ContainerError::NameTooLong)
        );
        let id = book.add("  Research  ", ContainerKind::Custom).unwrap();
        assert_eq!(book.get(id).unwrap().name(), "Research");
        assert_eq!(book.rename(id, "work"), Err(ContainerError::DuplicateName));
        book.rename(id, "Lab").unwrap();
        assert_eq!(book.get(id).unwrap().name(), "Lab");

        // Multi-character folds, not just ASCII lower-casing.
        let folded = book.add("Straße", ContainerKind::Custom).unwrap();
        assert_eq!(
            book.add("STRASSE", ContainerKind::Custom),
            Err(ContainerError::DuplicateName)
        );
        book.rename(folded, "Strasse 2").unwrap();

        assert_eq!(
            book.rename(ContainerId::new(999), "Other"),
            Err(ContainerError::UnknownContainer)
        );
    }

    #[test]
    fn the_book_is_bounded_by_count_and_id_space() {
        let mut book = ContainerBook::with_defaults();
        for index in 0..(MAX_CONTAINERS - book.len()) {
            book.add(&format!("extra {index}"), ContainerKind::Custom)
                .unwrap();
        }
        assert_eq!(book.len(), MAX_CONTAINERS);
        assert_eq!(
            book.add("one too many", ContainerKind::Custom),
            Err(ContainerError::TooManyContainers)
        );

        let mut book = ContainerBook::with_defaults();
        book.set_next_id(MAX_CONTAINER_ID);
        book.add("last", ContainerKind::Custom).unwrap();
        assert_eq!(
            book.add("none", ContainerKind::Custom),
            Err(ContainerError::NoMoreIds)
        );
    }

    fn saved(id: u64, name: &str, temporary: bool) -> Container {
        Container::restore(
            ContainerId::new(id),
            name,
            ContainerKind::Custom,
            Style::new(ContainerColor::Teal, ContainerIcon::Globe),
            temporary,
        )
        .unwrap()
    }

    #[test]
    fn a_saved_book_restores_past_every_stored_id() {
        let book = ContainerBook::restore(
            [saved(0, "Personal", false), saved(9, "Old", false), saved(2, "Work", false)],
            3, // a stale counter must not reissue 3..=9
        )
        .unwrap();
        assert_eq!(book.len(), 3);
        assert_eq!(book.iter().next().unwrap().id(), ContainerId::DEFAULT);
        assert_eq!(book.next_id(), 10);
        let mut book = book;
        assert_eq!(
            book.add("New", ContainerKind::Custom).unwrap().value(),
            10
        );

        // A second round-trip keeps the counter: nothing is ever reissued.
        let containers: Vec<_> = book.iter().cloned().collect();
        let mut again = ContainerBook::restore(containers, book.next_id()).unwrap();
        assert_eq!(
            again.add("Newer", ContainerKind::Custom).unwrap().value(),
            11
        );
    }

    #[test]
    fn a_saved_next_id_is_kept_within_the_id_space() {
        let book = ContainerBook::restore([saved(0, "Personal", false), saved(5, "Work", false)], 7)
            .unwrap();
        assert_eq!(book.next_id(), 7);
        let book = ContainerBook::restore([saved(0, "Personal", false)], MAX_CONTAINER_ID + 5)
            .unwrap();
        assert_eq!(book.next_id(), MAX_CONTAINER_ID + 1);
    }

    #[test]
    fn restoring_rejects_broken_books() {
        let style = Style::new(ContainerColor::Mint, ContainerIcon::Globe);
        assert_eq!(
            ContainerBook::restore([], 1),
            Err(ContainerError::MissingDefault)
        );
        assert_eq!(
            ContainerBook::restore([saved(1, "Work", false)], 2),
            Err(ContainerError::MissingDefault)
        );
        assert_eq!(
            ContainerBook::restore(
                [saved(0, "Personal", false), saved(0, "Again", false)],
                2
            ),
            Err(ContainerError::DuplicateContainerId)
        );
        assert_eq!(
            ContainerBook::restore(
                [
                    saved(0, "Personal", false),
                    saved(1, "Work", false),
                    saved(1, "Other", false),
                ],
                3
            ),
            Err(ContainerError::DuplicateContainerId)
        );
        assert_eq!(
            ContainerBook::restore(
                [
                    saved(0, "Personal", false),
                    saved(1, "Work", false),
                    saved(2, "work", false),
                ],
                4
            ),
            Err(ContainerError::DuplicateName)
        );
        assert_eq!(
            Container::restore(
                ContainerId::new(MAX_CONTAINER_ID + 1),
                "x",
                ContainerKind::Custom,
                style,
                false
            ),
            Err(ContainerError::InvalidContainerId)
        );
        assert_eq!(
            Container::restore(
                ContainerId::DEFAULT,
                "Personal",
                ContainerKind::Personal,
                style,
                true
            ),
            Err(ContainerError::ReservedContainer)
        );
    }

    #[test]
    fn ids_above_the_slint_int_are_rejected() {
        assert!(ContainerId::is_valid(MAX_CONTAINER_ID));
        assert!(!ContainerId::is_valid(MAX_CONTAINER_ID + 1));
        assert_eq!(
            ContainerId::try_new(MAX_CONTAINER_ID).map(ContainerId::value),
            Some(MAX_CONTAINER_ID)
        );
        assert_eq!(ContainerId::try_new(MAX_CONTAINER_ID + 1), None);
    }

    #[test]
    fn storage_keys_leave_the_default_partition_alone() {
        assert_eq!(ContainerId::DEFAULT.storage_key(), None);
        assert_eq!(
            ContainerId::new(7).storage_key().as_deref(),
            Some("mercury-container-7")
        );
        assert_eq!(
            ContainerId::new(MAX_CONTAINER_ID).storage_key().as_deref(),
            Some("mercury-container-2147483647")
        );
    }

    #[test]
    fn kind_names_round_trip_with_custom_as_the_fallback() {
        for kind in [
            ContainerKind::Personal,
            ContainerKind::Work,
            ContainerKind::Shopping,
            ContainerKind::Banking,
            ContainerKind::Custom,
        ] {
            assert_eq!(ContainerKind::from_name(kind.name()), kind);
        }
        assert_eq!(ContainerKind::from_name("future"), ContainerKind::Custom);
    }
}
