// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: storage keys for third-party contexts (EC8, net-2 lane, decision N2-D5). A new Mercury file, written
// from the HTML storage-key standard and the net-2 spec; nothing in it is copied from Servo or another project.
// Design references (ideas only, no code): Firefox `OriginAttributes.partitionKey` / `StoragePrincipalHelper`
// (MPL-2.0) and Chromium's storage key. The hooks are in `lib.rs`, `servo-storage/webstorage/mod.rs` and
// `servo-script/dom/globalscope/mercury_storage_key.rs`; `MERCURY.md` lists them.

//! Storage keys: the origin an embedded site's storage is kept under, so that `localStorage`, IndexedDB, Cache
//! Storage, BroadcastChannel and SharedWorker of one third party are separate per top-level site.
//!
//! Everything in the storage code is keyed by [`ImmutableOrigin`], so a third-party context gets a
//! **synthetic tuple origin** instead of a new key type: `scheme://<len>.<site>.<host>.partition.invalid:port`.
//! `len` is the byte length of the top-level site, so the encoding is unambiguous even when the site and the
//! host both contain dots. `partition.invalid` is reserved by RFC 2606 and never resolves, and no `http(s)`
//! page can have such a host, so a page cannot forge a partition by naming one: a document whose own host ends
//! in `partition.invalid` is a plain origin, and when it is embedded its origin is encoded again, nested.
//!
//! A first-party origin and an opaque origin are returned unchanged, so existing first-party data stays valid.

use servo_url::{Host, ImmutableOrigin};

/// The label that ends every synthetic partition host.
pub const PARTITION_SUFFIX: &str = "partition.invalid";

/// A decoded storage key: which top-level site a partition belongs to, and the embedded host it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartitionedOrigin {
    pub top_level_site: String,
    pub host: String,
}

/// The storage key of `origin` in a context whose top-level site is `top_level_site`.
///
/// `site_of_origin` is the site of `origin` (the registrable domain of its host, as the caller's public
/// suffix list gives it). The origin is returned unchanged when it is opaque, when it is first party
/// (its site is the top-level site) or when the top-level site is unknown (`None` or empty). A third-party
/// origin is encoded as `<len>.<top-level site>.<host>.partition.invalid`.
pub fn storage_origin(
    origin: &ImmutableOrigin,
    site_of_origin: &str,
    top_level_site: Option<&str>,
) -> ImmutableOrigin {
    let ImmutableOrigin::Tuple(scheme, host, port) = origin else {
        return origin.clone();
    };
    let Some(top_level_site) = top_level_site.filter(|site| !site.is_empty()) else {
        return origin.clone();
    };
    if site_of_origin == top_level_site {
        return origin.clone();
    }
    let host = host.to_string();
    let partition_host = format!(
        "{}.{}.{}.{}",
        top_level_site.len(),
        top_level_site,
        host,
        PARTITION_SUFFIX
    );
    ImmutableOrigin::Tuple(
        scheme.clone(),
        Host::Domain(partition_host),
        *port,
    )
}

/// The partition `origin` is a key of, if it is a synthetic storage key: the top-level site and the host it
/// was made for. A corrupt name (no leading length, a length that does not fit, no suffix) answers `None`, and
/// the origin is then treated as plain.
pub fn partition_of_origin(origin: &ImmutableOrigin) -> Option<PartitionedOrigin> {
    let ImmutableOrigin::Tuple(_, Host::Domain(domain), _) = origin else {
        return None;
    };
    let rest = domain.strip_suffix(PARTITION_SUFFIX)?.strip_suffix('.')?;
    let (len_label, rest) = rest.split_once('.')?;
    let site_len: usize = len_label.parse().ok()?;
    if site_len == 0 || site_len > rest.len() {
        return None;
    }
    let (top_level_site, rest) = rest.split_at(site_len);
    let host = rest.strip_prefix('.')?;
    if host.is_empty() {
        return None;
    }
    Some(PartitionedOrigin {
        top_level_site: top_level_site.to_owned(),
        host: host.to_owned(),
    })
}

/// Whether `origin` belongs to `site`: its own host's site is `site`, or it is a partition keyed by `site`.
/// `site_fn` is the caller's site function (the registrable domain of a host).
pub fn origin_belongs_to_site(
    origin: &ImmutableOrigin,
    site: &str,
    site_fn: &dyn Fn(&str) -> String,
) -> bool {
    if let Some(partition) = partition_of_origin(origin) {
        return partition.top_level_site == site ||
            partition.host == site ||
            site_of_host(&partition.host, site_fn) == site;
    }
    let ImmutableOrigin::Tuple(_, host, _) = origin else {
        return false;
    };
    match host {
        Host::Domain(domain) => site_fn(domain) == site,
        host => host.to_string() == site,
    }
}

// Mercury: the listing and site helpers below (EC11, net-2).
/// The site of a host string: an IP literal is its own site (the HTML site of an IP host is the host
/// itself), and a domain goes through `site_of_host`, the caller's public suffix list. Without the
/// IP arm, `reg_suffix("127.0.0.1")` is `"0.1"`, which is not the site the network partition key
/// holds (`"127.0.0.1"`), so an IP page would look third party to itself.
pub fn site_of_host(host: &str, site_of_host: &dyn Fn(&str) -> String) -> String {
    let bare = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    if bare.parse::<std::net::IpAddr>().is_ok() {
        // Kept as written: an IPv6 literal keeps its brackets, as `Host`'s text does.
        return host.to_ascii_lowercase();
    }
    site_of_host(host)
}

/// The site a stored origin descriptor is listed under, for the site-data listing: a plain origin
/// is its own site (an IP literal is itself), and a synthetic partition origin is the site of the
/// embedded host it holds. A partition keyed by a top-level site is still cleared by that site,
/// through [`origin_belongs_to_site`].
pub fn listed_site_of_origin(
    origin: &ImmutableOrigin,
    site_fn: &dyn Fn(&str) -> String,
) -> Option<String> {
    if let Some(partition) = partition_of_origin(origin) {
        return Some(site_of_host(&partition.host, site_fn));
    }
    match origin {
        ImmutableOrigin::Tuple(_, Host::Domain(domain), _) => Some(site_fn(domain)),
        ImmutableOrigin::Tuple(_, host, _) => Some(host.to_string().to_ascii_lowercase()),
        ImmutableOrigin::Opaque(_) => None,
    }
}
