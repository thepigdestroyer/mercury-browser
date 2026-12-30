# Patched sea-query-rusqlite 0.8.0

This directory vendors `sea-query-rusqlite` 0.8.0 under its own licence (`MIT OR Apache-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`1ec6038023c8517c623e5bf9606b3c54d40bc8296bb6b2986040428dd84deddd`), built from https://github.com/SeaQL/sea-query at commit
`f4f75ea470ce25572f3d3c856d6ebf1b10d6f62f`, path `sea-query-rusqlite`,
plus Mercury's changes in `third_party/patches/sea-query-rusqlite.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff sea-query-rusqlite` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

None yet. For each change, say what it does, why Mercury needs it, the upstream
file and line it changes, how it is tested and when it can be dropped.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/sea-query-rusqlite.patch` and this directory
once Mercury no longer needs to change the crate.
