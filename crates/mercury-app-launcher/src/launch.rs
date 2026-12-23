// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `Contents/Resources/launch.json`: what a generated Dock app runs.
//!
//! The launcher executable is tiny and shared by every generated bundle; the bundle's
//! `launch.json` says which Mercury executable to start and with which arguments. It is
//! validated before it is used: an absolute executable and exactly `--profile <id>` or
//! `--web-app <id>`.

use std::io::Read;
use std::path::{Path, PathBuf};

use mercury_profiles::ProfileId;
use serde::{Deserialize, Serialize};

use crate::identity::WebAppId;

/// The launcher executable's file name in `Contents/MacOS`.
pub const LAUNCHER_EXECUTABLE: &str = "mercury-app-launcher";
/// The configuration's file name in `Contents/Resources`.
pub const LAUNCH_CONFIG_FILE: &str = "launch.json";
/// The largest launch configuration read; a real one is a few hundred bytes.
pub const MAX_LAUNCH_CONFIG_BYTES: usize = 64 * 1024;

/// What a generated bundle starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchConfig {
    /// The Mercury executable, absolute.
    pub executable: PathBuf,
    /// `--profile <id>` or `--web-app <id>`.
    pub arguments: Vec<String>,
}

/// What the arguments select.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchTarget {
    /// A registry profile, by id.
    Profile(ProfileId),
    /// An installed web app, by id.
    WebApp(WebAppId),
}

/// Why a launch configuration is not usable.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LaunchError {
    /// The executable path is not absolute.
    #[error("the executable path {0} is not absolute")]
    RelativeExecutable(String),
    /// The arguments are not one of the two accepted forms.
    #[error("the launch arguments {0:?} are not --profile <id> or --web-app <id>")]
    UnknownArguments(Vec<String>),
    /// The file is not the JSON this code writes.
    #[error("the launch configuration cannot be read: {0}")]
    NotJson(String),
    /// The file is larger than any launch configuration.
    #[error("the launch configuration is larger than {MAX_LAUNCH_CONFIG_BYTES} bytes")]
    TooLarge,
}

impl LaunchConfig {
    /// The configuration that starts `target` from `executable`.
    pub fn for_target(executable: &Path, target: &LaunchTarget) -> Self {
        let arguments = match target {
            LaunchTarget::Profile(id) => vec!["--profile".to_owned(), id.to_string()],
            LaunchTarget::WebApp(id) => vec!["--web-app".to_owned(), id.to_string()],
        };
        Self {
            executable: executable.to_path_buf(),
            arguments,
        }
    }

    /// What this configuration selects, after checking the executable is absolute and the
    /// arguments are one accepted form.
    pub fn target(&self) -> Result<LaunchTarget, LaunchError> {
        if !self.executable.is_absolute() {
            return Err(LaunchError::RelativeExecutable(
                self.executable.display().to_string(),
            ));
        }
        let [option, id] = self.arguments.as_slice() else {
            return Err(LaunchError::UnknownArguments(self.arguments.clone()));
        };
        match option.as_str() {
            "--profile" => ProfileId::parse(id)
                .map(LaunchTarget::Profile)
                .map_err(|_| LaunchError::UnknownArguments(self.arguments.clone())),
            "--web-app" => WebAppId::parse(id)
                .map(LaunchTarget::WebApp)
                .ok_or_else(|| LaunchError::UnknownArguments(self.arguments.clone())),
            _ => Err(LaunchError::UnknownArguments(self.arguments.clone())),
        }
    }

    /// The configuration's JSON with a trailing newline.
    pub fn to_json(&self) -> String {
        let mut json = serde_json::to_string_pretty(self).unwrap_or_default();
        json.push('\n');
        json
    }

