// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Remote debugging in a real engine: the devtools server starts on the loopback address
//! only, and every client that connects waits for the user's answer - deny disconnects it,
//! allow greets it with the Firefox devtools protocol's root actor.
//!
//! `#[ignore]`d like the other engine tests (a GL context may hang while the screen is
//! locked; see `view_source_engine.rs`). Run it alone, in the GStreamer environment, with
//! port 7000 free:
//!
//! ```text
//! eval "$(scripts/macos/gstreamer.sh env)"
//! DYLD_FALLBACK_LIBRARY_PATH="$MERCURY_GSTREAMER_PREFIX/lib" \
//!   cargo test --release -p talaria-servo --test devtools_engine -- --ignored --exact \
//!   a_client_connection_is_asked_about_and_denied_or_allowed --nocapture
//! ```
//!
//! The runtime is `RuntimeOptions::single_process` for the same reason as there. Nothing
//! leaves the machine: the client is a `TcpStream` to `127.0.0.1:7000`.

use std::io::Read;
use std::net::TcpStream;
use std::time::{Duration, Instant};

use talaria_servo::{EventLoopWaker, RuntimeOptions, ServoRuntime};

/// How long any wait may take before the test gives up instead of hanging.
const WAIT: Duration = Duration::from_secs(90);

/// Runs the engine until `done` holds, as the application's loop does.
fn wait_for(runtime: &ServoRuntime, what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < WAIT, "timed out waiting for {what}");
        runtime.spin_event_loop();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Reads what the devtools server sends, up to `wanted` bytes or a timeout.
fn read_some(client: &mut TcpStream, wanted: usize) -> Vec<u8> {
    let mut received = Vec::new();
    let start = Instant::now();
    while received.len() < wanted && start.elapsed() < WAIT {
        let mut chunk = [0_u8; 512];
        match client.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => received.extend_from_slice(&chunk[..count]),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(error) => panic!("the devtools client could not read: {error}"),
        }
    }
    received
}

#[test]
#[ignore = "needs a real engine and the fixed loopback port 7000 free"]
fn a_client_connection_is_asked_about_and_denied_or_allowed() {
    let runtime = ServoRuntime::new(
        EventLoopWaker::new(|| {}),
        RuntimeOptions {
            gpu_canvas: false,
            experimental_web_features: false,
            block_ads_and_trackers: false,
            single_process: true,
            remote_debugging: true,
            ..RuntimeOptions::default()
        },
    );
    let devtools = runtime.devtools();

    // The server starts with the engine, on the loopback address the browser fixes.
    wait_for(&runtime, "the devtools server", || {
        devtools.server_port().is_some()
    });
    let port = devtools.server_port().expect("the server's port");
    assert_eq!(port, 7000);

    // A client that connects is not trusted: it waits for the answer.
    let mut denied = TcpStream::connect(("127.0.0.1", port)).expect("a loopback connection");
    denied
        .set_read_timeout(Some(Duration::from_secs(1)))
        .expect("a read timeout");
    wait_for(&runtime, "the first connection request", || {
        devtools.pending_id().is_some()
    });
    let id = devtools.pending_id().expect("the waiting request");
    assert!(devtools.answer(id, false));
    // Denied: the server closes the connection without a word.
    assert_eq!(read_some(&mut denied, 1), Vec::<u8>::new());

    // Allowed: the server greets the client with the Firefox devtools protocol's root actor.
    let mut allowed = TcpStream::connect(("127.0.0.1", port)).expect("a second connection");
    allowed
        .set_read_timeout(Some(Duration::from_secs(1)))
        .expect("a read timeout");
    wait_for(&runtime, "the second connection request", || {
        devtools.pending_id().is_some()
    });
    let id = devtools.pending_id().expect("the second request");
    assert!(devtools.answer(id, true));
    let greeting = String::from_utf8_lossy(&read_some(&mut allowed, 8)).into_owned();
    assert!(
        greeting.contains("\"from\":\"root\""),
        "the allowed client got {greeting:?}"
    );
}
