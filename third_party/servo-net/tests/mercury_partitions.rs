// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: tests for the partitioned cookie jar (EC7, storage side): a `Partitioned` cookie is kept per
// top-level site. See mercury_partitions.rs. New file.

//! The partitioned jar, on its own: no server, no fetch. The jar is driven through `push_scoped` and
//! `cookies_for_scope` with a scope written by hand, as the network policy builds it.

use net::cookie::ServoCookie;
use net::cookie_storage::CookieStorage;
use net::{CookieAccess, CookieScope, MAX_PARTITIONS, cap_lifetime};
use net_traits::CookieSource;
use std::time::{Duration, SystemTime};
use servo_url::ServoUrl;

fn scope(access: CookieAccess, partition: &str) -> CookieScope {
    CookieScope {
        access,
        partition: Some(partition.to_owned()),
        lifetime_cap: None,
    }
}

fn partitioned(cookie: &str, url: &ServoUrl) -> ServoCookie {
    ServoCookie::from_cookie_string(
        &format!("{cookie}; Secure; Partitioned"),
        url,
        CookieSource::HTTP,
    )
    .unwrap()
}

fn plain(cookie: &str, url: &ServoUrl) -> ServoCookie {
    ServoCookie::from_cookie_string(cookie, url, CookieSource::HTTP).unwrap()
}

fn any(_: &cookie::Cookie<'static>) -> bool {
    true
}

fn read(jar: &mut CookieStorage, url: &ServoUrl, scope: &CookieScope) -> Option<String> {
    jar.cookies_for_scope(url, CookieSource::HTTP, scope, &any)
}

#[test]
fn a_partitioned_cookie_is_stored_and_read_only_under_its_own_partition() {
    let mut jar = CookieStorage::new(150);
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    let a = scope(CookieAccess::PartitionedOnly, "a.test");
    jar.push_scoped(partitioned("sid=1", &url), &url, CookieSource::HTTP, &a);
    assert_eq!(read(&mut jar, &url, &a).as_deref(), Some("sid=1"));
    let c = scope(CookieAccess::PartitionedOnly, "c.test");
    assert_eq!(read(&mut jar, &url, &c), None);
}

#[test]
fn the_same_name_domain_and_path_in_two_partitions_does_not_overwrite() {
    let mut jar = CookieStorage::new(150);
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    let a = scope(CookieAccess::PartitionedOnly, "a.test");
    let c = scope(CookieAccess::PartitionedOnly, "c.test");
    jar.push_scoped(partitioned("sid=1", &url), &url, CookieSource::HTTP, &a);
    jar.push_scoped(partitioned("sid=2", &url), &url, CookieSource::HTTP, &c);
    assert_eq!(jar.partition_count(), 2);
    assert_eq!(read(&mut jar, &url, &a).as_deref(), Some("sid=1"));
    assert_eq!(read(&mut jar, &url, &c).as_deref(), Some("sid=2"));
}

#[test]
fn an_unpartitioned_cookie_is_refused_in_partitioned_only_mode_and_stored_in_full_mode() {
    let mut jar = CookieStorage::new(150);
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    let partitioned_only = scope(CookieAccess::PartitionedOnly, "a.test");
    jar.push_scoped(
        plain("plain=1", &url),
        &url,
        CookieSource::HTTP,
        &partitioned_only,
    );
    assert_eq!(jar.partition_count(), 0);
    let full = scope(CookieAccess::Full, "a.test");
    assert_eq!(read(&mut jar, &url, &full), None);
    jar.push_scoped(plain("plain=1", &url), &url, CookieSource::HTTP, &full);
    assert_eq!(read(&mut jar, &url, &full).as_deref(), Some("plain=1"));
}

#[test]
fn full_mode_sends_the_unpartitioned_cookies_and_the_partition_of_the_top_level_site() {
    let mut jar = CookieStorage::new(150);
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    let a = scope(CookieAccess::Full, "a.test");
    jar.push_scoped(plain("plain=1", &url), &url, CookieSource::HTTP, &a);
    jar.push_scoped(partitioned("sid=1", &url), &url, CookieSource::HTTP, &a);
    assert_eq!(read(&mut jar, &url, &a).as_deref(), Some("plain=1; sid=1"));
    let c = scope(CookieAccess::Full, "c.test");
    assert_eq!(read(&mut jar, &url, &c).as_deref(), Some("plain=1"));
}

#[test]
fn a_partitioned_cookie_needs_secure_and_a_key() {
    let mut jar = CookieStorage::new(150);
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    let a = scope(CookieAccess::Full, "a.test");
    let without_secure =
        ServoCookie::from_cookie_string("sid=1; Partitioned", &url, CookieSource::HTTP).unwrap();
    jar.push_scoped(without_secure, &url, CookieSource::HTTP, &a);
    assert_eq!(jar.partition_count(), 0);
    assert_eq!(read(&mut jar, &url, &a), None);

    let no_key = CookieScope {
        access: CookieAccess::Full,
        partition: None,
        lifetime_cap: None,
    };
    jar.push_scoped(
        partitioned("sid=2", &url),
        &url,
        CookieSource::HTTP,
        &no_key,
    );
    assert_eq!(jar.partition_count(), 0);
    assert_eq!(read(&mut jar, &url, &no_key), None);
}

