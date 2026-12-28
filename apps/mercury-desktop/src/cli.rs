// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
use std::path::PathBuf;
use std::time::Duration;

use talaria_servo::SandboxSetting;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LaunchOptions {
    pub urls: Vec<String>,
    pub screenshot: Option<ScreenshotOptions>,
    pub window_size: Option<(u32, u32)>,
    pub background: bool,
    pub gpu_canvas: bool,
    pub profile_dir: Option<PathBuf>,
    /// private-windows: a private window (a temporary profile, the private look and rules).
    /// Never combined with `--profile-dir`.
    pub private: bool,
    pub experimental_web_features: bool,
    /// `--sandbox` / `--no-sandbox`: whether content processes are confined (macOS; staged off).
    pub sandbox: SandboxSetting,
    // import-ui lane: diagnostics.
    pub import_from: Option<PathBuf>,
    pub import_snapshot: Option<PathBuf>,
    /// Diagnostics of the downloads work: `--download` and `--download-dir`.
    pub download_url: Option<String>,
    pub download_dir: Option<PathBuf>,
    pub download_offer_answer: Option<crate::downloads::OfferAnswer>,
    pub exit_request: Option<ExitRequest>,
    // find: diagnostics build only
    #[cfg(feature = "diagnostics")]
    pub find: Option<FindDiagnostic>,
    /// pdf-viewer lane: `--pdf-page` and `--pdf-find` (diagnostics build only; empty otherwise).
    pub pdf: crate::pdf::Diagnostics,
    /// media-capture: `--fake-media-devices`, a diagnostic for automated runs: pages get a fake
    /// camera and microphone. Allowed only beside a `lib` directory without the plugins that
    /// can open real ones (checked in `main`).
    pub fake_media_devices: bool,
    /// media-capture: `--answer-permission-prompts allow|deny` (fake-device runs only).
    pub answer_permission_prompts: Option<PromptAnswer>,
    /// media-capture: `--fake-system-denies-capture` (fake-device runs only): behave as if macOS
    /// refused Mercury the camera and the microphone.
    pub fake_system_denies_capture: bool,
    // blocklists
    /// Diagnostics: fetch filter-list updates from this loopback server at start-up. Boxed so
    /// that `CliOutcome::Run` stays small (clippy::large_enum_variant).
    pub filter_list_server: Option<Box<url::Url>>,
}

/// media-capture: the answer `--answer-permission-prompts` gives every permission prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PromptAnswer {
    Allow,
    Deny,
}

/// Diagnostics: a quit the browser requests of itself, so that quit paths can be exercised
/// without anyone at the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExitRequest {
    /// Counted from just before the event loop starts.
    pub after: Duration,
    pub by: ExitBy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitBy {
    /// The window's close request, as the title bar's close button sends it.
    CloseRequest,
    /// `slint::quit_event_loop()`, as the quit shortcut calls it.
    Quit,
    /// macOS: `-[NSApplication terminate:]`, as a Quit menu item sends it.
    Terminate,
    /// macOS: a quit Apple event to this process whose reason is `kAEReallyLogOut`, as an
    /// application gets when the user logs out.
    LogOut,
}

/// `--find`: a diagnostic that opens the find bar once the first page has loaded.
#[cfg(feature = "diagnostics")]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FindDiagnostic {
    /// Searched as if typed; empty opens the bar as Cmd+F does (the page's selection, if any).
    pub query: String,
    /// Next (positive) or Previous (negative) presses after the first search.
    pub steps: i32,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            urls: Vec::new(),
            screenshot: None,
            window_size: None,
            background: false,
            gpu_canvas: true,
            profile_dir: None,
            private: false,
            experimental_web_features: true,
            sandbox: SandboxSetting::Default,
            import_from: None,
            import_snapshot: None,
            download_url: None,
            download_dir: None,
            download_offer_answer: None,
            exit_request: None,
            #[cfg(feature = "diagnostics")]
            find: None,
            pdf: crate::pdf::Diagnostics::default(),
            fake_media_devices: false,
            answer_permission_prompts: None,
            fake_system_denies_capture: false,
            filter_list_server: None,
        }
    }
}

impl LaunchOptions {
    /// Screenshot and background runs are automated: they never use the user's own profile.
    pub(crate) fn is_automated(&self) -> bool {
        self.screenshot.is_some() || self.background || self.import_from.is_some()
    }

