// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Desktop passkey service built over `mercury-passkeys`.
//!
//! Normal interactive macOS runs store passkeys in the user's login keychain through
//! `KeychainPasskeyBackend::login()` and verify the user with LocalAuthentication (Touch ID or
//! login password). Automated runs, private windows, Linux runs, and unit tests keep passkeys
//! in memory only (`MemoryBackend`) and never touch the user's keychain or show system prompts.
//!
//! Private keys are never logged, never exposed through `PasskeySummary`, and are wiped on drop
//! by `mercury_passkeys::PrivateKey` and `mercury_passkeys::cxf::Exported`.

use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use mercury_passkeys::builtin::BuiltInAuthenticator;
use mercury_passkeys::cxf::{
    ExportAcknowledgement, export_cxf as cxf_export, import_cxf as cxf_import,
};
#[cfg(target_os = "macos")]
use mercury_passkeys::keychain::KeychainPasskeyBackend;
use mercury_passkeys::{
    AddOutcome, AssertRequest, COSE_ES256, CreateRequest, MemoryBackend, PasskeyAuthenticator,
    PasskeyBackend, PasskeyError, PasskeyKey, PasskeyRecord, PasskeyStore,
    PasskeySummary as StorePasskeySummary, RelyingParty, ResidentKey, SaveOutcome, UserEntity,
    UserVerification, UserVerifier, Verification, VerificationPurpose, VerificationRequest,
    VerifierCapabilities,
};
use serde_json::json;

/// One saved passkey as shown in the settings UI. Never holds private key material.
#[allow(dead_code)]
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PasskeySummary {
    pub(crate) rp_id: String,
    pub(crate) user_name: String,
    pub(crate) display_name: String,
    /// UTC calendar date (`YYYY-MM-DD`) when the passkey was created, or empty if unknown.
    pub(crate) created_at: String,
    /// Creation timestamp in milliseconds since the Unix epoch, if known.
    pub(crate) created_at_ms: Option<i64>,
    /// Lowercase hexadecimal encoding of the credential identifier.
    pub(crate) credential_id_hex: String,
}

impl fmt::Debug for PasskeySummary {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PasskeySummary")
            .field("rp_id", &self.rp_id)
            .field(
                "user_name",
                &format_args!("<redacted, {} chars>", self.user_name.chars().count()),
            )
            .field(
                "display_name",
                &format_args!("<redacted, {} chars>", self.display_name.chars().count()),
            )
            .field("created_at", &self.created_at)
            .field(
                "credential_id_hex",
                &format_args!("<{} hex chars>", self.credential_id_hex.len()),
            )
            .finish()
    }
}

impl From<StorePasskeySummary> for PasskeySummary {
    fn from(summary: StorePasskeySummary) -> Self {
        let created_at = summary
            .created_at_ms
            .map(format_utc_date)
            .unwrap_or_default();
        Self {
            rp_id: summary.key.rp_id,
            user_name: summary.username,
            display_name: summary.display_name,
            created_at,
            created_at_ms: summary.created_at_ms,
            credential_id_hex: encode_hex_lower(&summary.key.credential_id),
        }
    }
}

/// Output of creating a new passkey (`navigator.credentials.create`).
#[allow(dead_code)]
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct CreatedPasskey {
    pub(crate) credential_id: Vec<u8>,
    pub(crate) credential_id_hex: String,
    pub(crate) client_data_json: String,
    pub(crate) attestation_object: Vec<u8>,
    pub(crate) authenticator_data: Vec<u8>,
    pub(crate) public_key_algorithm: i64,
    pub(crate) public_key_spki: Option<Vec<u8>>,
}

impl fmt::Debug for CreatedPasskey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CreatedPasskey")
            .field(
                "credential_id",
                &format_args!("<{} bytes>", self.credential_id.len()),
            )
            .field(
                "attestation_object",
                &format_args!("<{} bytes>", self.attestation_object.len()),
            )
            .field(
                "authenticator_data",
                &format_args!("<{} bytes>", self.authenticator_data.len()),
            )
            .field("public_key_algorithm", &self.public_key_algorithm)
            .field(
                "public_key_spki",
                &self
                    .public_key_spki
                    .as_ref()
                    .map(|bytes| format!("<{} bytes>", bytes.len())),
            )
            .finish()
    }
}

