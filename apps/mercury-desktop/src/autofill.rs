// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Desktop form-autofill profiles, field classification and candidate ranking.
//!
//! Saved contact and postal-address profiles live in `<profile_root>/autofill.json` (written
//! atomically with mode `0600` on Unix) and are never read, written or offered in private
//! windows or automated runs without a profile directory. Field classification and ranking come
//! from `mercury_autofill`; values are only filled into a page through [`fill_command`] after
//! explicit user selection, never silently on focus or load.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use mercury_autofill::{
    Candidate, CandidateKind, FieldClassification, FieldDescriptor, FieldPurpose, InputKind,
    RankContext, classify, rank_candidates,
};
use talaria_core::{BrowserCommand, ImeInput};

/// File name of the saved autofill profiles inside the profile root.
const AUTOFILL_FILE: &str = "autofill.json";
/// Defensive cap on the size of `autofill.json` read from disk (1 MiB).
const MAX_AUTOFILL_BYTES: u64 = 1024 * 1024;
/// Maximum number of saved autofill profiles kept in one browser profile.
const MAX_PROFILES: usize = 200;

/// Monotonic counter so temporary files created in the same process never collide.
static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

/// A saved contact / postal-address profile for form autofill.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AutofillProfile {
    pub id: String,
    pub label: String,
    pub full_name: String,
    pub email: String,
    pub phone: String,
    pub street: String,
    pub city: String,
    pub region: String,
    pub postal_code: String,
    pub country: String,
}

/// One ranked autofill suggestion for a focused page form field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AutofillSuggestion {
    pub profile_id: String,
    pub label: String,
    pub value: String,
    pub purpose: FieldPurpose,
    pub score: i64,
}

#[derive(Default)]
struct State {
    profile_root: Option<PathBuf>,
    private: bool,
    profiles: Vec<AutofillProfile>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Installs the autofill store for this run.
///
/// In private windows (`private == true`), nothing is read from disk, nothing is persisted and
/// suggestions are suppressed. When `profile_root` is `None` (automated or temporary runs),
/// profiles stay in memory for the run only and are never written to disk.
pub(crate) fn install(profile_root: Option<&Path>, private: bool) {
    let next = if private {
        State {
            profile_root: None,
            private: true,
            profiles: Vec::new(),
        }
    } else {
        let profiles = profile_root.map_or_else(Vec::new, load_profiles);
        State {
            profile_root: profile_root.map(Path::to_path_buf),
            private: false,
            profiles,
        }
    };
    STATE.with(|state| {
        *state.borrow_mut() = next;
    });
}

/// Returns all saved autofill profiles, or an empty list in private mode.
pub(crate) fn list_profiles() -> Vec<AutofillProfile> {
    STATE.with(|state| {
        let state = state.borrow();
        if state.private {
            return Vec::new();
        }
        state.profiles.clone()
    })
}

/// Inserts or updates an autofill profile, returning its stable id.
///
/// Refused in private browsing and when every field is empty.
pub(crate) fn save_profile(profile: AutofillProfile) -> Result<String, String> {
    let mut normalized = normalize_profile(profile);
    if !has_any_field(&normalized) {
        return Err("Autofill profile must contain at least one field.".to_owned());
    }
    if normalized.id.is_empty() {
        normalized.id = generate_profile_id();
    }
    if normalized.label.is_empty() {
        normalized.label = fallback_label(&normalized);
    }

    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.private {
            return Err("Autofill profiles cannot be saved in private browsing.".to_owned());
        }

        let mut next = state.profiles.clone();
        if let Some(existing) = next.iter_mut().find(|item| item.id == normalized.id) {
            *existing = normalized.clone();
        } else {
            if next.len() >= MAX_PROFILES {
                return Err(format!(
                    "At most {MAX_PROFILES} autofill profiles can be saved."
                ));
            }
            next.push(normalized.clone());
        }

        if let Some(root) = state.profile_root.as_deref() {
            persist_profiles(root, &next)?;
        }
        state.profiles = next;
        Ok(normalized.id)
    })
}

/// Deletes the profile with `id`. Returns `true` if a matching profile was removed.
pub(crate) fn delete_profile(id: &str) -> bool {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.private {
            return false;
        }
        let Some(position) = state.profiles.iter().position(|item| item.id == id) else {
            return false;
        };
        let mut next = state.profiles.clone();
        next.remove(position);
        if let Some(root) = state.profile_root.as_deref()
            && let Err(error) = persist_profiles(root, &next)
        {
            log::warn!("autofill: failed to persist deletion: {error}");
            return false;
        }
        state.profiles = next;
        true
    })
}

