// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Which saved candidate to offer for a field, and in what order.
//!
//! The rules are deliberately conservative. A login is offered only for the exact origin of the
//! page it was saved on (the same rule as `mercury-passwords::Origin`, no subdomain matching)
//! and never when the page's origin is unknown. A candidate that cannot serve the field's
//! purpose is not offered at all. Among the rest, an exact origin match dominates, then a
//! user-name prefix the user is already typing, then how recently and how often it was used;
//! the final order is deterministic, so the same state always draws the same menu.

use crate::FieldPurpose;

/// What a saved candidate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CandidateKind {
    /// A saved login (user name and password).
    Login,
    /// A saved postal address.
    Address,
    /// A saved payment card.
    Card,
    /// A value remembered from an earlier form entry.
    FormHistory,
}

/// One saved thing that could fill a field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// A stable, opaque id (never a secret).
    pub id: String,
    /// What it is.
    pub kind: CandidateKind,
    /// The field purposes it can serve.
    pub purposes: Vec<FieldPurpose>,
    /// The origin it was saved on, when that matters (`Login` always; the others as a hint).
    pub origin: Option<String>,
    /// The user name of a login (the only text a prefix can match).
    pub username: Option<String>,
    /// When it was last used, in milliseconds since the Unix epoch.
    pub last_used_ms: Option<i64>,
    /// How many times it was used.
    pub use_count: u32,
}

impl Candidate {
    /// A candidate with only its id and kind.
    pub fn new(id: impl Into<String>, kind: CandidateKind) -> Self {
        Self {
            id: id.into(),
            kind,
            purposes: Vec::new(),
            origin: None,
            username: None,
            last_used_ms: None,
            use_count: 0,
        }
    }

    /// Sets the purposes it can serve.
    pub fn for_purposes(mut self, purposes: &[FieldPurpose]) -> Self {
        self.purposes = purposes.to_vec();
        self
    }

    /// Sets the origin.
    pub fn from_origin(mut self, origin: impl Into<String>) -> Self {
        self.origin = Some(origin.into());
        self
    }

    /// Sets the user name.
    pub fn with_username(mut self, username: impl Into<String>) -> Self {
        self.username = Some(username.into());
        self
    }

    /// Sets when it was last used.
    pub fn last_used(mut self, at_ms: i64) -> Self {
        self.last_used_ms = Some(at_ms);
        self
    }

    /// Sets how often it was used.
    pub fn used(mut self, times: u32) -> Self {
        self.use_count = times;
        self
    }
}

/// Everything the ranking depends on.
#[derive(Clone, Copy, Debug)]
pub struct RankContext<'a> {
    /// The purpose of the field being filled.
    pub purpose: FieldPurpose,
    /// The page's origin, serialised (`https://example.com`); `None` when it cannot hold logins.
    pub page_origin: Option<&'a str>,
    /// What the user has typed so far.
    pub current_text: &'a str,
    /// The current time, for recency.
    pub now_ms: i64,
}

/// Why a candidate scored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankReason {
    /// It serves the field's purpose.
    PurposeFits,
    /// Its kind belongs with the field's purpose.
    KindFits,
    /// It was saved for exactly this origin.
    OriginMatches,
    /// Its user name starts with what the user typed.
    UsernamePrefix,
    /// It was used recently.
    RecentUse,
    /// It was used often.
    FrequentUse,
}

/// A candidate with its score and why it scored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedCandidate {
    /// The candidate's id.
    pub id: String,
    /// Its kind.
    pub kind: CandidateKind,
    /// Its score; higher comes first.
    pub score: i64,
    /// Why it scored, in a fixed order.
    pub reasons: Vec<RankReason>,
}

// Scoring weights. Origin dominates on purpose: a login for another origin must never be
// preferred because it was used yesterday.
const PURPOSE_FITS: i64 = 20;
const KIND_FITS: i64 = 10;
const ORIGIN_MATCHES: i64 = 1_000;
const USERNAME_PREFIX: i64 = 200;
const MAX_FREQUENCY: i64 = 50;

