---
title: Content Sandbox
description: The macOS Seatbelt sandbox around Mercury's content processes, its staged default, and how to test it.
---

# Content sandbox

Every Mercury tab runs in a content process. On macOS that process can confine itself with a Seatbelt profile, so a compromised page cannot read the profile, keys, `~/.ssh`, open sockets or start programs. The mechanism ships **off by default** until it is verified on a real, unlocked Mac with real media and capture; the flip is one constant.

The profile is `crates/mercury-sandbox/profiles/content.sb`, translated from Chromium's `common.sb` and `renderer.sb` (BSD-3-Clause, The Chromium Authors). It is applied with `sandbox_init_with_parameters`, so paths (a home with `"`, `)` or a newline included) reach the kernel as parameter values and never as profile text.

## Turning it on

| Command line | Effect |
| --- | --- |
| (none) | The staged default: off while `CONTENT_SANDBOX_DEFAULT_ON` is `false` |
| `--sandbox` | Confine this run's content processes (macOS only; ignored elsewhere) |
| `--no-sandbox` | Never confine them; logged once at `warn` |

Single-process runs (engine tests) never claim a sandbox. A run that cannot be confined ends the content process with exit code 70 instead of continuing unconfined: the browser shows its existing crash page and the log says "content sandbox".

## Finishing the profile: report mode

`MERCURY_SANDBOX_REPORT=1` with the sandbox on makes the content process apply `(version 1) (allow default (with report))` instead of the profile: nothing is confined and every operation is logged, loudly, to the unified log. Load the pages you care about, then read the log with the tool:

```bash
cargo run --release -p mercury-devtools --bin sandbox-denials -- --last 15m --pid <content pid>
```

It prints the operations by kind and target, denials first. Keep or delete each `UNVERIFIED` Mach service name in `content.sb` by what the log shows. An enforcing run is checked the same way with `--denials-only`: it should be empty.

## Where it lives

| File | What it does |
| --- | --- |
| `crates/mercury-sandbox/src/profile.rs` | `ProfileInputs`, `content_profile` (validates and emits parameters), `report_profile` |
| `crates/mercury-sandbox/src/layout.rs` | The bundle root and the per-run root from the four `XDG_*` variables |
| `crates/mercury-sandbox/src/env.rs` | The content process environment allow-list and `content_process_command` |
| `crates/mercury-sandbox/src/seatbelt.rs` | The `sandbox_init_with_parameters` FFI |
| `crates/mercury-sandbox/src/confine.rs` | `confine`, `confine_this_process`, the canary and `exit_unconfined` (exit 70) |
| `crates/talaria-servo/src/content_sandbox.rs` | The adapter the engine hook finds, and `SandboxSetting` |
| `third_party/servo-embedder-traits/mercury/sandbox.rs` | The engine-side trait, registry and `submit_content_sandbox!` |

The engine hooks are listed in each vendored crate's `MERCURY.md`. They are Mercury patches, never proposed upstream.

## Tests

- `cargo test --release -p mercury-sandbox` runs the pure profile and environment tests everywhere, and on macOS the process tests: real child processes confined by the real profile, in temporary directories only. Nothing is applied to the test runner.
- `cargo test --release -p mercury-sandbox --test process_files` and the other `process_*` targets need macOS; a runner that is itself sandboxed prints `SKIP (runner is sandboxed)` and fails unless `MERCURY_SANDBOX_TEST_ALLOW_SKIP=1`.
- `make test TEST_ARGS="content_sandbox"` runs the setting, adapter and command-line tests.
- `make vendored-tests` runs the engine hook's unit tests.

The profile is not finished until the real-Mac evidence exists: Apple Silicon and Intel process tests, report-mode discovery for audio, VideoToolbox and capture, an enforcing run with zero denials, real camera and microphone, and Activity Monitor showing the content processes sandboxed. Those steps are in `deferred-hands-on.md` section H; the flip conditions are in the lane brief, section 9.