/// Classifies one HTML form field from its attributes using `mercury_autofill::classify`.
#[allow(dead_code)]
pub(crate) fn classify_field(
    name: &str,
    id_attr: &str,
    autocomplete: &str,
    input_type: &str,
    placeholder: &str,
) -> FieldClassification {
    let descriptor = build_descriptor(name, id_attr, autocomplete, input_type, placeholder);
    classify(&descriptor)
}

/// Suggests and ranks saved autofill values for a focused form field.
///
/// Uses `mercury_autofill::classify` to determine the field purpose and
/// `mercury_autofill::rank_candidates` to order eligible profiles. Never returns suggestions in
/// private mode, for hidden/non-text inputs, or for password/payment-secret fields.
pub(crate) fn suggest_for_field(
    name: &str,
    id_attr: &str,
    autocomplete: &str,
    input_type: &str,
    placeholder: &str,
    query: &str,
) -> Vec<AutofillSuggestion> {
    let descriptor = build_descriptor(name, id_attr, autocomplete, input_type, placeholder);
    // Gate secrets on the real input type as well as classified purpose (`mercury-autofill` rule).
    if matches!(
        descriptor.input,
        InputKind::Password | InputKind::Hidden | InputKind::Other
    ) {
        return Vec::new();
    }

    let classification = classify(&descriptor);
    let purpose = classification.purpose;
    if purpose == FieldPurpose::Unknown || is_secret_purpose(purpose) {
        return Vec::new();
    }

    let profiles = STATE.with(|state| {
        let state = state.borrow();
        if state.private {
            return None;
        }
        Some(state.profiles.clone())
    });
    let Some(profiles) = profiles else {
        return Vec::new();
    };
    if profiles.is_empty() {
        return Vec::new();
    }

    let typed = query.trim().to_lowercase();
    let mut candidates = Vec::new();
    let mut matched_values: Vec<(String, String, String)> = Vec::new();

    for profile in &profiles {
        let Some(value) = value_for_purpose(profile, purpose) else {
            continue;
        };
        let label = display_label(profile);
        if !typed.is_empty()
            && !value.to_lowercase().contains(&typed)
            && !label.to_lowercase().contains(&typed)
        {
            continue;
        }
        let purposes = profile_purposes(profile);
        candidates.push(
            Candidate::new(profile.id.clone(), CandidateKind::Address)
                .for_purposes(&purposes)
                .with_username(value.clone()),
        );
        matched_values.push((profile.id.clone(), label, value));
    }

    if candidates.is_empty() {
        return Vec::new();
    }

    let context = RankContext {
        purpose,
        page_origin: None,
        current_text: query,
        now_ms: now_unix_ms(),
    };
    let ranked = rank_candidates(&context, &candidates);

    ranked
        .into_iter()
        .filter_map(|candidate| {
            let (_, label, value) = matched_values
                .iter()
                .find(|(id, _, _)| *id == candidate.id)?;
            Some(AutofillSuggestion {
                profile_id: candidate.id,
                label: label.clone(),
                value: value.clone(),
                purpose,
                score: candidate.score,
            })
        })
        .collect()
}

/// Builds a page input command that inserts an explicitly chosen autofill value into the focused
/// editable control.
///
/// Must be invoked only in response to an explicit user selection, never silently on focus or
/// document load. `talaria_core::BrowserCommand` carries text insertion through
/// `ImeInput::InsertText` (the engine applies it as trusted input without an active composition).
pub(crate) fn fill_command(value: &str) -> BrowserCommand {
    BrowserCommand::ImeInput(ImeInput::InsertText {
        text: value.to_owned(),
        replacement: None,
    })
}

fn build_descriptor(
    name: &str,
    id_attr: &str,
    autocomplete: &str,
    input_type: &str,
    placeholder: &str,
) -> FieldDescriptor {
    let mut descriptor = FieldDescriptor::new(parse_input_kind(input_type));
    if !name.trim().is_empty() {
        descriptor = descriptor.named(name);
    }
    if !id_attr.trim().is_empty() {
        descriptor = descriptor.with_id(id_attr);
    }
    if !autocomplete.trim().is_empty() {
        descriptor = descriptor.autocomplete(autocomplete);
    }
    if !placeholder.trim().is_empty() {
        descriptor = descriptor.placeholder(placeholder);
    }
    descriptor
}

