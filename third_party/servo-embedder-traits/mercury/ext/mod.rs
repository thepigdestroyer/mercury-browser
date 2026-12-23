/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this whole directory is Mercury's own (lane ext-engine-a, EXT-1/EXT-3, R14e EE20,
// EE21, EE24, EE31). It holds the engine-side types of user-script/content-script injection and
// of the extension bridge. Nothing in upstream Servo refers to it.

//! The engine-side model of WebExtensions and user scripts (Mercury's `ext` lane).
//!
//! * [`options`]: what an injection asks for ([`InjectionOptions`], [`RunAt`], [`ScriptWorld`],
//!   [`CssOrigin`]) and its caps.
//! * [`patterns`]: Chrome/MDN match patterns ([`MatchPatternSet`]) and Greasemonkey globs
//!   ([`GlobSet`]), written from the documented grammar.
//! * [`document`]: which injections apply to one document ([`select_injections`]) and the blocked
//!   surfaces ([`is_blocked_surface`]).
//! * [`messages`]: the message types of the extension bridge and frame tree that cross the
//!   process boundary.
//!
//! Everything here is pure: no engine type, no I/O, so the script thread, the constellation and
//! the tests can all use it. The matcher is a second implementation of the grammar that
//! `mercury-extensions::match_pattern` parses; `talaria-servo` has a parity test for the two.

mod document;
mod messages;
mod options;
mod patterns;

pub use self::document::*;
pub use self::messages::*;
pub use self::options::*;
pub use self::patterns::*;