#[test]
fn the_2049th_partition_is_refused_and_the_first_2048_keep_working() {
    let mut jar = CookieStorage::new(150);
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    for i in 0..=MAX_PARTITIONS {
        let site = scope(CookieAccess::Full, &format!("site{i}.test"));
        let cookie = partitioned(&format!("sid={i}"), &url);
        jar.push_scoped(cookie, &url, CookieSource::HTTP, &site);
    }
    assert_eq!(jar.partition_count(), MAX_PARTITIONS);
    let first = scope(CookieAccess::Full, "site0.test");
    assert_eq!(read(&mut jar, &url, &first).as_deref(), Some("sid=0"));
    let refused = scope(CookieAccess::Full, &format!("site{MAX_PARTITIONS}.test"));
    assert_eq!(read(&mut jar, &url, &refused), None);
}

#[test]
fn clearing_a_site_clears_its_cookies_in_every_partition_and_the_partition_keyed_by_it() {
    let mut jar = CookieStorage::new(150);
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    let other = ServoUrl::parse("https://other.test/x").unwrap();
    let a = scope(CookieAccess::Full, "a.test");
    let c = scope(CookieAccess::Full, "c.test");
    jar.push_scoped(partitioned("sid=1", &url), &url, CookieSource::HTTP, &a);
    jar.push_scoped(partitioned("sid=2", &url), &url, CookieSource::HTTP, &c);
    jar.push_scoped(partitioned("oth=3", &other), &other, CookieSource::HTTP, &a);
    jar.push_scoped(partitioned("oth=4", &other), &other, CookieSource::HTTP, &c);

    jar.delete_cookies_for_sites(&vec!["embed.test".to_owned()]);
    assert_eq!(read(&mut jar, &url, &a), None);
    assert_eq!(read(&mut jar, &url, &c), None);
    assert_eq!(read(&mut jar, &other, &a).as_deref(), Some("oth=3"));
    assert_eq!(read(&mut jar, &other, &c).as_deref(), Some("oth=4"));

    jar.delete_cookies_for_sites(&vec!["a.test".to_owned()]);
    assert_eq!(read(&mut jar, &other, &a), None);
    assert_eq!(read(&mut jar, &other, &c).as_deref(), Some("oth=4"));

    jar.clear_storage(None);
    assert_eq!(jar.partition_count(), 0);
}

#[test]
fn a_jar_with_partitions_round_trips_through_serialisation() {
    let mut jar = CookieStorage::new(150);
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    let a = scope(CookieAccess::Full, "a.test");
    jar.push_scoped(partitioned("sid=1", &url), &url, CookieSource::HTTP, &a);
    let bytes = postcard::to_stdvec(&jar).unwrap();
    let mut back: CookieStorage = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(back.partition_count(), 1);
    assert_eq!(read(&mut back, &url, &a).as_deref(), Some("sid=1"));
}

