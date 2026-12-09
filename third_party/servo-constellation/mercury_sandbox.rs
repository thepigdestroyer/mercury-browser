/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: starts the macOS content process (R14 EC1). The Seatbelt profile is applied by the
// child itself, through the embedder's registered sandbox, not by the parent. The parent only
// chooses the command. With the sandbox off (`opts().sandbox` false), the child is started as an
// upstream unsandboxed one, so nothing here changes that default.

use std::env;
use std::process;

use embedder_traits::content_sandbox;
use ipc_channel::ipc::{IpcOneShotServer, IpcSender};

use crate::process_manager::Process;
use crate::sandboxing::{UnprivilegedContent, setup_common};

/// Starts the macOS content process and sends it `content`.
pub(crate) fn spawn_multiprocess(
    content: UnprivilegedContent,
) -> Result<Process, ipc_channel::IpcError> {
    let (server, token) = IpcOneShotServer::<IpcSender<UnprivilegedContent>>::new()
        .expect("Failed to create IPC one-shot server.");

    let path_to_self = env::current_exe().expect("Failed to get current executor.");
    let mut command = if content.opts().sandbox {
        // Fail closed: a browser asked to sandbox the content process with no
        // implementation registered must not start it unsandboxed.
        content_sandbox()
            .expect("Failed to start sandboxed child process!")
            .content_process_command(&path_to_self)
    } else {
        process::Command::new(&path_to_self)
    };
    setup_common(&mut command, token);

    let child = command
        .spawn()
        .expect("Failed to start content process child process!");
    // The child is always a `std::process::Child` here, so the existing
    // `Child::wait` reaps it (`Sandboxed` would never be waited for).
    let process = Process::Unsandboxed(child);

    let (_receiver, sender) = server.accept().expect("Server failed to accept.");
    sender.send(content)?;

    Ok(process)
}