/// Output of signing a WebAuthn assertion (`navigator.credentials.get`).
#[allow(dead_code)]
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PasskeyAssertion {
    pub(crate) credential_id: Vec<u8>,
    pub(crate) credential_id_hex: String,
    pub(crate) client_data_json: String,
    pub(crate) authenticator_data: Vec<u8>,
    pub(crate) signature: Vec<u8>,
    pub(crate) user_handle: Option<Vec<u8>>,
}

impl fmt::Debug for PasskeyAssertion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PasskeyAssertion")
            .field(
                "credential_id",
                &format_args!("<{} bytes>", self.credential_id.len()),
            )
            .field(
                "authenticator_data",
                &format_args!("<{} bytes>", self.authenticator_data.len()),
            )
            .field(
                "signature",
                &format_args!("<{} bytes>", self.signature.len()),
            )
            .field(
                "user_handle",
                &self
                    .user_handle
                    .as_ref()
                    .map(|bytes| format!("<{} bytes>", bytes.len())),
            )
            .finish()
    }
}

enum DesktopBackend {
    Memory(MemoryBackend),
    #[cfg(target_os = "macos")]
    Keychain(KeychainPasskeyBackend),
}

impl DesktopBackend {
    fn is_persistent(&self) -> bool {
        match self {
            Self::Memory(_) => false,
            #[cfg(target_os = "macos")]
            Self::Keychain(_) => true,
        }
    }
}

impl PasskeyBackend for DesktopBackend {
    fn put(&self, record: &PasskeyRecord) -> Result<SaveOutcome, PasskeyError> {
        match self {
            Self::Memory(backend) => backend.put(record),
            #[cfg(target_os = "macos")]
            Self::Keychain(backend) => backend.put(record),
        }
    }

    fn add(&self, record: &PasskeyRecord) -> Result<AddOutcome, PasskeyError> {
        match self {
            Self::Memory(backend) => backend.add(record),
            #[cfg(target_os = "macos")]
            Self::Keychain(backend) => backend.add(record),
        }
    }

    fn get(&self, key: &PasskeyKey) -> Result<Option<PasskeyRecord>, PasskeyError> {
        match self {
            Self::Memory(backend) => backend.get(key),
            #[cfg(target_os = "macos")]
            Self::Keychain(backend) => backend.get(key),
        }
    }

    fn set_counter(&self, key: &PasskeyKey, counter: u32) -> Result<bool, PasskeyError> {
        match self {
            Self::Memory(backend) => backend.set_counter(key, counter),
            #[cfg(target_os = "macos")]
            Self::Keychain(backend) => backend.set_counter(key, counter),
        }
    }

    fn delete(&self, key: &PasskeyKey) -> Result<bool, PasskeyError> {
        match self {
            Self::Memory(backend) => backend.delete(key),
            #[cfg(target_os = "macos")]
            Self::Keychain(backend) => backend.delete(key),
        }
    }

    fn list(&self) -> Result<Vec<StorePasskeySummary>, PasskeyError> {
        match self {
            Self::Memory(backend) => backend.list(),
            #[cfg(target_os = "macos")]
            Self::Keychain(backend) => backend.list(),
        }
    }

    fn stored_keys(&self) -> Result<Vec<PasskeyKey>, PasskeyError> {
        match self {
            Self::Memory(backend) => backend.stored_keys(),
            #[cfg(target_os = "macos")]
            Self::Keychain(backend) => backend.stored_keys(),
        }
    }
}

/// Verifier connecting `BuiltInAuthenticator` and `PasskeyStore` to the desktop platform.
///
/// Interactive macOS runs authenticate via `LocalAuthentication` (Touch ID or login password);
/// automated, private, Linux, and test runs approve in-process without showing a system dialog.
struct DesktopUserVerifier {
    interactive: bool,
    cancelled: AtomicBool,
}

