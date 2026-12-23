/* This Source Code Form is subject to the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the print lane's side of `window.print()`. The page only asks; the browser decides and
// prints (or not). Nothing here waits for an answer, and nothing here reads the page.

use content_security_policy::sandboxing_directive::SandboxingFlagSet;
use embedder_traits::{EmbedderMsg, MercuryEmbedderMsg, PrintMsg};
use script_bindings::codegen::GenericBindings::WindowBinding::Window_Binding::WindowMethods;

use crate::dom::window::window::Window;

impl Window {
    /// Asks the browser to print this page, from `window.print()`. Nothing waits for an answer.
    pub(crate) fn mercury_print(&self) {
        let document = self.Document();
        if !may_print(
            document.has_active_sandboxing_flag(SandboxingFlagSet::SANDBOXED_MODALS_FLAG),
            document.is_fully_active(),
        ) {
            return;
        }
        self.send_to_embedder(EmbedderMsg::Mercury(
            Some(self.webview_id()),
            MercuryEmbedderMsg::Print(PrintMsg::Requested {
                initiated_by_script: true,
            }),
        ));
    }
}

/// A page may ask to print only when its sandbox allows modals (the same rule as the other dialogs
/// of a window) and when it is fully active.
fn may_print(sandboxed_modals: bool, fully_active: bool) -> bool {
    fully_active && !sandboxed_modals
}

#[cfg(test)]
mod tests {
    use super::may_print;

    #[test]
    fn sandboxed_document_cannot_print() {
        assert!(!may_print(true, true));
    }

    #[test]
    fn inactive_document_cannot_print() {
        assert!(!may_print(false, false));
    }

    #[test]
    fn normal_document_can() {
        assert!(may_print(false, true));
    }
}

// Mercury: print lane.

