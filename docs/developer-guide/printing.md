---
title: Printing
description: How ⌘P and window.print() become a paginated picture PDF and a print job, the two crates involved (mercury-print and the desktop's print module), the capture driver, and what is a stop-gap until PRINT-2.
---

# Printing

Mercury prints a page as **pictures**: ⌘P (File ▸ Print…) or a page's `window.print()` opens the
Print window with thumbnails of the page, and "Save as PDF…" or "Print…" produce an image PDF.
Text in that PDF cannot be selected or searched, and the window says so. This is the EB1 stop-gap;
PRINT-2 replaces the raster stage with paged layout (EB2) and vector text (EB3), keeping the seams
described below.

The code is in two places:

- `crates/mercury-print` (engine-free, light pool): page setup, page ranges, break selection, the
  capture state machine, the PDF writer and the print backends.
- `apps/mercury-desktop/src/print/` (the desktop): the Print window's controller, the capture
  driver's host on the real web views, the save panel and the macOS print panel.
- The engine side is one message (`servo-embedder-traits/mercury/print.rs`, `PrintMsg`) and
  `talaria-servo/src/print_requests.rs`, the queue the desktop drains.

## From ⌘P to a PDF

```text
⌘P / File ▸ Print… / window.print() / context menu
  -> PrintMsg::Requested { initiated_by_script }        (window.print(), via print_requests)
  -> print_requests queue -> engine pump -> print::take_requests
  -> PrintFlow::Request -> StartCapture(CaptureConfig)  (mercury-print/src/flow.rs)
  -> FullPageCapture (talaria-servo/src/full_page.rs) drives CaptureMachine:
       scroll state, beforeprint, resize to paper width, measure, scroll/tile/screenshot,
       restore viewport, scroll and afterprint
  -> rows -> Paginator (blank-row breaks) -> pages (thumbnails in the Print window)
  -> "Save as PDF…": encode pages (PNG/JPEG) -> krilla -> the file the user chose
  -> "Print…": the same PDF in a private temporary file -> the macOS print panel (or lp)
```

The page is laid out at the printable width (`PageSetup::content_width_css_px`) so that it
re-wraps at paper width: that is what makes the raster pages readable. Capture is at 2 device
pixels per CSS pixel (about 190 dpi on A4); a tile is at most 8,192 device pixels tall, and pages
are encoded as soon as they are cut, so memory is one tile plus the compressed pages.

`window.print()` does not block the script thread (a blocked script thread could not lay out the
capture, which would deadlock). `beforeprint` and `afterprint` are dispatched by the browser as
scripts around the capture, so ⌘P and `window.print()` behave alike and the events are untrusted
(`isTrusted` false).

## The seams (for PRINT-2 / EB2 / EB3)

- One `PageSetup` model (paper, orientation, margins, scale) for the preview, the capture, the
  writer and the backend.
- One break selection (`breaks::select_breaks`) over candidate positions with a cost: EB1 feeds
  it blank pixel rows; EB2 will feed it the fragment tree (forced/allowed/avoided).
- The PDF writer takes `PageContent::Image`; EB3 adds `PageContent::Vector` to the same writer and
  the same `krilla::Document`.
- One `PrintFlow`, whose `StartCapture` effect becomes `StartLayoutPagination` in PRINT-2.
- One engine message, `PrintMsg::Requested`; EB2/EB3 add `PrintMsg::Document { .. }` in the same
  file.

## The vendored hooks (Servo 0.8)

| Hook | File | Drop when |
|---|---|---|
| `PrintMsg`, the `Print(PrintMsg)` variant, `mod print;`, `pub use`, the Debug arm | `third_party/servo-embedder-traits/mercury/{print,mod}.rs` | never (Mercury's scaffold) |
| `fn Print` in `impl WindowMethods`, `mod print;`, `mercury_print` | `third_party/servo-script/dom/window/{window,mod,print}.rs` | Servo implements `print()` itself |
| `undefined print();` | `third_party/servo-script-bindings/webidls/Window.webidl` | same |

The hooks are exported into `third_party/patches/*.patch`; `make servo-patches-check` fails when
the vendored directories and the patches disagree. `third_party/*/MERCURY.md` describes each
change.

## Running the engine test

`crates/talaria-servo/tests/print_engine.rs` is `#[ignore]`d (a software rendering context still
opens a GL context and may hang while the screen is locked). Run it on an unlocked screen, in
the GStreamer environment:

```text
eval "$(scripts/macos/gstreamer.sh env)"
DYLD_FALLBACK_LIBRARY_PATH="$MERCURY_GSTREAMER_PREFIX/lib" \
  cargo test --release -p talaria-servo --test print_engine -- --ignored --test-threads=1
```

## Not done yet

- The real print panel and a real printer are hands-on only (`deferred-hands-on.md`, the Print-1
  section): no test opens a panel or talks to a printer, and `lp` is never run by a test.
- Vector/selectable text, paged layout, `@page`, `break-*`, print stylesheets, headers and
  footers are PRINT-2 (EB2/EB3).
