// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: site matching for the storage files and threads (EC8/EC11, net-2 lane). A new Mercury file; nothing
// in it is copied from Servo or another project. The hooks are in `webstorage/mod.rs` (T6) and
// `client_storage.rs` (T8); `MERCURY.md` lists them.

//! Which stored origins belong to a site that the shell asked to clear.
//!
//! A stored origin can be a plain origin (`https://x.a.test`) or a synthetic partition key that
//! `storage_traits::mercury_partition` made (`https://<len>.a.test.b.test.partition.invalid`). Clearing
//! `a.test` must go into both: the entries of the site itself and every partition keyed by it (or holding it
//! as the embedded host). An origin whose name cannot be parsed is not cleared, and it is not a panic either
//! (the descriptor may come from a corrupt `localstorage.json` or an old version).

use log::warn;
use net_traits::pub_domains::reg_suffix;
use rusqlite::{Connection, OptionalExtension};
use servo_url::{ImmutableOrigin, ServoUrl};
use storage_traits::client_storage::StorageIdentifier;
use storage_traits::mercury_partition::{origin_belongs_to_site, site_of_host};

/// The origin of a stored origin descriptor name, if it parses.
pub fn origin_of_descriptor(name: &str) -> Option<ImmutableOrigin> {
    match ServoUrl::parse(name) {
        Ok(url) => Some(url.origin()),
        Err(_) => {
            warn!("Skipping a storage origin descriptor that does not parse as a URL");
            None
        },
    }
}

/// Whether a stored origin descriptor name belongs to one of `sites`.
pub fn descriptor_belongs_to_sites(name: &str, sites: &[String]) -> bool {
    let Some(origin) = origin_of_descriptor(name) else {
        return false;
    };
    origin_belongs_to_sites(&origin, sites)
}

/// Whether `origin` belongs to one of `sites` (by its own site or by its partition key).
pub fn origin_belongs_to_sites(origin: &ImmutableOrigin, sites: &[String]) -> bool {
    sites.iter().any(|site| {
        // Mercury: an IP host is its own site, as `origin_belongs_to_site` compares it.
        origin_belongs_to_site(origin, site, &|host| {
            site_of_host(host, &|h| reg_suffix(h).to_owned())
        })
    })
}

/// Obtaining a bucket creates empty bottles for every endpoint. Only a database
/// in the requested bottle is evidence of data for that endpoint.
pub fn client_storage_origins(
    connection: &Connection,
    identifier: StorageIdentifier,
) -> rusqlite::Result<Vec<String>> {
    let mut query = connection.prepare(
        "SELECT DISTINCT shelves.origin FROM shelves
         JOIN sheds ON sheds.id = shelves.shed_id
         JOIN buckets ON buckets.shelf_id = shelves.id
         JOIN bottles ON bottles.bucket_id = buckets.id
         JOIN databases ON databases.bottle_id = bottles.id
         WHERE sheds.storage_type = 'local' AND bottles.identifier = ?1
         ORDER BY shelves.origin",
    )?;
    query.query_map([identifier.as_str()], |row| row.get(0))?.collect()
}

/// Clears the client-side storage bottles of the requested `identifiers` for every shelf of the local shed
/// whose origin belongs to one of `sites` (EC11, net-2). Returns the number of shelves that were cleared.
///
/// The rows are deleted by `ON DELETE CASCADE`; the directories of the databases are removed first, and a
/// shelf whose directory could not be removed is kept so that the shell can report "restart to finish".
pub fn clear_client_storage_for_sites(
    connection: &mut Connection,
    sites: &[String],
    identifiers: &[StorageIdentifier],
) -> usize {
    let Ok(tx) = connection.transaction() else {
        warn!("Could not start the transaction that clears client storage");
        return 0;
    };

    let shelves = {
        let Ok(mut statement) = tx.prepare(
            "SELECT shelves.id, shelves.origin
             FROM shelves
             JOIN sheds ON shelves.shed_id = sheds.id
             WHERE sheds.storage_type = 'local';",
        ) else {
            warn!("Could not read the storage shelves to clear");
            return 0;
        };
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        });
        match rows {
            Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
            Err(error) => {
                warn!("Could not read the storage shelves to clear: {error:?}");
                Vec::new()
            },
        }
    };

    let mut cleared = 0;
    for (shelf_id, origin_name) in shelves {
        let Some(origin) = origin_of_descriptor(&origin_name) else {
            continue;
        };
        if !origin_belongs_to_sites(&origin, sites) {
            continue;
        }
        let bucket_id: Option<i64> = tx
            .query_row("SELECT id FROM buckets WHERE shelf_id = ?1;", [shelf_id], |row| {
                row.get(0)
            })
            .optional()
            .unwrap_or(None);
        let Some(bucket_id) = bucket_id else {
            continue;
        };

        let mut shelf_cleared = false;
        for identifier in identifiers {
            let bottles = {
                let Ok(mut statement) =
                    tx.prepare("SELECT id FROM bottles WHERE bucket_id = ?1 AND identifier = ?2;")
                else {
                    continue;
                };
                let rows = statement.query_map((bucket_id, identifier.as_str()), |row| {
                    row.get::<_, i64>(0)
                });
                match rows {
                    Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
                    Err(_) => Vec::new(),
                }
            };
            for bottle_id in bottles {
                let paths = {
                    let Ok(mut statement) = tx.prepare(
                        "SELECT directories.path
                         FROM directories
                         JOIN databases ON directories.database_id = databases.id
                         WHERE databases.bottle_id = ?1;",
                    ) else {
                        continue;
                    };
                    let rows = statement.query_map([bottle_id], |row| row.get::<_, String>(0));
                    match rows {
                        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
                        Err(_) => Vec::new(),
                    }
                };
                let mut all_removed = true;
                for path in paths {
                    if let Err(error) = std::fs::remove_dir_all(&path) &&
                        error.kind() != std::io::ErrorKind::NotFound
                    {
                        warn!("Could not remove a storage directory, keeping its shelf: {error:?}");
                        all_removed = false;
                    }
                }
                if all_removed && tx.execute("DELETE FROM bottles WHERE id = ?1;", [bottle_id]).is_ok() {
                    shelf_cleared = true;
                }
            }
        }
        if shelf_cleared {
            cleared += 1;
        }
    }

    if let Err(error) = tx.commit() {
        warn!("Could not commit the client storage clearing: {error:?}");
    }
    cleared
}