    /// Runs that never touch the user's own profile: the automated ones above, and a private
    /// window, which is interactive but runs on a temporary profile.
    pub(crate) fn uses_temporary_profile(&self) -> bool {
        self.is_automated() || self.private
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ScreenshotOptions {
    pub path: PathBuf,
    pub delay: Duration,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CliOutcome {
    /// Boxed: the options hold every lane's diagnostics too, and are far larger than the other
    /// variant.
    Run(Box<LaunchOptions>),
    PrintAndExit {
        text: String,
        code: i32,
    },
}

/// `--exit-by logout` sends the browser a log-out quit event; only builds with the
/// `quit-diagnostics` feature (never released ones) have it.
const LOG_OUT_DIAGNOSTIC: bool = cfg!(all(target_os = "macos", feature = "quit-diagnostics"));

const EXIT_BY_VALUES: &str = if LOG_OUT_DIAGNOSTIC {
    "close-request|quit|terminate|logout"
} else if cfg!(target_os = "macos") {
    "close-request|quit|terminate"
} else {
    "close-request|quit"
};

const DEFAULT_SCREENSHOT_DELAY: Duration = Duration::from_millis(1000);

const USAGE: &str = "\
Usage: mercury-browser [OPTIONS] [URL...]

Opens each URL in its own tab; the first one is shown.

Options:
  --screenshot <file.png>          Save a PNG of the window once the page has loaded, then exit
  --screenshot-delay <milliseconds>
                                   Wait this long after the page has loaded (default 1000)
  --window-size <W>x<H>            Set the window's logical size, for example 1280x800
  --background                     Start without taking focus (for automated runs)
  --disable-gpu-canvas             Draw 2D canvases on the CPU
  --disable-experimental-web-features
                                   Leave off Servo's experimental web-platform features
                                   (servoshell's list minus the async clipboard and
                                   WebGPU, which are always off)
                                   Both --disable options turn the feature off for this
                                   run whatever the setting says; they cannot turn on a
                                   feature the settings turned off
  --sandbox                        Confine every content process (macOS; off by default
                                   until the sandbox is verified on a real Mac)
  --no-sandbox                     Never confine the content processes (diagnostic;
                                   logged once, and the default on every other platform)
  --profile-dir <directory>        Keep cookies and site data in this directory
                                   (screenshot and background runs otherwise use a temporary one)
  --private                        Open a private window: no history, cookies or site data
                                   are kept (a temporary profile, deleted at the end), the
                                   window has a fixed look, and copied links are cleaned
  --download <URL>                 Diagnostic: download this address once the browser is up
  --download-dir <directory>       Diagnostic: save downloads in this directory in this run
  --download-offer-answer <download|block>
                                   Diagnostic: answer every 'wants to download' bar this way
  --help                           Print this help and exit
  --version                        Print the version and exit

Diagnostics:
  --exit-after <milliseconds>      Request a quit from inside the browser this long after
                                   start-up (a screenshot run then exits 1: no screenshot)
  --exit-by close-request|quit|terminate|logout
                                   How --exit-after quits: through the window's close
                                   request, as the close button does; as the quit
                                   shortcut does (default quit); on macOS only, through
                                   the system's terminate request, as a Quit menu item
                                   sends it (terminate); in diagnostic builds only, the
                                   quit Apple event of a log-out, sent to this process
                                   only (logout)
  --filter-list-server <http://127.0.0.1:port/path/>
                                   Check for filter-list updates once at start-up, from
                                   <path><list file> on this loopback server only, also in
                                   screenshot and background runs (which otherwise never
                                   update); the publishers are not contacted

Exit status:
  0  Success
  1  Failure, or a screenshot could not be saved
  2  Invalid command line
  3  The screenshot's page did not finish loading
  4  The profile is in use by another Mercury Browser
  On SIGTERM, SIGINT or SIGHUP the browser quits in order and then ends by that same
  signal (a shell reports 128 + its number: 143, 130, 129); a second one ends it at once.";

// import-ui lane, find: diagnostic options, only in builds with the `diagnostics` feature.
#[cfg(feature = "diagnostics")]
const DIAGNOSTIC_USAGE: &str = "

Diagnostic options (this build has the `diagnostics` feature):
  --import-from <directory>        Import the bookmarks and history of every browser profile
                                   found under this directory (laid out like the
                                   application-support directory) into the profile, print
                                   what was imported, then exit
  --import-snapshot <file.png>     With --import-from, save the import window as a PNG
                                   before exiting
  --find <text>                    Once the page has loaded, open the find bar, search for
                                   <text> (empty: use the page's selection) and print the result
  --find-steps <n>                 Then press Next n times (Previous if negative)
  --pdf-page <n>                   When a PDF opens in the viewer, scroll to its page <n> (from 1)
  --pdf-find <text>                When a PDF opens in the viewer, open the find bar and search
                                   for <text>";
#[cfg(not(feature = "diagnostics"))]
const DIAGNOSTIC_USAGE: &str = "";

fn usage() -> String {
    format!("{USAGE}{DIAGNOSTIC_USAGE}")
}

/// `--profile-dir` and `--screenshot` need paths that are valid UTF-8; anything else would be
/// silently altered by the conversion to `String`. Returns the usage error to print, if any.
pub(crate) fn reject_non_utf8_paths(arguments: &[std::ffi::OsString]) -> Option<CliOutcome> {
    let pair = arguments.windows(2).find(|pair| {
        matches!(
            pair[0].to_str(),
            Some(
                "--profile-dir"
                    | "--screenshot"
                    | "--import-from"
                    | "--import-snapshot"
                    | "--download-dir"
            )
        ) && pair[1].to_str().is_none()
    })?;
    Some(CliOutcome::PrintAndExit {
        text: format!(
            "mercury-browser: the {} path '{}' is not valid UTF-8; choose another path\n\n{}",
            pair[0].to_string_lossy(),
            pair[1].to_string_lossy(),
            usage()
        ),
        code: 2,
    })
}

/// Parses the command line, excluding the program name.
pub(crate) fn parse_arguments(arguments: impl IntoIterator<Item = String>) -> CliOutcome {
    match parse_launch_options(arguments.into_iter()) {
        Ok(outcome) => outcome,
        Err(message) => CliOutcome::PrintAndExit {
            text: format!("mercury-browser: {message}\n\n{}", usage()),
            code: 2,
        },
    }
}

fn parse_launch_options(mut arguments: impl Iterator<Item = String>) -> Result<CliOutcome, String> {
    let mut urls = Vec::new();
    let mut screenshot_path = None;
    let mut screenshot_delay = None;
    let mut window_size = None;
    let mut background = false;
    let mut gpu_canvas = true;
    let mut profile_dir = None;
    let mut private = false;
    let mut experimental_web_features = true;
    #[cfg_attr(
        not(feature = "diagnostics"),
        expect(unused_mut, reason = "set by diagnostics")
    )]
    let mut import_from = None;
    #[cfg_attr(
        not(feature = "diagnostics"),
        expect(unused_mut, reason = "set by diagnostics")
    )]
    let mut import_snapshot = None;
    let mut download_url = None;
    let mut download_dir = None;
    let mut download_offer_answer = None;
    let mut exit_after = None;
    let mut exit_by = None;
    #[cfg(feature = "diagnostics")]
    let mut find_query = None;
    #[cfg(feature = "diagnostics")]
    let mut find_steps = None;
    #[cfg(feature = "diagnostics")]
    let mut pdf_page = None;
    #[cfg(feature = "diagnostics")]
    let mut pdf_find = None;
    let mut fake_media_devices = false;
    let mut answer_permission_prompts = None;
    let mut fake_system_denies_capture = false;
    let mut filter_list_server = None;
    let mut sandbox = false;
    let mut no_sandbox = false;

    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--help" => {
                return Ok(CliOutcome::PrintAndExit {
                    text: usage(),
                    code: 0,
                });
            }
            "--version" => {
                return Ok(CliOutcome::PrintAndExit {
                    text: format!("Mercury Browser {}", env!("CARGO_PKG_VERSION")),
                    code: 0,
                });
            }
            "--screenshot" => {
                let value = option_value(&mut arguments, "--screenshot", "<file.png>")?;
                screenshot_path = Some(PathBuf::from(value));
            }
            "--screenshot-delay" => {
                let value = option_value(&mut arguments, "--screenshot-delay", "<milliseconds>")?;
                let milliseconds = value.parse::<u64>().map_err(|_| {
                    format!("invalid --screenshot-delay '{value}': expected milliseconds")
                })?;
                screenshot_delay = Some(Duration::from_millis(milliseconds));
            }
            "--window-size" => {
                let value = option_value(&mut arguments, "--window-size", "<W>x<H>")?;
                window_size = Some(parse_window_size(&value).ok_or_else(|| {
                    format!(
                        "invalid --window-size '{value}': expected <W>x<H>, for example 1280x800"
                    )
                })?);
            }
            "--background" => background = true,
            "--private" => private = true,
            "--disable-gpu-canvas" => gpu_canvas = false,
            "--disable-experimental-web-features" => experimental_web_features = false,
            "--sandbox" => sandbox = true,
            "--no-sandbox" => no_sandbox = true,
            // media-capture: a diagnostic, deliberately not in USAGE.
            "--fake-media-devices" => fake_media_devices = true,
            // media-capture: diagnostics, deliberately not in USAGE.
            "--answer-permission-prompts" => {
                let value = option_value(
                    &mut arguments,
                    "--answer-permission-prompts",
                    "<none|allow|deny>",
                )?;
                answer_permission_prompts = match value.as_str() {
                    "none" => None,
                    "allow" => Some(PromptAnswer::Allow),
                    "deny" => Some(PromptAnswer::Deny),
                    _ => {
                        return Err(format!(
                            "invalid --answer-permission-prompts '{value}': expected none, allow \
                             or deny"
                        ));
                    }
                };
            }
            "--fake-system-denies-capture" => fake_system_denies_capture = true,
            "--profile-dir" => {
                let value = option_value(&mut arguments, "--profile-dir", "<directory>")?;
                profile_dir = Some(PathBuf::from(value));
            }
            #[cfg(feature = "diagnostics")]
            "--import-from" => {
                let value = option_value(&mut arguments, "--import-from", "<directory>")?;
                import_from = Some(PathBuf::from(value));
            }
            #[cfg(feature = "diagnostics")]
            "--import-snapshot" => {
                let value = option_value(&mut arguments, "--import-snapshot", "<file.png>")?;
                import_snapshot = Some(PathBuf::from(value));
            }
            #[cfg(feature = "diagnostics")]
            "--find" => find_query = Some(option_value(&mut arguments, "--find", "<text>")?),
            #[cfg(feature = "diagnostics")]
            "--find-steps" => {
                let value = option_value(&mut arguments, "--find-steps", "<n>")?;
                find_steps = Some(value.parse::<i32>().map_err(|_| {
                    format!("invalid --find-steps '{value}': expected a whole number")
                })?);
            }
            // pdf-viewer lane
            #[cfg(feature = "diagnostics")]
            "--pdf-page" => {
                let value = option_value(&mut arguments, "--pdf-page", "<n>")?;
                pdf_page = Some(
                    value
                        .parse::<u32>()
                        .ok()
                        .filter(|page| *page >= 1)
                        .ok_or_else(|| {
                            format!("invalid --pdf-page '{value}': expected a page number from 1")
                        })?,
                );
            }
            #[cfg(feature = "diagnostics")]
            "--pdf-find" => pdf_find = Some(option_value(&mut arguments, "--pdf-find", "<text>")?),
            "--download" => {
                download_url = Some(option_value(&mut arguments, "--download", "<URL>")?);
            }
            "--download-dir" => {
                let value = option_value(&mut arguments, "--download-dir", "<directory>")?;
                download_dir = Some(PathBuf::from(value));
            }
            "--download-offer-answer" => {
                let value = option_value(
                    &mut arguments,
                    "--download-offer-answer",
                    "<download|block>",
                )?;
                download_offer_answer = Some(match value.as_str() {
                    "download" => crate::downloads::OfferAnswer::Download,
                    "block" => crate::downloads::OfferAnswer::Block,
                    _ => {
                        return Err(format!(
                            "invalid --download-offer-answer '{value}': expected download or block"
                        ));
                    }
                });
            }
            "--exit-after" => {
                let value = option_value(&mut arguments, "--exit-after", "<milliseconds>")?;
                let milliseconds = value.parse::<u64>().map_err(|_| {
                    format!("invalid --exit-after '{value}': expected milliseconds")
                })?;
                exit_after = Some(Duration::from_millis(milliseconds));
            }
            "--exit-by" => {
                let value = option_value(&mut arguments, "--exit-by", EXIT_BY_VALUES)?;
                exit_by = Some(match value.as_str() {
                    "close-request" => ExitBy::CloseRequest,
                    "quit" => ExitBy::Quit,
                    "terminate" if cfg!(target_os = "macos") => ExitBy::Terminate,
                    "logout" if LOG_OUT_DIAGNOSTIC => ExitBy::LogOut,
                    _ => {
                        return Err(format!(
                            "invalid --exit-by '{value}': expected {EXIT_BY_VALUES}"
                        ));
                    }
                });
            }
            // blocklists
            "--filter-list-server" => {
                let value = option_value(&mut arguments, "--filter-list-server", "<loopback URL>")?;
                let url = url::Url::parse(&value)
                    .ok()
                    .filter(|url| mercury_filter_lists::fetch::Sources::local_server(url).is_some())
                    .ok_or_else(|| {
                        format!(
                            "invalid --filter-list-server '{value}': expected an http URL on \
                             127.0.0.1, [::1] or localhost"
                        )
                    })?;
                filter_list_server = Some(Box::new(url));
            }
            _ if argument.starts_with("-psn_") => {}
            _ if argument.starts_with('-') => {
                return Err(format!("unknown option '{argument}'"));
            }
            _ => urls.push(argument),
        }
    }

    let screenshot = match (screenshot_path, screenshot_delay) {
        (Some(path), delay) => Some(ScreenshotOptions {
            path,
            delay: delay.unwrap_or(DEFAULT_SCREENSHOT_DELAY),
        }),
        (None, Some(_)) => return Err("--screenshot-delay requires --screenshot".to_owned()),
        (None, None) => None,
    };
    if import_snapshot.is_some() && import_from.is_none() {
        return Err("--import-snapshot requires --import-from".to_owned());
    }
    let exit_request = match (exit_after, exit_by) {
        (Some(after), by) => Some(ExitRequest {
            after,
            by: by.unwrap_or(ExitBy::Quit),
        }),
        (None, Some(_)) => return Err("--exit-by requires --exit-after".to_owned()),
        (None, None) => None,
    };
    if fake_media_devices && screenshot.is_none() && !background {
        return Err("--fake-media-devices requires --screenshot or --background".to_owned());
    }
    // private-windows: a private window must never read or write a real profile.
    if private && profile_dir.is_some() {
        return Err(
            "--private cannot be combined with --profile-dir: a private window uses a \
                    temporary profile"
                .to_owned(),
        );
    }
    if answer_permission_prompts.is_some() && !fake_media_devices {
        return Err("--answer-permission-prompts requires --fake-media-devices".to_owned());
    }
    if fake_system_denies_capture && !fake_media_devices {
        return Err("--fake-system-denies-capture requires --fake-media-devices".to_owned());
    }
    if sandbox && no_sandbox {
        return Err("--sandbox and --no-sandbox cannot be used together".to_owned());
    }
    let sandbox = if sandbox {
        SandboxSetting::On
    } else if no_sandbox {
        SandboxSetting::Off
    } else {
        SandboxSetting::Default
    };

    #[cfg(feature = "diagnostics")]
    let find = match (find_query, find_steps) {
        (Some(query), steps) => Some(FindDiagnostic {
            query,
            steps: steps.unwrap_or(0),
        }),
        (None, Some(_)) => return Err("--find-steps requires --find".to_owned()),
        (None, None) => None,
    };

    // pdf-viewer lane
    #[cfg(feature = "diagnostics")]
    let pdf = crate::pdf::Diagnostics {
        page: pdf_page,
        find: pdf_find,
    };
    #[cfg(not(feature = "diagnostics"))]
    let pdf = crate::pdf::Diagnostics::default();

    Ok(CliOutcome::Run(Box::new(LaunchOptions {
        urls,
        screenshot,
        window_size,
        background,
        gpu_canvas,
        profile_dir,
        private,
        experimental_web_features,
        sandbox,
        import_from,
        import_snapshot,
        download_url,
        download_dir,
        download_offer_answer,
        exit_request,
        #[cfg(feature = "diagnostics")]
        find,
        pdf,
        fake_media_devices,
        answer_permission_prompts,
        fake_system_denies_capture,
        filter_list_server,
    })))
}

