// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: the storage key of a global scope (EC8, net-2 lane, decision N2-D5). A new Mercury file; nothing in
// it is copied from Servo or another project. The call sites are in `dom/storage/*`, `dom/indexeddb/*`,
// `dom/serviceworker/*`, `dom/globalscope/broadcastchannel.rs` and `dom/workers/sharedworker.rs`;
// `MERCURY.md` lists them.

//! The origin a global scope's storage is kept under: the plain origin for a first party, a synthetic
//! partition origin for a third party (`storage_traits::mercury_partition::storage_origin`).
//!
//! The storage code of Servo 0.8 keys everything by `ImmutableOrigin`, so partitioning is one different value
//! at every call site, not a new message field. A worker uses the key of the document that created it (its
//! `network_partition_key`), as its requests do.

use servo_url::ImmutableOrigin;
use storage_traits::mercury_partition::{site_of_host, storage_origin};

use crate::dom::globalscope::GlobalScope;

impl GlobalScope {
    /// The storage key of this global: see the module comment.
    pub(crate) fn storage_origin(&self) -> ImmutableOrigin {
        let mutable_origin = self.origin();
        let origin = mutable_origin.immutable();
        // Mercury: an IP literal is its own site (`site_of_host`), not the PSL's last two labels.
        let site = match origin.host() {
            Some(host) => site_of_host(&host.to_string(), &|host| {
                net_traits::pub_domains::reg_suffix(host).to_owned()
            }),
            None => return origin.clone(),
        };
        let top_level_site = self.network_partition_key().map(|site| match site {
            net_traits::pub_domains::Site::Opaque(_) => String::new(),
            net_traits::pub_domains::Site::Tuple { host, .. } => host.to_string().to_ascii_lowercase(),
        });
        storage_origin(origin, &site, top_level_site.as_deref())
    }
}