fn parse_input_kind(input_type: &str) -> InputKind {
    match input_type.trim().to_ascii_lowercase().as_str() {
        "" | "text" => InputKind::Text,
        "search" => InputKind::Search,
        "email" => InputKind::Email,
        "tel" => InputKind::Tel,
        "url" => InputKind::Url,
        "password" => InputKind::Password,
        "number" => InputKind::Number,
        "date" | "datetime-local" | "month" | "time" | "week" => InputKind::Date,
        "hidden" => InputKind::Hidden,
        _ => InputKind::Other,
    }
}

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

fn value_for_purpose(profile: &AutofillProfile, purpose: FieldPurpose) -> Option<String> {
    let non_empty = |text: &str| {
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };
    match purpose {
        FieldPurpose::FullName => non_empty(&profile.full_name),
        FieldPurpose::GivenName => profile
            .full_name
            .split_whitespace()
            .next()
            .map(str::to_owned),
        FieldPurpose::FamilyName => {
            let mut parts = profile.full_name.split_whitespace();
            let _first = parts.next()?;
            parts.next_back().map(str::to_owned)
        }
        FieldPurpose::Email => non_empty(&profile.email),
        FieldPurpose::Phone => non_empty(&profile.phone),
        FieldPurpose::StreetAddress => non_empty(&profile.street),
        FieldPurpose::AddressLine1 => profile
            .street
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_owned),
        FieldPurpose::AddressLine2 => profile
            .street
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .nth(1)
            .map(str::to_owned),
        FieldPurpose::City => non_empty(&profile.city),
        FieldPurpose::Region => non_empty(&profile.region),
        FieldPurpose::PostalCode => non_empty(&profile.postal_code),
        FieldPurpose::Country => non_empty(&profile.country),
        _ => None,
    }
}

fn profile_purposes(profile: &AutofillProfile) -> Vec<FieldPurpose> {
    const SUPPORTED: [FieldPurpose; 12] = [
        FieldPurpose::FullName,
        FieldPurpose::GivenName,
        FieldPurpose::FamilyName,
        FieldPurpose::Email,
        FieldPurpose::Phone,
        FieldPurpose::StreetAddress,
        FieldPurpose::AddressLine1,
        FieldPurpose::AddressLine2,
        FieldPurpose::City,
        FieldPurpose::Region,
        FieldPurpose::PostalCode,
        FieldPurpose::Country,
    ];
    SUPPORTED
        .into_iter()
        .filter(|&purpose| value_for_purpose(profile, purpose).is_some())
        .collect()
}

fn normalize_profile(profile: AutofillProfile) -> AutofillProfile {
    AutofillProfile {
        id: profile.id.trim().to_owned(),
        label: profile.label.trim().to_owned(),
        full_name: profile.full_name.trim().to_owned(),
        email: profile.email.trim().to_owned(),
        phone: profile.phone.trim().to_owned(),
        street: profile.street.trim().to_owned(),
        city: profile.city.trim().to_owned(),
        region: profile.region.trim().to_owned(),
        postal_code: profile.postal_code.trim().to_owned(),
        country: profile.country.trim().to_owned(),
    }
}

fn has_any_field(profile: &AutofillProfile) -> bool {
    [
        &profile.label,
        &profile.full_name,
        &profile.email,
        &profile.phone,
        &profile.street,
        &profile.city,
        &profile.region,
        &profile.postal_code,
        &profile.country,
    ]
    .iter()
    .any(|field| !field.is_empty())
}

fn fallback_label(profile: &AutofillProfile) -> String {
    for candidate in [
        &profile.full_name,
        &profile.email,
        &profile.street,
        &profile.phone,
        &profile.city,
    ] {
        if !candidate.is_empty() {
            return candidate.clone();
        }
    }
    "Saved profile".to_owned()
}

fn display_label(profile: &AutofillProfile) -> String {
    if !profile.label.is_empty() {
        profile.label.clone()
    } else {
        fallback_label(profile)
    }
}

fn generate_profile_id() -> String {
    let mut bytes = [0_u8; 16];
    if getrandom::fill(&mut bytes).is_ok() {
        let mut hex = String::with_capacity(32);
        for byte in bytes {
            let _ = write!(hex, "{byte:02x}");
        }
        return hex;
    }
    let counter = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    format!("profile-{}-{counter}", std::process::id())
}

fn now_unix_ms() -> i64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    i64::try_from(millis).unwrap_or(i64::MAX)
}

