/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::path::PathBuf;

use rusqlite::Connection;
use servo_base::generic_channel;
use servo_base::generic_channel::GenericCallback;
use servo_base::id::{
    BrowsingContextId, PIPELINE_NAMESPACE, PipelineNamespace, PipelineNamespaceId, WebViewId,
};
use servo_url::ServoUrl;
use storage::ClientStorageThreadFactory;
use storage_traits::client_storage::{
    ClientStorageThreadHandle, ClientStorageThreadMessage, StorageIdentifier, StorageProxyMap,
    StorageType,
};

fn install_test_namespace() {
    if PIPELINE_NAMESPACE.get().is_none() {
        PipelineNamespace::install(PipelineNamespaceId(1));
    }
}

fn registry_db_path(tmp_dir: &tempfile::TempDir) -> PathBuf {
    tmp_dir
        .path()
        .join("clientstorage")
        .join("default_v1")
        .join("reg.sqlite")
}

fn open_registry(tmp_dir: &tempfile::TempDir) -> Connection {
    Connection::open(registry_db_path(tmp_dir)).expect("Registry database should exist")
}

fn obtain_bottle_map(
    handle: &ClientStorageThreadHandle,
    storage_type: StorageType,
    webview: Option<WebViewId>,
    storage_identifier: StorageIdentifier,
    origin: servo_url::ImmutableOrigin,
) -> StorageProxyMap {
    handle
        .obtain_a_storage_bottle_map(storage_type, webview, storage_identifier, origin)
        .recv()
        .unwrap()
        .unwrap()
}

#[test]
// Mercury: a profile-less run must never save its databases under the current directory.
fn profileless_storage_has_an_absolute_temporary_root() {
    install_test_namespace();
    let handle: ClientStorageThreadHandle = ClientStorageThreadFactory::new(None, false);
    let storage = obtain_bottle_map(
        &handle, StorageType::Local, None, StorageIdentifier::IndexedDB,
        ServoUrl::parse("https://test.example").unwrap().origin(),
    );
    let (path, _) = handle.create_database(storage.bottle_id, "temp".into()).recv().unwrap().unwrap();
    assert!(path.is_absolute(), "relative path: {path:?}");
    let (sender, receiver) = generic_channel::channel().unwrap();
    handle.send(ClientStorageThreadMessage::Exit(sender)).unwrap();
    receiver.recv().unwrap();
}

#[test]
fn test_exit() {
    let handle: ClientStorageThreadHandle = ClientStorageThreadFactory::new(None, false);

    let (sender, receiver) = generic_channel::channel().unwrap();
    handle
        .send(ClientStorageThreadMessage::Exit(sender))
        .unwrap();
    receiver.recv().unwrap();

    // Workaround for https://github.com/servo/servo/issues/32912
    #[cfg(windows)]
    std::thread::sleep(std::time::Duration::from_millis(1000));
}

#[test]
fn test_workflow() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);

    let url = ServoUrl::parse("https://example.com").unwrap();

    // Obtain a first storage proxy map.
    let storage_proxy_map = handle
        .obtain_a_storage_bottle_map(
            StorageType::Local,
            Some(WebViewId::new(servo_base::id::TEST_PAINTER_ID)),
            StorageIdentifier::IndexedDB,
            url.origin(),
        )
        .recv()
        .unwrap()
        .unwrap();

    // Create a db.
    let receiver = handle.create_database(storage_proxy_map.bottle_id, "test1".to_string());
    let (path, created) = receiver.recv().unwrap().expect("Path should be created");
    assert!(created);

    assert!(std::fs::read_dir(path.clone()).is_ok());

    // Create another db with the same name.
    let receiver = handle.create_database(storage_proxy_map.bottle_id, "test1".to_string());
    let (path, created) = receiver.recv().unwrap().expect("Path should be created");
    assert!(!created);

    // Create another db with a different same.
    let receiver = handle.create_database(storage_proxy_map.bottle_id, "test2".to_string());
    let (yet_another_path, created) = receiver.recv().unwrap().expect("Path should be created");
    assert_ne!(path, yet_another_path);
    assert!(created);

    // Delete the dbs.
    let receiver = handle.delete_database(storage_proxy_map.bottle_id, "test1".to_string());
    receiver.recv().unwrap().expect("Db should be deleted");
    let receiver = handle.delete_database(storage_proxy_map.bottle_id, "test2".to_string());
    receiver.recv().unwrap().expect("Db should be deleted");

    assert!(std::fs::read_dir(path).is_err());

    // Get another proxy map fro the same parameters.
    let second_proxy_map = handle
        .obtain_a_storage_bottle_map(
            StorageType::Local,
            Some(WebViewId::new(servo_base::id::TEST_PAINTER_ID)),
            StorageIdentifier::IndexedDB,
            url.origin(),
        )
        .recv()
        .unwrap()
        .unwrap();

    // Bottle id should be the same, because the manager returned the existing id.
    assert_eq!(second_proxy_map.bottle_id, storage_proxy_map.bottle_id);

    // Workaround for https://github.com/servo/servo/issues/32912
    #[cfg(windows)]
    std::thread::sleep(std::time::Duration::from_millis(1000));
}

