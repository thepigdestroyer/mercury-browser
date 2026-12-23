// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Protection requests: the per-site exceptions and the weekly tally, read once at start and
//! written as the shield panel changes them (protections-ui). The model's `persist` functions
//! decide what the rows mean; this module only runs them on the service thread.
//!
//! Every request has a reply except the tally flush, which happens too often to answer (a
//! failure is logged). Exceptions are small and rare, so their writes answer.

use mercury_protection::persist;
use mercury_protection::{ExceptionList, SiteException, TALLY_DAYS_KEPT, TallyDelta, WeeklyTally};

use super::{ProfileData, ProfileDataError};

/// What the profile holds for the protections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StoredProtections {
    /// Every site exception.
    pub(crate) exceptions: ExceptionList,
    /// The days of the tally still shown.
    pub(crate) tally: WeeklyTally,
}

impl ProfileData {
    /// Reads the exceptions and the tally.
    pub(crate) fn load_protections(
        &self,
        reply: impl FnOnce(Result<StoredProtections, ProfileDataError>) + 'static,
    ) {
        self.request(
            None,
            move |db, now| {
                let exceptions = persist::load_exceptions(db.store())?;
                let tally = persist::load_tally(db.store(), now)?;
                if exceptions.skipped > 0 || tally.skipped > 0 {
                    log::warn!(
                        "skipped {} exception row(s) and {} tally row(s) this build cannot read",
                        exceptions.skipped,
                        tally.skipped
                    );
                }
                Ok(StoredProtections {
                    exceptions: exceptions.value,
                    tally: tally.value,
                })
            },
            reply,
        );
    }

    /// Stores one exception (or removes it, when it changes nothing).
    pub(crate) fn save_protection_exception(
        &self,
        exception: SiteException,
        reply: impl FnOnce(Result<(), ProfileDataError>) + 'static,
    ) {
        self.request(
            None,
            move |db, _| persist::save_exception(db.store(), &exception),
            reply,
        );
    }

    /// Removes a site's exception. The reply says whether there was one.
    pub(crate) fn delete_protection_exception(
        &self,
        site: String,
        reply: impl FnOnce(Result<bool, ProfileDataError>) + 'static,
    ) {
        self.request(
            None,
            move |db, _| {
                let site = mercury_protection::Site::from_key(&site)
                    .ok_or(mercury_store::StoreError::InvalidArgument("not a site key"))?;
                persist::delete_exception(db.store(), &site)
            },
            reply,
        );
    }

    /// Adds the tally's changes and prunes the days too old to show. The reply says whether the
    /// write happened, so a caller can keep the changes for the next flush when it failed.
    pub(crate) fn flush_protection_tally(
        &self,
        deltas: Vec<TallyDelta>,
        reply: impl FnOnce(Result<(), ProfileDataError>) + 'static,
    ) {
        self.request(
            None,
            move |db, now| {
                for delta in deltas {
                    db.store()
                        .add_protection_tally(delta.day, delta.category.id(), delta.delta)?;
                }
                db.store()
                    .prune_protection_tally(WeeklyTally::day_of(now) - (TALLY_DAYS_KEPT - 1))?;
                Ok(())
            },
            reply,
        );
    }

    /// Removes every exception, tally and bounce record (the "reset protections" action).
    pub(crate) fn clear_protection_data(
        &self,
        reply: impl FnOnce(Result<(), ProfileDataError>) + 'static,
    ) {
        self.request(None, move |db, _| persist::clear_all(db.store()), reply);
    }
}
