/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

pub(crate) use self::window::*;
pub(crate) mod dissimilaroriginwindow;
pub(crate) mod history;
mod layout_image;
pub(crate) mod location;
mod print; // Mercury: the print lane (print-1).
pub(crate) mod screen;
pub(crate) mod scrolling_box;
// Mercury: SCR-1 (ED20), the smooth-scroll state and its easing live in their own module.
pub(crate) mod smooth_scroll;
pub(crate) mod useractivation;
#[allow(clippy::module_inception, reason = "The interface name is Window")]
pub(crate) mod window;
pub(crate) mod windowproxy;
