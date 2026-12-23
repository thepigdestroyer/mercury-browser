// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: the pure tests of the storage key encoding (EC8, net-2 lane). The crate `servo-storage-traits` has
// no test target, so they live here; `storage_origin` is in `storage_traits::mercury_partition`.

use net_traits::pub_domains::reg_suffix;
use servo_url::{Host, ImmutableOrigin, ServoUrl};
use storage_traits::mercury_partition::{
    PARTITION_SUFFIX, PartitionedOrigin, origin_belongs_to_site, partition_of_origin, storage_origin,
};

fn origin(url: &str) -> ImmutableOrigin {
    ServoUrl::parse(url).unwrap().origin()
}

fn site_of_host(host: &str) -> String {
    reg_suffix(host).to_owned()
}

#[test]
fn a_first_party_origin_is_returned_unchanged() {
    let origin = origin("https://a.test");
    assert_eq!(storage_origin(&origin, "a.test", Some("a.test")), origin);
}

#[test]
fn an_opaque_origin_is_unchanged() {
    let origin = ImmutableOrigin::new_opaque();
    assert_eq!(storage_origin(&origin, "a.test", Some("a.test")), origin);
}

#[test]
fn a_third_party_origin_gets_a_host_ending_in_partition_invalid_and_parses_back() {
    let third_party = origin("https://b.test");
    let key = storage_origin(&third_party, "b.test", Some("a.test"));
    let ImmutableOrigin::Tuple(scheme, Host::Domain(host), port) = &key else {
        panic!("a third-party key must be a tuple origin, got {key:?}");
    };
    assert_eq!(scheme, "https");
    assert_eq!(*port, 443);
    assert!(host.ends_with(PARTITION_SUFFIX), "{host}");
    assert_eq!(
        partition_of_origin(&key),
        Some(PartitionedOrigin {
            top_level_site: "a.test".to_owned(),
            host: "b.test".to_owned(),
        })
    );

    // The port is kept, and an IP literal host is encoded too (its dots are fine).
    let with_port = origin("https://b.test:8443");
    let key = storage_origin(&with_port, "b.test", Some("a.test"));
    assert_eq!(key.port(), Some(8443));
    assert_eq!(partition_of_origin(&key).unwrap().host, "b.test");
    let ip = origin("http://127.0.0.1:8080");
    let key = storage_origin(&ip, "127.0.0.1", Some("a.test"));
    assert_eq!(
        partition_of_origin(&key),
        Some(PartitionedOrigin {
            top_level_site: "a.test".to_owned(),
            host: "127.0.0.1".to_owned(),
        })
    );
    assert_eq!(key.port(), Some(8080));
}

#[test]
fn two_top_level_sites_give_two_origins_and_one_site_gives_one() {
    let third_party = origin("https://b.test");
    let under_a = storage_origin(&third_party, "b.test", Some("a.test"));
    let under_c = storage_origin(&third_party, "b.test", Some("c.test"));
    assert_ne!(under_a, under_c);
    assert_eq!(
        storage_origin(&third_party, "b.test", Some("a.test")),
        under_a
    );
    // An unknown top-level site is not a partition: the plain origin is kept.
    assert_eq!(storage_origin(&third_party, "b.test", None), third_party);
}

#[test]
fn the_encoding_cannot_be_forged_by_a_real_page_origin() {
    // A page cannot name a partition by pretending to be one: with no top-level key such an origin is
    // kept as a plain origin (and no real page has one)...
    let forged = origin("https://6.a.test.b.test.partition.invalid");
    assert_eq!(storage_origin(&forged, "partition.invalid", None), forged);
    // ... and when it is embedded, it is encoded again (nested), so it never equals the real partition of
    // b.test under a.test.
    let nested = storage_origin(&forged, "partition.invalid", Some("a.test"));
    let real = storage_origin(&origin("https://b.test"), "b.test", Some("a.test"));
    assert_ne!(nested, real);
    assert_eq!(
        partition_of_origin(&nested),
        Some(PartitionedOrigin {
            top_level_site: "a.test".to_owned(),
            host: "6.a.test.b.test.partition.invalid".to_owned(),
        })
    );
    assert_eq!(
        partition_of_origin(&real),
        Some(PartitionedOrigin {
            top_level_site: "a.test".to_owned(),
            host: "b.test".to_owned(),
        })
    );
}

#[test]
fn a_site_with_a_dot_in_both_parts_is_unambiguous() {
    let third_party = origin("https://b.test");
    let under_x_y = storage_origin(&third_party, "b.test", Some("x.y"));
    let under_x = storage_origin(&third_party, "b.test", Some("x"));
    assert_ne!(under_x_y, under_x);
    assert_eq!(
        partition_of_origin(&under_x_y),
        Some(PartitionedOrigin {
            top_level_site: "x.y".to_owned(),
            host: "b.test".to_owned(),
        })
    );
    assert_eq!(
        partition_of_origin(&under_x),
        Some(PartitionedOrigin {
            top_level_site: "x".to_owned(),
            host: "b.test".to_owned(),
        })
    );
}

#[test]
fn origin_belongs_to_site_matches_the_host_site_and_the_partition_site() {
    let partitioned = storage_origin(&origin("https://b.test"), "b.test", Some("a.test"));
    assert!(origin_belongs_to_site(&partitioned, "a.test", &site_of_host));
    assert!(origin_belongs_to_site(&partitioned, "b.test", &site_of_host));
    assert!(!origin_belongs_to_site(&partitioned, "c.test", &site_of_host));

    let plain = origin("https://x.a.test");
    assert!(origin_belongs_to_site(&plain, "a.test", &site_of_host));
    assert!(!origin_belongs_to_site(&plain, "b.test", &site_of_host));

    // A corrupt partition name is treated as a plain origin, not a panic.
    let corrupt = origin("https://nonsense.partition.invalid");
    assert_eq!(partition_of_origin(&corrupt), None);
}
