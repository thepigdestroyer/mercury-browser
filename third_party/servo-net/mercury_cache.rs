// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: per-site clearing and persistence of the HTTP cache (EF11/EC11, net-2 lane). A new Mercury file,
// written from the net-2 spec and the shape of Servo PR #49033 (the store-at-exit message); nothing in it is
// copied from Servo or another project. The hooks are in `http_cache.rs`, `disk_cache.rs`,
// `resource_thread.rs` and `servo-net-traits/lib.rs`; `MERCURY.md` lists them.

//! The HTTP cache operations the shell needs but Servo 0.8 does not have: writing the memory cache to disk at
//! exit (EF11), and removing the entries of a site when its data is cleared (EC11).
//!
//! Servo 0.8 only writes an entry to disk when it is evicted from the memory cache, so a short session leaves
//! an empty disk cache. [`HttpCache::persist_to_disk`] stores every finished entry instead. Clearing matches
//! by the registrable domain of the entry's URL, as site clearing does, and removes the entry from both the
//! memory and the disk cache.

use log::info;
use net_traits::pub_domains::reg_suffix;
use servo_url::ServoUrl;

use crate::http_cache::{CacheEntry, CacheKey, HttpCache};

/// The site of a host: an IP literal is its own site (the network partition key keeps it as it
/// is), a domain is its registrable domain. Without the IP arm `reg_suffix("127.0.0.1")` is `"0.1"`.
// Mercury: IP hosts are their own site (EC11, net-2).
fn site_of_host(host: &str) -> String {
    let bare = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    if bare.parse::<std::net::IpAddr>().is_ok() {
        // Kept as written: an IPv6 literal keeps its brackets.
        return host.to_ascii_lowercase();
    }
    reg_suffix(host).to_ascii_lowercase()
}

/// Whether `url` belongs to one of `sites`: its host's site is one of them.
fn url_belongs_to_sites(url: &ServoUrl, sites: &[String]) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let site = site_of_host(host);
    sites
        .iter()
        .any(|wanted| wanted.eq_ignore_ascii_case(&site))
}

impl HttpCache {
    /// Removes the memory and disk entries of `sites` (EC11).
    // Public because the integration tests in tests/ are a separate crate.
    pub async fn clear_for_sites(&self, sites: &[String]) {
        let keys: Vec<CacheKey> = self
            .entries
            .iter()
            .filter(|(key, _)| url_belongs_to_sites(key.url(), sites))
            .map(|(key, _)| key)
            .collect();
        for key in keys {
            self.entries.remove(&key);
        }
        if let Some(disk_cache) = &self.disk_cache {
            disk_cache
                .remove_where(&|key: &CacheKey| url_belongs_to_sites(key.url(), sites))
                .await;
        }
    }

    /// Whether the disk cache holds an entry for `url`. For the tests: they read back what
    /// [`persist_to_disk`](Self::persist_to_disk) wrote without building a second `HttpCache`, which would
    /// race with the other tests on the process-wide disk-cache preference.
    #[cfg(feature = "test-util")]
    pub async fn disk_entry_exists_for_test(&self, url: ServoUrl) -> bool {
        let Some(disk_cache) = self.disk_cache.clone() else {
            return false;
        };
        disk_cache.get(CacheKey::from_url(url)).await.is_some()
    }

    /// Writes every entry of the memory cache to the disk cache (EF11). A no-op without a disk cache.
    // Public because the integration tests in tests/ are a separate crate.
    pub async fn persist_to_disk(&self) {
        let Some(disk_cache) = self.disk_cache.clone() else {
            return;
        };
        let entries: Vec<(CacheKey, CacheEntry)> = self
            .entries
            .iter()
            .map(|(key, entry)| (key, entry))
            .collect();
        info!(
            "Persisting {} HTTP cache entries to disk",
            entries.len()
        );
        disk_cache.store_all(entries).await;
    }
}
