// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The relying party id rules of `validate_rp_id`: what a passkey may be bound to.

use mercury_passkeys::{
    AssertRequest, COSE_ES256, CreateRequest, RelyingParty, ResidentKey, UserEntity,
    UserVerification, validate_origin, validate_rp_id,
};

fn label(length: usize) -> String {
    "a".repeat(length)
}

#[test]
fn ordinary_host_names_are_accepted() {
    for rp_id in [
        "example.com",
        "a.b.example.co.uk",
        "localhost",
        "my_host.example",
        "xn--bcher-kva.example",
        "a-b.example",
    ] {
        assert!(validate_rp_id(rp_id).is_ok(), "{rp_id:?} must be accepted");
    }
}

#[test]
fn a_label_of_63_bytes_is_accepted_and_64_is_refused() {
    let longest = format!("{}.example.com", label(63));
    assert!(validate_rp_id(&longest).is_ok());
    let too_long = format!("{}.example.com", label(64));
    assert!(validate_rp_id(&too_long).is_err());
}

#[test]
fn a_total_of_253_bytes_is_accepted_and_254_is_refused() {
    let longest = format!("{}.{}.{}.{}", label(63), label(63), label(63), label(61));
    assert_eq!(longest.len(), 253);
    assert!(validate_rp_id(&longest).is_ok());
    let too_long = format!("{}.{}.{}.{}", label(63), label(63), label(63), label(62));
    assert_eq!(too_long.len(), 254);
    assert!(validate_rp_id(&too_long).is_err());
}

#[test]
fn ip_addresses_are_refused() {
    for rp_id in [
        "1.2.3.4",
        "127.0.0.1",
        "192.168.1.1",
        "0",
        "0x",
        "0x7f.0.0.1",
        "a.0x",
        "::1",
        "[::1]",
        "2001:db8::1",
    ] {
        assert!(validate_rp_id(rp_id).is_err(), "{rp_id:?} must be refused");
    }
}

#[test]
fn a_single_label_rp_id_is_refused_except_localhost() {
    for rp_id in ["com", "example", "co", "bank", "0x"] {
        assert!(validate_rp_id(rp_id).is_err(), "{rp_id:?} must be refused");
    }
    assert!(validate_rp_id("localhost").is_ok());
    assert!(validate_rp_id("example.com").is_ok());
}

// The stopgap: without the Public Suffix List a two-label id can still be a registry suffix, so
// the engine's CRED-1 check is the real fix. A single-label suffix is refused here already.
#[test]
fn a_public_suffix_is_refused_where_this_crate_can_recognise_it() {
    assert!(validate_origin("https://bank.com", "com").is_err());
    assert!(validate_rp_id("com").is_err());
    // Still accepted, and must stay the engine's job: `co.uk` is a public suffix.
    assert!(validate_rp_id("co.uk").is_ok());
    assert!(validate_origin("https://bank.co.uk", "co.uk").is_ok());
}

#[test]
fn a_leading_or_trailing_hyphen_in_a_label_is_refused() {
    for rp_id in [
        "-example.com",
        "example-.com",
        "example.-com",
        "example.com-",
    ] {
        assert!(validate_rp_id(rp_id).is_err(), "{rp_id:?} must be refused");
    }
}

#[test]
fn an_empty_label_is_refused() {
    for rp_id in ["", ".", ".example.com", "example.com.", "a..b"] {
        assert!(validate_rp_id(rp_id).is_err(), "{rp_id:?} must be refused");
    }
}

#[test]
fn uppercase_is_refused() {
    for rp_id in ["Example.com", "EXAMPLE.COM", "example.COM"] {
        assert!(validate_rp_id(rp_id).is_err(), "{rp_id:?} must be refused");
    }
}

#[test]
fn non_ascii_is_refused() {
    for rp_id in ["bücher.example", "例え.jp", "exämple.com"] {
        assert!(validate_rp_id(rp_id).is_err(), "{rp_id:?} must be refused");
    }
}

#[test]
fn bidi_controls_are_refused() {
    for rp_id in [
        "example\u{202E}moc.elpmaxe",
        "exa\u{2066}mple.com",
        "example\u{200B}.com",
    ] {
        assert!(validate_rp_id(rp_id).is_err(), "{rp_id:?} must be refused");
    }
}