#[test]
fn test_repeated_local_obtain_reuses_same_logical_rows() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);

    let origin = ServoUrl::parse("https://example.com").unwrap().origin();
    let webview = Some(WebViewId::new(servo_base::id::TEST_PAINTER_ID));

    let first = obtain_bottle_map(
        &handle,
        StorageType::Local,
        webview,
        StorageIdentifier::IndexedDB,
        origin.clone(),
    );
    let second = obtain_bottle_map(
        &handle,
        StorageType::Local,
        webview,
        StorageIdentifier::IndexedDB,
        origin.clone(),
    );

    assert_eq!(first.bottle_id, second.bottle_id);

    let registry = open_registry(&tmp_dir);
    let local_shed_count: i64 = registry
        .query_row(
            "SELECT COUNT(*) FROM sheds WHERE storage_type = 'local' AND browsing_context IS NULL;",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let shelf_count: i64 = registry
        .query_row(
            "SELECT COUNT(*) FROM shelves WHERE origin = ?1;",
            [origin.ascii_serialization().into_owned()],
            |row| row.get(0),
        )
        .unwrap();
    let bucket_count: i64 = registry
        .query_row("SELECT COUNT(*) FROM buckets;", [], |row| row.get(0))
        .unwrap();
    let bottle_count: i64 = registry
        .query_row("SELECT COUNT(*) FROM bottles;", [], |row| row.get(0))
        .unwrap();

    assert_eq!(local_shed_count, 1);
    assert_eq!(shelf_count, 1);
    assert_eq!(bucket_count, 1);
    assert_eq!(bottle_count, 4);
}

#[test]
fn test_repeated_session_obtain_reuses_same_logical_rows() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);

    let origin = ServoUrl::parse("https://example.com").unwrap().origin();
    let webview = Some(WebViewId::new(servo_base::id::TEST_PAINTER_ID));
    let browsing_context = Into::<BrowsingContextId>::into(webview.clone().unwrap()).to_string();

    let first = obtain_bottle_map(
        &handle,
        StorageType::Session,
        webview,
        StorageIdentifier::SessionStorage,
        origin.clone(),
    );
    let second = obtain_bottle_map(
        &handle,
        StorageType::Session,
        webview,
        StorageIdentifier::SessionStorage,
        origin.clone(),
    );

    assert_eq!(first.bottle_id, second.bottle_id);

    let registry = open_registry(&tmp_dir);
    let session_shed_count: i64 = registry
        .query_row(
            "SELECT COUNT(*) FROM sheds WHERE storage_type = 'session' AND browsing_context = ?1;",
            [browsing_context],
            |row| row.get(0),
        )
        .unwrap();
    let shelf_count: i64 = registry
        .query_row(
            "SELECT COUNT(*) FROM shelves WHERE origin = ?1;",
            [origin.ascii_serialization().into_owned()],
            |row| row.get(0),
        )
        .unwrap();
    let bucket_count: i64 = registry
        .query_row("SELECT COUNT(*) FROM buckets;", [], |row| row.get(0))
        .unwrap();
    let bottle_count: i64 = registry
        .query_row("SELECT COUNT(*) FROM bottles;", [], |row| row.get(0))
        .unwrap();

    assert_eq!(session_shed_count, 1);
    assert_eq!(shelf_count, 1);
    assert_eq!(bucket_count, 1);
    assert_eq!(bottle_count, 1);
}

#[test]
fn test_local_persistence_and_estimate() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);

    let origin = ServoUrl::parse("https://example.com").unwrap().origin();
    let webview = WebViewId::new(servo_base::id::TEST_PAINTER_ID);
    let storage_proxy_map = obtain_bottle_map(
        &handle,
        StorageType::Local,
        Some(webview),
        StorageIdentifier::IndexedDB,
        origin.clone(),
    );

    let (cb, rx) = GenericCallback::new_blocking().unwrap();
    handle.persisted(origin.clone(), cb).unwrap();
    assert!(!rx.recv().unwrap().unwrap());

    let (cb, rx) = GenericCallback::new_blocking().unwrap();
    handle.persist(origin.clone(), false, cb).unwrap();
    assert!(!rx.recv().unwrap().unwrap());

    let (cb, rx) = GenericCallback::new_blocking().unwrap();
    handle.persisted(origin.clone(), cb).unwrap();
    assert!(!rx.recv().unwrap().unwrap());

    let (cb, rx) = GenericCallback::new_blocking().unwrap();
    handle.persist(origin.clone(), true, cb).unwrap();
    assert!(rx.recv().unwrap().unwrap());

    let (cb, rx) = GenericCallback::new_blocking().unwrap();
    handle.persisted(origin.clone(), cb).unwrap();
    assert!(rx.recv().unwrap().unwrap());

    let (path, _created) = handle
        .create_database(storage_proxy_map.bottle_id, "estimate".to_string())
        .recv()
        .unwrap()
        .unwrap();
    let payload = vec![0x5a; 8192];
    std::fs::write(path.join("payload.bin"), &payload).unwrap();

    let (cb, rx) = GenericCallback::new_blocking().unwrap();
    handle.estimate(origin, cb).unwrap();
    let (usage, quota) = rx.recv().unwrap().unwrap();
    assert!(usage >= payload.len() as u64);
    assert!(quota > usage);
}

