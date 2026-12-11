/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this whole directory is Mercury's own (lane ext-engine-a, EXT-1/EXT-3, R14e EE20,
// EE21, EE24, EE31). Upstream files call into it through hook lines only, each marked
// `Mercury:` and listed in MERCURY.md. Nothing in upstream Servo refers to it.

//! The engine side of user scripts and WebExtensions in the script thread.
//!
//! [`user_content`]: URL-filtered user scripts and styles at their injection points (EE20).
//! [`world`]: the content-script world, one global per (window, extension) (EE21).

pub(crate) mod bridge;
pub(crate) mod user_content;
pub(crate) mod world;
