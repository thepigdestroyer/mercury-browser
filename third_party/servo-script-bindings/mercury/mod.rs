/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this whole directory is Mercury's own (lane ext-engine-a, EE21). It holds the
// request that makes a content-script global get its own compartment, so that `interface.rs`
// needs one hook line and `Bindings.conf` no `useSystemCompartment` (which would also replace
// the runtime's trusted principals, spec D-E6).

//! The ext lane's hooks into the binding generator's runtime.
//!
//! [`world`]: the compartment request a content-script global's creation sets.

pub mod world;