fn load_profiles(profile_root: &Path) -> Vec<AutofillProfile> {
    let path = profile_root.join(AUTOFILL_FILE);
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            log::warn!("autofill: cannot inspect {}: {error}", path.display());
            return Vec::new();
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        log::warn!(
            "autofill: {} is not a regular file; ignoring it",
            path.display()
        );
        return Vec::new();
    }
    if metadata.len() > MAX_AUTOFILL_BYTES {
        log::warn!(
            "autofill: {} exceeds {MAX_AUTOFILL_BYTES} bytes; ignoring it",
            path.display()
        );
        return Vec::new();
    }
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("autofill: cannot read {}: {error}", path.display());
            return Vec::new();
        }
    };
    match serde_json::from_slice::<Vec<AutofillProfile>>(&bytes) {
        Ok(mut profiles) => {
            profiles.truncate(MAX_PROFILES);
            profiles
        }
        Err(error) => {
            log::warn!("autofill: cannot parse {}: {error}", path.display());
            Vec::new()
        }
    }
}

fn persist_profiles(profile_root: &Path, profiles: &[AutofillProfile]) -> Result<(), String> {
    create_private_directory(profile_root).map_err(|error| {
        format!(
            "cannot create profile directory {}: {error}",
            profile_root.display()
        )
    })?;
    let path = profile_root.join(AUTOFILL_FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(format!(
                "{} is not a regular file; refusing to overwrite it",
                path.display()
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!("cannot inspect {}: {error}", path.display()));
        }
    }

    let mut json = serde_json::to_vec_pretty(profiles)
        .map_err(|error| format!("cannot serialise autofill profiles: {error}"))?;
    json.push(b'\n');

    let counter = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let temporary = profile_root.join(format!(
        ".{AUTOFILL_FILE}.{}-{counter}.tmp",
        std::process::id()
    ));
    let write_result =
        write_private_file(&temporary, &json).and_then(|()| std::fs::rename(&temporary, &path));
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("cannot save {}: {error}", path.display()));
    }
    Ok(())
}

