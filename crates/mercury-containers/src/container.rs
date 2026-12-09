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
    /// default cannot be temporary.
    pub fn set_temporary(
        &mut self,
        id: ContainerId,
        temporary: bool,
    ) -> Result<(), ContainerError> {
        if id.is_default() {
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
        let name = name.trim();
        if name.is_empty() {
            return Err(ContainerError::EmptyName);
        }
        if name.len() > MAX_NAME_BYTES {
            return Err(ContainerError::NameTooLong);
        }
        let folded = name.to_lowercase();
        let duplicate = self.containers.iter().any(|container| {
            Some(container.id) != except && container.name.to_lowercase() == folded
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
        let style = Style::new(ContainerColor::Mint, ContainerIcon::Globe);
        assert!(book.set_style(ContainerId::DEFAULT, style).is_ok());
        assert_eq!(book.get(ContainerId::DEFAULT).unwrap().style(), style);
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
