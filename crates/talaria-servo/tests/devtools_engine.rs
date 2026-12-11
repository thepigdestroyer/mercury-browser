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
fn wait_for(runtime: &ServoRuntime, what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < WAIT, "timed out waiting for {what}");
        runtime.spin_event_loop();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Reads until the server closes the connection, returning what it sent first. A connection
/// that stays open for the whole [`WAIT`] fails: a denied client must be disconnected, not
/// merely silent (m2).
fn read_until_closed(client: &mut TcpStream) -> Vec<u8> {
    let mut received = Vec::new();
    let start = Instant::now();
    loop {
        assert!(
            start.elapsed() < WAIT,
            "the devtools server did not close the connection"
        );
        let mut chunk = [0_u8; 512];
        match client.read(&mut chunk) {
            Ok(0) => return received,
            Ok(count) => received.extend_from_slice(&chunk[..count]),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(error) => panic!("the devtools client could not read: {error}"),
        }
    }
}

/// Reads until what the server sent contains `needle`, so a TCP read that delivers the packet
/// in pieces does not fail the test (m3).
fn read_until_contains(client: &mut TcpStream, needle: &str) -> Vec<u8> {
    let needle = needle.as_bytes();
    let mut received = Vec::new();
    let start = Instant::now();
    while !received
        .windows(needle.len())
        .any(|window| window == needle)
    {
        assert!(start.elapsed() < WAIT, "timed out waiting for {needle:?}");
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
    assert!(read_until_closed(&mut denied).is_empty());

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
    let greeting = String::from_utf8_lossy(&read_until_contains(&mut allowed, "\"from\":\"root\""))
        .into_owned();
    assert!(
        greeting.contains("\"from\":\"root\""),
        "the allowed client got {greeting:?}"
    );

    // Turning remote debugging off stops the server and disconnects the allowed client at
    // once, not at the next start (M3).
    devtools.disable();
    let _leftover = read_until_closed(&mut allowed);

    // The listener is stopped too: the port is free again, not held until the app quits.
    let start = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(start.elapsed() < WAIT, "the devtools port is still open");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "needs a real engine and the fixed loopback port 7000"]
fn a_port_already_in_use_is_reported_to_the_browser() {
    // Another program (a second Mercury, say) holds the fixed devtools port.
    let taken =
        std::net::TcpListener::bind(("127.0.0.1", 7000)).expect("the test takes the devtools port");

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

    // The failure reaches the browser instead of passing silently (M2).
    let mut failed = false;
    wait_for(&runtime, "the devtools start failure", || {
        failed = devtools.take_start_failure();
        failed
    });
    assert!(failed, "the browser was told the server could not start");
    assert_eq!(devtools.server_port(), None);
    drop(taken);
}
