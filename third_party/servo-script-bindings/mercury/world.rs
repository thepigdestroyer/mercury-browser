/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EE21). The content-script world's compartment.

use std::cell::Cell;

thread_local! {
    /// Whether the next global created by `create_global_object` is a content-script global.
    static ISOLATED_COMPARTMENT_REQUESTED: Cell<bool> = const { Cell::new(false) };
}

/// Ask `create_global_object` to put the next global in a new compartment of its own.
/// `servo-script`'s world calls it immediately before wrapping a `ContentScriptGlobalScope`.
pub fn request_isolated_compartment() {
    ISOLATED_COMPARTMENT_REQUESTED.with(|requested| requested.set(true));
}

/// Take the request: true exactly once per [`request_isolated_compartment`].
pub(crate) fn take_isolated_compartment_request() -> bool {
    ISOLATED_COMPARTMENT_REQUESTED.with(|requested| requested.replace(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_is_taken_exactly_once() {
        assert!(!take_isolated_compartment_request());
        request_isolated_compartment();
        assert!(take_isolated_compartment_request());
        assert!(!take_isolated_compartment_request());
    }
}
