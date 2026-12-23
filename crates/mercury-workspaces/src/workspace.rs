// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Workspace identity and the values a workspace stores: its id, its icon, its name and the
//! home URL of an Essentials pin.

use std::fmt;

use mercury_settings::MAX_URL_BYTES;
use url::Url;

/// The most workspaces one window holds (the session file's limit too).
pub const MAX_WORKSPACES: usize = 64;
/// The longest workspace name, in bytes (the session file's limit too).
pub const MAX_WORKSPACE_NAME_BYTES: usize = 64;
/// The largest workspace id. Slint's `int` carries ids, so they stay within `i32`.
pub const MAX_WORKSPACE_ID: u64 = i32::MAX as u64;

/// Names a workspace for the life of a profile: ids are never reused (the next id is saved in
/// the session file) and never exceed [`MAX_WORKSPACE_ID`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorkspaceId(u64);

impl WorkspaceId {
    /// The first workspace id.
    pub(crate) const FIRST: Self = Self(1);

    /// The id with `value` (the browser core's number for it), or `None` when `value` is not a
    /// workspace id: 0 names no workspace and ids stay within [`MAX_WORKSPACE_ID`].
    pub const fn new(value: u64) -> Option<Self> {
        if value != 0 && value <= MAX_WORKSPACE_ID {
            Some(Self(value))
        } else {
            None
        }
    }

    /// The number stored in the session file.
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// The icon a workspace shows. A closed set of stored names, like a tab group's colours: the
/// interface decides how each one is drawn, and a name it does not know is no icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WorkspaceIcon {
    /// The default: a plain dot.
    #[default]
    Circle,
    /// A briefcase.
    Briefcase,
    /// A shopping cart.
    Cart,
    /// Angle brackets.
    Code,
    /// A game controller.
    Gamepad,
    /// A musical note.
    Music,
    /// An aeroplane.
    Plane,
    /// A star.
    Star,
    /// A house.
    Home,
    /// An open book.
    Book,
    /// A heart.
    Heart,
    /// A leaf.
    Leaf,
}

impl WorkspaceIcon {
    /// Every icon, in the order a picker shows them.
    pub const ALL: [Self; 12] = [
        Self::Circle,
        Self::Briefcase,
        Self::Cart,
        Self::Code,
        Self::Gamepad,
        Self::Music,
        Self::Plane,
        Self::Star,
        Self::Home,
        Self::Book,
        Self::Heart,
        Self::Leaf,
    ];

    /// The stored name: lower case, for example `"briefcase"`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Briefcase => "briefcase",
            Self::Cart => "cart",
            Self::Code => "code",
            Self::Gamepad => "gamepad",
            Self::Music => "music",
            Self::Plane => "plane",
            Self::Star => "star",
            Self::Home => "home",
            Self::Book => "book",
            Self::Heart => "heart",
            Self::Leaf => "leaf",
        }
    }

    /// The icon stored as `name`: exactly the lower-case name (`"Circle"` is not `circle`).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|icon| icon.name() == name)
    }
}

/// Why a workspace operation was refused. A refused operation changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceError {
    /// There is no such workspace.
    NotFound,
    /// A window keeps at least one workspace.
    LastWorkspace,
    /// A window holds at most [`MAX_WORKSPACES`] workspaces.
    TooManyWorkspaces,
    /// A name with nothing left after cleaning.
    EmptyName,
    /// Workspace ids are used up ([`MAX_WORKSPACE_ID`]).
    IdsExhausted,
    /// The tab belongs to an Essentials pin, which is shared by every workspace.
    TabAlreadyPinned,
    /// The tab belongs to a workspace, so an Essentials pin cannot hold it.
    TabInWorkspace,
    /// There is no such Essentials pin.
    EssentialNotFound,
    /// A window holds at most 32 Essentials pins.
    TooManyEssentials,
    /// An empty home URL.
    EmptyUrl,
    /// Not an http, https or file URL.
    BadUrl,
    /// Longer than the session's URL limit.
    UrlTooLong,
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => formatter.write_str("there is no such workspace"),
            Self::LastWorkspace => formatter.write_str("a window keeps at least one workspace"),
            Self::TooManyWorkspaces => {
                write!(
                    formatter,
                    "a window holds at most {MAX_WORKSPACES} workspaces"
                )
            }
            Self::EmptyName => formatter.write_str("a workspace needs a name"),
            Self::IdsExhausted => formatter.write_str("workspace ids are used up"),
            Self::TabAlreadyPinned => {
                formatter.write_str("the tab of an Essentials pin is shared by every workspace")
            }
            Self::TabInWorkspace => formatter.write_str("the tab belongs to a workspace"),
            Self::EssentialNotFound => formatter.write_str("there is no such Essentials pin"),
            Self::TooManyEssentials => formatter.write_str("too many Essentials pins"),
            Self::EmptyUrl => formatter.write_str("a pin needs a home URL"),
            Self::BadUrl => formatter.write_str("not a web address"),
            Self::UrlTooLong => formatter.write_str("the address is too long"),
        }
    }
}

impl std::error::Error for WorkspaceError {}

/// A workspace name as it is stored: control characters removed, trimmed, cut to
/// [`MAX_WORKSPACE_NAME_BYTES`] at a character boundary. `None` when nothing is left.
pub fn clean_workspace_name(raw: &str) -> Option<String> {
    clean_text(raw, MAX_WORKSPACE_NAME_BYTES)
}

/// Text as it is stored: control characters removed, leading white space skipped, trimmed at
/// the end, cut to `max_bytes` at a character boundary. `None` when nothing is left.
pub(crate) fn clean_text(raw: &str, max_bytes: usize) -> Option<String> {
    // One pass that stops at the limit, so a huge input costs no more than a short one.
    let mut text = String::new();
    for letter in raw.chars().filter(|letter| !letter.is_control()) {
        if text.is_empty() && letter.is_whitespace() {
            continue;
        }
        if text.len() + letter.len_utf8() > max_bytes {
            break;
        }
        text.push(letter);
    }
    // The cut may have left white space at the end.
    text.truncate(text.trim_end().len());
    if text.is_empty() { None } else { Some(text) }
}

/// An Essentials home URL as it is stored: `http`, `https` or `file`, parsed, with any user name
/// and password removed, at most [`MAX_URL_BYTES`] long before and after.
pub fn clean_home_url(raw: &str) -> Result<String, WorkspaceError> {
    if raw.is_empty() {
        return Err(WorkspaceError::EmptyUrl);
    }
    if raw.len() > MAX_URL_BYTES {
        return Err(WorkspaceError::UrlTooLong);
    }
    let mut url = Url::parse(raw).map_err(|_| WorkspaceError::BadUrl)?;
    if !matches!(url.scheme(), "http" | "https" | "file") {
        return Err(WorkspaceError::BadUrl);
    }
    if !url.username().is_empty() || url.password().is_some() {
        // A file URL cannot carry (or drop) credentials.
        if url.scheme() == "file" {
            return Err(WorkspaceError::BadUrl);
        }
        url.set_username("").map_err(|_| WorkspaceError::BadUrl)?;
        url.set_password(None).map_err(|_| WorkspaceError::BadUrl)?;
    }
    let text = url.to_string();
    if text.len() > MAX_URL_BYTES {
        return Err(WorkspaceError::UrlTooLong);
    }
    Ok(text)
}
