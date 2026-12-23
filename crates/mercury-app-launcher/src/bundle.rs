// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! A generated Dock app bundle as data, and writing it into a directory.
//!
//! The caller assembles the bundle in a staging directory, then moves it into
//! `~/Applications`: nothing here registers it with LaunchServices or signs it, and no path
//! outside the given directory is ever written.

use std::io::Write;
use std::path::{Component, Path, PathBuf};

use crate::launch::{LAUNCH_CONFIG_FILE, LAUNCHER_EXECUTABLE, LaunchConfig};
use crate::plist::BundleInfo;

/// The contents of one file of a bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileContents {
    /// UTF-8 text.
    Text(String),
    /// Bytes (the launcher executable, the icon).
    Bytes(Vec<u8>),
}

/// Every file of a bundle, by path relative to the bundle directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BundleLayout {
    files: Vec<(PathBuf, FileContents)>,
}

impl BundleLayout {
    /// The files, in the order they are written.
    pub fn files(&self) -> &[(PathBuf, FileContents)] {
        &self.files
    }
}

/// One generated bundle: its Info.plist values, how it launches Mercury, and its icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleSpec {
    /// The Info.plist values.
    pub info: BundleInfo,
    /// What the launcher starts.
    pub launch: LaunchConfig,
    /// The `.icns` bytes, if the caller rendered one.
    pub icon: Option<Vec<u8>>,
}

impl BundleSpec {
    /// The bundle's files. `launcher` is the launcher executable's bytes.
    pub fn layout(&self, launcher: &[u8]) -> BundleLayout {
        let mut files = vec![
            (
                PathBuf::from("Contents/Info.plist"),
                FileContents::Text(self.info.to_plist()),
            ),
            (
                PathBuf::from("Contents/PkgInfo"),
                FileContents::Text("APPL????".to_owned()),
            ),
            (
                PathBuf::from(format!("Contents/MacOS/{LAUNCHER_EXECUTABLE}")),
                FileContents::Bytes(launcher.to_vec()),
            ),
            (
                PathBuf::from(format!("Contents/Resources/{LAUNCH_CONFIG_FILE}")),
                FileContents::Text(self.launch.to_json()),
            ),
        ];
        if let Some(icon) = &self.icon {
            files.push((
                PathBuf::from("Contents/Resources/AppIcon.icns"),
                FileContents::Bytes(icon.clone()),
            ));
        }
        BundleLayout { files }
    }
}

/// Why a bundle could not be written.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    /// A file or directory operation failed.
    #[error("cannot write {path}: {source}")]
    Io {
        /// The path.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
    /// The destination holds something else.
    #[error("{} exists and is not an empty directory", .0.display())]
    NotEmpty(PathBuf),
    /// A layout path is absolute or steps outside the bundle.
    #[error("the bundle path {} is not inside the bundle", .0.display())]
    UnsafePath(PathBuf),
}

