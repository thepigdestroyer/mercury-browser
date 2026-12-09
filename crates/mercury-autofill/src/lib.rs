// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The pure model behind Mercury's autofill: what a form field is for, and which saved
//! candidate to offer first.
//!
//! Nothing here touches the engine, a window, the Keychain or the network. The browser's shell
//! turns the engine's field facts into a [`FieldDescriptor`], asks [`classify`] what the field
//! is, and asks [`rank_candidates`] which saved login, address, card or remembered value to
//! list first. Keeping the decisions pure is what makes them testable without a page and what
//! keeps the security-critical checks (exact origin, no login without one) in one place.

#![warn(missing_docs)]

mod field;
mod ranking;

pub use field::{
    ClassificationSignal, FieldClassification, FieldDescriptor, FieldPurpose, InputKind, classify,
    classify_form,
};
pub use ranking::{
    Candidate, CandidateKind, RankContext, RankReason, RankedCandidate, rank_candidates,
};
