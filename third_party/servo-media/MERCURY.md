# Patched servo-media 0.9.0

This directory vendors `servo-media` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`22dc4612545d636bee58233379776625a3adea5b0a8bc488a0a7f6edf38417a5`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/media/servo-media`,
plus Mercury's changes in `third_party/patches/servo-media.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-media` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

1. **`lib.rs`: `Backend::create_media_source` and `Backend::is_type_supported_mse`** (lane med-1, MSE by Plan B).
   Two new trait methods with default bodies ("not supported", `false`), so a backend that knows nothing of
   Media Source Extensions (the dummy one) compiles unchanged. `create_media_source` takes a
   `GenericCallback<MseEvent>` and returns an `Arc<dyn MediaSourceBackend>`: the script thread makes the callback
   (it queues a media-element task), the backend sends its events from its own worker thread. The types are
   Mercury's (`crates/mercury-mse`, re-exported as `servo_media_player::mse`). Not in upstream; stays while
   Mercury carries its own MSE (the drop condition is in `third_party/servo-script/MERCURY.md`).

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-media.patch` and this directory
once Mercury no longer needs to change the crate.
