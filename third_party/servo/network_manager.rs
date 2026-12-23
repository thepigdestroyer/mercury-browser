/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::collections::HashSet;

use net_traits::ResourceThreads;
use servo_base::generic_channel;
use servo_constellation_traits::EmbedderToConstellationMessage;

use crate::proxies::ConstellationProxy;

#[derive(Clone, Debug, PartialEq)]
pub struct CacheEntry {
    key: String,
}

impl CacheEntry {
    pub fn new(key: String) -> Self {
        Self { key }
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

/// Provides APIs for managing network-related state.
///
/// `NetworkManager` is responsible for data owned by the networking layer,
/// such as the HTTP cache. This data is not considered site data and is
/// therefore intentionally separate from `SiteDataManager`.
pub struct NetworkManager {
    public_resource_threads: ResourceThreads,
    private_resource_threads: ResourceThreads,
    constellation_proxy: ConstellationProxy,
}

impl NetworkManager {
    pub(crate) fn new(
        public_resource_threads: ResourceThreads,
        private_resource_threads: ResourceThreads,
        constellation_proxy: ConstellationProxy,
    ) -> Self {
        Self {
            public_resource_threads,
            private_resource_threads,
            constellation_proxy,
        }
    }

    /// Returns cache entries currently stored in the HTTP cache.
    ///
    /// The returned list contains one [`CacheEntry`] per unique cache key
    /// (URL) for which the networking layer currently maintains cached
    /// responses.
    ///
    /// Both public and private browsing contexts are included in the result.
    ///
    /// Note: The networking layer currently only implements an in-memory HTTP
    /// cache. Support for an on-disk cache is under development.
    pub fn cache_entries(&self) -> Vec<CacheEntry> {
        let public_entries = self.public_resource_threads.cache_entries();
        let private_entries = self.private_resource_threads.cache_entries();

        let unique_keys: HashSet<String> = public_entries
            .into_iter()
            .chain(private_entries)
            .map(|entry| entry.key)
            .collect();

        unique_keys.into_iter().map(CacheEntry::new).collect()
    }

    /// Clears the network (HTTP) cache.
    ///
    /// This removes all cached network responses maintained by the networking
    /// layer for both public and private browsing contexts.
    ///
    /// Note: The networking layer currently only implements an in-memory HTTP
    /// cache. Support for an on-disk cache is under development.
    pub fn clear_cache(&self) {
        self.public_resource_threads.clear_cache();
        self.private_resource_threads.clear_cache();
    }

    // Mercury: the HSTS hosts the engine learned, and the removal of one HSTS
    // host or one certificate exception. Both browsing contexts are covered.
    pub fn hsts_hosts(&self) -> Vec<String> {
        let mut hosts = self.public_resource_threads.hsts_hosts();
        hosts.extend(self.private_resource_threads.hsts_hosts());
        hosts.sort();
        hosts.dedup();
        hosts
    }

    pub fn clear_hsts_host(&self, host: &str) {
        self.public_resource_threads.clear_hsts_host(host);
        self.private_resource_threads.clear_hsts_host(host);
    }

    // Mercury: clears the HTTP cache entries of the given sites (EC11, net-2).
    pub fn clear_cache_for_sites(&self, sites: &[&str]) {
        self.public_resource_threads.clear_cache_for_sites(sites);
        self.private_resource_threads.clear_cache_for_sites(sites);
    }

    // Mercury: certificate exceptions of both network stacks (EC27, net-2). A revoke replaces the
    // HTTP client of each, so the connections opened under the exception are dropped in a normal
    // window and in a private one.
    pub fn certificate_exceptions(&self) -> Vec<(String, [u8; 32])> {
        let mut entries = self.public_resource_threads.certificate_exceptions();
        entries.extend(self.private_resource_threads.certificate_exceptions());
        entries.sort();
        entries.dedup();
        entries
    }

    pub fn revoke_certificate_exception(&self, host: &str) -> usize {
        self.public_resource_threads
            .revoke_certificate_exception(host) +
            self.private_resource_threads
                .revoke_certificate_exception(host)
    }

    pub fn restore_certificate_exception(
        &self,
        host: &str,
        certificate: &[u8],
    ) -> Result<(), String> {
        self.public_resource_threads
            .restore_certificate_exception(host, certificate)?;
        self.private_resource_threads
            .restore_certificate_exception(host, certificate)
    }

    /// Set the network online state. This controls the value of [`navigator.onLine`]
    /// and may fire `online` and `offline` events in web content.
    ///
    /// [`navigator.onLine`]: https://html.spec.whatwg.org/multipage/#dom-navigator-online
    pub fn set_online_state(&self, online: bool) {
        self.constellation_proxy
            .send(EmbedderToConstellationMessage::SetNetworkOnlineState(
                online,
            ));
    }

    /// Stores the http cache to disk.
    pub fn store_http_cache_to_disk(&self) {
        let (sender, receiver) = generic_channel::channel().unwrap();
        self.constellation_proxy
            .send(EmbedderToConstellationMessage::StoreCacheToDisk(sender));
        let _ = receiver.recv();
    }
}
