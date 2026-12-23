// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The installed user scripts and their one JSON file (`userscripts.json`, version 1).
//!
//! Loading follows the store rule: an unknown version is refused and the file is left
//! untouched; a corrupt file is renamed `userscripts.json.corrupt-<n>` and the shell starts
//! from an empty library, showing the error. Saving is atomic (a temporary file, then a rename).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::metadata::ScriptMetadata;

/// The version of the file format.
const FORMAT_VERSION: u32 = 1;

/// One installed script's identity. Assigned by [`Library::add`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct EntryId(pub u64);

/// One installed user script.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct UserScriptEntry {
    pub id: EntryId,
    pub enabled: bool,
    /// The whole script source (metadata block included).
    pub source: String,
    pub metadata: ScriptMetadata,
    /// Sites (host names) where this script is switched off.
    pub site_off: BTreeSet<String>,
    /// The URL it was installed from, when it was installed from one.
    pub installed_from: Option<String>,
}

/// Why a library could not be loaded or saved.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("the user scripts file is not valid JSON")]
    InvalidJson(#[source] serde_json::Error),
    #[error("the user scripts file has version {version}; this version reads {FORMAT_VERSION}")]
    UnsupportedVersion { version: u32 },
    #[error("the user scripts file was corrupt and is now at {}", renamed_to.display())]
    Corrupt { renamed_to: PathBuf },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct LibraryFile {
    version: u32,
    next_id: u64,
    entries: Vec<UserScriptEntry>,
}

/// The installed user scripts.
#[derive(Clone, Debug, Default)]
pub struct Library {
    entries: Vec<UserScriptEntry>,
    next_id: u64,
}

impl Library {
    /// Load the file at `path`; a missing file is an empty library.
    ///
    /// A corrupt file is renamed `userscripts.json.corrupt-<n>` first, then
    /// [`LibraryError::Corrupt`] is returned: the shell starts from [`Library::default`] and
    /// shows the error. [`Library::load_recovering`] does both in one call.
    pub fn load(path: &Path) -> Result<Self, LibraryError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(LibraryError::Io(error)),
        };
        let file: LibraryFile = match serde_json::from_str(&text) {
            Ok(file) => file,
            Err(error) => {
                let renamed_to = rename_corrupt(path)?;
                let _ = error;
                return Err(LibraryError::Corrupt { renamed_to });
            }
        };
        if file.version != FORMAT_VERSION {
            return Err(LibraryError::UnsupportedVersion {
                version: file.version,
            });
        }
        Ok(Self {
            entries: file.entries,
            next_id: file.next_id,
        })
    }

    /// [`load`](Self::load), but always with a usable library: `(empty, Some(error))` for a
    /// corrupt file, `(empty, Some(error))` for an unreadable one too, so the shell can show it.
    pub fn load_recovering(path: &Path) -> (Self, Option<LibraryError>) {
        match Self::load(path) {
            Ok(library) => (library, None),
            Err(error) => (Self::default(), Some(error)),
        }
    }

    /// Save atomically: write `userscripts.json.tmp` in the same directory, then rename it.
    pub fn save(&self, path: &Path) -> Result<(), LibraryError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = LibraryFile {
            version: FORMAT_VERSION,
            next_id: self.next_id,
            entries: self.entries.clone(),
        };
        let text = serde_json::to_string_pretty(&file).expect("a library serialises");
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, path)?;
        Ok(())
    }

    /// Add a script and return its id.
    pub fn add(
        &mut self,
        source: String,
        metadata: ScriptMetadata,
        installed_from: Option<String>,
    ) -> EntryId {
        self.next_id += 1;
        let id = EntryId(self.next_id);
        self.entries.push(UserScriptEntry {
            id,
            enabled: true,
            source,
            metadata,
            site_off: BTreeSet::new(),
            installed_from,
        });
        id
    }

    pub fn remove(&mut self, id: EntryId) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        before != self.entries.len()
    }

    pub fn enable(&mut self, id: EntryId) -> bool {
        self.set_enabled(id, true)
    }

    pub fn disable(&mut self, id: EntryId) -> bool {
        self.set_enabled(id, false)
    }

    fn set_enabled(&mut self, id: EntryId, enabled: bool) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        entry.enabled = enabled;
        true
    }

    /// Switch one script off (or on again) for one site (a host name).
    pub fn set_site_off(&mut self, id: EntryId, site: impl Into<String>, off: bool) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        if off {
            entry.site_off.insert(site.into());
        } else {
            entry.site_off.remove(&site.into());
        }
        true
    }

    /// The scripts that may run on `url`: enabled, and not switched off for its host. Pattern
    /// filtering is the engine's (`select_injections`), not this crate's.
    pub fn entries_for(&self, url: &Url) -> Vec<&UserScriptEntry> {
        let host = url.host_str().unwrap_or("").to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|entry| entry.enabled)
            .filter(|entry| !entry.site_off.iter().any(|site| site_matches(&host, site)))
            .collect()
    }

    pub fn entries(&self) -> &[UserScriptEntry] {
        &self.entries
    }

    pub fn get(&self, id: EntryId) -> Option<&UserScriptEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }
}

