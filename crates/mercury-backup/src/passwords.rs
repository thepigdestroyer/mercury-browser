// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Saved logins in and out of a backup, through `mercury-passwords`.
//!
//! Logins are read from the backend the caller passes (the Keychain in the browser,
//! [`MemoryBackend`] in tests) only when the user set a backup password, and are written in
//! the Chrome CSV format the password manager already exports. The CSV holds every password
//! in clear text, so it lives inside the encrypted payload and its buffer is wiped when
//! dropped.

use mercury_passwords::{
    CsvSkipped, LoginKey, Origin, Password, SecretBackend, parse_logins_csv, write_logins_csv,
};
use zeroize::Zeroizing;

use crate::error::BackupError;

/// Reads every saved login, with its password, and writes the password manager's CSV.
///
/// Fails rather than skipping a login whose password cannot be read, so a backup never
/// silently loses one.
pub fn export_logins(backend: &dyn SecretBackend) -> Result<Zeroizing<String>, BackupError> {
    let summaries = backend.list()?;
    let mut logins: Vec<(LoginKey, Password)> = Vec::with_capacity(summaries.len());
    for summary in summaries {
        let password = backend
            .get(&summary.key)?
            .ok_or(BackupError::Damaged("a listed login has no password"))?;
        logins.push((summary.key, password));
    }
    let pairs = logins.iter().map(|(key, password)| (key, password));
    Ok(write_logins_csv(pairs))
}

/// What [`import_logins`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginImport {
    /// Logins saved into the backend.
    pub imported: usize,
    /// Rows that were not saved, with their line and a reason (never a field value).
    pub skipped: Vec<CsvSkipped>,
}

/// Reads a login CSV and saves every row into `backend`.
///
/// A row with a realm becomes an HTTP-authentication login; every other row is a form
/// login. Rows the reader refuses are returned in [`LoginImport::skipped`].
pub fn import_logins(text: &str, backend: &dyn SecretBackend) -> Result<LoginImport, BackupError> {
    let parsed = parse_logins_csv(text)?;
    let mut imported = 0;
    for login in parsed.logins {
        let origin = Origin::parse(&login.url)?;
        let key = match login.http_realm.as_deref() {
            Some(realm) if !realm.is_empty() => {
                LoginKey::http_auth(origin, realm, login.username.clone())
            }
            _ => LoginKey::form(origin, login.username.clone()),
        };
        backend.put(&key, &login.password)?;
        imported += 1;
    }
    Ok(LoginImport {
        imported,
        skipped: parsed.skipped,
    })
}

#[cfg(test)]
mod tests {
    use mercury_passwords::{LoginKind, MemoryBackend, PasswordError, SaveOutcome};

    use super::*;

    fn login(backend: &MemoryBackend, url: &str, username: &str, password: &str) {
        let key = LoginKey::form(
            Origin::parse(url).expect("a valid origin"),
            username.to_owned(),
        );
        assert_eq!(
            backend
                .put(&key, &Password::new(password.to_owned()))
                .expect("the login"),
            SaveOutcome::Created
        );
    }

    #[test]
    fn an_empty_store_exports_only_the_header() {
        let backend = MemoryBackend::new();

        let csv = export_logins(&backend).expect("the export");

        assert_eq!(csv.as_str(), "name,url,username,password,note\n");
    }

    #[test]
    fn logins_round_trip_through_a_backup_csv() {
        let source = MemoryBackend::new();
        login(
            &source,
            "https://example.com",
            "alice",
            "s3cret, with comma",
        );
        login(&source, "https://other.example", "", "pa\"ss");
        let csv = export_logins(&source).expect("the export");

        let target = MemoryBackend::new();
        let imported = import_logins(&csv, &target).expect("the import");

        assert_eq!(imported.imported, 2);
        assert!(imported.skipped.is_empty());
        let mut listed = target.list().expect("the target's logins");
        listed.sort_by(|a, b| a.key.origin.cmp(&b.key.origin));
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].key.origin.as_str(), "https://example.com");
        assert_eq!(listed[0].key.username, "alice");
        assert_eq!(
            target
                .get(&listed[0].key)
                .expect("the password")
                .expect("a password")
                .expose(),
            "s3cret, with comma"
        );
        assert_eq!(listed[1].key.username, "");
        assert_eq!(
            target
                .get(&listed[1].key)
                .expect("the password")
                .expect("a password")
                .expose(),
            "pa\"ss"
        );
    }

    #[test]
    fn a_realm_row_becomes_an_http_auth_login() {
        let backend = MemoryBackend::new();
        let csv = "url,username,password,httpRealm,formActionOrigin,guid,timeCreated,\
                   timeLastUsed,timePasswordChanged\n\
                   https://example.com,alice,secret,Private Area,,guid,0,0,0\n";

        let imported = import_logins(csv, &backend).expect("the import");

        assert_eq!(imported.imported, 1);
        let listed = backend.list().expect("the login");
        assert_eq!(listed.len(), 1);
        assert!(matches!(
            &listed[0].key.kind,
            LoginKind::HttpAuth { realm } if realm == "Private Area"
        ));
    }

    #[test]
    fn bad_rows_are_skipped_and_reported() {
        let backend = MemoryBackend::new();
        let csv = "name,url,username,password,note\n\
                   good,https://example.com,alice,secret,\n\
                   bad,http://example.com,alice,secret,\n\
                   empty,https://example.com,alice,,\n";

        let imported = import_logins(csv, &backend).expect("the import");

        assert_eq!(imported.imported, 1);
        assert_eq!(imported.skipped.len(), 2);
        assert_eq!(imported.skipped[0].line, 3);
        assert_eq!(backend.list().expect("one login").len(), 1);
    }

    struct Refusing;

    impl SecretBackend for Refusing {
        fn put(&self, _: &LoginKey, _: &Password) -> Result<SaveOutcome, PasswordError> {
            Err(PasswordError::AccessDenied)
        }
        fn get(&self, _: &LoginKey) -> Result<Option<Password>, PasswordError> {
            Err(PasswordError::AccessDenied)
        }
        fn delete(&self, _: &LoginKey) -> Result<bool, PasswordError> {
            Err(PasswordError::AccessDenied)
        }
        fn list(&self) -> Result<Vec<mercury_passwords::LoginSummary>, PasswordError> {
            Err(PasswordError::AccessDenied)
        }
    }

    #[test]
    fn a_backend_that_refuses_fails_the_export() {
        assert!(matches!(
            export_logins(&Refusing),
            Err(BackupError::Passwords(_))
        ));
    }
}