#[test]
fn test_storage_manager_operations_fail_for_opaque_origins() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);

    let origin = ServoUrl::parse("data:text/plain,hello").unwrap().origin();

    let (cb, rx) = GenericCallback::new_blocking().unwrap();
    handle.persisted(origin.clone(), cb).unwrap();
    assert!(rx.recv().unwrap().is_err());

    let (cb, rx) = GenericCallback::new_blocking().unwrap();
    handle.persist(origin.clone(), true, cb).unwrap();
    assert!(rx.recv().unwrap().is_err());

    let (cb, rx) = GenericCallback::new_blocking().unwrap();
    handle.estimate(origin, cb).unwrap();
    assert!(rx.recv().unwrap().is_err());
}

// Mercury: per-site clearing of IndexedDB, Cache Storage and service workers (net-2, EC11).
fn clear_sites(
    handle: &ClientStorageThreadHandle,
    sites: &[&str],
    identifiers: Vec<StorageIdentifier>,
) -> usize {
    let (sender, receiver) = generic_channel::channel().unwrap();
    handle
        .send(ClientStorageThreadMessage::ClearSites {
            sites: sites.iter().map(|site| site.to_string()).collect(),
            identifiers,
            sender,
        })
        .unwrap();
    receiver.recv().unwrap()
}

fn row_count(registry: &Connection, sql: &str, params: &[&dyn rusqlite::ToSql]) -> i64 {
    registry
        .query_row(sql, params, |row| row.get(0))
        .unwrap_or(0)
}

#[test]
// Mercury: sites with only IndexedDB data must be listed so the browser can clear them.
fn client_storage_origins_follow_database_creation_and_site_clearing() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);
    let origins = |identifier| {
        let (sender, receiver) = generic_channel::channel().unwrap();
        handle.send(ClientStorageThreadMessage::ListOrigins { identifier, sender }).unwrap();
        receiver.recv().unwrap()
    };
    let storage = obtain_bottle_map(
        &handle, StorageType::Local, None, StorageIdentifier::IndexedDB,
        ServoUrl::parse("https://a.test").unwrap().origin(),
    );
    assert!(origins(StorageIdentifier::IndexedDB).is_empty());
    handle.create_database(storage.bottle_id, "notes".into()).recv().unwrap().unwrap();
    assert_eq!(origins(StorageIdentifier::IndexedDB), ["https://a.test"]);
    assert!(origins(StorageIdentifier::Caches).is_empty());
    assert_eq!(clear_sites(&handle, &["a.test"], vec![StorageIdentifier::IndexedDB]), 1);
    assert!(origins(StorageIdentifier::IndexedDB).is_empty());
}

#[test]
fn clearing_a_site_removes_its_indexeddb_bottle_and_database_directories() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);
    let origin = ServoUrl::parse("https://a.test").unwrap().origin();

    let idb = obtain_bottle_map(
        &handle,
        StorageType::Local,
        None,
        StorageIdentifier::IndexedDB,
        origin.clone(),
    );
    let (idb_dir, created) = handle
        .create_database(idb.bottle_id, "idb1".to_string())
        .recv()
        .unwrap()
        .unwrap();
    assert!(created);
    std::fs::write(idb_dir.join("data.bin"), b"x").unwrap();
    let caches = obtain_bottle_map(
        &handle,
        StorageType::Local,
        None,
        StorageIdentifier::Caches,
        origin.clone(),
    );
    let (cache_dir, _) = handle
        .create_database(caches.bottle_id, "cache1".to_string())
        .recv()
        .unwrap()
        .unwrap();

    assert_eq!(
        clear_sites(&handle, &["a.test"], vec![StorageIdentifier::IndexedDB]),
        1
    );

    // The IndexedDB directory, its database row and its bottle are gone.
    assert!(std::fs::read_dir(&idb_dir).is_err());
    let registry = open_registry(&tmp_dir);
    assert_eq!(
        row_count(&registry, "SELECT COUNT(*) FROM bottles WHERE id = ?1;", &[&idb.bottle_id]),
        0
    );
    // The Caches bottle of the same shelf is untouched.
    assert_eq!(
        row_count(&registry, "SELECT COUNT(*) FROM bottles WHERE id = ?1;", &[&caches.bottle_id]),
        1
    );
    assert!(std::fs::read_dir(&cache_dir).is_ok());
}

