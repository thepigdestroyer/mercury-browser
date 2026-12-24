// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: a preloaded HSTS entry that is itself a public suffix covers its subdomains (FU-5). This is a
// new Mercury file; nothing in it is copied from Servo or another project. The hook is in `hsts.rs`,
// `MERCURY.md` lists it.

//! The HSTS preload check for the host's ancestors above its registrable domain.
//!
//! Servo's `HstsPreloadList::is_host_secure` starts its walk at `reg_suffix(host)`, the public suffix
//! plus one label, and only adds labels from there. An entry that is itself a public suffix (`dev`,
//! `appspot.com`, ...) is therefore never looked at for a host below it: `dev` covers the bare host
//! `dev` only, and `http://example.dev/` is not upgraded. Chromium walks every parent down to the
//! last label, and so does Mercury's `hsts-preload` tool (`Preload::is_secure` in
//! `crates/mercury-devtools/src/hsts/fstmap.rs`). [`is_listed_above`] closes that gap for the
//! preload list; the walk at and below the registrable domain stays Servo's own.

/// Whether `map` lists a proper ancestor of `base_domain` (its parent, grandparent, ... down to the
/// last label) with include-subdomains set.
///
/// `base_domain` is the registrable domain of the host being checked, so every ancestor is a
/// suffix of the host but never the host itself; that is why the exact-host branch of Servo's rule
/// (`id % 2 == 1 || domain == host`) is just the parity check here. The ids in the FST map are
/// `2 * rank + include_subdomains`, so an odd id means the entry covers subdomains.
pub(crate) fn is_listed_above(map: &fst::Map<impl AsRef<[u8]>>, base_domain: &str) -> bool {
    // `reg_suffix` keeps a trailing dot (`pub_domains.rs`), so strip it: a fully-qualified host
    // must find its public-suffix ancestors like any other.
    let base_domain = base_domain.strip_suffix('.').unwrap_or(base_domain);
    let mut ancestor = base_domain.split_once('.').map(|(_, parent)| parent);
    while let Some(domain) = ancestor {
        if map.get(domain).is_some_and(|id| id % 2 == 1) {
            return true;
        }
        ancestor = domain.split_once('.').map(|(_, parent)| parent);
    }
    false
}

#[cfg(test)]
mod tests {
    use net::hsts::HstsPreloadList;

    /// A preload list from `(host, include_subdomains)` pairs, built with the shipped id scheme
    /// (`2 * rank + flag`, written in key order) so the parity rule reads it as Servo does.
    fn preload(entries: &[(&str, bool)]) -> HstsPreloadList {
        let mut entries = entries.to_vec();
        entries.sort();
        entries.dedup_by(|a, b| a.0 == b.0);
        let mut builder = fst::MapBuilder::memory();
        for (rank, (host, include_subdomains)) in entries.iter().enumerate() {
            let id = 2 * rank as u64 + u64::from(*include_subdomains);
            builder.insert(host, id).expect("keys in order");
        }
        let bytes = builder.into_inner().expect("finish the map");
        HstsPreloadList::from_preload(embedder_traits::resources::ResourceBytes::from_vec(bytes))
            .expect("a valid map")
    }

    #[test]
    fn a_listed_public_suffix_covers_its_subdomains() {
        let listed = preload(&[("dev", true)]);
        assert!(listed.is_host_secure("dev"), "the bare host");
        assert!(listed.is_host_secure("example.dev"), "one label below");
        assert!(listed.is_host_secure("a.b.dev"), "two labels below");

        // Without the flag an entry covers its exact host only, as at any other domain.
        let not_listed = preload(&[("dev", false)]);
        assert!(not_listed.is_host_secure("dev"));
        assert!(!not_listed.is_host_secure("example.dev"));
        assert!(!not_listed.is_host_secure("a.b.dev"));
    }

    #[test]
    fn a_multi_label_public_suffix_covers_its_subdomains() {
        // `appspot.com` is a public suffix, so the registrable domain of `foo.appspot.com` is
        // itself and the walk never reached the entry before.
        let listed = preload(&[("appspot.com", true)]);
        assert!(listed.is_host_secure("appspot.com"));
        assert!(listed.is_host_secure("foo.appspot.com"));
        assert!(listed.is_host_secure("a.b.appspot.com"));

        let not_listed = preload(&[("appspot.com", false)]);
        assert!(not_listed.is_host_secure("appspot.com"));
        assert!(!not_listed.is_host_secure("foo.appspot.com"));
    }

    #[test]
    fn a_trailing_dot_host_still_finds_its_public_suffix_ancestor() {
        // `reg_suffix` keeps a trailing dot (`pub_domains.rs`), so the walk must strip it or a
        // fully-qualified host like `example.dev.` never reaches the `dev` entry.
        let listed = preload(&[("dev", true)]);
        assert!(listed.is_host_secure("example.dev."), "one label below");
        assert!(listed.is_host_secure("a.b.dev."), "two labels below");
    }

    #[test]
    fn an_entry_two_levels_above_the_registrable_domain_covers_too() {
        // `a.b.example.co.uk` has the registrable domain `example.co.uk`, so the walk must visit
        // `co.uk` and then `uk`. An implementation that stops after one ancestor stops at `co.uk`.
        let listed = preload(&[("uk", true)]);
        assert!(listed.is_host_secure("a.b.example.co.uk"));
    }

    #[test]
    fn an_entry_above_the_registrable_domain_covers_too() {
        // Nothing in the list is above a TLD, but the rule is "every ancestor to the last label",
        // so a flagged `com` would cover every `.com` name (as it would in Chromium).
        let listed = preload(&[("com", true)]);
        assert!(listed.is_host_secure("example.com"));
        assert!(listed.is_host_secure("a.b.example.com"));

        let not_listed = preload(&[("com", false)]);
        assert!(not_listed.is_host_secure("com"));
        assert!(!not_listed.is_host_secure("example.com"));
    }

    #[test]
    fn ordinary_entries_keep_servos_behaviour() {
        let flagged = preload(&[("example.com", true)]);
        assert!(flagged.is_host_secure("example.com"));
        assert!(flagged.is_host_secure("a.b.example.com"));

        let exact = preload(&[("paypal.com", false), ("www.paypal.com", false)]);
        assert!(exact.is_host_secure("paypal.com"));
        assert!(exact.is_host_secure("www.paypal.com"));
        assert!(!exact.is_host_secure("login.paypal.com"));
        assert!(!exact.is_host_secure("sub.www.paypal.com"));
    }

    #[test]
    fn unrelated_hosts_are_not_secure() {
        let list = preload(&[("dev", true), ("appspot.com", true), ("example.org", true)]);
        for host in [
            "example.com",
            "notdev",
            "example.dev.org",
            "appspot.com.org",
        ] {
            assert!(!list.is_host_secure(host), "{host}");
        }
    }

    #[test]
    fn hsts_still_checks_the_ancestors_above_the_registrable_domain() {
        // A Servo upgrade or a merge that drops the hook would leave the gap silently open.
        let source = include_str!("hsts.rs");
        assert!(
            source.contains("mercury_hsts::is_listed_above"),
            "hsts.rs no longer calls mercury_hsts::is_listed_above (FU-5)"
        );
        assert!(
            source.contains("let base_domain = reg_suffix(host);"),
            "hsts.rs changed its walk start; re-check where the hook belongs"
        );
    }
}
