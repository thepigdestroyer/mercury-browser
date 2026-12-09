// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The limits of the API host, in one struct so a caller or a test can lower them.
//!
//! The numbers follow Chrome's documented quotas where Chrome has one (each field says where),
//! and Mercury's own conservative caps elsewhere.

/// Every limit the API host enforces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Listeners an extension may register on all events together (Mercury's cap).
    pub max_event_listeners: usize,
    /// Bytes of one runtime message, as JSON (Chrome's native-messaging cap, 64 MiB).
    pub max_message_bytes: usize,
    /// Total bytes of `storage.session` (Chrome: `QUOTA_BYTES` 10 MiB).
    pub max_storage_bytes_session: u64,
    /// Total bytes of the local-only `storage.sync` area (Chrome: 100 KiB).
    pub max_storage_bytes_sync: u64,
    /// Total bytes of `storage.local` (Mercury: unlimited by default, Chrome's is 10 MiB
    /// unless `unlimitedStorage`).
    pub max_storage_bytes_local: u64,
    /// Keys in one storage area (Mercury's cap).
    pub max_storage_keys: usize,
    /// Bytes of one storage value once serialised (Mercury's cap: 10 MiB).
    pub max_storage_item_bytes: usize,
    /// Nesting of one storage value (Mercury's cap: 64).
    pub max_storage_depth: usize,
    /// Entries kept in one area's change log (Mercury's cap).
    pub max_change_log: usize,
    /// Open tabs (Mercury's cap).
    pub max_tabs: usize,
    /// Open windows (Mercury's cap).
    pub max_windows: usize,
    /// Alarms (Chrome: no documented cap; Mercury's).
    pub max_alarms: usize,
    /// Bytes of an alarm name (Mercury's cap).
    pub max_alarm_name_bytes: usize,
    /// Menu items (Mercury's cap).
    pub max_menus: usize,
    /// Nesting of the context-menu tree (Mercury's cap).
    pub max_menu_depth: usize,
    /// Extension contexts (popups, options pages, workers, ...) open at once (Mercury's cap).
    pub max_contexts: usize,
    /// Registered user scripts (Mercury's cap).
    pub max_user_scripts: usize,
    /// Bytes of one user script's source (Mercury's cap: 1 MiB).
    pub max_user_script_bytes: usize,
    /// Ports an extension may have open (Mercury's cap).
    pub max_ports: usize,
    /// Messages queued on one port (Mercury's cap).
    pub max_messages_per_port: usize,
    /// Locales in one extension's `_locales` (Mercury's cap).
    pub max_locales: usize,
    /// Messages in one locale's `messages.json` (Mercury's cap).
    pub max_messages_per_locale: usize,
    /// Characters of action badge text (Chrome: 4).
    pub max_badge_text: usize,
    /// Bytes of a tab title the model keeps (Mercury's cap).
    pub max_tab_title_bytes: usize,
    /// Rulesets `declarativeNetRequest` may hold, static + dynamic + session combined at the
    /// API level (Mercury's cap; the rule caps themselves are `mercury_dnr::Limits`).
    pub max_dnr_rulesets: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_event_listeners: 1_000,
            max_message_bytes: 64 * 1024 * 1024,
            max_storage_bytes_session: 10 * 1024 * 1024,
            max_storage_bytes_sync: 100 * 1024,
            max_storage_bytes_local: u64::MAX,
            max_storage_keys: 10_000,
            max_storage_item_bytes: 10 * 1024 * 1024,
            max_storage_depth: 64,
            max_change_log: 1_000,
            max_tabs: 10_000,
            max_windows: 1_000,
            max_alarms: 1_000,
            max_alarm_name_bytes: 256,
            max_menus: 1_000,
            max_menu_depth: 16,
            max_contexts: 1_000,
            max_user_scripts: 1_000,
            max_user_script_bytes: 1024 * 1024,
            max_ports: 1_000,
            max_messages_per_port: 1_000,
            max_locales: 100,
            max_messages_per_locale: 10_000,
            max_badge_text: 4,
            max_tab_title_bytes: 1024,
            max_dnr_rulesets: 100,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_documented_quotas() {
        let limits = Limits::default();
        assert_eq!(limits.max_storage_bytes_session, 10 * 1024 * 1024);
        assert_eq!(limits.max_storage_bytes_sync, 100 * 1024);
        assert_eq!(limits.max_storage_bytes_local, u64::MAX);
        assert_eq!(limits.max_badge_text, 4);
        assert_eq!(limits.max_message_bytes, 64 * 1024 * 1024);
    }

    #[test]
    fn a_lowered_limit_is_used_instead_of_the_default() {
        let limits = Limits {
            max_tabs: 2,
            ..Limits::default()
        };
        assert_eq!(limits.max_tabs, 2);
        assert_eq!(limits.max_windows, Limits::default().max_windows);
    }
}