/// Ranks the candidates that may be offered for the field, best first.
///
/// Candidates that cannot serve the purpose are left out, and a [`CandidateKind::Login`] is
/// left out unless it has the exact `page_origin`.
pub fn rank_candidates(
    context: &RankContext<'_>,
    candidates: &[Candidate],
) -> Vec<RankedCandidate> {
    let mut scored: Vec<(RankedCandidate, Option<i64>)> = candidates
        .iter()
        .filter_map(|candidate| {
            let (score, reasons) = score(context, candidate)?;
            Some((
                RankedCandidate {
                    id: candidate.id.clone(),
                    kind: candidate.kind,
                    score,
                    reasons,
                },
                candidate.last_used_ms,
            ))
        })
        .collect();
    scored.sort_by(|(a, a_used), (b, b_used)| {
        b.score
            .cmp(&a.score)
            .then_with(|| b_used.cmp(a_used))
            .then_with(|| a.id.cmp(&b.id))
    });
    scored.into_iter().map(|(ranked, _)| ranked).collect()
}

fn score(context: &RankContext<'_>, candidate: &Candidate) -> Option<(i64, Vec<RankReason>)> {
    let serves_purpose = candidate.purposes.contains(&context.purpose);
    // An unknown field is where the user's own earlier entries are the only useful guess.
    let generic_history =
        context.purpose == FieldPurpose::Unknown && candidate.kind == CandidateKind::FormHistory;
    if !serves_purpose && !generic_history {
        return None;
    }
    // Remembered text is never a secret, whatever a stored row claims: this is the gate, not
    // just the `KindFits` bonus (spec D6).
    if candidate.kind == CandidateKind::FormHistory && is_secret_purpose(context.purpose) {
        return None;
    }
    if candidate.kind == CandidateKind::Login {
        // No origin, no login offer: the origin is the security boundary, not a hint.
        let page_origin = context.page_origin?;
        if candidate.origin.as_deref() != Some(page_origin) {
            return None;
        }
    }

    let mut score = 0;
    let mut reasons = Vec::new();
    if serves_purpose {
        score += PURPOSE_FITS;
        reasons.push(RankReason::PurposeFits);
    }
    if kind_fits(context.purpose, candidate.kind) {
        score += KIND_FITS;
        reasons.push(RankReason::KindFits);
    }
    if let (Some(page_origin), Some(origin)) = (context.page_origin, candidate.origin.as_deref())
        && page_origin == origin
    {
        score += ORIGIN_MATCHES;
        reasons.push(RankReason::OriginMatches);
    }
    let typed = context.current_text.trim().to_lowercase();
    if !typed.is_empty()
        && let Some(username) = &candidate.username
        && username.to_lowercase().starts_with(&typed)
    {
        score += USERNAME_PREFIX;
        reasons.push(RankReason::UsernamePrefix);
    }
    if let Some(last_used) = candidate.last_used_ms {
        let age = context.now_ms.saturating_sub(last_used).max(0);
        let recency = match age / 86_400_000 {
            0..=1 => 100,
            2..=7 => 80,
            8..=30 => 60,
            31..=90 => 40,
            91..=365 => 20,
            _ => 0,
        };
        if recency > 0 {
            score += recency;
            reasons.push(RankReason::RecentUse);
        }
    }
    if candidate.use_count > 0 {
        score += (i64::from(candidate.use_count) * 5).min(MAX_FREQUENCY);
        reasons.push(RankReason::FrequentUse);
    }
    Some((score, reasons))
}

