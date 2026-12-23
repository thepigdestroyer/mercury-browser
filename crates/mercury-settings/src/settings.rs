// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The settings model, its defaults and its validation.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::appearance::{DEFAULT_LAYOUT, DEFAULT_PALETTE, TabGroupSettings};
use crate::bounded::{self, Unread};
use crate::navigation::NavigationSettings;
use crate::search::{DEFAULT_ENGINE_ID, SearchEngine};

/// The smallest default page zoom, in percent.
pub const MIN_ZOOM_PERCENT: u16 = 30;
/// The largest default page zoom, in percent.
pub const MAX_ZOOM_PERCENT: u16 = 500;
/// The longest URL kept anywhere in settings or a session, in bytes.
pub const MAX_URL_BYTES: usize = 8 * 1024;
/// The longest BCP 47 language tag accepted, in bytes (RFC 5646 §4.4.1's recommended minimum
/// buffer).
pub const MAX_LANGUAGE_TAG_BYTES: usize = 35;
/// The longest download directory accepted, in bytes.
pub const MAX_PATH_BYTES: usize = 4096;
/// The longest camera or microphone name kept, in bytes.
pub const MAX_DEVICE_NAME_BYTES: usize = 200;
/// How many origins the "never save passwords" list keeps.
pub const MAX_NEVER_SAVE_ORIGINS: usize = 1000;
// site-data
/// How many entries each per-site data rule list keeps ("keep at exit", "forget on close").
pub const MAX_SITE_DATA_RULES: usize = 1000;
/// The longest entry in the "never save passwords" list, in bytes.
pub const MAX_ORIGIN_BYTES: usize = 300;
/// The most pages the start-up list keeps.
pub const MAX_STARTUP_PAGES: usize = 10;
/// How many per-file-type action rows the downloads table keeps.
pub const MAX_FILE_ACTIONS: usize = 64;
/// The longest MIME type in a downloads table row, in bytes.
pub const MAX_MIME_BYTES: usize = 200;

/// Everything the user can set. Every field has a default, so a file that lacks some of them,
/// or is empty, still loads.
///
/// Its `Deserialize` is bounded: the custom engines and the "never save" list keep at most their
/// limits and skip the rest unread, for any caller. Decoding never validates: call
/// [`validated`](Self::validated) (as [`crate::SettingsStore::load`] does).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// What a new window shows at start-up.
    pub startup: StartupBehavior,
    /// The pages start-up opens, in order, when the session is not restored and the command
    /// line names none ([`MAX_STARTUP_PAGES`] at most; each an http, https, file or about URL).
    /// Empty keeps the start-up choice's own page; an empty entry is not a page and is dropped
    /// by [`validated`](Self::validated).
    ///
    /// `Deserialize` keeps at most [`MAX_STARTUP_PAGES`] and skips the rest unread, for any
    /// caller.
    #[serde(deserialize_with = "bounded::startup_pages")]
    pub startup_pages: Vec<String>,
    /// The home page; empty means none.
    pub homepage: String,
    /// The new tab page.
    pub new_tab: NewTabSettings,
    /// Search engines and address-bar search.
    pub search: SearchSettings,
    /// Where downloads go.
    pub downloads: DownloadSettings,
    /// How the browser looks.
    pub appearance: AppearanceSettings,
    /// Privacy and security.
    pub privacy: PrivacySettings,
    /// The protections model's settings (level, custom table, GPC, compatibility, local-network
    /// policy). A file that predates it loads the default (protections-ui).
    pub protection: mercury_protection::ProtectionSettings,
    /// The password manager.
    pub passwords: PasswordSettings,
    /// Web-platform features.
    pub web: WebSettings,
    /// Navigation: ⌘-click, new-tab focus and the quit warning.
    pub navigation: NavigationSettings,
    /// Developer tools (the Develop menu).
    pub developer: DeveloperSettings,
    /// The user-interface language as a BCP 47 tag; `None` follows the system.
    pub language: Option<String>,
    /// Tab strip behaviour (R13 W2-4).
    pub tabs: TabSettings,
}

/// What the browser shows when it starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupBehavior {
    /// A new tab page.
    #[default]
    NewTab,
    /// The home page.
    Homepage,
    /// The tabs of the previous session.
    RestoreSession,
}

/// The new tab page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewTabSettings {
    /// The URL a new tab opens instead of the start page; empty shows the start page. An
    /// `about:blank` here gives an empty new tab.
    pub custom_url: String,
    /// The start page's background colour, `#rrggbb`; empty uses the theme's.
    pub background_colour: String,
    /// A picture drawn behind the start page; `None` uses none.
    pub background_image: Option<PathBuf>,
}

/// Search settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchSettings {
    /// The id of the engine used for address-bar searches.
    pub default_engine: String,
    /// Engines the user added, after the built-in ones. Its `Deserialize` keeps at most
    /// [`MAX_CUSTOM_ENGINES`](crate::MAX_CUSTOM_ENGINES) and skips the rest unread, for any
    /// caller.
    #[serde(deserialize_with = "bounded::custom_engines")]
    pub custom_engines: Vec<SearchEngine>,
    /// Whether to fetch search suggestions while typing. Off by default because it sends every
    /// keystroke in the address bar to the search engine.
    pub suggestions: bool,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            default_engine: DEFAULT_ENGINE_ID.to_owned(),
            custom_engines: Vec::new(),
            suggestions: false,
        }
    }
}

