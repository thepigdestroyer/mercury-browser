// SPDX-License-Identifier: MPL-2.0
mod address;
// nav-basics
mod back_list;
mod browser;
// certificate exceptions
mod certificate_exception;
// media-capture
mod capture;
mod clipboard;
// w3-2: the command palette's row model and fuzzy ranking
mod command_palette;
// w3-5 commands-and-keys
pub mod commands;
mod controller;
mod controls;
mod cursor;
mod energy; // energy-2
mod find;
// gestures
pub mod gestures;
// groups-core
mod groups;
// W3-3 tab-organise-2
mod group_collapse;
mod input;
// site-settings-ui
mod initials;
mod media;
mod memory_report; // energy-2
// new-tab-start
mod new_tab;
// openurl
mod navigation_policy;
// omnibox-core
mod omnibox;
// passwords
mod login_fill;
mod page_icon;
mod page_request;
// sh-pages
mod site_images;
// macos-1: Look Up's selection read
mod selection;
// site-data
mod site_data;
mod site_security;
mod sleep; // energy-2
mod tab;
// tab-organise-1
mod tab_organise;
mod tab_selection;
// txt-1: IME input and the focused editable's text state
mod text_input;
// sh-pages
mod view_source;
mod visibility_policy; // energy-1
mod visits;
mod web_view;
mod zoom;