impl DesktopUserVerifier {
    fn new(interactive: bool) -> Self {
        Self {
            interactive,
            cancelled: AtomicBool::new(false),
        }
    }
}

impl UserVerifier for DesktopUserVerifier {
    fn capabilities(&self) -> VerifierCapabilities {
        #[cfg(target_os = "macos")]
        if self.interactive {
            return VerifierCapabilities {
                presence: true,
                verification: Some(macos_auth::can_verify()),
            };
        }
        let _ = self.interactive;
        VerifierCapabilities {
            presence: true,
            verification: Some(true),
        }
    }

    fn verify(&self, request: &VerificationRequest) -> Result<Verification, PasskeyError> {
        if self.cancelled.swap(false, Ordering::SeqCst) {
            return Err(PasskeyError::Cancelled);
        }
        #[cfg(target_os = "macos")]
        if self.interactive {
            if !request.require_verification {
                return Ok(Verification {
                    presence: true,
                    verification: false,
                });
            }
            let reason = verification_reason(request);
            let verified = macos_auth::verify(&reason);
            return Ok(Verification {
                presence: verified,
                verification: verified,
            });
        }
        let _ = request;
        Ok(Verification {
            presence: true,
            verification: true,
        })
    }

    fn choose_passkey(
        &self,
        _origin: &str,
        candidates: &[StorePasskeySummary],
    ) -> Result<Option<usize>, PasskeyError> {
        if self.cancelled.swap(false, Ordering::SeqCst) {
            return Err(PasskeyError::Cancelled);
        }
        // `PasskeyStore` returns candidates newest first; pick the most recently created passkey.
        Ok((!candidates.is_empty()).then_some(0))
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}

/// One-shot verifier passed to `mercury_passkeys::cxf::export_cxf` after `PasskeyService` has
/// already verified the user for the export (avoiding prompting Touch ID once per passkey).
struct ExportPreVerified;

impl UserVerifier for ExportPreVerified {
    fn capabilities(&self) -> VerifierCapabilities {
        VerifierCapabilities {
            presence: true,
            verification: Some(true),
        }
    }

    fn verify(&self, request: &VerificationRequest) -> Result<Verification, PasskeyError> {
        if matches!(request.purpose, VerificationPurpose::ExportPasskeys { .. }) {
            Ok(Verification {
                presence: true,
                verification: true,
            })
        } else {
            Err(PasskeyError::NotAllowed)
        }
    }

    fn choose_passkey(
        &self,
        _origin: &str,
        _candidates: &[StorePasskeySummary],
    ) -> Result<Option<usize>, PasskeyError> {
        Err(PasskeyError::NotAllowed)
    }
}

#[cfg(target_os = "macos")]
fn verification_reason(request: &VerificationRequest) -> String {
    match &request.purpose {
        VerificationPurpose::CreatePasskey { rp, .. } => {
            format!("create a passkey for {}", rp.id)
        }
        VerificationPurpose::UsePasskey(summary) => {
            format!("sign in with your passkey for {}", summary.key.rp_id)
        }
        VerificationPurpose::ExcludedPasskeyFound(summary) => {
            format!("confirm passkey status for {}", summary.key.rp_id)
        }
        VerificationPurpose::NoPasskeyFound { rp_id } => {
            format!("check saved passkeys for {rp_id}")
        }
        VerificationPurpose::ExportPasskeys { count } => {
            if *count == 1 {
                "export 1 saved passkey".to_owned()
            } else {
                format!("export {count} saved passkeys")
            }
        }
        VerificationPurpose::DeletePasskeys { count } => match count {
            Some(1) => "delete a saved passkey".to_owned(),
            Some(n) => format!("delete {n} saved passkeys"),
            None => "delete saved passkeys".to_owned(),
        },
    }
}

#[cfg(target_os = "macos")]
mod macos_auth {
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2_foundation::NSString;

    #[link(name = "LocalAuthentication", kind = "framework")]
    unsafe extern "C" {}

    /// `LAPolicyDeviceOwnerAuthentication`: biometrics or login password fallback.
    const DEVICE_OWNER_AUTHENTICATION: isize = 2;
    const AUTH_TIMEOUT: Duration = Duration::from_secs(120);