    /// Reads `Contents/Resources/launch.json` of the bundle whose `Contents` is
    /// `bundle_contents`.
    pub fn read(bundle_contents: &Path) -> Result<Self, LaunchError> {
        let path = bundle_contents.join("Resources").join(LAUNCH_CONFIG_FILE);
        // Read at most one byte over the cap: the length is decided by what was read, not by
        // a metadata check another process could race.
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .and_then(|file| {
                file.take((MAX_LAUNCH_CONFIG_BYTES + 1) as u64)
                    .read_to_end(&mut bytes)
            })
            .map_err(|error| LaunchError::NotJson(format!("{}: {error}", path.display())))?;
        if bytes.len() > MAX_LAUNCH_CONFIG_BYTES {
            return Err(LaunchError::TooLarge);
        }
        serde_json::from_slice(&bytes).map_err(|error| LaunchError::NotJson(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(label: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "mercury-launch-test-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_nanos())
            ));
            Self(directory)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_profile_configuration_round_trips() {
        let id = ProfileId::default_profile();
        let config = LaunchConfig::for_target(
            Path::new("/Applications/Mercury Browser.app/Contents/MacOS/mercury-browser"),
            &LaunchTarget::Profile(id.clone()),
        );
        assert_eq!(
            config.arguments,
            vec!["--profile".to_owned(), "default".to_owned()]
        );
        assert_eq!(config.target(), Ok(LaunchTarget::Profile(id)));
        let again: LaunchConfig = serde_json::from_str(&config.to_json()).expect("its JSON");
        assert_eq!(again, config);
    }

    #[test]
    fn a_web_app_configuration_round_trips() {
        let id = WebAppId::parse("0123456789abcdef0123456789abcdef").expect("an id");
        let config = LaunchConfig::for_target(
            Path::new("/Applications/Mercury Browser.app/Contents/MacOS/mercury-browser"),
            &LaunchTarget::WebApp(id.clone()),
        );
        assert_eq!(
            config.arguments,
            vec!["--web-app".to_owned(), id.as_str().to_owned()]
        );
        assert_eq!(config.target(), Ok(LaunchTarget::WebApp(id)));
    }

    #[test]
    fn a_relative_executable_is_refused() {
        let config = LaunchConfig {
            executable: PathBuf::from("mercury-browser"),
            arguments: vec!["--profile".to_owned(), "default".to_owned()],
        };
        assert!(matches!(
            config.target(),
            Err(LaunchError::RelativeExecutable(_))
        ));
    }

    #[test]
    fn arguments_that_are_not_a_profile_or_a_web_app_are_refused() {
        let executable =
            PathBuf::from("/Applications/Mercury Browser.app/Contents/MacOS/mercury-browser");
        for arguments in [
            vec![],
            vec!["--profile".to_owned()],
            vec!["--profile".to_owned(), "not an id".to_owned()],
            vec!["--web-app".to_owned(), "default".to_owned()],
            vec!["--private".to_owned(), "default".to_owned()],
            vec![
                "--profile".to_owned(),
                "default".to_owned(),
                "https://a.test/".to_owned(),
            ],
            vec![
                "--profile".to_owned(),
                "default".to_owned(),
                "--private".to_owned(),
            ],
        ] {
            let config = LaunchConfig {
                executable: executable.clone(),
                arguments: arguments.clone(),
            };
            assert!(
                matches!(config.target(), Err(LaunchError::UnknownArguments(_))),
                "{arguments:?} should be refused"
            );
        }
    }

    #[test]
    fn reading_a_missing_configuration_is_an_error_not_a_panic() {
        let result = LaunchConfig::read(Path::new("/nonexistent/bundle/Contents"));
        assert!(matches!(result, Err(LaunchError::NotJson(_))));
    }

    #[test]
    fn an_oversized_configuration_is_refused() {
        let directory = TestDirectory::new("oversized");
        let contents = directory.path().join("Contents");
        std::fs::create_dir_all(contents.join("Resources")).expect("the bundle");
        std::fs::write(
            contents.join("Resources").join(LAUNCH_CONFIG_FILE),
            vec![b' '; MAX_LAUNCH_CONFIG_BYTES + 1],
        )
        .expect("a large file");

        assert!(matches!(
            LaunchConfig::read(&contents),
            Err(LaunchError::TooLarge)
        ));
    }
}
