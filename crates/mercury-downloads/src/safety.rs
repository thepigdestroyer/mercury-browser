// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Safety rules for downloads: what a file's type or its source makes of it, and what the
//! service lists say.
//!
//! Everything here is pure: no I/O, no clock, no network. The browser supplies the service
//! lists through [`SafetyLists`] (the `mercury-services` crate of the online-services lane
//! implements it; until then [`NoLists`] is used), and carries the answers out in its own UI.

use std::path::Path;

use url::Url;

/// What a service list says about one URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListAnswer {
    /// No list knows it.
    Unlisted,
    /// A list says it is dangerous; the text says why, for the user.
    Blocked(String),
}

/// The service-backed lists (Safe Browsing and dangerous-download reputation), as the browser
/// supplies them. The lookup is synchronous and must be cheap (a local table); the client that
/// fetches the lists is the browser's own.
pub trait SafetyLists {
    fn check(&self, url: &Url) -> ListAnswer;
}

/// No lists are installed: every URL is unlisted.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoLists;

impl SafetyLists for NoLists {
    fn check(&self, _url: &Url) -> ListAnswer {
        ListAnswer::Unlisted
    }
}

/// Why a download is dangerous.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Danger {
    /// The file can run code, install software or open an address when opened.
    Executable,
    /// A service list says so; the text is its reason, for the user.
    Listed(String),
}

/// What is wrong with one download.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assessment {
    /// It comes from a plain `http:` source (loopback excepted).
    pub insecure: bool,
    /// It should not be kept without asking; `None` when nothing is wrong.
    pub danger: Option<Danger>,
}

impl Assessment {
    /// Whether the user must be asked before the file is kept.
    #[must_use]
    pub fn is_dangerous(&self) -> bool {
        self.danger.is_some()
    }
}

/// Assesses one download: `url` is where it comes from (the final URL when known),
/// `file_name` the name it will be saved under, `mime_type` what the server said.
///
/// A list's answer wins over the type rule: a blocked file shows the list's reason.
#[must_use]
pub fn assess(
    url: &Url,
    file_name: &str,
    mime_type: Option<&str>,
    lists: &dyn SafetyLists,
) -> Assessment {
    let danger = match lists.check(url) {
        ListAnswer::Blocked(reason) => Some(Danger::Listed(reason)),
        ListAnswer::Unlisted => {
            is_dangerous_file(file_name, mime_type).then_some(Danger::Executable)
        }
    };
    Assessment {
        insecure: is_insecure(url),
        danger,
    }
}

/// Whether a URL is a plain `http:` source whose content can be read or changed on the way.
///
/// Loopback addresses (`localhost`, `127.0.0.0/8`, `::1`) are potentially trustworthy, as the
/// secure-context rules say, and are not warned about.
#[must_use]
pub fn is_insecure(url: &Url) -> bool {
    url.scheme() == "http" && !is_loopback(url)
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// Extensions of files that run code, install software, change settings or open an address
/// when opened. Installers and scripts on every system Mercury runs on are listed too, even
/// where they cannot run: a file may be copied to another machine.
const DANGEROUS: &[&str] = &[
    // macOS applications, scripts and installers.
    "app",
    "command",
    "tool",
    "terminal",
    "pkg",
    "mpkg",
    "scpt",
    "scptd",
    "applescript",
    "workflow",
    "action",
    "prefpane",
    "kext",
    "osx",
    "dylib",
    "bundle",
    "plugin",
    "service",
    "shortcut",
    "mobileconfig",
    // Address files that open whatever they point at.
    "fileloc",
    "inetloc",
    "webloc",
    "url",
    // Scripts any system runs.
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "fish",
    "py",
    "pyw",
    "pl",
    "rb",
    "php",
    "jar",
    "jnlp",
    // Linux.
    "appimage",
    "desktop",
    "run",
    "deb",
    "rpm",
    "flatpak",
    "snap",
    // Windows.
    "exe",
    "msi",
    "bat",
    "cmd",
    "com",
    "scr",
    "pif",
    "jse",
    "ws",
    "wsf",
    "gadget",
    "application",
    "ps1",
    "vbs",
    "vbe",
    "hta",
    "lnk",
    "reg",
    "cpl",
    "msc",
];

/// Documents that run scripts when a browser opens them. Kept out of `DANGEROUS` (saving a
/// page as HTML is an everyday download) but never one click from opening.
const UNSAFE_DOCUMENTS: &[&str] = &["html", "htm", "xhtml", "shtml", "svg"];

/// MIME types that name a program when the file name has no telling extension.
const DANGEROUS_MIME: &[&str] = &[
    "application/x-msdownload",
    "application/x-dosexec",
    "application/x-executable",
    "application/x-sh",
    "application/x-mach-binary",
    "application/java-archive",
];

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
}

fn in_list(list: &[&str], extension: &str) -> bool {
    list.iter()
        .any(|known| known.eq_ignore_ascii_case(extension))
}

fn mime_essence(mime_type: &str) -> String {
    mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// Whether a download of this name (or, without an extension, this type) can run code or
/// install software: it is never kept without a warning.
///
/// A known extension decides; the MIME type is only a fallback when the name has none.
#[must_use]
pub fn is_dangerous_file(file_name: &str, mime_type: Option<&str>) -> bool {
    let path = Path::new(file_name);
    if let Some(extension) = extension(path) {
        if !extension.is_empty() {
            return in_list(DANGEROUS, &extension);
        }
    }
    mime_type.is_some_and(|mime_type| {
        let essence = mime_essence(mime_type);
        DANGEROUS_MIME.iter().any(|known| *known == essence)
    })
}

/// Whether a downloaded file gets no direct "Open": programs, installers, scripts, address
/// files, and documents that run scripts in a browser. The list offers "Show in Finder"
/// instead, so a download is never one click from running.
#[must_use]
pub fn is_unsafe_to_open(path: &Path) -> bool {
    extension(path).is_some_and(|extension| {
        in_list(DANGEROUS, &extension) || in_list(UNSAFE_DOCUMENTS, &extension)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dangerous_type_is_also_unsafe_to_open() {
        // The warning list is the stricter one: what warns must also lose its Open button.
        for extension in DANGEROUS {
            assert!(
                is_unsafe_to_open(Path::new(&format!("file.{extension}"))),
                "{extension}"
            );
        }
        for extension in UNSAFE_DOCUMENTS {
            assert!(
                !is_dangerous_file(&format!("file.{extension}"), None),
                "{extension}"
            );
        }
    }
}