/// Whether `site` (a host name) covers `host`: the same host or a parent domain on a label
/// boundary.
fn site_matches(host: &str, site: &str) -> bool {
    let site = site.to_ascii_lowercase();
    host == site || host.ends_with(&format!(".{site}"))
}

/// Rename a corrupt file to the first free `userscripts.json.corrupt-<n>`.
fn rename_corrupt(path: &Path) -> Result<PathBuf, LibraryError> {
    for number in 1u32.. {
        let candidate = path.with_extension(format!("json.corrupt-{number}"));
        if candidate.exists() {
            continue;
        }
        fs::rename(path, &candidate)?;
        return Ok(candidate);
    }
    unreachable!("the loop only ends by returning or by running out of numbers")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::parse_script_metadata;

    fn entry(index: u64) -> (String, ScriptMetadata) {
        let metadata = parse_script_metadata(&format!(
            "// ==UserScript==\n// @name Script {index}\n// @match https://example.com/*\n// ==/UserScript=="
        ))
        .expect("the metadata parses");
        (format!("source {index}"), metadata)
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mercury-userscripts-test-{}-{index}",
            std::process::id(),
            index = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("the clock is after 1970")
                .subsec_nanos()
        ));
        fs::create_dir_all(&dir).expect("the temp dir is created");
        dir
    }

    #[test]
    fn a_library_round_trips_through_its_file() {
        let dir = temp_dir();
        let path = dir.join("userscripts.json");
        let mut library = Library::default();
        let first = library.add(
            entry(1).0,
            entry(1).1,
            Some("https://install.example/".into()),
        );
        library.add(entry(2).0, entry(2).1, None);
        library.disable(first);
        library.set_site_off(first, "example.com", true);
        library.save(&path).expect("it saves");

        let loaded = Library::load(&path).expect("it loads");
        assert_eq!(loaded.entries().len(), 2);
        let first = loaded.get(first).expect("the first script is there");
        assert!(!first.enabled);
        assert!(first.site_off.contains("example.com"));
        assert_eq!(first.metadata.name, "Script 1");

        // Ids keep increasing after a reload.
        let mut loaded = loaded;
        let next = loaded.add(entry(3).0, entry(3).1, None);
        assert_eq!(next, EntryId(3));
        fs::remove_dir_all(dir).expect("the temp dir goes");
    }

    #[test]
    fn a_missing_file_is_an_empty_library() {
        let path = temp_dir().join("absent.json");
        assert!(Library::load(&path).expect("it loads").entries().is_empty());
    }

    #[test]
    fn an_unknown_version_is_refused_and_the_file_is_left_untouched() {
        let dir = temp_dir();
        let path = dir.join("userscripts.json");
        let text = r#"{"version":2,"next_id":0,"entries":[]}"#;
        fs::write(&path, text).expect("the file is written");
        assert!(matches!(
            Library::load(&path),
            Err(LibraryError::UnsupportedVersion { version: 2 })
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        fs::remove_dir_all(dir).expect("the temp dir goes");
    }

    #[test]
    fn a_corrupt_file_is_renamed_and_an_empty_library_comes_back() {
        let dir = temp_dir();
        let path = dir.join("userscripts.json");
        fs::write(&path, "this is not json").expect("the file is written");
        let (library, problem) = Library::load_recovering(&path);
        assert!(library.entries().is_empty());
        assert!(matches!(problem, Some(LibraryError::Corrupt { .. })));
        assert!(!path.exists());
        assert!(dir.join("userscripts.json.corrupt-1").exists());

        // A second corrupt load takes the next number.
        fs::write(&path, "still not json").expect("the file is written again");
        let _ = Library::load_recovering(&path);
        assert!(dir.join("userscripts.json.corrupt-2").exists());
        fs::remove_dir_all(dir).expect("the temp dir goes");
    }

    #[test]
    fn entries_for_skips_disabled_and_switched_off_scripts() {
        let url = Url::parse("https://sub.example.com/page").expect("the URL parses");
        let mut library = Library::default();
        let kept = library.add(entry(1).0, entry(1).1, None);
        let disabled = library.add(entry(2).0, entry(2).1, None);
        let off = library.add(entry(3).0, entry(3).1, None);
        library.disable(disabled);
        library.set_site_off(off, "example.com", true);
        let ids: Vec<EntryId> = library
            .entries_for(&url)
            .iter()
            .map(|entry| entry.id)
            .collect();
        assert_eq!(ids, vec![kept]);
    }

    #[test]
    fn a_site_covers_its_subdomains_on_a_label_boundary() {
        assert!(site_matches("a.example.com", "example.com"));
        assert!(site_matches("example.com", "example.com"));
        assert!(!site_matches("badexample.com", "example.com"));
    }

    #[test]
    fn removing_and_enabling_report_whether_the_entry_existed() {
        let mut library = Library::default();
        let id = library.add(entry(1).0, entry(1).1, None);
        assert!(library.disable(id));
        assert!(library.enable(id));
        assert!(library.remove(id));
        assert!(!library.remove(id));
        assert!(!library.enable(id));
        assert!(!library.set_site_off(id, "example.com", true));
    }
}