/// Download settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadSettings {
    /// An absolute directory; `None` is the platform's Downloads folder.
    ///
    /// The check is syntactic only: the directory may not exist, may not be writable, or may
    /// have been replaced since. The application must check it again each time it saves a
    /// download there, and fall back to asking.
    pub directory: Option<PathBuf>,
    /// Whether to ask where to save each download.
    pub ask_where_to_save: bool,
    /// What happens to finished entries of the downloads list.
    pub keep_finished: KeepFinished,
    /// What to do with a download by its MIME type, before the default (save it). Its
    /// `Deserialize` keeps at most [`MAX_FILE_ACTIONS`] rows and skips the rest unread.
    #[serde(deserialize_with = "bounded::file_actions")]
    pub file_actions: Vec<FileActionRule>,
}

/// When finished entries leave the downloads list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepFinished {
    /// Only when the user removes them (or clears the list).
    #[default]
    Manual,
    /// Entries finished more than a day ago are removed at start-up.
    AfterADay,
    /// The list is emptied when the browser quits.
    OnQuit,
}

/// What the browser does with a finished download.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileAction {
    /// Ask on the page's bar before fetching.
    Ask,
    /// Save it.
    #[default]
    Save,
    /// Open it when it has finished.
    Open,
}

/// One row of the downloads table: a MIME type and what to do with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileActionRule {
    /// `type/subtype` or `type/*`, lower case (validation canonicalises it).
    pub mime: String,
    /// What to do with a file of that type.
    pub action: FileAction,
}

/// The colour scheme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Follow the system.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// Appearance settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    /// The colour scheme.
    pub theme: Theme,
    /// The zoom of a page with no zoom of its own, in percent
    /// ([`MIN_ZOOM_PERCENT`]..=[`MAX_ZOOM_PERCENT`]).
    pub default_zoom_percent: u16,
    /// Whether the bookmarks bar is shown.
    pub show_bookmarks_bar: bool,
    /// Whether the toolbar has a home button.
    pub show_home_button: bool,
    /// The layout id: one of [`LAYOUT_IDS`](crate::LAYOUT_IDS). A validated string, not an enum,
    /// so a layout from a later version loads here as the default with a repair.
    pub layout: String,
    /// The id of the palette used in the light scheme (see `mercury-appearance`).
    pub palette_light: String,
    /// The id of the palette used in the dark scheme.
    pub palette_dark: String,
    /// The tab-group controls.
    pub tab_groups: TabGroupSettings,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            default_zoom_percent: 100,
            show_bookmarks_bar: true,
            show_home_button: false,
            layout: DEFAULT_LAYOUT.to_owned(),
            palette_light: DEFAULT_PALETTE.to_owned(),
            palette_dark: DEFAULT_PALETTE.to_owned(),
            tab_groups: TabGroupSettings::default(),
        }
    }
}

/// Privacy and security settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacySettings {
    /// Block ads and trackers.
    pub block_ads_and_trackers: bool,
    /// Fetch updated filter lists from their publishers in the background, at most once a
    /// day (blocklists).
    pub update_filter_lists: bool,
    /// Load pages over HTTPS only.
    pub https_only: bool,
    /// Block pop-up windows.
    pub block_popups: bool,
    /// Send the Global Privacy Control signal (read when the engine starts).
    pub global_privacy_control: bool,
    /// Block the cookies of third-party requests: a site embedded in the page you are on neither
    /// receives nor sets cookies. A file written before this setting existed has no value for it
    /// and gets the default, on. A change reaches the engine at once.
    pub block_third_party_cookies: bool,
    /// Remove tracking parameters (`utm_*`, `fbclid` and the like) from the addresses of links.
    /// A file written before this setting existed gets the default, on.
    pub strip_tracking_params: bool,
    /// Unwrap bounce-tracking redirects: a link that only passes through a tracker's address
    /// goes straight to the destination. A file written before this setting existed gets the
    /// default, on.
    pub debounce_redirects: bool,
    /// Unwrap AMP viewer and cache addresses to the publisher's own page. A file written before
    /// this setting existed gets the default, on.
    pub de_amp: bool,
    /// What is cleared when the browser quits.
    pub clear_on_exit: ClearOnExit,
    // site-data
    /// Origins kept when "Clear cookies and site data" runs at quit (and when the next start
    /// finds that the last quit did not finish). An origin covers its host, its subdomains and
    /// the parent domain of its host; applied by `talaria_core::SiteDataRules`.
    #[serde(deserialize_with = "bounded::keep_on_exit")]
    pub site_data_keep_on_exit: Vec<String>,
    /// Origins whose data is forgotten when their last tab closes.
    #[serde(deserialize_with = "bounded::forget_on_close")]
    pub site_data_forget_on_close: Vec<String>,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            block_ads_and_trackers: true,
            update_filter_lists: true,
            https_only: false,
            block_popups: true,
            global_privacy_control: true,
            block_third_party_cookies: true,
            strip_tracking_params: true,
            debounce_redirects: true,
            de_amp: true,
            clear_on_exit: ClearOnExit::default(),
            site_data_keep_on_exit: Vec::new(),
            site_data_forget_on_close: Vec::new(),
        }
    }
}

