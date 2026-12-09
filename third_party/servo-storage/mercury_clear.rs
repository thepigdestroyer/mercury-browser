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
use servo_url::{ImmutableOrigin, ServoUrl};
use storage_traits::mercury_partition::origin_belongs_to_site;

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
    sites
        .iter()
        .any(|site| origin_belongs_to_site(&origin, site, &|host| reg_suffix(host).to_owned()))
}
