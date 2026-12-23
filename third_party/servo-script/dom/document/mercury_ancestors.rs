// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: the ancestor chain of a document for SameSite (EC6b, net-2 lane). A new Mercury file, written
// from the HTML standard's internal ancestor origin objects list and the RFC 6265bis SameSite section;
// nothing in it is copied from Servo or another project. The hook is the `mod` line in
// `dom/document/mod.rs`; `MERCURY.md` lists it.

//! Whether a document's ancestor chain crosses sites, for the `SameSite` cookie rules (EC6b).
//!
//! A `SameSite=Strict` or `Lax` cookie is meant for a request whose whole chain (the document, its
//! parent, ..., the top level) is one site. Servo 0.8 compares only the request's initiator with the
//! top-level site, so `a.test` framed by `b.test` inside a page of `a.test` looked same-site. The engine
//! flag `RequestClient::cross_site_ancestor` closes that: [`Document::cross_site_ancestor`] is true when
//! any entry of the document's internal ancestor origin objects list is on another site than the
//! document itself, and `mercury_cookies::is_same_site_request` refuses the restricted cookies when it
//! is set.
//!
//! A top-level document has no ancestors, so it is always false. An ancestor that is not in this
//! process (a cross-origin frame of another process) is not in the list: the list is what the document
//! was created with, and a same-process chain is what this check covers (a documented gap, like the
//! workers').

use net_traits::pub_domains::Site;

use crate::dom::document::Document;

impl Document {
    /// Whether an ancestor of this document is on another site than it is (EC6b): false for a
    /// top-level document and for a chain whose every ancestor is same-site.
    pub(crate) fn cross_site_ancestor(&self) -> bool {
        if self.window().is_top_level() {
            return false;
        }
        let ancestors = self.internal_ancestor_origin_objects_list();
        let Some(ancestors) = ancestors.as_ref() else {
            return false;
        };
        let own_site = Site::from_origin(&self.origin().immutable());
        ancestors
            .iter()
            .any(|ancestor| Site::from_origin(ancestor) != own_site)
    }
}
