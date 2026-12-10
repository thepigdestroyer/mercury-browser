// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Recent searches (omnibox-plus): the address bar's remembered search terms. The store owns
//! the table (`mercury-store`'s `searches`, cleared with history); these are the service's
//! requests for the UI.

use mercury_store::RecentSearch;

use super::{Area, ProfileData, ProfileDataError};

impl ProfileData {
    /// The recent searches whose term starts with `prefix`, newest first (at most 20).
    pub(crate) fn recent_searches(
        &self,
        prefix: String,
        limit: u32,
        reply: impl FnOnce(Result<Vec<RecentSearch>, ProfileDataError>) + 'static,
    ) {
        self.request(
            None,
            move |db, _| db.store().recent_searches(&prefix, limit),
            reply,
        );
    }

    /// Deletes one recent search; `false` if it was not there.
    pub(crate) fn delete_recent_search(
        &self,
        term: String,
        reply: impl FnOnce(Result<bool, ProfileDataError>) + 'static,
    ) {
        self.request(
            Some(Area::History),
            move |db, _| db.store().delete_recent_search(&term),
            reply,
        );
    }

    /// Records a search the user made. No reply: a failure is logged, and the address bar works
    /// without the database.
    pub(crate) fn record_search(&self, term: String, engine_id: Option<String>) {
        self.submit(Some(Area::History), "recording a search", move |db, now| {
            db.store().record_search(&term, engine_id.as_deref(), now)?;
            Ok(())
        });
    }
}