/// Data cleared when the browser quits. Nothing by default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClearOnExit {
    /// Browsing history.
    pub history: bool,
    /// Cookies and site data.
    pub cookies: bool,
    /// The cache.
    pub cache: bool,
}

/// Password-manager settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PasswordSettings {
    /// Offer to save passwords.
    pub offer_to_save: bool,
    /// Origins (`scheme://host[:port]`) for which saving was declined for good. Its
    /// `Deserialize` keeps at most [`MAX_NEVER_SAVE_ORIGINS`] and skips the rest unread, for
    /// any caller.
    #[serde(deserialize_with = "bounded::never_save_origins")]
    pub never_save_origins: Vec<String>,
}

impl Default for PasswordSettings {
    fn default() -> Self {
        Self {
            offer_to_save: true,
            never_save_origins: Vec::new(),
        }
    }
}

/// Features for people working on pages or on the browser itself, from the Develop menu.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeveloperSettings {
    /// Run Servo's remote-debugging devtools server, which Firefox's developer tools can
    /// connect to. It listens on the loopback address only and every client is asked
    /// before it connects. Read when the engine starts, so a change applies at the next start.
    pub remote_debugging: bool,
}

/// Web-platform settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebSettings {
    /// Turn on web features the engine marks as experimental.
    pub experimental_web_features: bool,
    /// Draw `<canvas>` on the GPU.
    pub gpu_canvas: bool,
    /// What happens when a link, a typed address or a page leads to a PDF file.
    pub pdf: PdfAction,
    /// Whether a two-finger swipe on the trackpad goes back and forward (gestures lane).
    pub swipe_navigation: bool,
    /// The camera a page's capture request uses; empty means the system default.
    pub media_device_camera: String,
    /// The microphone a page's capture request uses; empty means the system default.
    pub media_device_microphone: String,
}

impl Default for WebSettings {
    fn default() -> Self {
        Self {
            experimental_web_features: true,
            gpu_canvas: true,
            pdf: PdfAction::default(),
            swipe_navigation: true,
            media_device_camera: String::new(),
            media_device_microphone: String::new(),
        }
    }
}

/// What happens when a link, a typed address or a page leads to a PDF file.
///
/// Stored as `open_in_mercury`, `open_in_system_viewer` or `download`. A value the file holds
/// that this version does not know (a setting a newer version wrote, or a hand-edited one) reads
/// as the default and nothing else in the file is affected: `Theme` and the other choices would
/// make the whole file unreadable, so this one decodes by hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfAction {
    /// Show it in Mercury Browser's own PDF viewer, in the tab.
    #[default]
    OpenInMercury,
    /// Save it in the Downloads folder and open it with the system's PDF app, when the user
    /// asked for it; otherwise it is saved only.
    OpenInSystemViewer,
    /// Save it in the Downloads folder, as any other file.
    Download,
}

impl<'de> Deserialize<'de> for PdfAction {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{self, IgnoredAny, MapAccess, SeqAccess, Visitor};

        /// Reads whatever value is there; only the three known strings choose, the rest is the
        /// default (and is consumed, so the document goes on to decode).
        struct Choice;

        impl<'de> Visitor<'de> for Choice {
            type Value = PdfAction;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a PDF action")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<PdfAction, E> {
                Ok(match text {
                    "open_in_mercury" => PdfAction::OpenInMercury,
                    "open_in_system_viewer" => PdfAction::OpenInSystemViewer,
                    "download" => PdfAction::Download,
                    other => {
                        log::info!(
                            "settings: web.pdf {} is not known to this version; using the default",
                            quoted(other)
                        );
                        PdfAction::default()
                    }
                })
            }

            fn visit_bool<E: de::Error>(self, _: bool) -> Result<PdfAction, E> {
                Ok(PdfAction::default())
            }

            fn visit_i64<E: de::Error>(self, _: i64) -> Result<PdfAction, E> {
                Ok(PdfAction::default())
            }

            fn visit_u64<E: de::Error>(self, _: u64) -> Result<PdfAction, E> {
                Ok(PdfAction::default())
            }

            fn visit_f64<E: de::Error>(self, _: f64) -> Result<PdfAction, E> {
                Ok(PdfAction::default())
            }

            fn visit_unit<E: de::Error>(self) -> Result<PdfAction, E> {
                Ok(PdfAction::default())
            }

            fn visit_none<E: de::Error>(self) -> Result<PdfAction, E> {
                Ok(PdfAction::default())
            }

            fn visit_some<D2: serde::Deserializer<'de>>(
                self,
                deserializer: D2,
            ) -> Result<PdfAction, D2::Error> {
                deserializer.deserialize_any(self)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<PdfAction, A::Error> {
                while sequence.next_element::<IgnoredAny>()?.is_some() {}
                Ok(PdfAction::default())
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<PdfAction, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(PdfAction::default())
            }
        }

        deserializer.deserialize_any(Choice)
    }
}