    pub(super) fn can_verify() -> bool {
        let Some(class) = AnyClass::get(c"LAContext") else {
            return false;
        };
        // SAFETY: `+new` returns an owned `LAContext`.
        let context: Retained<AnyObject> = unsafe { msg_send![class, new] };
        let mut error: *mut AnyObject = std::ptr::null_mut();
        // SAFETY: `canEvaluatePolicy:error:` takes `LAPolicy` and `NSError **`.
        let can: Bool = unsafe {
            msg_send![&*context, canEvaluatePolicy: DEVICE_OWNER_AUTHENTICATION, error: &mut error]
        };
        can.as_bool()
    }

    pub(super) fn verify(reason: &str) -> bool {
        let Some(class) = AnyClass::get(c"LAContext") else {
            log::warn!("passkeys: LocalAuthentication is not available");
            return false;
        };
        // SAFETY: `+new` returns an owned `LAContext`.
        let context: Retained<AnyObject> = unsafe { msg_send![class, new] };
        let mut error: *mut AnyObject = std::ptr::null_mut();
        // SAFETY: `canEvaluatePolicy:error:` takes `LAPolicy` and `NSError **`.
        let can: Bool = unsafe {
            msg_send![&*context, canEvaluatePolicy: DEVICE_OWNER_AUTHENTICATION, error: &mut error]
        };
        if !can.as_bool() {
            log::info!("passkeys: this Mac cannot authenticate its user");
            return false;
        }

        let (sender, receiver) = mpsc::channel::<bool>();
        let sender = Arc::new(Mutex::new(Some(sender)));
        let reply = RcBlock::new(move |success: Bool, _error: *mut AnyObject| {
            if let Ok(mut slot) = sender.lock()
                && let Some(tx) = slot.take()
            {
                let _ = tx.send(success.as_bool());
            }
        });
        let localized_reason = NSString::from_str(reason);
        // SAFETY: `evaluatePolicy:localizedReason:reply:` copies the reply block and invokes it
        // once on a private queue; `context` stays alive until `receiver` completes.
        let _: () = unsafe {
            msg_send![
                &*context,
                evaluatePolicy: DEVICE_OWNER_AUTHENTICATION,
                localizedReason: &*localized_reason,
                reply: &*reply
            ]
        };
        match receiver.recv_timeout(AUTH_TIMEOUT) {
            Ok(allowed) => allowed,
            Err(_) => {
                // SAFETY: `invalidate` cancels any pending authentication prompt on `LAContext`.
                let _: () = unsafe { msg_send![&*context, invalidate] };
                false
            }
        }
    }
}

/// Desktop passkey manager holding the store, user verifier, and built-in ES256 authenticator.
pub(crate) struct PasskeyService {
    store: Arc<PasskeyStore<DesktopBackend>>,
    verifier: Arc<DesktopUserVerifier>,
    authenticator: BuiltInAuthenticator<DesktopBackend>,
}

#[allow(dead_code)]
impl PasskeyService {
    /// Builds a passkey service using macOS Keychain on interactive non-private macOS runs,
    /// and an in-memory backend on automated, private, or non-macOS runs.
    pub(crate) fn new(automated: bool, private: bool) -> Result<Self, String> {
        let interactive = !automated && !private;
        #[cfg(target_os = "macos")]
        let backend = if interactive {
            DesktopBackend::Keychain(KeychainPasskeyBackend::login())
        } else {
            DesktopBackend::Memory(MemoryBackend::new())
        };
        #[cfg(not(target_os = "macos"))]
        let backend = {
            let _ = interactive;
            DesktopBackend::Memory(MemoryBackend::new())
        };

        let persistent = backend.is_persistent();
        let store = Arc::new(PasskeyStore::new(backend));
        let verifier = Arc::new(DesktopUserVerifier::new(persistent));
        let authenticator = BuiltInAuthenticator::new(Arc::clone(&store), verifier.clone())
            .map_err(|error| error.to_string())?;
        Ok(Self {
            store,
            verifier,
            authenticator,
        })
    }

