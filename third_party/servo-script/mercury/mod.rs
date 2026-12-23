/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this whole directory is Mercury's own (lane ext-engine-a, EXT-1/EXT-3). Upstream files
// call into it through hook lines only, each marked `Mercury:` and listed in MERCURY.md.
// Nothing in upstream Servo refers to it.

//! The script thread's Mercury code, one submodule per lane feature.

pub(crate) mod ext;