fn option_value(
    arguments: &mut impl Iterator<Item = String>,
    option: &str,
    placeholder: &str,
) -> Result<String, String> {
    arguments
        .next()
        .filter(|value| !value.starts_with("--"))
        .ok_or_else(|| format!("{option} requires a value {placeholder}"))
}

fn parse_window_size(value: &str) -> Option<(u32, u32)> {
    let (width, height) = value.split_once('x')?;
    let width = parse_dimension(width)?;
    let height = parse_dimension(height)?;
    Some((width, height))
}

fn parse_dimension(value: &str) -> Option<u32> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<u32>().ok().filter(|dimension| *dimension > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> CliOutcome {
        parse_arguments(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    fn run(options: LaunchOptions) -> CliOutcome {
        CliOutcome::Run(Box::new(options))
    }

    fn exit_code(outcome: &CliOutcome) -> Option<i32> {
        match outcome {
            CliOutcome::Run(_) => None,
            CliOutcome::PrintAndExit { code, .. } => Some(*code),
        }
    }

    #[test]
    fn no_arguments_run_with_no_urls() {
        assert_eq!(parse(&[]), run(LaunchOptions::default()));
    }

    #[test]
    fn urls_are_kept_in_order() {
        assert_eq!(
            parse(&["https://a.test", "b.test"]),
            run(LaunchOptions {
                urls: vec!["https://a.test".to_owned(), "b.test".to_owned()],
                ..LaunchOptions::default()
            })
        );
    }

    #[test]
    fn screenshot_options_and_window_size_are_parsed() {
        assert_eq!(
            parse(&[
                "--screenshot",
                "out.png",
                "--screenshot-delay",
                "250",
                "--window-size",
                "800x600",
                "https://a.test",
            ]),
            run(LaunchOptions {
                urls: vec!["https://a.test".to_owned()],
                screenshot: Some(ScreenshotOptions {
                    path: PathBuf::from("out.png"),
                    delay: Duration::from_millis(250),
                }),
                window_size: Some((800, 600)),
                background: false,
                gpu_canvas: true,
                profile_dir: None,
                private: false,
                experimental_web_features: true,
                sandbox: SandboxSetting::Default,
                import_from: None,
                import_snapshot: None,
                download_url: None,
                download_dir: None,
                download_offer_answer: None,
                exit_request: None,
                #[cfg(feature = "diagnostics")]
                find: None,
                pdf: crate::pdf::Diagnostics::default(),
                fake_media_devices: false,
                answer_permission_prompts: None,
                fake_system_denies_capture: false,
                filter_list_server: None,
            })
        );
    }

    #[test]
    fn screenshot_delay_defaults_to_one_second() {
        let CliOutcome::Run(options) = parse(&["--screenshot", "out.png"]) else {
            panic!("a screenshot path alone should be accepted");
        };

        assert_eq!(
            options.screenshot,
            Some(ScreenshotOptions {
                path: PathBuf::from("out.png"),
                delay: Duration::from_secs(1),
            })
        );
    }

    #[test]
    fn content_sandbox_flags_are_parsed() {
        let CliOutcome::Run(options) = parse(&["--sandbox"]) else {
            panic!("--sandbox should be accepted");
        };
        assert_eq!(options.sandbox, SandboxSetting::On);

        let CliOutcome::Run(options) = parse(&["--no-sandbox"]) else {
            panic!("--no-sandbox should be accepted");
        };
        assert_eq!(options.sandbox, SandboxSetting::Off);

        let CliOutcome::Run(options) = parse(&[]) else {
            panic!("no arguments should run");
        };
        assert_eq!(options.sandbox, SandboxSetting::Default);
    }

    #[test]
    fn content_sandbox_flags_conflict_is_an_error() {
        assert_eq!(exit_code(&parse(&["--sandbox", "--no-sandbox"])), Some(2));
        assert_eq!(exit_code(&parse(&["--no-sandbox", "--sandbox"])), Some(2));
    }

    #[test]
    fn window_size_without_a_height_is_a_usage_error() {
        assert_eq!(exit_code(&parse(&["--window-size", "800"])), Some(2));
    }

    #[test]
    fn invalid_window_sizes_are_usage_errors() {
        for size in [
            "0x600",
            "800x0",
            "x600",
            "800x",
            "800x600x2",
            "-800x600",
            "wide",
        ] {
            assert_eq!(
                exit_code(&parse(&["--window-size", size])),
                Some(2),
                "{size}"
            );
        }
    }

    #[test]
    fn screenshot_without_a_value_is_a_usage_error() {
        assert_eq!(exit_code(&parse(&["--screenshot"])), Some(2));
    }

    #[test]
    fn invalid_screenshot_delay_is_a_usage_error() {
        assert_eq!(
            exit_code(&parse(&[
                "--screenshot",
                "out.png",
                "--screenshot-delay",
                "soon"
            ])),
            Some(2)
        );
        assert_eq!(
            exit_code(&parse(&["--screenshot", "out.png", "--screenshot-delay"])),
            Some(2)
        );
    }

    #[test]
    fn screenshot_delay_without_screenshot_is_a_usage_error() {
        assert_eq!(exit_code(&parse(&["--screenshot-delay", "250"])), Some(2));
    }

    #[test]
    fn unknown_option_is_a_usage_error_with_usage_text() {
        let outcome = parse(&["--bogus"]);

        let CliOutcome::PrintAndExit { text, code } = outcome else {
            panic!("an unknown option should not run the browser");
        };
        assert_eq!(code, 2);
        assert!(
            text.lines()
                .next()
                .is_some_and(|line| line.contains("--bogus"))
        );
        assert!(text.contains("Usage: mercury-browser [OPTIONS] [URL...]"));
    }

    #[test]
    fn version_prints_the_product_name_and_version() {
        let CliOutcome::PrintAndExit { text, code } = parse(&["--version"]) else {
            panic!("--version should not run the browser");
        };

        assert_eq!(code, 0);
        assert!(text.contains(&format!("Mercury Browser {}", env!("CARGO_PKG_VERSION"))));
    }

    #[test]
    fn help_prints_usage_and_succeeds() {
        let CliOutcome::PrintAndExit { text, code } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        assert_eq!(code, 0);
        assert!(text.contains("Usage: mercury-browser [OPTIONS] [URL...]"));
        assert!(text.contains("--screenshot <file.png>"));
    }

    #[test]
    fn background_is_off_by_default_and_parsed() {
        let CliOutcome::Run(default_options) = parse(&["https://a.test"]) else {
            panic!("a URL alone should run the browser");
        };
        assert!(!default_options.background);

        assert_eq!(
            parse(&["--background", "https://a.test"]),
            run(LaunchOptions {
                urls: vec!["https://a.test".to_owned()],
                background: true,
                ..LaunchOptions::default()
            })
        );
    }

    #[test]
    fn help_describes_background() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        assert!(text.contains("--background"));
        assert!(text.contains("Start without taking focus (for automated runs)"));
    }

    #[test]
    fn gpu_canvas_is_on_by_default_and_disable_gpu_canvas_turns_it_off() {
        let CliOutcome::Run(default_options) = parse(&["https://a.test"]) else {
            panic!("a URL alone should run the browser");
        };
        assert!(default_options.gpu_canvas);

        assert_eq!(
            parse(&["--disable-gpu-canvas", "https://a.test"]),
            run(LaunchOptions {
                urls: vec!["https://a.test".to_owned()],
                gpu_canvas: false,
                ..LaunchOptions::default()
            })
        );
    }

    #[test]
    fn help_describes_disable_gpu_canvas() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        assert!(text.contains("--disable-gpu-canvas"));
        assert!(text.contains("Draw 2D canvases on the CPU"));
    }

    #[test]
    fn profile_dir_is_parsed() {
        assert_eq!(
            parse(&["--profile-dir", "/x", "https://a.test"]),
            run(LaunchOptions {
                urls: vec!["https://a.test".to_owned()],
                profile_dir: Some(PathBuf::from("/x")),
                ..LaunchOptions::default()
            })
        );
    }

    #[test]
    fn help_describes_profile_dir() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        assert!(text.contains("--profile-dir <directory>"));
    }

    // private-windows
    #[test]
    fn private_is_off_by_default_and_parsed() {
        let CliOutcome::Run(default_options) = parse(&["https://a.test"]) else {
            panic!("a URL alone should run the browser");
        };
        assert!(!default_options.private);

        assert_eq!(
            parse(&["--private", "https://a.test"]),
            run(LaunchOptions {
                urls: vec!["https://a.test".to_owned()],
                private: true,
                ..LaunchOptions::default()
            })
        );
    }

    // private-windows
    #[test]
    fn a_private_window_uses_a_temporary_profile_but_is_not_automated() {
        let private = |arguments: &[&str]| {
            let CliOutcome::Run(options) = parse(arguments) else {
                panic!("{arguments:?} should run the browser");
            };
            (options.is_automated(), options.uses_temporary_profile())
        };

        assert_eq!(private(&["--private"]), (false, true));
        assert_eq!(private(&["--background"]), (true, true));
        assert_eq!(private(&[]), (false, false));
        assert_eq!(private(&["--private", "--background"]), (true, true));
    }

    // private-windows
    #[test]
    fn a_private_window_refuses_a_profile_dir() {
        let outcome = parse(&["--private", "--profile-dir", "/x"]);

        let CliOutcome::PrintAndExit { text, code } = outcome else {
            panic!("a private window must not use a real profile");
        };
        assert_eq!(code, 2);
        assert!(
            text.contains("--private cannot be combined with --profile-dir"),
            "{text}"
        );
    }

    // private-windows
    #[test]
    fn help_describes_private() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        assert!(text.contains("--private"));
        assert!(text.contains("Open a private window"));
    }

    #[test]
    fn screenshot_and_background_runs_are_automated() {
        let automated = |arguments: &[&str]| {
            let CliOutcome::Run(options) = parse(arguments) else {
                panic!("these arguments should run the browser");
            };
            options.is_automated()
        };

        assert!(!automated(&[]));
        assert!(!automated(&["--profile-dir", "/x"]));
        assert!(automated(&["--screenshot", "out.png"]));
        assert!(automated(&["--background"]));
    }

    #[test]
    fn help_says_automated_runs_use_a_temporary_profile() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        assert!(text.contains("screenshot and background runs otherwise use a temporary one"));
    }

    #[test]
    fn help_documents_the_profile_in_use_exit_status() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        assert!(text.contains(&format!(
            "  {}  The profile is in use by another Mercury Browser",
            crate::profile::EXIT_PROFILE_IN_USE
        )));
    }

    #[cfg(unix)]
    #[test]
    fn path_options_that_are_not_utf8_are_usage_errors() {
        use std::ffi::{OsStr, OsString};
        use std::os::unix::ffi::OsStrExt;

        let arguments = [
            OsString::from("--profile-dir"),
            OsStr::from_bytes(b"/tmp/\xffprofile").to_owned(),
        ];

        assert_eq!(
            reject_non_utf8_paths(&arguments)
                .as_ref()
                .and_then(exit_code),
            Some(2)
        );
        assert_eq!(
            reject_non_utf8_paths(&[OsString::from("--profile-dir"), OsString::from("/x")]),
            None
        );
        assert_eq!(
            reject_non_utf8_paths(&[
                OsString::from("--screenshot"),
                OsStr::from_bytes(b"\xff.png").to_owned()
            ])
            .as_ref()
            .and_then(exit_code),
            Some(2)
        );
        assert_eq!(
            reject_non_utf8_paths(&[OsString::from("--screenshot"), OsString::from("out.png")]),
            None
        );
    }

    #[test]
    fn help_says_the_disable_options_win_over_the_settings() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        assert!(text.contains("run whatever the setting says"));
    }

    #[test]
    fn profile_dir_without_a_value_is_a_usage_error() {
        assert_eq!(exit_code(&parse(&["--profile-dir"])), Some(2));
    }

    #[test]
    fn experimental_web_features_are_on_by_default_and_can_be_disabled() {
        let CliOutcome::Run(default_options) = parse(&["https://a.test"]) else {
            panic!("a URL alone should run the browser");
        };
        assert!(default_options.experimental_web_features);

        assert_eq!(
            parse(&["--disable-experimental-web-features", "https://a.test"]),
            run(LaunchOptions {
                urls: vec!["https://a.test".to_owned()],
                experimental_web_features: false,
                ..LaunchOptions::default()
            })
        );
    }

    #[test]
    fn help_describes_disable_experimental_web_features() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        assert!(text.contains("--disable-experimental-web-features"));
    }

    #[test]
    fn exit_after_is_parsed_and_quits_by_default() {
        let CliOutcome::Run(options) = parse(&["--background", "--exit-after", "300"]) else {
            panic!("--exit-after with a delay should run the browser");
        };

        assert_eq!(
            options.exit_request,
            Some(ExitRequest {
                after: Duration::from_millis(300),
                by: ExitBy::Quit,
            })
        );
        assert_eq!(LaunchOptions::default().exit_request, None);
    }

    #[test]
    fn exit_by_chooses_the_close_request_or_the_quit() {
        let exit_by = |value: &str| {
            let CliOutcome::Run(options) = parse(&["--exit-by", value, "--exit-after", "0"]) else {
                panic!("--exit-by {value} should run the browser");
            };
            options.exit_request.map(|request| request.by)
        };

        assert_eq!(exit_by("close-request"), Some(ExitBy::CloseRequest));
        assert_eq!(exit_by("quit"), Some(ExitBy::Quit));
    }

    #[test]
    fn exit_by_terminate_is_macos_only_and_logout_needs_a_diagnostic_build() {
        for (value, expected, available) in [
            ("terminate", ExitBy::Terminate, cfg!(target_os = "macos")),
            ("logout", ExitBy::LogOut, LOG_OUT_DIAGNOSTIC),
        ] {
            let outcome = parse(&["--exit-after", "0", "--exit-by", value]);
            if available {
                let CliOutcome::Run(options) = outcome else {
                    panic!("--exit-by {value} should run the browser on macOS");
                };
                assert_eq!(
                    options.exit_request.map(|request| request.by),
                    Some(expected)
                );
            } else {
                assert_eq!(exit_code(&outcome), Some(2), "{value}");
            }
        }
    }

    #[test]
    fn exit_after_works_with_a_screenshot() {
        let CliOutcome::Run(options) = parse(&[
            "--screenshot",
            "out.png",
            "--exit-after",
            "50",
            "--exit-by",
            "close-request",
        ]) else {
            panic!("--exit-after should be accepted with --screenshot");
        };

        assert!(options.screenshot.is_some());
        assert_eq!(
            options.exit_request,
            Some(ExitRequest {
                after: Duration::from_millis(50),
                by: ExitBy::CloseRequest,
            })
        );
    }

    #[test]
    fn invalid_exit_requests_are_usage_errors() {
        for arguments in [
            &["--exit-after"][..],
            &["--exit-after", "soon"],
            &["--exit-after", "-5"],
            &["--exit-after", "100", "--exit-by"],
            &["--exit-after", "100", "--exit-by", "kill"],
            &["--exit-by", "quit"],
        ] {
            assert_eq!(exit_code(&parse(arguments)), Some(2), "{arguments:?}");
        }
    }

    #[test]
    fn help_documents_how_quit_signals_end_the_browser() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        let exit_status = text
            .split_once("Exit status:")
            .map(|(_, rest)| rest)
            .expect("an exit status section");
        assert!(exit_status.contains("SIGTERM, SIGINT or SIGHUP"));
        assert!(exit_status.contains("ends by that same"));
    }

    #[test]
    fn help_lists_the_exit_request_under_diagnostics() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };

        let diagnostics = text
            .split_once("Diagnostics:")
            .map(|(_, rest)| rest)
            .expect("a diagnostics heading");
        assert!(diagnostics.contains("--exit-after <milliseconds>"));
        assert!(diagnostics.contains("--exit-by close-request|quit|terminate|logout"));
    }

    #[test]
    fn macos_process_serial_number_is_ignored() {
        assert_eq!(
            parse(&["-psn_0_123", "https://a.test"]),
            run(LaunchOptions {
                urls: vec!["https://a.test".to_owned()],
                ..LaunchOptions::default()
            })
        );
    }

    // media-capture
    #[test]
    fn fake_media_devices_are_for_automated_runs() {
        for arguments in [
            &["--fake-media-devices", "--background"][..],
            &["--screenshot", "out.png", "--fake-media-devices"][..],
        ] {
            let CliOutcome::Run(options) = parse(arguments) else {
                panic!("{arguments:?} should be accepted");
            };
            assert!(options.fake_media_devices, "{arguments:?}");
        }
        assert!(!LaunchOptions::default().fake_media_devices);
    }

    // media-capture
    #[test]
    fn fake_media_devices_without_an_automated_run_are_a_usage_error() {
        let outcome = parse(&["--fake-media-devices", "https://a.test"]);

        assert_eq!(exit_code(&outcome), Some(2));
        let CliOutcome::PrintAndExit { text, .. } = outcome else {
            unreachable!()
        };
        assert!(
            text.contains("--fake-media-devices requires --screenshot or --background"),
            "{text}"
        );
    }

    // media-capture: a diagnostic, not listed in the help.
    #[test]
    fn fake_media_devices_are_not_in_the_help() {
        assert!(!USAGE.contains("--fake-media-devices"));
    }

    // media-capture
    #[test]
    fn permission_prompts_can_be_answered_in_fake_device_runs() {
        for (value, expected) in [
            ("allow", Some(PromptAnswer::Allow)),
            ("deny", Some(PromptAnswer::Deny)),
            ("none", None),
        ] {
            let CliOutcome::Run(options) = parse(&[
                "--screenshot",
                "out.png",
                "--fake-media-devices",
                "--answer-permission-prompts",
                value,
            ]) else {
                panic!("{value} should be accepted");
            };
            assert_eq!(options.answer_permission_prompts, expected, "{value}");
        }
        assert_eq!(LaunchOptions::default().answer_permission_prompts, None);
    }

    // media-capture
    #[test]
    fn answering_permission_prompts_needs_fake_devices_and_a_known_answer() {
        let outcome = parse(&[
            "--screenshot",
            "out.png",
            "--answer-permission-prompts",
            "allow",
        ]);
        let CliOutcome::PrintAndExit { text, code } = outcome else {
            panic!("refused");
        };
        assert_eq!(code, 2);
        assert!(
            text.contains("--answer-permission-prompts requires --fake-media-devices"),
            "{text}"
        );
        assert_eq!(
            exit_code(&parse(&[
                "--screenshot",
                "out.png",
                "--fake-media-devices",
                "--answer-permission-prompts",
                "maybe",
            ])),
            Some(2)
        );
    }

    // media-capture
    #[test]
    fn a_refusing_system_can_be_simulated_in_fake_device_runs() {
        let CliOutcome::Run(options) = parse(&[
            "--background",
            "--fake-media-devices",
            "--fake-system-denies-capture",
        ]) else {
            panic!("accepted");
        };
        assert!(options.fake_system_denies_capture);
        assert!(!LaunchOptions::default().fake_system_denies_capture);
        assert_eq!(
            exit_code(&parse(&["--background", "--fake-system-denies-capture"])),
            Some(2)
        );
    }

    // media-capture: diagnostics, not listed in the help.
    #[test]
    fn capture_diagnostics_are_not_in_the_help() {
        assert!(!USAGE.contains("--answer-permission-prompts"));
        assert!(!USAGE.contains("--fake-system-denies-capture"));
    }

    // blocklists
    #[test]
    fn filter_list_server_must_be_a_loopback_url() {
        let CliOutcome::Run(options) = parse(&[
            "--filter-list-server",
            "http://127.0.0.1:8765/filter-lists/",
            "--background",
        ]) else {
            panic!("a run");
        };
        assert_eq!(
            options
                .filter_list_server
                .map(|url| String::from(*url))
                .as_deref(),
            Some("http://127.0.0.1:8765/filter-lists/")
        );
        for refused in [
            "https://easylist.to/easylist/",
            "http://192.168.0.2/",
            "not a url",
        ] {
            assert_eq!(
                exit_code(&parse(&["--filter-list-server", refused])),
                Some(2),
                "{refused}"
            );
        }
        assert_eq!(exit_code(&parse(&["--filter-list-server"])), Some(2));
    }

    // blocklists
    #[test]
    fn help_lists_the_filter_list_server_under_diagnostics() {
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("help");
        };
        let diagnostics = text.split("Diagnostics:").nth(1).expect("a section");
        assert!(diagnostics.contains("--filter-list-server"));
    }

    #[cfg(not(feature = "diagnostics"))]
    #[test]
    fn without_the_diagnostics_feature_import_from_is_unknown() {
        assert_eq!(exit_code(&parse(&["--import-from", "/fixtures"])), Some(2));
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };
        assert!(!text.contains("--import-from"));
    }

    // find
    #[cfg(not(feature = "diagnostics"))]
    #[test]
    fn without_the_diagnostics_feature_find_is_unknown() {
        assert_eq!(exit_code(&parse(&["--find", "needle"])), Some(2));
        assert_eq!(exit_code(&parse(&["--find-steps", "1"])), Some(2));
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };
        assert!(!text.contains("--find"));
    }

    #[cfg(feature = "diagnostics")]
    #[test]
    fn import_from_is_a_diagnostic_that_makes_the_run_automated() {
        let CliOutcome::Run(options) = parse(&[
            "--import-from",
            "/fixtures",
            "--import-snapshot",
            "import.png",
        ]) else {
            panic!("--import-from should run the browser");
        };
        assert_eq!(options.import_from, Some(PathBuf::from("/fixtures")));
        assert_eq!(options.import_snapshot, Some(PathBuf::from("import.png")));
        assert!(options.is_automated());
        assert_eq!(exit_code(&parse(&["--import-from"])), Some(2));
        assert_eq!(
            exit_code(&parse(&["--import-snapshot", "import.png"])),
            Some(2),
            "a snapshot needs --import-from"
        );
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };
        assert!(text.contains("--import-from <directory>"));
    }

    #[cfg(feature = "diagnostics")]
    #[test]
    fn the_find_diagnostic_takes_a_query_and_optional_steps() {
        let CliOutcome::Run(options) = parse(&["--find", "needle", "--find-steps", "-2"]) else {
            panic!("--find with steps should be accepted");
        };
        assert_eq!(
            options.find,
            Some(FindDiagnostic {
                query: "needle".to_owned(),
                steps: -2,
            })
        );

        let CliOutcome::Run(options) = parse(&["--find", ""]) else {
            panic!("an empty --find query should be accepted");
        };
        assert_eq!(
            options.find,
            Some(FindDiagnostic {
                query: String::new(),
                steps: 0,
            })
        );
    }

    #[cfg(feature = "diagnostics")]
    #[test]
    fn find_steps_need_find_and_a_number() {
        assert_eq!(exit_code(&parse(&["--find-steps", "2"])), Some(2));
        assert_eq!(
            exit_code(&parse(&["--find", "x", "--find-steps", "two"])),
            Some(2)
        );
        assert_eq!(exit_code(&parse(&["--find"])), Some(2));
    }

    // pdf-viewer lane
    #[cfg(feature = "diagnostics")]
    #[test]
    fn the_pdf_diagnostics_take_a_page_and_a_query() {
        let CliOutcome::Run(options) = parse(&["--pdf-page", "2", "--pdf-find", "needle"]) else {
            panic!("the PDF diagnostics should be accepted");
        };
        assert_eq!(
            options.pdf,
            crate::pdf::Diagnostics {
                page: Some(2),
                find: Some("needle".to_owned()),
            }
        );
        let CliOutcome::Run(options) = parse(&["--pdf-find", ""]) else {
            panic!("an empty --pdf-find query should be accepted");
        };
        assert_eq!(options.pdf.find.as_deref(), Some(""));
        assert_eq!(exit_code(&parse(&["--pdf-page"])), Some(2));
        assert_eq!(exit_code(&parse(&["--pdf-page", "0"])), Some(2));
        assert_eq!(exit_code(&parse(&["--pdf-page", "two"])), Some(2));
        assert_eq!(exit_code(&parse(&["--pdf-find"])), Some(2));
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };
        assert!(text.contains("--pdf-page <n>") && text.contains("--pdf-find <text>"));
    }

    #[cfg(not(feature = "diagnostics"))]
    #[test]
    fn without_the_diagnostics_feature_the_pdf_options_are_unknown() {
        assert_eq!(exit_code(&parse(&["--pdf-page", "2"])), Some(2));
        assert_eq!(exit_code(&parse(&["--pdf-find", "needle"])), Some(2));
        let CliOutcome::PrintAndExit { text, .. } = parse(&["--help"]) else {
            panic!("--help should not run the browser");
        };
        assert!(!text.contains("--pdf-"));
    }

    // downloads-ui lane
    #[test]
    fn download_diagnostics_are_parsed() {
        let CliOutcome::Run(options) = parse(&[
            "--download",
            "http://127.0.0.1:8000/a.zip",
            "--download-dir",
            "/scratch/downloads",
            "http://127.0.0.1:8000/",
        ]) else {
            panic!("the download diagnostics should be accepted");
        };
        assert_eq!(
            options.download_url.as_deref(),
            Some("http://127.0.0.1:8000/a.zip")
        );
        assert_eq!(
            options.download_dir.as_deref(),
            Some(std::path::Path::new("/scratch/downloads"))
        );
        assert_eq!(options.urls, ["http://127.0.0.1:8000/"]);
        assert_eq!(exit_code(&parse(&["--download"])), Some(2));
        assert_eq!(exit_code(&parse(&["--download-dir"])), Some(2));
        let CliOutcome::Run(options) = parse(&["--download-offer-answer", "block"]) else {
            panic!("a bar answer should be accepted");
        };
        assert_eq!(
            options.download_offer_answer,
            Some(crate::downloads::OfferAnswer::Block)
        );
        assert_eq!(
            exit_code(&parse(&["--download-offer-answer", "maybe"])),
            Some(2)
        );
    }
}