#[test]
fn origin_binding_accepts_the_site_and_its_subdomains() {
    for (origin, rp_id) in [
        ("https://example.com", "example.com"),
        ("https://login.example.com", "example.com"),
        ("https://a.b.example.co.uk:8443", "example.co.uk"),
        ("https://example.com:8443", "example.com"),
        ("https://example.com/some/path?q=1#fragment", "example.com"),
        ("http://localhost:3000", "localhost"),
        ("http://app.localhost", "localhost"),
    ] {
        assert!(
            validate_origin(origin, rp_id).is_ok(),
            "{origin:?} may use {rp_id:?}"
        );
    }
}

#[test]
fn origin_binding_refuses_another_site() {
    for (origin, rp_id) in [
        ("https://evil.example", "bank.example"),
        ("https://bank.example.evil.example", "bank.example"),
        ("https://notbank.example", "bank.example"),
        ("https://example.com.evil.com", "example.com"),
        ("https://evil-example.com", "example.com"),
        ("https://example.com.", "example.com"),
    ] {
        assert!(
            validate_origin(origin, rp_id).is_err(),
            "{origin:?} must not use {rp_id:?}"
        );
    }
}

#[test]
fn origin_binding_refuses_a_non_secure_or_malformed_origin() {
    for origin in [
        "http://example.com",
        "ftp://example.com",
        "example.com",
        "",
        "https://",
        "https://user:password@example.com",
        "https://[::1]",
        "https://example.com:not-a-port",
        "https://127.0.0.1",
    ] {
        assert!(
            validate_origin(origin, "example.com").is_err(),
            "{origin:?} must be refused"
        );
    }
}

#[test]
fn origin_binding_refuses_a_non_canonical_origin() {
    for origin in [
        // A browser reads the backslash as `/`, so this is the host `evil.com`, not a subdomain.
        r"https://evil.com\.example.com",
        "https://example.com\\",
        "https://exa mple.com",
        "https://example .com",
        "https://example..com",
        "https://.example.com",
        "https://example.com.",
        "https://example.com:",
        "https://example%2ecom",
    ] {
        assert!(
            validate_origin(origin, "example.com").is_err(),
            "{origin:?} is not canonical and must be refused"
        );
    }
}

#[test]
fn origin_binding_also_applies_the_rp_id_rules() {
    assert!(validate_origin("https://example.com", "Example.com").is_err());
    assert!(validate_origin("https://example.com", "").is_err());
    assert!(validate_origin("https://example.com", "1.2.3.4").is_err());
}

fn create_request(origin: &str, rp_id: &str) -> CreateRequest {
    CreateRequest {
        origin: origin.to_owned(),
        rp: RelyingParty {
            id: rp_id.to_owned(),
            name: None,
        },
        user: UserEntity {
            id: b"user-1".to_vec(),
            name: "alice".to_owned(),
            display_name: "Alice".to_owned(),
        },
        client_data_hash: [1; 32],
        algorithms: vec![COSE_ES256],
        exclude: Vec::new(),
        resident_key: ResidentKey::Required,
        user_verification: UserVerification::Preferred,
        timeout_ms: None,
    }
}

fn assert_request(origin: &str, rp_id: &str) -> AssertRequest {
    AssertRequest {
        origin: origin.to_owned(),
        rp_id: rp_id.to_owned(),
        client_data_hash: [2; 32],
        allow: Vec::new(),
        user_verification: UserVerification::Preferred,
        timeout_ms: None,
    }
}

#[test]
fn create_request_checks_the_origin_against_the_rp_id() {
    assert!(
        create_request("https://login.example.com", "example.com")
            .validate_origin()
            .is_ok()
    );
    assert!(
        create_request("https://evil.example", "bank.example")
            .validate_origin()
            .is_err()
    );
    assert!(
        create_request("https://bank.com", "com")
            .validate_origin()
            .is_err()
    );
    assert!(
        create_request(r"https://evil.com\.example.com", "example.com")
            .validate_origin()
            .is_err()
    );
}

#[test]
fn assert_request_checks_the_origin_against_the_rp_id() {
    assert!(
        assert_request("https://login.example.com", "example.com")
            .validate_origin()
            .is_ok()
    );
    assert!(
        assert_request("https://bank.example.evil.example", "bank.example")
            .validate_origin()
            .is_err()
    );
    assert!(
        assert_request("https://evil.com", "com")
            .validate_origin()
            .is_err()
    );
    assert!(
        assert_request(r"https://evil.com\.example.com", "example.com")
            .validate_origin()
            .is_err()
    );
}