fn kind_fits(purpose: FieldPurpose, kind: CandidateKind) -> bool {
    match kind {
        CandidateKind::Login => matches!(
            purpose,
            FieldPurpose::Username
                | FieldPurpose::Email
                | FieldPurpose::Password
                | FieldPurpose::NewPassword
                | FieldPurpose::OneTimeCode
        ),
        CandidateKind::Address => matches!(
            purpose,
            FieldPurpose::FullName
                | FieldPurpose::GivenName
                | FieldPurpose::MiddleName
                | FieldPurpose::FamilyName
                | FieldPurpose::Organization
                | FieldPurpose::Phone
                | FieldPurpose::Email
                | FieldPurpose::StreetAddress
                | FieldPurpose::AddressLine1
                | FieldPurpose::AddressLine2
                | FieldPurpose::AddressLine3
                | FieldPurpose::City
                | FieldPurpose::Region
                | FieldPurpose::PostalCode
                | FieldPurpose::Country
        ),
        CandidateKind::Card => matches!(
            purpose,
            FieldPurpose::CardholderName
                | FieldPurpose::CardNumber
                | FieldPurpose::CardExpiry
                | FieldPurpose::CardExpiryMonth
                | FieldPurpose::CardExpiryYear
                | FieldPurpose::CardSecurityCode
                | FieldPurpose::CardType
        ),
        // Remembered text is useful for everything that is not a secret.
        CandidateKind::FormHistory => !is_secret_purpose(purpose),
    }
}