/// One value that [`Settings::validated`] changed, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repair {
    /// The dotted path of the field, for example `appearance.default_zoom_percent`.
    pub field: &'static str,
    /// What was wrong and what was done about it.
    pub reason: String,
}

/// The longest piece of text from a file that a repair message quotes, in bytes.
pub const MAX_QUOTED_BYTES: usize = 40;

/// `text` quoted for a message, cut to [`MAX_QUOTED_BYTES`].
pub(crate) fn quoted(text: &str) -> String {
    if text.len() <= MAX_QUOTED_BYTES {
        format!("{text:?}")
    } else {
        format!("{:?}…", truncated(text, MAX_QUOTED_BYTES))
    }
}

impl Settings {
    /// Repairs out-of-range or inconsistent values and reports each repair.
    ///
    /// In field order: a home page that [`homepage_url`] refuses is cleared, and one it accepts
    /// is stored in the form it returns; unusable custom search engines are dropped (see
    /// [`SearchSettings::engines`]) and a default engine that does not exist becomes
    /// [`DEFAULT_ENGINE_ID`]; a download directory that is not absolute, not UTF-8 or longer
    /// than [`MAX_PATH_BYTES`] becomes `None`; a zoom outside
    /// [`MIN_ZOOM_PERCENT`]..=[`MAX_ZOOM_PERCENT`] becomes 100; a layout that is not one of
    /// [`LAYOUT_IDS`](crate::LAYOUT_IDS) becomes [`DEFAULT_LAYOUT`]; a light or dark palette id
    /// that is not well formed (1 to [`MAX_PALETTE_ID_BYTES`](crate::MAX_PALETTE_ID_BYTES)
    /// bytes of `a-z`, `0-9` and `-`, not starting with `-`) becomes [`DEFAULT_PALETTE`], while
    /// whether a well formed id names a real palette is not checked here; a tab-group preview
    /// cap (`snapshot_cap_mb`) or key hold (`hold_ms`) outside its range becomes its default;
    /// the default key sequence is cut to its ASCII letters in capitals, the first of each (the
    /// default sequence if none is left; an empty one stays empty); "never save" entries are put
    /// through [`canonical_origin`], those it refuses and duplicates are dropped, and the list
    /// is cut at [`MAX_NEVER_SAVE_ORIGINS`]. Camera and microphone names are trimmed of
    /// surrounding space and control characters and cut to [`MAX_DEVICE_NAME_BYTES`].
    /// A language that [`is_plausible_language_tag`]
    /// refuses becomes `None`; start-up pages that are empty or [`homepage_url`] refuses, and
    /// duplicates, are dropped and the list is cut at [`MAX_STARTUP_PAGES`]; the new tab page's
    /// custom URL goes
    /// through [`homepage_url`], its background colour is `#rrggbb` in lower case or empty, and
    /// its picture path must be absolute, UTF-8 and within [`MAX_PATH_BYTES`]. Each list gives
    /// at most one repair, with counts, and so does each appearance field. Validating the result
    /// again repairs nothing.
    pub fn validated(self) -> (Self, Vec<Repair>) {
        self.validated_with(&Unread::default())
    }

