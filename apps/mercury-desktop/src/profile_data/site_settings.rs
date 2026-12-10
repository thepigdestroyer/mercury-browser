// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Site settings (per-site permissions, defaults, protocol handlers): the rows go to and
//! come from `places.sqlite` here, on the profile data service. The model that decides what
//! they mean is `mercury-site-settings`, kept by the browser (`site_settings`).

use mercury_store::{SiteSettingChange, SiteSettingsSnapshot};

use super::{ProfileData, ProfileDataError};

impl ProfileData {
    /// Every stored site setting, protocol handler and meta value.
    pub(crate) fn load_site_settings(
        &self,
        reply: impl FnOnce(Result<SiteSettingsSnapshot, ProfileDataError>) + 'static,
    ) {
        self.request(
            None,
            move |database, _| database.store().site_settings_snapshot(),
            reply,
        );
    }

    /// Applies one batch of changes in one transaction. The reply says whether it was
    /// written; a caller that gets an error puts the changes back in its journal.
    pub(crate) fn apply_site_setting_changes(
        &self,
        changes: Vec<SiteSettingChange>,
        reply: impl FnOnce(Result<(), ProfileDataError>) + 'static,
    ) {
        self.request(
            None,
            move |database, _| database.store().apply_site_setting_changes(&changes),
            reply,
        );
    }
}