pub use address::{
    AddressResolutionError, NavigationTarget, SearchUrlBuilder, classify_address, resolve_address,
};
// nav-basics
pub use back_list::{
    BackList, Direction, HistoryEntry, HistoryPopup, MAX_ENTRIES, POPUP_ROWS, PopupAction,
    PopupRow, row_label,
};
pub use browser::{
    BrowserCommand, BrowserEvent, BrowserState, ConsoleLevel, DownloadOffer, DownloadSignal,
    FieldFocusInfo, FieldInputType, LoadState, PageNotification, PasswordSubmittedInfo,
    PointerButton, PointerButtonAction, display_origin, placeholder_title,
};
// media-capture
pub use capture::CaptureAccess;
pub use clipboard::{
    ASYNC_CLIPBOARD_OFFERED, AsyncAccess, CLIPBOARD_READ_FRAME_GATE, ClipboardGate,
    ClipboardReadDecision, ClipboardRequestOrigin, ClipboardSourceKind, MemoryPasteboard,
    Pasteboard, PasteboardImage, PasteboardItem, RefusalReason, TEXT_PLAIN_MIME,
    USER_CLIPBOARD_ACTION_WINDOW, async_read_access, async_write_access, clipboard_shortcut,
    context_menu_clipboard_command, is_text_plain, mime_essence,
};
// w3-2
pub use command_palette::{
    FuzzyMatch, MAX_QUERY_CHARS, PaletteItem, PaletteMatch, fuzzy_match, rank_items,
};
pub use controller::{BrowserController, CloseTabOutcome};
// tabs-plus
pub use controller::{PinnedCloseOutcome, tab_matches_query};
pub use controls::{
    ContextMenuAction, ContextMenuEntry, ContextMenuInfo, ControlAnswer, ControlId, ControlRect,
    ControlRequest, DateTimeKind, MediaAction, Rgb, SelectEntry, SelectOption,
    context_menu_search_text,
};
pub use cursor::{ColorScheme, PointerCursor};
// energy-2
pub use energy::{
    ActivityReason, AppNapInputs, ENERGY_BALANCED_SLEEP_TIMEOUT, ENERGY_MAXIMUM_SLEEP_TIMEOUT,
    EnergySaverInputs, EnergySaverLevel,
};
pub use find::{
    CONTINUATION_ROUNDS, EndFindRequest, FindMatches, FindOutcome, FindRequest, FindSelection,
    FindState, FindStatus, FindStep,
};
pub use gestures::{
    Feedback, Reach, Stage, SwipeDirection, SwipeRecogniser, Tuning, Update, WheelPhase,
    WheelSample,
};
// groups-core
pub use groups::{
    ClosedGroup, DEFAULT_GROUP_KEY_SEQUENCE, GroupBook, GroupColour, GroupError, GroupId, GroupKey,
    GroupPreset, GroupSummary, MAX_GROUP_ID, MAX_GROUP_NAME_BYTES, MAX_GROUPS, RestoredGroup,
    TabGroup, TabStatus, clean_group_name, load_progress_estimate,
};
// W3-3 tab-organise-2
pub use group_collapse::{
    GroupCollapse, GroupPeek, PEEK_TABS, peek_group, peek_tabs, reveal_on_select,
};
// site-settings-ui
pub use initials::tab_initials;
pub use input::{
    ClipboardCommand, CompositionState, ImeInput, KeyLocation, KeyState, KeyboardInput,
    KeyboardModifiers,
};
// media session
pub use media::{
    MediaMetadata, MediaOverviewEntry, MediaPlaybackState, MediaPosition, MediaProbe,
    MediaSessionAction, MediaState, TabAudio, VideoAction, VideoFrameSave, png_from_data_url,
};
// omnibox-core
pub use omnibox::{
    AtCandidate, CompletionMode, EngineEntry, MAX_PASTE_BYTES, MAX_PASTE_URLS, OpenIn, OpenTab,
    Paste, Platform as OmniboxPlatform, REMOTE_SUGGEST_ENGINE_IDS, ReturnKeys, ReturnResolution,
    ReturnTarget, SWITCH_TO_TAB_ROWS, Scope, ScopeNames, SearchModes, TabCompletion, TabMatch,
    Typed, paste_and_go, remote_suggestions_allowed, return_plan, switch_to_tab_matches,
};
// energy-2
pub use memory_report::{
    MEMORY_REPORT_REFRESH, MemoryEntry, MemoryKind, MemoryReport, ProcessMemory, RefreshThrottle,
    TabMemory, TabMemoryInput,
};
// new-tab-start
pub use new_tab::{MAX_TILES, NewTabModel, NewTabTile, TileSource, greeting, search_placeholder};
// passwords
pub use login_fill::LoginFill;
pub use page_icon::PageIcon;
pub use page_request::{
    GEOLOCATION_FRAME_GATE, GEOLOCATION_OFFERED, HttpCredentials, MAX_COMBINING_MARKS,
    MAX_MESSAGE_CHARS, MAX_PROMPT_VALUE_CHARS, PageOrigin, PagePermission, PageRequest,
    PageRequestAnswer, PageRequestId, PageRequestKind, PageRequestReply, PendingPageRequest,
    PermissionDecision, PermissionDecisions, SIGN_IN_RETRY_INTERVAL, SUCCESSIVE_DIALOG_INTERVAL,
    SessionPermissionDecisions, sanitize_page_text, strip_user_info,
};
// certificate exceptions
pub use certificate_exception::{certificate_exception_allowed, certificate_exception_host};
// site security
pub use site_security::{
    ErrorPageKind, HttpsOnlyInterstitial, HttpsPolicy, HttpsUpgradeChain, MainFrameLoad,
    SecurityIndicator, is_local_host, main_frame_load, security_indicator, typed_https_upgrade,
};
pub use tab::{RestoredTab, Tab, TabActivation, TabCommand, TabEvent, TabId};
// tab-organise-1
pub use tab_organise::{
    AutoCloseTab, CloseSide, NewTabPosition, StripTab, TabMenuActions, auto_close_targets,
    close_side_targets, duplicate_targets, insertion_index, menu_actions, menu_actions_all,
    same_page,
};
pub use tab_selection::TabSelection;
// txt-1
pub use text_input::{
    ImeClause, ImeClauseKind, ImeReplacement, TextInputState, Utf16Range, utf8_offset_of_utf16,
    utf16_len, utf16_offset_of_byte,
};
// energy-2
pub use sleep::{
    BALANCED_SLEEP_TIMEOUT, FORM_INPUT_GRACE, MAXIMUM_SLEEP_TIMEOUT, MODERATE_SLEEP_TIMEOUT,
    MemoryPressure, MemorySaverLevel, PRESSURE_SLEEP_AGE, RestoredClock, SleepCandidate,
    SleepConfig, SleepExemption, SleepInputs, SleepReason, may_sleep_now, next_sleep_due,
    restored_clock, sleep_candidates,
};
// energy-1
pub use visibility_policy::{
    Exemption, MINIMISED_HIDE_DELAY, OCCLUDED_HIDE_DELAY, ViewVisibility, VisibilityInputs,
    VisibilityPolicy, WindowCover,
};
pub use visits::{NavigationOrigin, VisitKey, VisitUpdate};
pub use web_view::{WebView, dispatch_command};
pub use zoom::{DEFAULT_ZOOM_PERCENT, ZOOM_STEPS, zoom_in, zoom_out};
// openurl
pub use navigation_policy::{
    ExternalLinkRequest, NavigationVerdict, navigation_verdict, refuses_local_file_load,
    remembered_origin,
};
// sh-pages
pub use site_images::{MAX_IMAGE_BLOCKED_SITES, SiteImages, SiteImagesError, image_site_key};
// site-data
pub use site_data::SiteDataRules;
pub use view_source::{
    VIEW_SOURCE_SCHEME, is_view_source, view_source_address, view_source_normalised,
    view_source_target,
};
// w3-5 commands-and-keys
pub use commands::{
    Binding, COMMAND_REGISTRY, COMMANDS, Command, CommandGroup, CommandId, CommandRegistry,
    Conflict, Key, KeyChord, Keymap, KeymapEntry, MAX_CHORDS_PER_COMMAND, MAX_COMMAND_ID_BYTES,
    MAX_KEYMAP_ENTRIES, Modifiers, Platform, Platforms, RESERVED_CHORDS, ReservedChord,
};