    /// [`validated`](Self::validated), also counting the list items a bounded decode skipped.
    pub(crate) fn validated_with(mut self, unread: &Unread) -> (Self, Vec<Repair>) {
        let mut repairs = Vec::new();

        match homepage_url(&self.homepage) {
            None => {
                repairs.push(Repair {
                    field: "homepage",
                    reason: format!(
                        "not an http, https, file or about URL without credentials, of at most \
                         {MAX_URL_BYTES} bytes; cleared"
                    ),
                });
                self.homepage.clear();
            }
            Some(canonical) if canonical != self.homepage => {
                repairs.push(Repair {
                    field: "homepage",
                    reason: "written in its canonical form".to_owned(),
                });
                self.homepage = canonical;
            }
            Some(_) => {}
        }

        // new-tab-start: the start-up pages, then the new tab page's own settings.
        let (pages, pages_repair) = canonical_startup_pages(
            std::mem::take(&mut self.startup_pages),
            unread.get(bounded::STARTUP_PAGES),
        );
        self.startup_pages = pages;
        repairs.extend(pages_repair);

        match homepage_url(&self.new_tab.custom_url) {
            None => {
                repairs.push(Repair {
                    field: "new_tab.custom_url",
                    reason: format!(
                        "not an http, https, file or about URL without credentials, of at most \
                         {MAX_URL_BYTES} bytes; cleared"
                    ),
                });
                self.new_tab.custom_url.clear();
            }
            Some(canonical) if canonical != self.new_tab.custom_url => {
                repairs.push(Repair {
                    field: "new_tab.custom_url",
                    reason: "written in its canonical form".to_owned(),
                });
                self.new_tab.custom_url = canonical;
            }
            Some(_) => {}
        }

        match background_colour(&self.new_tab.background_colour) {
            None => {
                repairs.push(Repair {
                    field: "new_tab.background_colour",
                    reason: "not a #rrggbb colour; using the theme's".to_owned(),
                });
                self.new_tab.background_colour.clear();
            }
            Some(canonical) if canonical != self.new_tab.background_colour => {
                repairs.push(Repair {
                    field: "new_tab.background_colour",
                    reason: "written in lower case".to_owned(),
                });
                self.new_tab.background_colour = canonical;
            }
            Some(_) => {}
        }

        if let Some(image) = &self.new_tab.background_image {
            let problem = match image.to_str() {
                None => Some("is not valid UTF-8"),
                Some(text) if text.len() > MAX_PATH_BYTES => Some("is too long"),
                Some(_) if !image.is_absolute() => Some("is not absolute"),
                Some(_) => None,
            };
            if let Some(problem) = problem {
                repairs.push(Repair {
                    field: "new_tab.background_image",
                    reason: format!("the picture path {problem}; using none"),
                });
                self.new_tab.background_image = None;
            }
        }

        let (usable, dropped) = crate::search::usable_custom_engines(
            &self.search.custom_engines,
            unread.get(bounded::CUSTOM_ENGINES),
        );
        repairs.extend(dropped);
        self.search.custom_engines = usable;
        if !self
            .search
            .engines()
            .iter()
            .any(|engine| engine.id == self.search.default_engine)
        {
            repairs.push(Repair {
                field: "search.default_engine",
                reason: format!(
                    "no engine has the id {}; using {DEFAULT_ENGINE_ID:?}",
                    quoted(&self.search.default_engine)
                ),
            });
            self.search.default_engine = DEFAULT_ENGINE_ID.to_owned();
        }

        if let Some(directory) = &self.downloads.directory {
            let problem = match directory.to_str() {
                None => Some("is not valid UTF-8"),
                Some(text) if text.len() > MAX_PATH_BYTES => Some("is too long"),
                Some(_) if !directory.is_absolute() => Some("is not absolute"),
                Some(_) => None,
            };
            if let Some(problem) = problem {
                repairs.push(Repair {
                    field: "downloads.directory",
                    reason: format!("the directory {problem}; using the Downloads folder"),
                });
                self.downloads.directory = None;
            }
        }

        let (file_actions, actions_repair) = canonical_file_actions(
            std::mem::take(&mut self.downloads.file_actions),
            unread.get(bounded::FILE_ACTIONS),
        );
        self.downloads.file_actions = file_actions;
        repairs.extend(actions_repair);

        let zoom = self.appearance.default_zoom_percent;
        if !(MIN_ZOOM_PERCENT..=MAX_ZOOM_PERCENT).contains(&zoom) {
            repairs.push(Repair {
                field: "appearance.default_zoom_percent",
                reason: format!(
                    "{zoom} is outside {MIN_ZOOM_PERCENT}-{MAX_ZOOM_PERCENT}; using 100"
                ),
            });
            self.appearance.default_zoom_percent = 100;
        }
        self.appearance.validate(&mut repairs);

        let (origins, origin_repair) = canonical_origins(
            std::mem::take(&mut self.passwords.never_save_origins),
            unread.get(bounded::NEVER_SAVE_ORIGINS),
        );
        self.passwords.never_save_origins = origins;
        repairs.extend(origin_repair);

        // A device is named by the platform's own name or id: plain text, kept short.
        for (field, name) in [
            ("web.media_device_camera", &mut self.web.media_device_camera),
            (
                "web.media_device_microphone",
                &mut self.web.media_device_microphone,
            ),
        ] {
            let cleaned = clean_device_name(name);
            if cleaned != *name {
                repairs.push(Repair {
                    field,
                    reason: format!(
                        "trimmed to plain text of at most {MAX_DEVICE_NAME_BYTES} bytes"
                    ),
                });
                *name = cleaned;
            }
        }

        // site-data: the same rule for the two per-site lists
        let (kept, keep_repair) = canonical_origins_for(
            std::mem::take(&mut self.privacy.site_data_keep_on_exit),
            unread.get(bounded::KEEP_ON_EXIT),
            MAX_SITE_DATA_RULES,
            bounded::KEEP_ON_EXIT,
        );
        self.privacy.site_data_keep_on_exit = kept;
        repairs.extend(keep_repair);
        let (forgotten, forget_repair) = canonical_origins_for(
            std::mem::take(&mut self.privacy.site_data_forget_on_close),
            unread.get(bounded::FORGET_ON_CLOSE),
            MAX_SITE_DATA_RULES,
            bounded::FORGET_ON_CLOSE,
        );
        self.privacy.site_data_forget_on_close = forgotten;
        repairs.extend(forget_repair);

        if let Some(language) = &self.language
            && !is_plausible_language_tag(language)
        {
            repairs.push(Repair {
                field: "language",
                reason: format!(
                    "{} is not a BCP 47 language tag; following the system",
                    quoted(language)
                ),
            });
            self.language = None;
        }

        // tab-organise-1: saved group presets are capped, name-bounded and unique by name.
        let saved = std::mem::take(&mut self.tabs.saved_group_presets);
        let saved_count = saved.len();
        let mut kept: Vec<SavedGroupPreset> = Vec::new();
        for mut preset in saved {
            // A group name may be 64 bytes: cut a longer one at a character boundary (as group
            // names are) instead of dropping a valid preset.
            preset.name = truncated(preset.name.trim(), MAX_GROUP_PRESET_NAME_BYTES)
                .trim_end()
                .to_owned();
            preset.colour = saved_group_colour(&preset.colour);
            preset.key = preset.key.as_deref().and_then(saved_group_key);
            if preset.name.is_empty()
                || kept.iter().any(|other| other.name == preset.name)
                || kept.len() == MAX_SAVED_GROUP_PRESETS
            {
                continue;
            }
            kept.push(preset);
        }
        if kept.len() != saved_count {
            repairs.push(Repair {
                field: "tabs.saved_group_presets",
                reason: format!(
                    "at most {MAX_SAVED_GROUP_PRESETS} groups with a unique non-empty name of \
                     at most {MAX_GROUP_PRESET_NAME_BYTES} bytes; the rest dropped"
                ),
            });
        }
        self.tabs.saved_group_presets = kept;

        (self, repairs)
    }
}

