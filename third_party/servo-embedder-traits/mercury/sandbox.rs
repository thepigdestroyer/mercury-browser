/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the content-process sandbox hook (R14 EC1). The embedder registers its sandbox once,
// with `submit_content_sandbox!`; the engine asks for it through `content_sandbox()` and never
// names a platform. The engine enters the sandbox only when the browser asks for it, so with the
// sandbox off nothing here runs and the content process is an upstream one. A process that is
// asked to enter a sandbox that is not registered fails closed.

//! The sandbox the engine uses to start and confine its content process.

use std::path::Path;
use std::process::Command;

/// What the engine needs from the sandbox. Implemented by the embedder, in `talaria-servo`.
pub trait ContentSandboxMethods: Sync + Send {
    /// The command that starts the content process at `executable`, with the sandbox's
    /// environment and any launch restrictions already set.
    fn content_process_command(&self, executable: &Path) -> Command;

    /// Confines the calling process as a content process. Called once, in the child, before the
    /// child does any work. An error means the child must not continue, unconfined.
    fn enter(&self) -> Result<(), String>;
}

/// A registered sandbox. Built by [`submit_content_sandbox!`](crate::submit_content_sandbox).
pub struct ContentSandbox(pub &'static dyn ContentSandboxMethods);

// The macro expands in the embedder's crate, which does not depend on `inventory` itself.
#[doc(hidden)]
pub use inventory as _inventory;

inventory::collect!(ContentSandbox);

/// The first of `entries`, or `None` when there are none.
fn first_sandbox<'a>(
    entries: impl IntoIterator<Item = &'a ContentSandbox>,
) -> Option<&'static dyn ContentSandboxMethods> {
    entries.into_iter().next().map(|sandbox| sandbox.0)
}

/// The registered sandbox, or `None` when the embedder registered none.
pub fn content_sandbox() -> Option<&'static dyn ContentSandboxMethods> {
    first_sandbox(inventory::iter::<ContentSandbox>)
}

/// Confines the calling process with the registered sandbox. Fails when none is registered, so
/// a process that was asked to enter a sandbox never runs unconfined.
pub fn enter_content_sandbox() -> Result<(), String> {
    match content_sandbox() {
        Some(sandbox) => sandbox.enter(),
        None => Err("no content sandbox registered".to_owned()),
    }
}

/// Registers a sandbox for the whole process: `submit_content_sandbox!(&MY_SANDBOX);`, where
/// `MY_SANDBOX` is a `static` that implements [`ContentSandboxMethods`].
#[macro_export]
macro_rules! submit_content_sandbox {
    ($sandbox:expr) => {
        $crate::mercury::_inventory::submit! {
            $crate::ContentSandbox($sandbox)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    impl ContentSandboxMethods for Fake {
        fn content_process_command(&self, executable: &Path) -> Command {
            Command::new(executable)
        }

        fn enter(&self) -> Result<(), String> {
            Err("entered the fake sandbox".to_owned())
        }
    }

    static FAKE: Fake = Fake;

    #[test]
    fn empty_registry_is_an_error() {
        assert!(first_sandbox(std::iter::empty()).is_none());
        assert!(content_sandbox().is_none());
        assert_eq!(
            enter_content_sandbox(),
            Err("no content sandbox registered".to_owned())
        );
    }

    #[test]
    fn a_registered_implementation_is_found() {
        let entries = [ContentSandbox(&FAKE)];
        let found = first_sandbox(entries.iter()).expect("the registered sandbox is found");
        assert_eq!(
            found.enter(),
            Err("entered the fake sandbox".to_owned()),
            "the result of enter passes through"
        );
    }
}
