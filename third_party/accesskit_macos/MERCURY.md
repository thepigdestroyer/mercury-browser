# Patched accesskit_macos 0.26.3

This directory vendors `accesskit_macos` 0.26.3 under its original MIT OR Apache-2.0
license. `third_party/patches/accesskit_macos.patch` is the whole difference
from the crate as published on crates.io, and it is one file:

- `src/subclass.rs` is the file of `accesskit_macos` 0.27.3, a backport of
  [AccessKit/accesskit#835](https://github.com/AccessKit/accesskit/pull/835)
  (451885c185, the fix of
  [#823](https://github.com/AccessKit/accesskit/issues/823)).

The adapter changes the class of a window's view while the window is open and
used to put the old class back when the window closed. AppKit's Touch Bar code
observes the first responder with key-value observing, which changes the
view's class as well. Putting the old class back took that change away too,
and AppKit then failed with `Cannot remove an observer`, or crashed later
while it freed the window. Mercury crashed this way as Settings, Import and
the other secondary windows closed.

Mercury stays on 0.26.3 because newer versions need a newer `accesskit` than the
`accesskit_winit` that Slint uses.

Remove the root `[patch.crates-io]` entry, the `third_party/vendor.toml`
entry, `third_party/patches/accesskit_macos.patch` and this directory once
Slint uses `accesskit_macos` 0.27.2 or later.
