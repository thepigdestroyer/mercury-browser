# Patched servo-media-streams 0.9.0

This directory vendors `servo-media-streams` 0.9.0 under its original MPL-2.0
license (declared in `Cargo.toml`; MPL-2.0 headers; no licence file in the
crate). It is the crate exactly as published on crates.io (checksum
`85259b88f8e384491cfb7f29aba55ab122d8959b947492abb1517e8d55c37443`), built from
https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/media/streams`. `third_party/patches/servo-media-streams.patch` is the difference from the
published crate, and `make servo-patches-check` fails if the two disagree.

It is part of the media-capture patch described in
`third_party/servo-script/MERCURY.md`.

## Changes

1. **`lib.rs`:** `MediaStream::stop(&mut self)`, a trait method with an empty
   default, which `servo-script` calls to release a camera or microphone. The
   stream stays registered: several consumers `expect()` it in the registry.
   Upstream nothing ever stops a device stream (the registry's only
   `unregister_stream` caller is the stream's own `Drop`, which cannot run
   while the registry holds it).
