/* This Source Code Form is subject to the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the print lane. Add variants (and the payload types they need) here
// only, never in another lane's file or in a shared enum.

use std::fmt;

use serde::{Deserialize, Serialize};
use strum::IntoStaticStr;

/// Messages from the engine to Mercury for the `print` lane.
///
/// `Requested` is sent when the page asks to be printed: `window.print()` (with
/// `initiated_by_script: true`) or the browser's own print command for a page. The browser decides
/// what to do with it. Nothing in the engine waits for an answer.
///
/// `Debug` prints only the variant name, never a payload.
#[derive(Deserialize, IntoStaticStr, Serialize)]
pub enum PrintMsg {
    /// The page asked to print. `initiated_by_script` is `true` for `window.print()`.
    Requested { initiated_by_script: bool },
}

impl fmt::Debug for PrintMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MercuryEmbedderMsg;

    #[test]
    fn print_msg_debug_prints_the_variant_only() {
        let message = MercuryEmbedderMsg::Print(PrintMsg::Requested {
            initiated_by_script: true,
        });
        assert_eq!(format!("{message:?}"), "Print::Requested");
        assert_eq!(
            format!(
                "{:?}",
                PrintMsg::Requested {
                    initiated_by_script: true
                }
            ),
            "Requested"
        );
    }
}