/// Whether a purpose is a secret that must never be remembered as plain text: a password, a
/// one-time code or a payment-card field (spec D6).
fn is_secret_purpose(purpose: FieldPurpose) -> bool {
    matches!(
        purpose,
        FieldPurpose::Password
            | FieldPurpose::NewPassword
            | FieldPurpose::OneTimeCode
            | FieldPurpose::CardholderName
            | FieldPurpose::CardNumber
            | FieldPurpose::CardExpiry
            | FieldPurpose::CardExpiryMonth
            | FieldPurpose::CardExpiryYear
            | FieldPurpose::CardSecurityCode
            | FieldPurpose::CardType
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    const DAY: i64 = 86_400_000;

    fn context<'a>(purpose: FieldPurpose, page_origin: Option<&'a str>) -> RankContext<'a> {
        RankContext {
            purpose,
            page_origin,
            current_text: "",
            now_ms: NOW,
        }
    }

    fn login(id: &str, origin: &str, username: &str, days_ago: i64) -> Candidate {
        Candidate::new(id, CandidateKind::Login)
            .for_purposes(&[FieldPurpose::Username, FieldPurpose::Password])
            .from_origin(origin)
            .with_username(username)
            .last_used(NOW - days_ago * DAY)
            .used(1)
    }

    fn ids(ranked: &[RankedCandidate]) -> Vec<&str> {
        ranked
            .iter()
            .map(|candidate| candidate.id.as_str())
            .collect()
    }

    #[test]
    fn a_login_for_another_origin_is_never_offered() {
        let ranked = rank_candidates(
            &context(FieldPurpose::Password, Some("https://bank.test")),
            &[login("other", "https://other.test", "ann", 0)],
        );

        assert!(ranked.is_empty());
    }

    #[test]
    fn no_origin_means_no_login_offer() {
        let ranked = rank_candidates(
            &context(FieldPurpose::Password, None),
            &[login("l", "https://bank.test", "ann", 0)],
        );

        assert!(ranked.is_empty());
    }

    #[test]
    fn a_login_for_the_page_origin_comes_before_history() {
        let history = Candidate::new("h", CandidateKind::FormHistory)
            .for_purposes(&[FieldPurpose::Username])
            .last_used(NOW)
            .used(9);
        let ranked = rank_candidates(
            &context(FieldPurpose::Username, Some("https://bank.test")),
            &[history, login("l", "https://bank.test", "ann", 30)],
        );

        assert_eq!(ids(&ranked), vec!["l", "h"]);
        assert!(ranked[0].reasons.contains(&RankReason::OriginMatches));
    }

    #[test]
    fn a_username_prefix_beats_a_more_recent_login() {
        let mut context = context(FieldPurpose::Username, Some("https://bank.test"));
        context.current_text = "an";
        let ranked = rank_candidates(
            &context,
            &[
                login("bob", "https://bank.test", "bob", 0),
                login("ann", "https://bank.test", "ann", 40),
            ],
        );

        assert_eq!(ids(&ranked), vec!["ann", "bob"]);
        assert!(ranked[0].reasons.contains(&RankReason::UsernamePrefix));
    }

    #[test]
    fn recent_use_breaks_a_score_tie() {
        // Two days and three days are the same recency band, so only the last-used time orders
        // the two.
        let older = login("older", "https://bank.test", "ann", 3);
        let newer = login("newer", "https://bank.test", "ann", 2);
        let ranked = rank_candidates(
            &context(FieldPurpose::Password, Some("https://bank.test")),
            &[older, newer],
        );

        assert_eq!(ids(&ranked), vec!["newer", "older"]);
    }

    #[test]
    fn frequent_use_beats_when_recency_is_equal() {
        let rare = login("rare", "https://bank.test", "ann", 2).used(1);
        let often = login("often", "https://bank.test", "ann", 2).used(4);
        let ranked = rank_candidates(
            &context(FieldPurpose::Password, Some("https://bank.test")),
            &[rare, often],
        );

        assert_eq!(ids(&ranked), vec!["often", "rare"]);
        assert!(ranked[0].reasons.contains(&RankReason::FrequentUse));
    }

    #[test]
    fn an_unknown_field_only_gets_form_history() {
        let card =
            Candidate::new("card", CandidateKind::Card).for_purposes(&[FieldPurpose::CardNumber]);
        let history = Candidate::new("history", CandidateKind::FormHistory).last_used(NOW);
        let ranked = rank_candidates(
            &context(FieldPurpose::Unknown, Some("https://bank.test")),
            &[card, history],
        );

        assert_eq!(ids(&ranked), vec!["history"]);
    }

    #[test]
    fn a_card_candidate_is_not_offered_for_a_password_field() {
        let card =
            Candidate::new("card", CandidateKind::Card).for_purposes(&[FieldPurpose::CardNumber]);
        let ranked = rank_candidates(
            &context(FieldPurpose::Password, Some("https://bank.test")),
            &[card],
        );

        assert!(ranked.is_empty());
    }

    #[test]
    fn form_history_never_ranks_for_a_card_field() {
        for purpose in [
            FieldPurpose::CardholderName,
            FieldPurpose::CardNumber,
            FieldPurpose::CardExpiry,
            FieldPurpose::CardExpiryMonth,
            FieldPurpose::CardExpiryYear,
            FieldPurpose::CardSecurityCode,
            FieldPurpose::CardType,
        ] {
            let history = Candidate::new("h", CandidateKind::FormHistory).for_purposes(&[purpose]);
            let ranked = rank_candidates(&context(purpose, Some("https://shop.test")), &[history]);
            assert!(
                ranked.is_empty(),
                "{purpose:?} must never rank a form-history candidate"
            );
        }
        // The gate is about secrets only: ordinary remembered text still ranks.
        let history =
            Candidate::new("h", CandidateKind::FormHistory).for_purposes(&[FieldPurpose::Search]);
        let ranked = rank_candidates(
            &context(FieldPurpose::Search, Some("https://shop.test")),
            &[history],
        );
        assert_eq!(ids(&ranked), vec!["h"]);
    }

    #[test]
    fn address_candidates_rank_for_address_purposes() {
        let address = Candidate::new("home", CandidateKind::Address)
            .for_purposes(&[FieldPurpose::AddressLine1])
            .last_used(NOW - DAY);
        let ranked = rank_candidates(
            &context(FieldPurpose::AddressLine1, Some("https://shop.test")),
            &[address],
        );

        assert_eq!(ids(&ranked), vec!["home"]);
        assert!(ranked[0].reasons.contains(&RankReason::KindFits));
    }

    #[test]
    fn ranking_is_deterministic() {
        let same = |id: &str| {
            Candidate::new(id, CandidateKind::FormHistory)
                .for_purposes(&[FieldPurpose::Search])
                .last_used(NOW)
                .used(2)
        };
        let context = context(FieldPurpose::Search, Some("https://shop.test"));
        let candidates = [same("b"), same("a")];

        let first = rank_candidates(&context, &candidates);
        let second = rank_candidates(&context, &candidates);

        assert_eq!(ids(&first), vec!["a", "b"]);
        assert_eq!(first, second);
    }
}
