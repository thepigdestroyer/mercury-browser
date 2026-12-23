# Patched servo-script-traits 0.9.0

This directory vendors `servo-script-traits` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`161a7013b2f3da2a37bf41bcac35a3ccef1ac208e746436969f4c56fe19fbc2a`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/shared/script`,
plus Mercury's changes in `third_party/patches/servo-script-traits.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-script-traits` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

### `ScriptThreadMessage::Mercury` and the lanes' payload types — `lib.rs`, new `mercury/`

- **What:** a `Mercury(MercuryScriptThreadMsg)` variant after `ExitScriptThread` in `ScriptThreadMessage`, and the new `mercury`
  module (`mercury/mod.rs`, `mercury/page.rs`) with `MercuryScriptThreadMsg` and `PageThreadMsg`. `Debug` on the payloads
  prints only variant names.
- **Why:** the constellation sends the page lane's messages (`PermitUnload`, `StopLoading`, `ReloadBypassingCache`,
  `NavigationRefused`) to the script thread. One wrapper variant keeps the upstream enum change to a single line for all lanes.
- **Tested by:** `cargo check` of `servo-script` and the page lane's tests.
- **Drop when:** Mercury no longer needs script-thread messages, or the lane's messages move elsewhere.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-script-traits.patch` and this directory
once Mercury no longer needs to change the crate.
