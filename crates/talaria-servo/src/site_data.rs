// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Clearing what the engine keeps for sites, for "Clear browsing data": cookies, web storage
//! (`localStorage`, `sessionStorage`) and the HTTP cache; and listing it, for the all-sites
//! viewer (site-data lane).
//!
//! Servo 0.9 cannot clear any of these by date (`SiteDataManager` clears by site or all,
//! `NetworkManager::clear_cache` clears everything), so each kind is cleared entirely, whatever
//! time range the user chose for history.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;

use servo::StorageType;

use crate::runtime::ServoRuntime;

/// Every kind of site data the manager holds.
const ALL_KINDS: StorageType = StorageType::Cookies
    .union(StorageType::Local)
    .union(StorageType::Session)
    .union(StorageType::IndexedDb)
    .union(StorageType::CacheStorage)
    .union(StorageType::ServiceWorkers);

/// What to clear.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SiteDataKinds {
    /// Every cookie, and every site's local and session storage (and the client storage of
    /// net-2: IndexedDB, Cache Storage, service-worker registrations).
    pub cookies_and_site_data: bool,
    /// The HTTP cache.
    pub cache: bool,
}

/// One site's stored data, as the all-sites viewer lists it (site-data lane).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteDataEntry {
    /// The site's name: an eTLD+1 host, as the engine stores it.
    pub site: String,
    pub cookies: bool,
    pub local_storage: bool,
    pub session_storage: bool,
    pub indexed_db: bool,
    pub cache_storage: bool,
    pub service_workers: bool,
}

impl SiteDataEntry {
    pub fn is_empty(&self) -> bool {
        !(self.cookies
            || self.local_storage
            || self.session_storage
            || self.indexed_db
            || self.cache_storage
            || self.service_workers)
    }