/// A device name without control characters or surrounding space, at most
/// [`MAX_DEVICE_NAME_BYTES`] bytes (cut at a character boundary).
fn clean_device_name(name: &str) -> String {
    let cleaned = name
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>();
    let cleaned = cleaned.trim();
    if cleaned.len() <= MAX_DEVICE_NAME_BYTES {
        return cleaned.to_owned();
    }
    let mut cut = MAX_DEVICE_NAME_BYTES;
    while !cleaned.is_char_boundary(cut) {
        cut -= 1;
    }
    cleaned[..cut].to_owned()
}

/// The form in which `input` is stored as the home page, or `None` if it is not acceptable.
///
/// Acceptable: empty (no home page), or an `http`, `https`, `file` or `about` URL without a user
/// name or password, at most [`MAX_URL_BYTES`] long before and after parsing. The form returned
/// is the parsed URL's text (so tabs and newlines the parser ignores are gone), which is what
/// the browser would open.
pub fn homepage_url(input: &str) -> Option<String> {
    if input.is_empty() {
        return Some(String::new());
    }
    if input.len() > MAX_URL_BYTES {
        return None;
    }
    let parsed = url::Url::parse(input).ok()?;
    let acceptable = matches!(parsed.scheme(), "http" | "https" | "file" | "about")
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.as_str().len() <= MAX_URL_BYTES;
    acceptable.then(|| parsed.into())
}

/// The parsed text of `url` if a session may hold it for a tab: an `http`, `https`, `file` or
/// `about` URL of at most [`MAX_URL_BYTES`] before and after parsing, with any user name and
/// password removed. Only the user-info part is removed: tokens in the query string or the
/// fragment are kept.
pub(crate) fn session_url(url: &str) -> Option<String> {
    if url.len() > MAX_URL_BYTES {
        return None;
    }
    let mut parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https" | "file" | "about") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        // Only URLs with a host carry credentials, and those accept these calls.
        parsed.set_username("").ok()?;
        parsed.set_password(None).ok()?;
    }
    (parsed.as_str().len() <= MAX_URL_BYTES).then(|| parsed.into())
}

