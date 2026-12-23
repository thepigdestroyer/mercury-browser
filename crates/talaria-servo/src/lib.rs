// SPDX-License-Identifier: MPL-2.0
// a11y-1: the page's accessibility tree on its way out of the engine.
mod accessibility;
mod adblocker;
mod clipboard;
// console: the page's console lines, shortened before they cross to the browser.
mod console;
// the content sandbox (R14 EC1): the engine hook's adapter and the launch setting.
mod content_process;
// devtools: remote debugging and its connection prompt (the Develop menu).
mod devtools;
mod content_sandbox;
mod document_starts;
mod download_offers;
mod downloads;
mod embedder_controls;
// engine prefs: the preferences Mercury sets for the engine, in one file.
mod engine_prefs;
mod error;
mod error_pages;
mod exit_clearing;
// ext lane (ext-engine-a): the engine's extension/user-script glue.
mod ext_user_content;
// media-capture
#[cfg(target_os = "macos")]
mod fake_media_devices;
mod find_in_page;
mod frame_ready;
// print: the full-page capture driver (`full_page.rs`).
mod full_page;
mod geolocation;
mod history_events;
mod http_disk_cache;
mod load_metrics;
// nav-basics: stop and hard reload, until the engine's own versions land.
mod media_session;
mod nav_interim;
// engine messages: routes the engine's Mercury message variants to the lanes that own them.
mod mercury_messages;
// net: the engine's network policy from the privacy settings, and the net lane's engine messages.
mod net_messages;
mod net_policy;
mod opengl_context;
// openurl
mod openurl;
mod page_defaults;
mod page_feedback;
// macos-1: the selection read for Look Up
mod page_messages;
mod page_requests;
mod page_tabs;
mod panics;
// protections-ui: the protections model in the engine's hands (per-site table, counters, tally, LNA, geometry).
mod print_requests;
mod protection;
mod runtime;
mod screen;
pub mod selection;
mod session_data;
mod site_data;
// text lane (txt-1): the engine's text input state as a browser event.
mod text_messages;
// txt-2: the engine's form messages (focus, password submit, date picker, validation) as core types.
mod forms_messages;
mod wake_lock;
mod web_view;
mod wheel_ledger; // gestures
// site security
mod certificate_exceptions;
mod reader_protocol;
mod resources;
mod site_information;
mod site_security;
// sh-pages
mod site_images;
mod view_source;
// url-clean: the top-level navigation's cleaned address (`url_clean.rs`).
mod url_clean;

pub use resources::record_error_page_secret;
pub use site_information::SiteDataSummary;

pub use accessibility::AccessibilitySink; // a11y-1
pub use adblocker::FilterEngineSlot;
pub use clipboard::{ActivationUse, UserActivationCheck};
pub use console::{MAX_MESSAGE_BYTES, truncate_message};
// site security: the certificate exceptions the network state holds, and the TLS facts of a page.
pub use certificate_exceptions::CertificateException;
pub use content_process::{
    ContentProcessArgumentError, record_browser_process_id, run_content_process_if_requested,
};
pub use devtools::{DEVTOOLS_LOOPBACK_ADDRESS, DevtoolsHandle, FAILED_LINE, server_line};
pub use content_sandbox::{
    CONTENT_SANDBOX_DEFAULT_ON, SandboxSetting, sandbox_enabled, sandbox_for_run,
};
pub use error::ServoWebViewError;
pub use error_pages::error_page_titles;
pub use exit_clearing::{EngineSwitches, ExitClearing};
// ext lane (ext-engine-a)
pub use ext_user_content::{
    ExtensionEngine, Injection, InjectionRegistration, MAX_REGISTRATIONS, MAX_SOURCE_BYTES,
    RegistrationError, RegistrationId, engine_options, user_script, user_style_sheet,
};
// media-capture
#[cfg(target_os = "macos")]
pub use fake_media_devices::{
    FAKE_MEDIA_DEVICES_VARIABLE, executable_lib_dir, fake_media_devices_problem,
};
pub use full_page::{CaptureStatus, FullPageCapture, STEP_TIMEOUT}; // print
pub use geolocation::{
    FakeLocation, FixedPosition, GeolocationDiagnostic, GeolocationSetup, LocationError,
};
pub use http_disk_cache::remove_http_disk_cache;
pub use mercury_proxy::{ProxyPreferences, ProxyServer, SystemProxySettings};
// net
pub use net_policy::{NetPolicyControl, NetPolicySetup};
// The TLS facts of a page and their summary for the padlock details (EC26).
pub use mercury_net_policy::{TlsFacts, TlsSummary, summarize_tls};
pub use opengl_context::ViewportSize;
pub use page_requests::page_request_clock;
pub use page_tabs::{
    AdoptedWebView, DocumentRequestListener, DocumentStartedListener, NewTabAllocator,
};
pub use panics::{hard_fail_in_single_process, should_panic_hook_suppress_termination};
// protections-ui
pub use print_requests::{PrintRequest, take as take_print_requests}; // print
pub use protection::ProtectionsHandle;
pub use runtime::{EventLoopWaker, NEW_TAB_URL, RuntimeOptions, ServoRuntime};
// page-1: the screen wake lock's OS side, implemented by the app.
pub use screen::ScreenMetrics;
pub use site_data::{SiteDataEntry, SiteDataKinds, origin_covers_site};
pub use wake_lock::{DisplayAwake, DisplayAwakeHandle, MercuryWakeLock};
// sh-pages: the sites whose images are refused (the desktop app fills it); the `view-source:`
// handler's registration, public for the engine test (`tests/view_source_engine.rs`).
pub use site_images::SiteImagesHandle;
pub use view_source::{ViewSourceConfig, register as register_view_source};
pub use web_view::ServoWebView;