#[test]
fn a_jar_with_partitions_round_trips_through_json_and_an_old_jar_without_the_field_loads() {
    // `cookie_jar.json` is read and written with `servo_base`'s serde_json helpers (resource_thread.rs), so this
    // is the file path, not a serialisation of our own.
    let dir = std::env::temp_dir().join(format!("mercury-partitions-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    let a = scope(CookieAccess::Full, "a.test");

    // A new file with a partition loads back with it, and with the unpartitioned cookies.
    let mut jar = CookieStorage::new(150);
    jar.push_scoped(plain("keep=1", &url), &url, CookieSource::HTTP, &a);
    jar.push_scoped(partitioned("sid=1", &url), &url, CookieSource::HTTP, &a);
    servo_base::write_json_to_file(&jar, &dir, "cookie_jar.json");
    let mut back: CookieStorage = servo_base::read_json_from_file(&dir, "cookie_jar.json")
        .unwrap_or_else(|_| panic!("read the partitioned jar"));
    assert_eq!(back.partition_count(), 1);
    assert_eq!(read(&mut back, &url, &a).as_deref(), Some("keep=1; sid=1"));

    // The file the code before partitions wrote has no `partitions` field: a jar with no partitions, written,
    // with that field removed, still loads (serde default) and keeps its cookies.
    let mut plain_jar = CookieStorage::new(150);
    plain_jar.push_scoped(plain("keep=1", &url), &url, CookieSource::HTTP, &a);
    servo_base::write_json_to_file(&plain_jar, &dir, "old_cookie_jar.json");
    let path = dir.join("old_cookie_jar.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let old_format = text.replace(",\n  \"partitions\": {}", "");
    assert_ne!(old_format, text, "the partitions field was in the file");
    std::fs::write(&path, old_format).unwrap();
    let mut old: CookieStorage = servo_base::read_json_from_file(&dir, "old_cookie_jar.json")
        .unwrap_or_else(|_| panic!("read the legacy jar"));
    assert_eq!(old.partition_count(), 0);
    assert_eq!(read(&mut old, &url, &a).as_deref(), Some("keep=1"));

    std::fs::remove_dir_all(&dir).unwrap();
}

// ---- the lifetime cap (EF12) ----

const CAP: Duration = Duration::from_secs(180 * 24 * 60 * 60);

fn expiring(cookie: &str, url: &ServoUrl) -> ServoCookie {
    ServoCookie::from_cookie_string(cookie, url, CookieSource::HTTP).unwrap()
}

#[test]
fn a_cookie_with_a_five_hundred_day_max_age_is_capped_to_180_days() {
    let url = ServoUrl::parse("https://a.test/").unwrap();
    // 500 days; Servo clamps Max-Age to 400 days first, the cap brings it to 180.
    let mut cookie = expiring("sid=1; Max-Age=43200000", &url);
    let now = SystemTime::now();
    cap_lifetime(&mut cookie, Some(CAP), now);
    let expiry = cookie.expiry_time.expect("a persistent cookie keeps an expiry");
    assert!(expiry <= now + CAP, "{expiry:?} is later than the cap");
    assert!(
        expiry > now + CAP - Duration::from_secs(60),
        "{expiry:?} is the cap, not something shorter"
    );
}

#[test]
fn a_cookie_expiring_in_ten_days_is_unchanged() {
    let url = ServoUrl::parse("https://a.test/").unwrap();
    let mut cookie = expiring("sid=1; Max-Age=864000", &url);
    let before = cookie.expiry_time;
    cap_lifetime(&mut cookie, Some(CAP), SystemTime::now());
    assert_eq!(cookie.expiry_time, before);
}

#[test]
fn a_session_cookie_stays_a_session_cookie() {
    let url = ServoUrl::parse("https://a.test/").unwrap();
    let mut cookie = expiring("sid=1", &url);
    assert!(!cookie.persistent);
    cap_lifetime(&mut cookie, Some(CAP), SystemTime::now());
    assert_eq!(cookie.expiry_time, None);
}

#[test]
fn no_cap_changes_nothing() {
    let url = ServoUrl::parse("https://a.test/").unwrap();
    let mut cookie = expiring("sid=1; Max-Age=43200000", &url);
    let before = cookie.expiry_time;
    cap_lifetime(&mut cookie, None, SystemTime::now());
    assert_eq!(cookie.expiry_time, before);
}

#[test]
fn an_expires_in_the_past_still_deletes_the_cookie() {
    let url = ServoUrl::parse("https://a.test/").unwrap();
    let mut cookie = expiring("sid=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT", &url);
    assert!(cookie.expiry_time.is_some_and(|expiry| expiry < SystemTime::now()));
    cap_lifetime(&mut cookie, Some(CAP), SystemTime::now());
    assert!(
        cookie.expiry_time.is_some_and(|expiry| expiry < SystemTime::now()),
        "a cap must not resurrect a deletion"
    );
}

// Mercury: the listing and the cookie query walk the partitions (EC11, net-2).
#[test]
fn a_partitioned_cookie_is_listed_for_both_sites_counted_for_its_url_and_clearable() {
    let mut jar = CookieStorage::new(150);
    let url = ServoUrl::parse("https://embed.test/x").unwrap();
    let a = scope(CookieAccess::Full, "a.test");
    jar.push_scoped(partitioned("sid=1", &url), &url, CookieSource::HTTP, &a);

    // The listing names the top-level site and the host the cookie belongs to.
    let mut names: Vec<String> = jar
        .cookie_site_descriptors()
        .into_iter()
        .map(|descriptor| descriptor.name)
        .collect();
    names.sort();
    assert_eq!(names, vec!["a.test".to_owned(), "embed.test".to_owned()]);

    // The popover's cookie query sees it; `document.cookie` does not (it is partitioned).
    let cookies = jar.cookies_data_for_url_including_partitions(&url, CookieSource::HTTP);
    assert_eq!(cookies.len(), 1);
    assert_eq!(cookies[0].name(), "sid");
    assert_eq!(
        jar.cookies_data_for_url(&url, CookieSource::HTTP).count(),
        0
    );

    // Clearing every listed name clears it.
    jar.delete_cookies_for_sites(&names);
    jar.remove_all_expired_cookies();
    assert_eq!(jar.partition_count(), 0);
    assert_eq!(
        jar.cookies_data_for_url_including_partitions(&url, CookieSource::HTTP)
            .len(),
        0
    );
}