/// At most `max` bytes of `text`, cut at a character boundary.
pub(crate) fn truncated(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Whether `tag` is shaped like a BCP 47 language tag: a primary language subtag of 2 to 8
/// letters, then subtags of 1 to 8 letters or digits, separated by `-`, at most
/// [`MAX_LANGUAGE_TAG_BYTES`] in all. It does not check the subtags against the registry.
pub fn is_plausible_language_tag(tag: &str) -> bool {
    if tag.len() > MAX_LANGUAGE_TAG_BYTES {
        return false;
    }
    let mut subtags = tag.split('-');
    let primary_ok = subtags.next().is_some_and(|primary| {
        (2..=8).contains(&primary.len()) && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
    });
    primary_ok
        && subtags.all(|subtag| {
            (1..=8).contains(&subtag.len())
                && subtag.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

/// The "never save" list with every entry an http(s) origin in canonical form
/// (`https://example.org`, `http://localhost:8080`), duplicates removed and the length capped,
/// and at most one repair describing what changed.
fn canonical_origins(entries: Vec<String>, unread: u64) -> (Vec<String>, Option<Repair>) {
    canonical_origins_for(
        entries,
        unread,
        MAX_NEVER_SAVE_ORIGINS,
        bounded::NEVER_SAVE_ORIGINS,
    )
}

/// [`canonical_origins`] for any list of origins with its own cap and repair field name
/// (site-data: "keep at exit" and "forget on close").
fn canonical_origins_for(
    entries: Vec<String>,
    unread: u64,
    cap: usize,
    field: &'static str,
) -> (Vec<String>, Option<Repair>) {
    let mut origins: Vec<String> = Vec::new();
    let mut refused = 0_u64;
    let mut first_refused = None;
    let mut duplicates = 0_u64;
    let mut rewritten = 0_u64;
    let mut over_limit = unread;

    for entry in entries {
        let Some(origin) = canonical_origin(&entry) else {
            refused += 1;
            first_refused.get_or_insert_with(|| quoted(&entry));
            continue;
        };
        if origins.contains(&origin) {
            duplicates += 1;
            continue;
        }
        if origins.len() == cap {
            over_limit += 1;
            continue;
        }
        if origin != entry {
            rewritten += 1;
        }
        origins.push(origin);
    }

    let mut parts = Vec::new();
    if refused > 0 {
        parts.push(format!(
            "dropped {refused} not of the form scheme://host[:port] (the first: {})",
            first_refused.unwrap_or_default()
        ));
    }
    if duplicates > 0 {
        parts.push(format!("dropped {duplicates} listed twice"));
    }
    if rewritten > 0 {
        parts.push(format!("wrote {rewritten} in canonical form"));
    }
    if over_limit > 0 {
        parts.push(format!("dropped {over_limit} beyond the first {cap}"));
    }
    let repair = (!parts.is_empty()).then(|| Repair {
        field,
        reason: parts.join("; "),
    });
    (origins, repair)
}

/// The start-up page list with every entry in the form [`homepage_url`] returns, empty entries
/// dropped (they would open a blank tab and suppress the home page), duplicates removed and the
/// length capped at [`MAX_STARTUP_PAGES`], and at most one repair describing what changed.
fn canonical_startup_pages(pages: Vec<String>, unread: u64) -> (Vec<String>, Option<Repair>) {
    let mut kept: Vec<String> = Vec::new();
    let mut refused = 0_u64;
    let mut first_refused = None;
    let mut duplicates = 0_u64;
    let mut rewritten = 0_u64;
    let mut over_limit = unread;

    for page in pages {
        // An empty entry is not a page: keeping it would open a blank tab and, because the
        // list is not empty, keep the home page from opening at all.
        let Some(canonical) = homepage_url(&page).filter(|canonical| !canonical.is_empty()) else {
            refused += 1;
            first_refused.get_or_insert_with(|| quoted(&page));
            continue;
        };
        if kept.contains(&canonical) {
            duplicates += 1;
            continue;
        }
        if kept.len() == MAX_STARTUP_PAGES {
            over_limit += 1;
            continue;
        }
        if canonical != page {
            rewritten += 1;
        }
        kept.push(canonical);
    }

    let mut parts = Vec::new();
    if refused > 0 {
        parts.push(format!(
            "dropped {refused} empty or not an http, https, file or about URL (the first: {})",
            first_refused.unwrap_or_default()
        ));
    }
    if duplicates > 0 {
        parts.push(format!("dropped {duplicates} listed twice"));
    }
    if rewritten > 0 {
        parts.push(format!("wrote {rewritten} in canonical form"));
    }
    if over_limit > 0 {
        parts.push(format!(
            "dropped {over_limit} beyond the first {MAX_STARTUP_PAGES}"
        ));
    }
    let repair = (!parts.is_empty()).then(|| Repair {
        field: "startup_pages",
        reason: parts.join("; "),
    });
    (kept, repair)
}

/// The stored form of a start-page background colour: empty (the theme's), or `#rrggbb` in
/// lower case. `None` for anything else.
pub fn background_colour(input: &str) -> Option<String> {
    if input.is_empty() {
        return Some(String::new());
    }
    let bytes = input.as_bytes();
    (bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit))
        .then(|| input.to_ascii_lowercase())
}

/// The canonical form of an entry in the "never save passwords" list, or `None` if it is not
/// an `http` or `https` origin: scheme, host and optional port only (a lone `/` path is
/// accepted), no user name, password, path, query or fragment, at most [`MAX_ORIGIN_BYTES`].
/// The form returned is the ASCII serialisation of the origin (`https://Bank.Example:443/` →
/// `https://bank.example`).
pub fn canonical_origin(entry: &str) -> Option<String> {
    if entry.len() > MAX_ORIGIN_BYTES {
        return None;
    }
    let url = url::Url::parse(entry).ok()?;
    let plain = matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.host().is_some();
    plain.then(|| url.origin().ascii_serialization())
}

// tab-organise-1

/// The most saved tab groups a window keeps.
pub const MAX_SAVED_GROUP_PRESETS: usize = 16;

/// The longest saved group name, in bytes: the group book's own limit, so every valid group
/// name can be saved.
pub const MAX_GROUP_PRESET_NAME_BYTES: usize = 64;

/// The longest saved group colour: a 16-letter preset name (a `#rrggbb` is 7).
const MAX_GROUP_PRESET_COLOUR_BYTES: usize = 16;

/// A saved group colour, bounded and in stored form: a lower-case ASCII name of 1 to 16
/// letters, or `#` and six hex digits (lowered). Empty for anything else: the group book then
/// gives the default colour.
fn saved_group_colour(raw: &str) -> String {
    if raw.len() > MAX_GROUP_PRESET_COLOUR_BYTES {
        return String::new();
    }
    let lowered = raw.to_ascii_lowercase();
    let is_name = !lowered.is_empty() && lowered.bytes().all(|byte| byte.is_ascii_lowercase());
    let is_hex = lowered.len() == 7
        && lowered
            .strip_prefix('#')
            .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()));
    if is_name || is_hex {
        lowered
    } else {
        String::new()
    }
}

/// A saved group key, bounded: one letter `A`..`Z` (either case) or `KeyA`..`KeyZ`, stored as
/// the capital letter. `None` for anything else.
fn saved_group_key(raw: &str) -> Option<String> {
    let letter = match raw.as_bytes() {
        [letter] => *letter,
        [b'K', b'e', b'y', letter] => *letter,
        _ => return None,
    };
    letter
        .is_ascii_alphabetic()
        .then(|| char::from(letter.to_ascii_uppercase()).to_string())
}

/// Tab strip behaviour (R13 W2-4 MA44, MA48): where a new tab goes, whether it is selected at
/// once, whether closing the active tab returns to its opener, and when idle tabs close.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabSettings {
    /// Where a new tab is inserted.
    pub new_tab_position: NewTabPosition,
    /// Whether a tab opened in the background is selected at once.
    pub switch_to_new_tab: bool,
    /// Whether closing the active tab returns to the tab that opened it.
    pub return_to_opener: bool,
    /// How old a tab must be before it closes itself; `None` never.
    pub auto_close_after: Option<AutoCloseAfter>,
    /// Saved tab groups, oldest first; at most [`MAX_SAVED_GROUP_PRESETS`].
    pub saved_group_presets: Vec<SavedGroupPreset>,
}

