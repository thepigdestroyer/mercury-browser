// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Mercury Browser's settings and saved session.
//!
//! A library only: typed models with safe defaults, validation of whatever is on disk, private
//! files replaced atomically, search engines and their keywords, and the snapshot that restores
//! tabs after a restart or a crash. It never reads the clock, never generates random values and
//! starts no threads; methods that need the time take `now_ms` (milliseconds since the Unix
//! epoch) from the caller.
//!
//! # The contract for the application
//!
//! The guarantees of this crate hold only if the application wiring it in does the following.
//! Check the wiring code against this list.
//!
//! 1. **Take the profile's single-instance lock first, and keep it** for the life of the
//!    process, before creating a [`SettingsStore`] or a [`SessionStore`].
//! 2. **Sweep right after taking the lock**: call [`sweep_stale_temporaries`]. Never call it
//!    without holding the lock.
//! 3. **Call [`SessionStore::begin_run`] exactly once per start**, before any session save.
//! 4. **Call [`SettingsStore::load`] before any settings save.**
//! 5. **Offer [`StartupSessions::recovery`] whenever it is not empty**, whatever the start-up
//!    setting. Call [`SessionStore::resolve_recovery`] only after the user has restored or
//!    dismissed what it offers, and [`SessionStore::remove_recovery`] for one entry the user
//!    restored; after a restore, only once the restored tabs have been saved.
//! 6. **Restore a `last` that exited cleanly only when the start-up setting says so**
//!    ([`StartupBehavior::RestoreSession`]); otherwise keep it for "restore previous session".
//!    A `last` that did not exit cleanly is already in the recovery list.
//! 7. **Session saves may continue while recoveries are pending**: a save never touches the
//!    recovery list.
//! 8. **Save through the throttle**: call [`SaveThrottle::mark_dirty`] on every change; when
//!    [`SaveThrottle::should_save`] gives a token, write with `exited_cleanly: false` (off the
//!    UI thread if you like), and hand the token to [`SaveThrottle::saved`] only if the write
//!    succeeded.
//! 9. **On quit**, wait for any save in flight, then write once more with
//!    `exited_cleanly: true` — even when nothing is dirty, because `begin_run` marked the file
//!    as running — and then call [`SaveThrottle::flushed`]. A worker's save landing after that
//!    final save would mark the run as crashed.
//! 10. **New-tab and internal pages are `about:` URLs** (for example `about:newtab`), or they
//!     are dropped on restore.
//! 11. **On a [`Loaded::Ok`] with repairs, save that file once. On [`Loaded::Newer`], or a
//!     [`SettingsError::NewerVersion`] from a save, never save that file again in this run**,
//!     and tell the user once.
//! 12. **Validate user input** with [`homepage_url`], [`is_plausible_language_tag`],
//!     [`canonical_origin`] and [`SearchEngine::validate`] before saving it.
//! 13. **Check the download directory again at each use**: [`DownloadSettings::directory`] is
//!     checked only for its form.

#![deny(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod appearance;
mod atomic;
mod bounded;
mod crash;
mod error;
mod navigation; // nav-basics
mod read;
mod search;
mod session;
mod settings;
// The settings window's own search (not the search engines above).
pub mod settings_index;
// sh-pages
mod site_images;
mod store;

pub use appearance::{
    DEFAULT_KEY_HOLD_MS, DEFAULT_KEY_SEQUENCE, DEFAULT_LAYOUT, DEFAULT_PALETTE,
    DEFAULT_SNAPSHOT_CAP_MB, DialCorner, DockStart, GroupKeySettings, KeyCapture, LAYOUT_CLASSIC,
    LAYOUT_IDS, LAYOUT_MERCURY, MAX_KEY_HOLD_MS, MAX_KEY_SEQUENCE_LEN, MAX_PALETTE_ID_BYTES,
    MAX_SNAPSHOT_CAP_MB, MIN_KEY_HOLD_MS, MIN_SNAPSHOT_CAP_MB, TabGroupSettings,
};
pub use atomic::write_private_atomic;
pub use crash::{
    CRASH_REPORTS_DIR, CrashKind, CrashReport, CrashReports, MAX_CRASH_REPORT_BYTES,
    MAX_CRASH_REPORTS, RawReport,
};
pub use error::SettingsError;
pub use navigation::NavigationSettings; // nav-basics
pub use search::{
    DEFAULT_ENGINE_ID, MAX_CUSTOM_ENGINES, MAX_ENGINE_ID_BYTES, MAX_ENGINE_NAME_BYTES,
    MAX_KEYWORD_BYTES, MAX_TEMPLATE_BYTES, SEARCH_TERMS_PLACEHOLDER, SearchEngine, builtin_engines,
};
pub use session::{
    ClosedTab, GroupSnapshot, MAX_CLOSED_TABS, MAX_GROUP_NAME_BYTES, MAX_GROUPS_PER_WINDOW,
    MAX_RECOVERY_SESSIONS, MAX_RESTORED_TABS, MAX_TITLE_BYTES, MAX_WINDOW_COORDINATE,
    MAX_WINDOW_SIDE, MIN_WINDOW_SIDE, SaveThrottle, SaveToken, SessionSnapshot, TabSnapshot,
    WindowBounds, WindowSnapshot,
};
pub use settings::{
    AppearanceSettings, ClearOnExit, DeveloperSettings, DownloadSettings, FileAction,
    FileActionRule, KeepFinished, MAX_DEVICE_NAME_BYTES, MAX_FILE_ACTIONS, MAX_LANGUAGE_TAG_BYTES,
    MAX_MIME_BYTES, MAX_NEVER_SAVE_ORIGINS, MAX_ORIGIN_BYTES, MAX_PATH_BYTES, MAX_QUOTED_BYTES,
    MAX_SITE_DATA_RULES, MAX_STARTUP_PAGES, MAX_URL_BYTES, MAX_ZOOM_PERCENT, MIN_ZOOM_PERCENT,
    NewTabSettings, PasswordSettings, PdfAction, PrivacySettings, Repair, SearchSettings, Settings,
    StartupBehavior, Theme, WebSettings, background_colour, canonical_mime, canonical_origin,
    homepage_url, is_plausible_language_tag,
};
// tab-organise-1
pub use settings::{
    AutoCloseAfter, MAX_GROUP_PRESET_NAME_BYTES, MAX_SAVED_GROUP_PRESETS, NewTabPosition,
    SavedGroupPreset, TabSettings,
};
// sh-pages
pub use site_images::{
    MAX_SITE_IMAGE_HOSTS, MAX_SITE_IMAGES_FILE_BYTES, SITE_IMAGES_FORMAT_VERSION, SiteImagesFile,
    SiteImagesStore,
};
pub use store::{
    Loaded, MAX_SESSION_FILE_BYTES, MAX_SETTINGS_FILE_BYTES, PreviousSession,
    SESSION_FORMAT_VERSION, SETTINGS_FORMAT_VERSION, SessionStore, SettingsStore, StartupSessions,
    sweep_stale_temporaries,
};