    /// An in-memory passkey service that never touches the OS keychain or shows prompts.
    #[cfg(test)]
    pub(crate) fn in_memory() -> Result<Self, String> {
        Self::new(true, false)
    }

    /// Whether passkeys are stored persistently in the OS keychain.
    pub(crate) fn is_persistent(&self) -> bool {
        self.store.backend().is_persistent()
    }

    /// Lists all saved passkeys without reading any private key material.
    pub(crate) fn list_passkeys(&self) -> Result<Vec<PasskeySummary>, String> {
        self.store
            .all()
            .map(|items| items.into_iter().map(PasskeySummary::from).collect())
            .map_err(|error| error.to_string())
    }

    /// Deletes the passkey matching `(rp_id, credential_id_hex)`.
    pub(crate) fn delete_passkey(
        &self,
        rp_id: &str,
        credential_id_hex: &str,
    ) -> Result<(), String> {
        let credential_id =
            decode_hex(credential_id_hex).ok_or_else(|| "invalid credential id hex".to_owned())?;
        if credential_id.is_empty() {
            return Err("credential id must not be empty".to_owned());
        }
        let key = PasskeyKey {
            rp_id: rp_id.to_owned(),
            credential_id,
        };
        match self.store.remove(&key, self.verifier.as_ref()) {
            Ok(true) => Ok(()),
            Ok(false) => Err(PasskeyError::NotFound.to_string()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Creates and stores a new ES256 passkey using the built-in software authenticator.
    pub(crate) fn create_passkey(
        &self,
        rp_id: &str,
        origin: &str,
        user_id: &[u8],
        user_name: &str,
        user_display_name: &str,
        challenge: &[u8],
    ) -> Result<CreatedPasskey, String> {
        let (client_data_json, client_data_hash) =
            build_client_data("webauthn.create", origin, challenge);
        let request = CreateRequest {
            origin: origin.to_owned(),
            rp: RelyingParty {
                id: rp_id.to_owned(),
                name: Some(rp_id.to_owned()),
            },
            user: UserEntity {
                id: user_id.to_vec(),
                name: user_name.to_owned(),
                display_name: user_display_name.to_owned(),
            },
            client_data_hash,
            algorithms: vec![COSE_ES256],
            exclude: Vec::new(),
            resident_key: ResidentKey::Required,
            user_verification: UserVerification::Preferred,
            timeout_ms: None,
        };
        let response = self
            .authenticator
            .make_credential(&request)
            .map_err(|error| error.to_string())?;
        let credential_id_hex = encode_hex_lower(&response.credential_id);
        Ok(CreatedPasskey {
            credential_id: response.credential_id,
            credential_id_hex,
            client_data_json,
            attestation_object: response.attestation_object,
            authenticator_data: response.authenticator_data,
            public_key_algorithm: response.public_key_algorithm,
            public_key_spki: response.public_key_spki,
        })
    }

    /// Signs a WebAuthn assertion for `rp_id` / `origin` using a stored passkey.
    pub(crate) fn assert_passkey(
        &self,
        rp_id: &str,
        origin: &str,
        challenge: &[u8],
    ) -> Result<PasskeyAssertion, String> {
        let (client_data_json, client_data_hash) =
            build_client_data("webauthn.get", origin, challenge);
        let request = AssertRequest {
            origin: origin.to_owned(),
            rp_id: rp_id.to_owned(),
            client_data_hash,
            allow: Vec::new(),
            user_verification: UserVerification::Preferred,
            timeout_ms: None,
        };
        let response = self
            .authenticator
            .get_assertion(&request)
            .map_err(|error| error.to_string())?;
        let credential_id_hex = encode_hex_lower(&response.credential_id);
        Ok(PasskeyAssertion {
            credential_id: response.credential_id,
            credential_id_hex,
            client_data_json,
            authenticator_data: response.authenticator_data,
            signature: response.signature,
            user_handle: response.user_handle,
        })
    }

    /// Exports all stored passkeys as a FIDO Credential Exchange Format (CXF 1.0) JSON document.
    ///
    /// Prompts user verification once before reading any private key material.
    pub(crate) fn export_cxf(&self) -> Result<String, String> {
        let summaries = self.store.all().map_err(|error| error.to_string())?;
        let verification = self
            .verifier
            .verify(&VerificationRequest {
                origin: String::new(),
                purpose: VerificationPurpose::ExportPasskeys {
                    count: summaries.len(),
                },
                require_presence: true,
                require_verification: true,
            })
            .map_err(|error| error.to_string())?;
        if !(verification.presence && verification.verification) {
            return Err(PasskeyError::NotAllowed.to_string());
        }

        let mut records = Vec::with_capacity(summaries.len());
        for summary in &summaries {
            if let Some(record) = self
                .store
                .backend()
                .get(&summary.key)
                .map_err(|error| error.to_string())?
            {
                records.push(record);
            }
        }
        let exported = cxf_export(
            &records,
            ExportAcknowledgement::PrivateKeysInClear,
            now_unix_secs(),
            &ExportPreVerified,
        )
        .map_err(|error| error.to_string())?;
        std::str::from_utf8(exported.as_bytes())
            .map(str::to_owned)
            .map_err(|_| "exported CXF document is not valid UTF-8".to_owned())
    }

    /// Imports passkeys from a CXF 1.0 JSON document without overwriting existing credentials.
    /// Returns the number of newly saved passkeys.
    pub(crate) fn import_cxf(&self, json: &str) -> Result<usize, String> {
        let imported = cxf_import(json.as_bytes()).map_err(|error| error.to_string())?;
        let outcome = self
            .store
            .import(&imported.records)
            .map_err(|error| error.to_string())?;
        Ok(outcome.saved)
    }
}

thread_local! {
    static STATE: RefCell<Option<PasskeyService>> = const { RefCell::new(None) };
}

fn with_service<R>(
    operation: impl FnOnce(&PasskeyService) -> Result<R, String>,
) -> Result<R, String> {
    STATE.with(|state| {
        let guard = state.borrow();
        let service = guard
            .as_ref()
            .ok_or_else(|| "passkey service is not installed".to_owned())?;
        operation(service)
    })
}

/// Initializes the thread-local desktop passkey service.
#[allow(dead_code)]
pub(crate) fn install(automated: bool, private: bool) {
    match PasskeyService::new(automated, private) {
        Ok(service) => {
            log::info!(
                "passkeys: initialized ({})",
                if service.is_persistent() {
                    "login keychain"
                } else {
                    "in-memory session"
                }
            );
            STATE.with(|state| {
                *state.borrow_mut() = Some(service);
            });
        }
        Err(error) => {
            log::error!("passkeys: failed to initialize passkey service: {error}");
            STATE.with(|state| {
                *state.borrow_mut() = None;
            });
        }
    }
}

/// Whether the installed passkey service persists passkeys in the system keychain.
#[allow(dead_code)]
pub(crate) fn is_persistent() -> bool {
    STATE.with(|state| {
        state
            .borrow()
            .as_ref()
            .is_some_and(PasskeyService::is_persistent)
    })
}

/// Lists every saved passkey without exposing private keys.
#[allow(dead_code)]
pub(crate) fn list_passkeys() -> Result<Vec<PasskeySummary>, String> {
    with_service(PasskeyService::list_passkeys)
}

/// Deletes a saved passkey by relying party id and lowercase/uppercase hex credential id.
#[allow(dead_code)]
pub(crate) fn delete_passkey(rp_id: &str, credential_id_hex: &str) -> Result<(), String> {
    with_service(|service| service.delete_passkey(rp_id, credential_id_hex))
}

/// Creates a new ES256 passkey and stores it in the active backend.
#[allow(dead_code)]
pub(crate) fn create_passkey(
    rp_id: &str,
    origin: &str,
    user_id: &[u8],
    user_name: &str,
    user_display_name: &str,
    challenge: &[u8],
) -> Result<CreatedPasskey, String> {
    with_service(|service| {
        service.create_passkey(
            rp_id,
            origin,
            user_id,
            user_name,
            user_display_name,
            challenge,
        )
    })
}

/// Produces a WebAuthn assertion signed by a stored passkey for `rp_id`.
#[allow(dead_code)]
pub(crate) fn assert_passkey(
    rp_id: &str,
    origin: &str,
    challenge: &[u8],
) -> Result<PasskeyAssertion, String> {
    with_service(|service| service.assert_passkey(rp_id, origin, challenge))
}

/// Exports saved passkeys in FIDO Credential Exchange Format (CXF 1.0).
#[allow(dead_code)]
pub(crate) fn export_cxf() -> Result<String, String> {
    with_service(PasskeyService::export_cxf)
}

/// Imports passkeys from a CXF 1.0 JSON string; returns the count of newly imported passkeys.
#[allow(dead_code)]
pub(crate) fn import_cxf(json: &str) -> Result<usize, String> {
    with_service(|service| service.import_cxf(json))
}

// ---- WebAuthn clientDataJSON, SHA-256, encoding, and UTC date helpers ----------------------------

fn build_client_data(kind: &str, origin: &str, challenge: &[u8]) -> (String, [u8; 32]) {
    let client_data_json = json!({
        "type": kind,
        "challenge": encode_base64url_nopad(challenge),
        "origin": origin,
        "crossOrigin": false,
    })
    .to_string();
    let hash = sha256(client_data_json.as_bytes());
    (client_data_json, hash)
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn format_utc_date(timestamp_ms: i64) -> String {
    let secs = timestamp_ms.div_euclid(1_000);
    let days = secs.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Converts days since 1970-01-01 to proleptic Gregorian `(year, month, day)` (Howard Hinnant's
/// `civil_from_days` algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day)
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let nibble = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = nibble(pair[0])?;
        let lo = nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn encode_base64url_nopad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(char::from(TABLE[((triple >> 18) & 0x3f) as usize]));
        out.push(char::from(TABLE[((triple >> 12) & 0x3f) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(TABLE[((triple >> 6) & 0x3f) as usize]));
        }
        if chunk.len() > 2 {
            out.push(char::from(TABLE[(triple & 0x3f) as usize]));
        }
    }
    out
}

/// FIPS 180-4 SHA-256 for hashing `clientDataJSON`.
fn sha256(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((input.len() + 9).next_multiple_of(64));
    padded.extend_from_slice(input);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for block in padded.as_chunks::<64>().0 {
        for (index, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[index] = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for (&k, &word) in K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automated_and_private_runs_never_use_persistent_keychain() {
        install(true, false);
        assert!(!is_persistent());

        install(false, true);
        assert!(!is_persistent());

        install(true, true);
        assert!(!is_persistent());
    }

    #[test]
    fn create_list_assert_and_delete_round_trip() {
        install(true, false);
        assert!(list_passkeys().expect("initial list").is_empty());

        let created = create_passkey(
            "example.com",
            "https://example.com",
            b"user-handle-1",
            "alice@example.com",
            "Alice Example",
            b"registration-challenge",
        )
        .expect("create passkey");
        assert_eq!(created.credential_id.len(), 32);
        assert_eq!(created.credential_id_hex.len(), 64);
        assert_eq!(created.public_key_algorithm, COSE_ES256);
        assert!(created.public_key_spki.is_some());
        assert!(!created.attestation_object.is_empty());
        assert!(created.client_data_json.contains("\"webauthn.create\""));

        let listed = list_passkeys().expect("list after create");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].rp_id, "example.com");
        assert_eq!(listed[0].user_name, "alice@example.com");
        assert_eq!(listed[0].display_name, "Alice Example");
        assert_eq!(listed[0].credential_id_hex, created.credential_id_hex);
        assert!(!listed[0].created_at.is_empty());

        let assertion = assert_passkey("example.com", "https://example.com", b"login-challenge")
            .expect("assert passkey");
        assert_eq!(assertion.credential_id, created.credential_id);
        assert_eq!(assertion.credential_id_hex, created.credential_id_hex);
        assert_eq!(
            assertion.user_handle.as_deref(),
            Some(&b"user-handle-1"[..])
        );
        assert!(!assertion.signature.is_empty());
        assert!(assertion.client_data_json.contains("\"webauthn.get\""));

        delete_passkey("example.com", &created.credential_id_hex).expect("delete passkey");
        assert!(list_passkeys().expect("list after delete").is_empty());

        let err = assert_passkey("example.com", "https://example.com", b"after-delete")
            .expect_err("deleted passkey must not assert");
        assert!(err.contains("no matching passkey"), "{err}");
    }

    #[test]
    fn cxf_export_and_import_round_trip_preserves_signing_key() {
        install(true, false);
        let created = create_passkey(
            "vault.example",
            "https://vault.example",
            b"uid-42",
            "bob",
            "Bob",
            b"create-challenge",
        )
        .expect("create passkey");

        let exported_json = export_cxf().expect("export cxf");
        assert!(exported_json.contains("vault.example"));
        assert!(exported_json.contains("Mercury Browser"));

        // Install a fresh in-memory service and import the exported CXF document.
        install(true, false);
        assert!(list_passkeys().expect("empty fresh store").is_empty());

        let saved = import_cxf(&exported_json).expect("import cxf");
        assert_eq!(saved, 1);

        // Re-importing the same file skips duplicates rather than overwriting.
        let duplicate_saved = import_cxf(&exported_json).expect("re-import cxf");
        assert_eq!(duplicate_saved, 0);

        let listed = list_passkeys().expect("list after import");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].rp_id, "vault.example");
        assert_eq!(listed[0].user_name, "bob");
        assert_eq!(listed[0].credential_id_hex, created.credential_id_hex);

        // The imported private key signs assertions normally.
        let assertion = assert_passkey("vault.example", "https://vault.example", b"sign-in")
            .expect("assert imported passkey");
        assert_eq!(assertion.credential_id, created.credential_id);
        assert!(!assertion.signature.is_empty());
    }

    #[test]
    fn origin_mismatch_and_bad_hex_are_refused() {
        install(true, false);
        let err = create_passkey(
            "bank.example",
            "https://evil.example",
            b"uid-1",
            "alice",
            "Alice",
            b"challenge",
        )
        .expect_err("origin mismatch must fail");
        assert!(err.contains("origin"), "{err}");
        assert!(list_passkeys().expect("list").is_empty());

        assert!(delete_passkey("bank.example", "not-hex").is_err());
        assert!(delete_passkey("bank.example", "abc").is_err());
        assert!(delete_passkey("bank.example", "").is_err());
        assert!(import_cxf("not valid json").is_err());
    }

    #[test]
    fn debug_output_never_reveals_user_names_or_credential_bytes() {
        let service = PasskeyService::in_memory().expect("service");
        let created = service
            .create_passkey(
                "example.com",
                "https://example.com",
                b"secret-handle",
                "alice-secret-name",
                "Alice Secret Display",
                b"challenge",
            )
            .expect("create");
        let listed = service.list_passkeys().expect("list");
        let assertion = service
            .assert_passkey("example.com", "https://example.com", b"challenge")
            .expect("assert");

        let debug_text = format!("{listed:?}\n{created:?}\n{assertion:?}");
        assert!(!debug_text.contains("alice-secret-name"));
        assert!(!debug_text.contains("Alice Secret Display"));
        assert!(!debug_text.contains(&created.credential_id_hex));
    }

    #[test]
    fn sha256_matches_standard_test_vectors() {
        assert_eq!(
            encode_hex_lower(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            encode_hex_lower(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            encode_hex_lower(&sha256(b"example.com")),
            "a379a6f6eeafb9a55e378c118034e2751e682fab9f2d30ab13d2125586ce1947"
        );
    }

    #[test]
    fn utc_date_formatting_handles_epoch_and_leap_day() {
        assert_eq!(format_utc_date(0), "1970-01-01");
        assert_eq!(format_utc_date(1_709_208_000_000), "2024-02-29");
        assert_eq!(format_utc_date(1_794_777_389_000), "2026-11-15");
    }
}