impl Default for TabSettings {
    fn default() -> Self {
        Self {
            new_tab_position: NewTabPosition::End,
            switch_to_new_tab: false,
            return_to_opener: false,
            auto_close_after: None,
            saved_group_presets: Vec::new(),
        }
    }
}

/// Where a new tab goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewTabPosition {
    /// Right after the pinned tabs.
    Start,
    /// Right after the tab that opened it.
    AfterOpener,
    /// At the end of the strip.
    #[default]
    End,
}

/// How long an idle tab lives before it closes itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoCloseAfter {
    /// One day.
    Day,
    /// One week.
    Week,
    /// Thirty days.
    Month,
}

impl AutoCloseAfter {
    /// The age after which a tab closes.
    pub const fn duration(self) -> std::time::Duration {
        let days = match self {
            Self::Day => 1,
            Self::Week => 7,
            Self::Month => 30,
        };
        std::time::Duration::from_secs(days * 24 * 60 * 60)
    }
}

/// A tab group saved to be made again later (R13 MA25): its name, colour and key, as the group
/// book writes them (`"blue"`, `"A"`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedGroupPreset {
    /// The group's name, 1 to [`MAX_GROUP_PRESET_NAME_BYTES`] bytes.
    pub name: String,
    /// The stored colour: a preset's name (`"blue"`) or `"#rrggbb"`; empty for the default.
    pub colour: String,
    /// The group key (`"A"`), when it had one.
    pub key: Option<String>,
}
/// The canonical form of a downloads-table MIME type, or `None` if it is not `type/subtype`
/// or `type/*` (lower-case HTTP tokens, at most [`MAX_MIME_BYTES`]): parameters, spaces and
/// empty parts are refused.
pub fn canonical_mime(mime: &str) -> Option<String> {
    if mime.len() > MAX_MIME_BYTES {
        return None;
    }
    let essence = mime.trim().to_ascii_lowercase();
    let (kind, subtype) = essence.split_once('/')?;
    let token = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(
                        byte,
                        b'!' | b'#'
                            | b'$'
                            | b'&'
                            | b'\''
                            | b'*'
                            | b'+'
                            | b'-'
                            | b'.'
                            | b'^'
                            | b'_'
                            | b'`'
                            | b'|'
                            | b'~'
                    )
            })
    };
    (token(kind) && token(subtype)).then(|| format!("{kind}/{subtype}"))
}

/// The downloads table as stored: rows with a canonical MIME type, one per type, never a PDF
/// (the PDF setting owns those), at most [`MAX_FILE_ACTIONS`].
fn canonical_file_actions(
    entries: Vec<FileActionRule>,
    unread: u64,
) -> (Vec<FileActionRule>, Option<Repair>) {
    let mut rules: Vec<FileActionRule> = Vec::new();
    let mut refused = 0_u64;
    let mut first_refused = None;
    let mut pdf = 0_u64;
    let mut duplicates = 0_u64;
    let mut over_limit = unread;

    for entry in entries {
        let Some(mime) = canonical_mime(&entry.mime) else {
            refused += 1;
            first_refused.get_or_insert_with(|| quoted(&entry.mime));
            continue;
        };
        if mime == "application/pdf" {
            pdf += 1;
            continue;
        }
        if rules.iter().any(|rule| rule.mime == mime) {
            duplicates += 1;
            continue;
        }
        if rules.len() == MAX_FILE_ACTIONS {
            over_limit += 1;
            continue;
        }
        rules.push(FileActionRule {
            mime,
            action: entry.action,
        });
    }

    let mut parts = Vec::new();
    if refused > 0 {
        parts.push(format!(
            "dropped {refused} not of the form type/subtype (the first: {})",
            first_refused.unwrap_or_default()
        ));
    }
    if pdf > 0 {
        parts.push(format!(
            "dropped {pdf} PDF rows (the PDF files setting decides those)"
        ));
    }
    if duplicates > 0 {
        parts.push(format!("dropped {duplicates} listed twice"));
    }
    if over_limit > 0 {
        parts.push(format!(
            "dropped {over_limit} beyond the first {MAX_FILE_ACTIONS}"
        ));
    }
    let repair = (!parts.is_empty()).then(|| Repair {
        field: bounded::FILE_ACTIONS,
        reason: parts.join("; "),
    });
    (rules, repair)
}