fn create_private_directory(path: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_profile(label: &str, name: &str, email: &str) -> AutofillProfile {
        AutofillProfile {
            id: String::new(),
            label: label.to_owned(),
            full_name: name.to_owned(),
            email: email.to_owned(),
            phone: "+1 555-0100".to_owned(),
            street: "742 Evergreen Terrace\nApt 2B".to_owned(),
            city: "Springfield".to_owned(),
            region: "OR".to_owned(),
            postal_code: "97477".to_owned(),
            country: "United States".to_owned(),
        }
    }

    #[test]
    fn field_classification_recognises_autocomplete_keywords_and_types() {
        assert_eq!(
            classify_field("x", "", "email", "text", "").purpose,
            FieldPurpose::Email
        );
        assert_eq!(
            classify_field("postal_code", "", "", "text", "ZIP").purpose,
            FieldPurpose::PostalCode
        );
        assert_eq!(
            classify_field("contact", "", "", "tel", "").purpose,
            FieldPurpose::Phone
        );
        assert_eq!(
            classify_field("firstName", "", "", "text", "").purpose,
            FieldPurpose::GivenName
        );
        assert_eq!(
            classify_field("lastName", "", "", "text", "").purpose,
            FieldPurpose::FamilyName
        );
    }

    #[test]
    fn crud_and_persistence_round_trip_with_private_permissions() {
        let dir = tempfile::tempdir().expect("a temp profile dir");
        install(Some(dir.path()), false);
        assert!(list_profiles().is_empty());

        let id = save_profile(sample_profile("Home", "Ada Lovelace", "ada@example.com"))
            .expect("profile should save");
        assert!(!id.is_empty());
        assert_eq!(list_profiles().len(), 1);
        assert_eq!(list_profiles()[0].email, "ada@example.com");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(AUTOFILL_FILE))
                .expect("autofill.json exists")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Update existing profile in place.
        let mut updated = list_profiles().pop().expect("saved profile");
        updated.email = "ada@analytical.test".to_owned();
        let same_id = save_profile(updated).expect("update should succeed");
        assert_eq!(same_id, id);
        assert_eq!(list_profiles().len(), 1);
        assert_eq!(list_profiles()[0].email, "ada@analytical.test");

        // Reload on a clean thread to simulate restart.
        let root = dir.path().to_path_buf();
        std::thread::spawn(move || {
            install(Some(&root), false);
            let loaded = list_profiles();
            assert_eq!(loaded.len(), 1);
            assert_eq!(loaded[0].email, "ada@analytical.test");
            assert_eq!(loaded[0].label, "Home");
        })
        .join()
        .expect("reload thread");

        assert!(delete_profile(&id));
        assert!(!delete_profile(&id));
        assert!(list_profiles().is_empty());

        // Deletion persisted.
        install(Some(dir.path()), false);
        assert!(list_profiles().is_empty());
    }

    #[test]
    fn empty_profile_is_rejected() {
        install(None, false);
        assert!(save_profile(AutofillProfile::default()).is_err());
    }

    #[test]
    fn private_mode_suppresses_loading_saving_and_suggestions() {
        let dir = tempfile::tempdir().expect("a temp profile dir");
        install(Some(dir.path()), false);
        save_profile(sample_profile("Home", "Ada Lovelace", "ada@example.com"))
            .expect("save in normal mode");
        assert!(dir.path().join(AUTOFILL_FILE).is_file());

        // Switching to private mode hides everything and forbids writes.
        install(Some(dir.path()), true);
        assert!(list_profiles().is_empty());
        assert!(
            suggest_for_field("email", "", "email", "email", "", "").is_empty(),
            "private mode must never offer autofill suggestions"
        );
        assert!(save_profile(sample_profile("Temp", "Grace Hopper", "grace@test")).is_err());
        assert!(!delete_profile("nonexistent"));
    }

    #[test]
    fn suggestions_rank_prefix_matches_first_and_skip_secrets() {
        install(None, false);
        save_profile(sample_profile(
            "Work",
            "Malcolm Reynolds",
            "malcolm@serenity.test",
        ))
        .expect("first profile");
        save_profile(sample_profile(
            "Personal",
            "Alice Walker",
            "alice@example.com",
        ))
        .expect("second profile");
        save_profile(sample_profile("Other", "Bob Builder", "bob@other.test"))
            .expect("third profile");

        let suggestions = suggest_for_field("email", "", "email", "email", "", "al");
        let values: Vec<&str> = suggestions.iter().map(|s| s.value.as_str()).collect();
        assert_eq!(values, vec!["alice@example.com", "malcolm@serenity.test"]);
        assert!(suggestions[0].score > suggestions[1].score);
        assert_eq!(suggestions[0].purpose, FieldPurpose::Email);

        // Name splitting & multiline street support.
        let given = suggest_for_field("first_name", "", "given-name", "text", "", "Ali");
        assert_eq!(given.len(), 1);
        assert_eq!(given[0].value, "Alice");

        let family = suggest_for_field("last_name", "", "family-name", "text", "", "Walk");
        assert_eq!(family.len(), 1);
        assert_eq!(family[0].value, "Walker");

        let line1 = suggest_for_field("address1", "", "address-line1", "text", "", "742");
        assert!(!line1.is_empty());
        assert_eq!(line1[0].value, "742 Evergreen Terrace");

        let line2 = suggest_for_field("address2", "", "address-line2", "text", "", "Apt");
        assert!(!line2.is_empty());
        assert_eq!(line2[0].value, "Apt 2B");

        // Secret and hidden fields never receive profile suggestions.
        assert!(
            suggest_for_field("password", "", "current-password", "password", "", "").is_empty()
        );
        assert!(suggest_for_field("email", "", "email", "password", "", "").is_empty());
        assert!(suggest_for_field("email", "", "email", "hidden", "", "").is_empty());
        assert!(suggest_for_field("cc-number", "", "cc-number", "text", "", "").is_empty());
    }

    #[test]
    fn fill_command_builds_insert_text_command() {
        assert_eq!(
            fill_command("ada@example.com"),
            BrowserCommand::ImeInput(ImeInput::InsertText {
                text: "ada@example.com".to_owned(),
                replacement: None,
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_autofill_file_is_ignored_and_not_overwritten() {
        let dir = tempfile::tempdir().expect("a temp profile dir");
        let outside = dir.path().join("outside.json");
        std::fs::write(&outside, b"keep").expect("outside file");
        std::os::unix::fs::symlink(&outside, dir.path().join(AUTOFILL_FILE)).expect("symlink");

        install(Some(dir.path()), false);
        assert!(list_profiles().is_empty());
        assert!(save_profile(sample_profile("Home", "Ada", "ada@example.com")).is_err());
        assert_eq!(std::fs::read(&outside).expect("outside intact"), b"keep");
    }
}