/// Writes every file of `layout` under `directory`, which must not exist or be an empty
/// directory (a staging directory). Directories are created as needed; files are created new
/// (never replacing or following anything), the launcher executable is 0755 and the rest 0644.
pub fn write_bundle(layout: &BundleLayout, directory: &Path) -> Result<(), BundleError> {
    for (path, _) in &layout.files {
        let safe = path
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
        if path.is_absolute() || !safe {
            return Err(BundleError::UnsafePath(path.clone()));
        }
    }
    match std::fs::symlink_metadata(directory) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(BundleError::NotEmpty(directory.to_path_buf()));
        }
        Ok(_) => {
            let mut entries = std::fs::read_dir(directory).map_err(|source| BundleError::Io {
                path: directory.to_path_buf(),
                source,
            })?;
            if entries.next().is_some() {
                return Err(BundleError::NotEmpty(directory.to_path_buf()));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(BundleError::Io {
                path: directory.to_path_buf(),
                source,
            });
        }
    }
    for (path, contents) in &layout.files {
        let full = directory.join(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).map_err(|source| BundleError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        let executable = path
            .file_name()
            .is_some_and(|name| name == std::ffi::OsStr::new(LAUNCHER_EXECUTABLE));
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;

            options.mode(if executable { 0o755 } else { 0o644 });
        }
        #[cfg(not(unix))]
        let _ = executable;
        let mut file = options.open(&full).map_err(|source| BundleError::Io {
            path: full.clone(),
            source,
        })?;
        let written = match contents {
            FileContents::Text(text) => file.write_all(text.as_bytes()),
            FileContents::Bytes(bytes) => file.write_all(bytes),
        };
        written
            .and_then(|()| file.sync_all())
            .map_err(|source| BundleError::Io { path: full, source })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> BundleSpec {
        BundleSpec {
            info: BundleInfo::new(
                "io.github.thepigdestroyer.mercury-browser.profile.default".to_owned(),
                "Mercury Work".to_owned(),
                "0.2.0".to_owned(),
                "13.0".to_owned(),
            ),
            launch: LaunchConfig::for_target(
                Path::new("/Applications/Mercury Browser.app/Contents/MacOS/mercury-browser"),
                &crate::launch::LaunchTarget::Profile(
                    mercury_profiles::ProfileId::default_profile(),
                ),
            ),
            icon: Some(vec![1, 2, 3]),
        }
    }

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(label: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "mercury-launcher-test-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_nanos())
            ));
            Self(directory)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_layout_has_every_file_of_a_bundle() {
        let layout = spec().layout(b"launcher");
        let paths = layout
            .files()
            .iter()
            .map(|(path, _)| path.to_str().unwrap_or_default())
            .collect::<Vec<_>>();
        assert_eq!(
            paths,
            [
                "Contents/Info.plist",
                "Contents/PkgInfo",
                "Contents/MacOS/mercury-app-launcher",
                "Contents/Resources/launch.json",
                "Contents/Resources/AppIcon.icns",
            ]
        );
    }

    #[test]
    fn a_bundle_without_an_icon_has_no_icon_file() {
        let mut spec = spec();
        spec.icon = None;
        assert!(
            !spec
                .layout(b"launcher")
                .files()
                .iter()
                .any(|(path, _)| path.ends_with("AppIcon.icns"))
        );
    }

    #[test]
    fn a_bundle_is_written_into_an_empty_directory() {
        let base = TestDirectory::new("write");
        let directory = base.0.join("Mercury Work.app");
        let layout = spec().layout(b"launcher");

        write_bundle(&layout, &directory).expect("the bundle is written");

        for (path, contents) in layout.files() {
            let full = directory.join(path);
            assert!(full.is_file(), "{} should exist", full.display());
            match contents {
                FileContents::Text(text) => {
                    assert_eq!(std::fs::read_to_string(&full).expect("the file"), *text)
                }
                FileContents::Bytes(bytes) => {
                    assert_eq!(std::fs::read(&full).expect("the file"), *bytes)
                }
            }
        }
        let launch = LaunchConfig::read(&directory.join("Contents")).expect("the launch config");
        assert_eq!(
            launch.target().expect("a target"),
            spec().launch.target().expect("a target")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_launcher_is_executable_and_the_data_files_are_not() {
        use std::os::unix::fs::PermissionsExt;

        let base = TestDirectory::new("modes");
        let directory = base.0.join("Mercury Work.app");
        write_bundle(&spec().layout(b"launcher"), &directory).expect("the bundle is written");

        let mode = |path: &str| {
            std::fs::metadata(directory.join(path))
                .expect("the file")
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("Contents/MacOS/mercury-app-launcher"), 0o755);
        assert_eq!(mode("Contents/Info.plist"), 0o644);
        assert_eq!(mode("Contents/Resources/launch.json"), 0o644);
    }

    #[test]
    fn a_non_empty_directory_is_refused() {
        let base = TestDirectory::new("non-empty");
        let directory = base.0.join("Mercury Work.app");
        std::fs::create_dir_all(&directory).expect("the directory");
        std::fs::write(directory.join("keep"), "keep me").expect("a file");

        let result = write_bundle(&spec().layout(b"launcher"), &directory);

        assert!(matches!(result, Err(BundleError::NotEmpty(_))));
        assert_eq!(
            std::fs::read_to_string(directory.join("keep")).expect("the file"),
            "keep me"
        );
    }

    #[test]
    fn a_path_that_leaves_the_bundle_is_refused_before_writing() {
        let base = TestDirectory::new("unsafe");
        let directory = base.0.join("Mercury Work.app");
        let layout = BundleLayout {
            files: vec![(
                PathBuf::from("../outside"),
                FileContents::Text("no".to_owned()),
            )],
        };

        let result = write_bundle(&layout, &directory);

        assert!(matches!(result, Err(BundleError::UnsafePath(_))));
        assert!(!base.0.join("outside").exists());
    }
}