#[test]
fn clearing_by_caches_leaves_indexeddb() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);
    let origin = ServoUrl::parse("https://a.test").unwrap().origin();

    let idb = obtain_bottle_map(&handle, StorageType::Local, None, StorageIdentifier::IndexedDB, origin.clone());
    let (idb_dir, _) = handle
        .create_database(idb.bottle_id, "idb1".to_string())
        .recv()
        .unwrap()
        .unwrap();
    let caches = obtain_bottle_map(&handle, StorageType::Local, None, StorageIdentifier::Caches, origin);
    let (cache_dir, _) = handle
        .create_database(caches.bottle_id, "cache1".to_string())
        .recv()
        .unwrap()
        .unwrap();

    assert_eq!(
        clear_sites(&handle, &["a.test"], vec![StorageIdentifier::Caches]),
        1
    );

    assert!(std::fs::read_dir(&cache_dir).is_err());
    assert!(std::fs::read_dir(&idb_dir).is_ok());
    let registry = open_registry(&tmp_dir);
    assert_eq!(
        row_count(&registry, "SELECT COUNT(*) FROM bottles WHERE id = ?1;", &[&idb.bottle_id]),
        1
    );
}

#[test]
fn a_site_clear_matches_by_registrable_domain() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);
    let origin = ServoUrl::parse("https://x.a.test").unwrap().origin();
    let _ = obtain_bottle_map(&handle, StorageType::Local, None, StorageIdentifier::IndexedDB, origin);

    assert_eq!(
        clear_sites(&handle, &["a.test"], vec![StorageIdentifier::IndexedDB]),
        1
    );
}

#[test]
fn a_partitioned_shelf_goes_with_its_top_level_site_and_with_its_own_site() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);
    let a = ServoUrl::parse("https://a.test").unwrap().origin();
    let b = ServoUrl::parse("https://b.test").unwrap().origin();
    // A partition keyed by a.test holding b.test, and one keyed by c.test holding a.test.
    let b_under_a = storage_traits::mercury_partition::storage_origin(&b, "b.test", Some("a.test"));
    let a_under_c = storage_traits::mercury_partition::storage_origin(&a, "a.test", Some("c.test"));
    let _ = obtain_bottle_map(&handle, StorageType::Local, None, StorageIdentifier::IndexedDB, b_under_a);
    let _ = obtain_bottle_map(&handle, StorageType::Local, None, StorageIdentifier::IndexedDB, a_under_c);

    // Both go: one is keyed by a.test, the other holds a.test.
    assert_eq!(
        clear_sites(&handle, &["a.test"], vec![StorageIdentifier::IndexedDB]),
        2
    );
    // Their bottles are gone (the shelf rows stay).
    let registry = open_registry(&tmp_dir);
    assert_eq!(
        row_count(
            &registry,
            "SELECT COUNT(*) FROM bottles WHERE identifier = 'indexeddb';",
            &[]
        ),
        0
    );
    assert_eq!(
        clear_sites(&handle, &["a.test"], vec![StorageIdentifier::IndexedDB]),
        0
    );
}

#[test]
fn an_unrelated_site_is_untouched() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);
    let origin = ServoUrl::parse("https://b.test").unwrap().origin();
    let proxy = obtain_bottle_map(&handle, StorageType::Local, None, StorageIdentifier::IndexedDB, origin);
    let (dir, _) = handle
        .create_database(proxy.bottle_id, "idb1".to_string())
        .recv()
        .unwrap()
        .unwrap();

    assert_eq!(
        clear_sites(&handle, &["a.test"], vec![StorageIdentifier::IndexedDB]),
        0
    );
    assert!(std::fs::read_dir(&dir).is_ok());
}

#[test]
fn clearing_nothing_returns_zero() {
    install_test_namespace();
    let tmp_dir = tempfile::tempdir().unwrap();
    let handle: ClientStorageThreadHandle =
        ClientStorageThreadFactory::new(Some(tmp_dir.path().to_path_buf()), false);
    assert_eq!(
        clear_sites(&handle, &[], vec![StorageIdentifier::IndexedDB]),
        0
    );
    assert_eq!(
        clear_sites(&handle, &["a.test"], vec![StorageIdentifier::IndexedDB]),
        0
    );
}