    /// What the site holds, for its row: "Cookies, local and session storage".
    pub fn kinds(&self) -> String {
        let web = match (self.cookies, self.local_storage, self.session_storage) {
            (false, false, false) => "",
            (true, false, false) => "Cookies",
            (false, true, false) => "Local storage",
            (false, false, true) => "Session storage",
            (true, true, false) => "Cookies, local storage",
            (true, false, true) => "Cookies, session storage",
            (false, true, true) => "Local and session storage",
            (true, true, true) => "Cookies, local and session storage",
        };
        [
            (!web.is_empty()).then_some(web),
            self.indexed_db.then_some("IndexedDB"),
            self.cache_storage.then_some("Cache Storage"),
            self.service_workers.then_some("Service workers"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
    }
}

/// Whether a stored exception origin covers an engine site name. The origin is a canonical
/// origin (`https://example.com`); a site is an eTLD+1 host (`example.com`). Site data is kept
/// per site, not per origin, so an origin covers its own host, every subdomain of it, and the
/// parent domain of its host (an exception for `www.example.com` keeps `example.com`'s
/// stored data); scheme and port do not matter.
pub fn origin_covers_site(origin: &str, site: &str) -> bool {
    let Ok(url) = url::Url::parse(origin) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let site = site.trim_end_matches('.').to_ascii_lowercase();
    if site.is_empty() {
        return false;
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == site || host.ends_with(&format!(".{site}")) || site.ends_with(&format!(".{host}"))
}

/// Merges the engine's per-site listings (a name and the kinds it holds, possibly several rows
/// for one site) into one entry per site with the union of the kinds, sorted by site.
pub(crate) fn merge_sites(
    sites: impl IntoIterator<Item = (String, StorageType)>,
) -> Vec<SiteDataEntry> {
    let mut merged: BTreeMap<String, StorageType> = BTreeMap::new();
    for (site, kinds) in sites {
        *merged.entry(site).or_insert(StorageType::empty()) |= kinds;
    }
    merged
        .into_iter()
        .map(|(site, kinds)| SiteDataEntry {
            site,
            cookies: kinds.contains(StorageType::Cookies),
            local_storage: kinds.contains(StorageType::Local),
            session_storage: kinds.contains(StorageType::Session),
            indexed_db: kinds.contains(StorageType::IndexedDb),
            cache_storage: kinds.contains(StorageType::CacheStorage),
            service_workers: kinds.contains(StorageType::ServiceWorkers),
        })
        .collect()
}

/// The sites to clear when `keep` is kept: every site not covered by an exception, in order.
pub(crate) fn sites_to_clear(entries: &[SiteDataEntry], keep: &[String]) -> Vec<String> {
    entries
        .iter()
        .filter(|entry| {
            !keep
                .iter()
                .any(|origin| origin_covers_site(origin, &entry.site))
        })
        .map(|entry| entry.site.clone())
        .collect()
}
/// The storage kinds "cookies and site data" covers: web storage and net-2's client storage
/// (IndexedDB, Cache Storage, service-worker registrations). The HTTP cache has its own flag,
/// and cookies are cleared through `clear_cookies`.
pub(crate) fn site_data_storage() -> StorageType {
    ALL_KINDS.difference(StorageType::Cookies)
}

impl ServoRuntime {
    /// Clears the chosen kinds of site data, all of it. Returns false if the engine's resource
    /// threads did not answer (the failure is logged).
    pub fn clear_site_data(&self, kinds: SiteDataKinds) -> bool {
        let servo = self.servo();
        contained("clearing site data", || {
            if kinds.cookies_and_site_data {
                let manager = servo.site_data_manager();
                manager.clear_cookies(None);
                let storage = site_data_storage();
                let sites = manager
                    .site_data(storage)
                    .iter()
                    .map(|site| site.name())
                    .collect::<Vec<_>>();
                let sites = sites.iter().map(String::as_str).collect::<Vec<_>>();
                manager.clear_site_data(&sites, storage);
            }
            if kinds.cache {
                servo.network_manager().clear_cache();
            }
            true
        })
    }

    /// Every site the engine holds data for, sorted by site (site-data lane).
    pub fn site_data_entries(&self) -> Vec<SiteDataEntry> {
        let servo = self.servo();
        contained("listing site data", || list_site_data(servo))
    }

    /// Clears the cookies and storage of `sites`; returns how many names were cleared (0 if
    /// the engine did not answer).
    pub fn clear_sites(&self, sites: &[String]) -> usize {
        if sites.is_empty() {
            return 0;
        }
        let servo = self.servo();
        contained("clearing the site data of some sites", || {
            clear_named(servo, sites);
            sites.len()
        })
    }

    /// Clears every site's cookies and storage except the sites covered by `keep` (the
    /// per-site exceptions of the clear-at-exit setting). Returns how many sites were
    /// cleared.
    pub fn clear_site_data_keeping(&self, keep: &[String]) -> usize {
        let servo = self.servo();
        contained("clearing site data except kept sites", || {
            clear_keeping(servo, keep)
        })
    }

    /// The hosts with an HSTS entry (loaded over HTTPS only from now on), for the site-data
    /// viewer.
    pub fn hsts_hosts(&self) -> Vec<String> {
        let servo = self.servo();
        contained("listing HSTS hosts", || {
            servo.network_manager().hsts_hosts()
        })
    }

    /// Removes every HSTS entry of `host`.
    pub fn clear_hsts_host(&self, host: &str) {
        let servo = self.servo();
        contained("clearing the HSTS entry of a host", || {
            servo.network_manager().clear_hsts_host(host)
        })
    }

    /// Removes every HSTS entry.
    pub fn clear_hsts_hosts(&self) {
        for host in self.hsts_hosts() {
            self.clear_hsts_host(&host);
        }
    }
}

/// Clears the cookies and storage of every site not covered by `keep`; returns how many
/// sites were cleared (site-data lane). Panics like the manager's calls; callers contain it.
pub(crate) fn clear_keeping(servo: &servo::Servo, keep: &[String]) -> usize {
    let entries = list_site_data(servo);
    let clear = sites_to_clear(&entries, keep);
    clear_named(servo, &clear);
    clear.len()
}

fn list_site_data(servo: &servo::Servo) -> Vec<SiteDataEntry> {
    merge_sites(
        servo
            .site_data_manager()
            .site_data(ALL_KINDS)
            .into_iter()
            .map(|site| (site.name(), site.storage_types())),
    )
}

fn clear_named(servo: &servo::Servo, sites: &[String]) {
    if sites.is_empty() {
        return;
    }
    let names = sites.iter().map(String::as_str).collect::<Vec<_>>();
    servo.site_data_manager().clear_site_data(&names, ALL_KINDS);
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    #[test]
    fn client_only_sites_are_included_in_clear_except_kept_sites() {
        for (kind, label) in [
            (StorageType::IndexedDb, "IndexedDB"),
            (StorageType::CacheStorage, "Cache Storage"),
            (StorageType::ServiceWorkers, "Service workers"),
        ] {
            let entries = merge_sites([("app.example".into(), kind)]);
            assert_eq!(entries.len(), 1);
            assert!(!entries[0].is_empty());
            assert_eq!(entries[0].kinds(), label);
            assert_eq!(sites_to_clear(&entries, &[]), ["app.example"]);
            assert!(sites_to_clear(&entries, &["https://app.example".into()]).is_empty());
            assert!(ALL_KINDS.contains(kind));
        }
    }

    #[test]
    fn site_data_clear_flags_include_the_new_storage_kinds() {
        let storage = site_data_storage();
        for kind in [
            StorageType::Local,
            StorageType::Session,
            StorageType::IndexedDb,
            StorageType::CacheStorage,
            StorageType::ServiceWorkers,
        ] {
            assert!(storage.contains(kind), "{kind:?}");
        }
        // Cookies are cleared separately and the HTTP cache has its own flag.
        assert!(!storage.contains(StorageType::Cookies));
        assert!(!storage.contains(StorageType::HttpCache));
    }
}

/// Runs `call`, which talks to the engine's site-data or network manager. Those calls are
/// synchronous round trips to the resource threads and panic when the threads do not answer
/// (during shutdown, or after the network process has gone). Such a failure is logged as
/// "`what` failed" and gives `T::default()`, so the browser carries on.
pub(crate) fn contained<T: Default>(what: &str, call: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| {
        log::error!("{what} failed (the engine's resource threads did not answer)");
        T::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_origin_covers_its_site_and_subdomains() {
        let covers = [
            ("https://example.com", "example.com"),
            ("https://example.com", "a.example.com"),
            ("http://example.com:8080", "b.a.example.com"),
            ("https://Example.COM", "example.com"),
            ("https://example.com.", "example.com"),
            // Site data is stored per site: an exception for a subdomain keeps the site.
            ("https://www.example.com", "example.com"),
            ("https://shop.a.example.com", "example.com"),
        ];
        for (origin, site) in covers {
            assert!(
                origin_covers_site(origin, site),
                "{origin} should cover {site}"
            );
        }
        let does_not_cover = [
            ("https://example.com", "notexample.com"),
            ("https://example.com", "example.org"),
            ("https://example.com", "example.com.evil.org"),
            ("file:///x", "x"),
            ("not an origin", "example.com"),
            ("https://example.com", ""),
        ];
        for (origin, site) in does_not_cover {
            assert!(
                !origin_covers_site(origin, site),
                "{origin} should not cover {site}"
            );
        }
    }

    #[test]
    fn listings_merge_by_site_name() {
        let merged = merge_sites([
            ("b.example".to_owned(), StorageType::Cookies),
            ("a.example".to_owned(), StorageType::Local),
            ("b.example".to_owned(), StorageType::Session),
        ]);
        assert_eq!(
            merged,
            vec![
                SiteDataEntry {
                    site: "a.example".to_owned(),
                    cookies: false,
                    local_storage: true,
                    session_storage: false,
                    indexed_db: false,
                    cache_storage: false,
                    service_workers: false,
                },
                SiteDataEntry {
                    site: "b.example".to_owned(),
                    cookies: true,
                    local_storage: false,
                    session_storage: true,
                    indexed_db: false,
                    cache_storage: false,
                    service_workers: false,
                },
            ]
        );
        assert_eq!(merged[1].kinds(), "Cookies, session storage");
        assert!(!merged[1].is_empty());
    }

    #[test]
    fn what_is_kept_is_not_cleared() {
        let entries = merge_sites([
            ("keep.example".to_owned(), StorageType::Cookies),
            ("also.keep.example".to_owned(), StorageType::Local),
            ("clear.example".to_owned(), StorageType::Cookies),
        ]);
        let clear = sites_to_clear(&entries, &["https://keep.example".to_owned()]);
        assert_eq!(clear, vec!["clear.example".to_owned()]);
        assert_eq!(sites_to_clear(&entries, &[]).len(), 3);
    }

    #[test]
    fn a_failing_engine_call_gives_an_empty_answer() {
        let entries: Vec<SiteDataEntry> = contained("listing site data", || {
            panic!("the resource thread is gone")
        });
        assert!(entries.is_empty());
        let cleared: usize = contained("clearing", || panic!("the resource thread is gone"));
        assert_eq!(cleared, 0);
    }
}
