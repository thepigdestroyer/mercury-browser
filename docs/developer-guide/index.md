---
title: Developer Guide
description: How the Mercury Browser codebase is organised, how to build and test it, and how to prepare a focused contribution.
---

# Developer Guide

Mercury is written in Rust, with its interface in Slint, on the published Servo 0.8 engine, plus a few small patches kept as exported patches against vendored crates. It builds on macOS, on Apple Silicon and on Intel Macs. The browser logic doesn't know about Servo, and the interface doesn't know about the browser logic's internals, so most behaviour can be tested without starting the engine or opening a window. This guide shows where Mercury ends, where Servo begins, and how to test the seam between them.

Work happens on the `mercury` branch. Each feature is developed on its own branch, starts with tests, is reviewed by someone other than its author, and merges once the full checks pass.

## A useful reading order

1. [Development setup](setup.md): build the app on macOS (Apple Silicon or Intel), with its GStreamer copy and the build slots.
2. [Architecture](architecture.md): follow commands from Slint to a web view and events back to the interface.
3. [Servo integration](servo-integration.md): rendering through Metal, media, content blocking, process isolation and shutdown.
4. [Testing and quality](testing.md): the checks to run for the area you changed.
5. [Hands-on checklist](hands-on-checklist.md): what to try by hand, because automated runs can't click.
6. [Vendored patches](vendored-patches.md): the rules for the few patched dependencies.
7. [Continuous integration](continuous-integration.md): what CI and the release workflow check, and the dependency policy.
8. [Licence compliance](licence-compliance.md): what Mercury must credit and publish when it ships, how the credits page is generated, and the notes on the LGPL libraries, Slint, codecs and patents.
9. [Origins and credits](origins.md): what came from Hermes Browser and what Mercury added.
10. [Saved logins](passwords.md): the Keychain store, the password manager and the worker that keeps Keychain calls off the interface thread.
11. [Camera and microphone](media-capture.md): how pages get them, and testing with fake devices only.
12. [PDF viewer](pdf.md): how a PDF reaches the viewer, where PDFium comes from and how it is pinned, the helper process and its protocol, and the limits.
13. [Media Source Extensions](media-source.md): how `MediaSource` and `SourceBuffer` run on Mercury's own backend, the development switch, and the test pages.
14. [Testing Media Source Extensions](mse-testing.md): the one command for the window run (pages, WPT, dash.js, Shaka, hls.js), the failure classes, and the by-hand list for real sites.
15. [Content sandbox](sandbox.md): the macOS Seatbelt confinement of content processes, staged off, and how to finish and verify its profile.
16. [Releases](releases.md): the macOS disk image, the Linux archive, the update manifest and the documentation site.
17. [Contributing](contributing.md): how to prepare a focused, reviewable change.

## Repository map

| Path | Purpose |
| --- | --- |
| `apps/mercury-desktop` | The application: window, macOS menu bar, shortcuts, file panels, settings window glue, start-up and an orderly quit on every path, and the glue for history, bookmarks, downloads, find in page, sessions, saved logins, camera and microphone, site security, the filter lists and Now Playing |
| `crates/mercury-ui` | The Slint interface: tab strip and tab search, address bar, new tab page, settings window, dialogs, pickers, browser menu, About window, the history, bookmarks, import and downloads windows, find bar, site information popover |
| `crates/talaria-core` | Browser logic with no engine inside: tabs (pinned, restored), navigation, address resolution, page requests, find, the HTTPS policy, the clipboard rules, commands and events, tested with fake web views |
| `crates/talaria-servo` | The bridge to Servo: web views, content blocking, permission and dialog requests, media and the media session, downloads, find in page, error pages, the HTTP cache, proxies, clearing data at exit |
| `crates/mercury-settings` | Settings, search engines and their keywords, stored as `settings.json` in the profile, and the saved session (`session.json`) |
| `crates/mercury-appearance` | How Mercury looks, as data: the palettes and the contrast rules each one must pass, the tab-group colours, the one-letter group-key map, and the resolving of the stored layout, palette and tab-group settings into values for the interface. No engine and no Slint |
| `crates/mercury-pdf` | The PDF viewer without PDFium, the engine or the interface toolkit: the protocol with the helper process, the client, the helper's serve loop and the model of what to draw ([details](pdf.md)) |
| `crates/mercury-pdfium` | The PDFium backend of the viewer and the helper process's entry point (`mercury-browser --pdf-worker`); PDFium is loaded at run time from a prebuilt library ([details](pdf.md)) |
| `crates/mercury-ui` theme layer | `ui/theme/chrome-palette.slint` (two colour tables, one `out` property per role) and `ui/theme/chrome-metrics.slint` (the chrome's sizes) are filled from `mercury-appearance` by `mercury_ui::apply_look` (`src/theme`), which the desktop calls once per window and on every settings change (`settings::apply_chrome_theme`). New roles and sizes: `.superpowers/sdd/ui-lanes.md`, "Colours and sizes". `pixel-diff` (`crates/mercury-devtools`) and `scripts/dev/render-scenes.sh` prove a change draws what it drew before |
| `crates/mercury-store` | SQLite storage for history, bookmarks, downloads, site settings, recent searches, protection records and the reading list. Provides search and address-bar suggestions |
| `crates/mercury-omnibox` | The address bar's smart answers, with no engine and no interface: the calculator (with percent, constants and functions), unit conversion, and time-zone conversion on the bundled IANA data. `answer()` gives one answer or none for what was typed |
| `crates/mercury-site-settings` | What the user decided per site, as data: origin patterns, the setting axes with their allow, block and ask values and lifetimes, last-used times and auto-revoke, the protocol-handler table, and the one-time import of the existing lists. No engine, no Slint and no clock: the profile-data worker applies its change journal through `mercury-store` |
| `crates/mercury-protection` | The protections model, with no engine and no Slint: the per-site settings and their resolution, the level presets, the exception list, the local-network access rule, the screen-geometry rounding, the cross-site bounce tracker, the compatibility list, the per-tab counters, the weekly tally and the panel's view model ([details](testing.md#protections-model)) |
| `crates/mercury-passwords` | Saved logins in the macOS Keychain, a password generator, CSV import and export ([details](passwords.md)) |
| `crates/mercury-passkeys` | Passkeys and security keys: the built-in manager, USB keys, credential-exchange import and export ([details](passkeys.md)) |
| `crates/mercury-password-manager` | The logic between `mercury-passwords` and the interface: the list in Settings, editing, the authentication gate before a password is shown or copied, manual fill, saving HTTP sign-ins ([details](passwords.md#the-password-manager-in-the-browser)) |
| `crates/mercury-downloads` | The download engine: fetching files, resuming after an interruption, stopping cleanly at quit |
| `crates/mercury-import` | Reading history and bookmarks from Chromium-based browsers, Firefox and bookmark files |
| `crates/mercury-filter-lists` | The ad and tracker filter lists as data files with a manifest, the engine built from them at start-up, and the background updates |
| `crates/mercury-site-security` | Internationalised names shown safely, Mercury's network, certificate and crash pages, and the certificate-exception request |
| `crates/mercury-proxy` | Which proxy Mercury uses, with no engine inside: the system's proxy settings as data, the choice between them and the `http_proxy`, `https_proxy` and `no_proxy` variables, and `mercury_proxy::apply_process_proxy`, which every reqwest client that talks to the web calls so that it goes where Servo's requests go |
| `crates/mercury-dnr` | The `declarativeNetRequest` evaluator for browser extensions: rule parsing, limits, URL filters, and the verdict or request rewrite for one request, without the engine ([details](extensions.md#declarativenetrequest-mercury-dnr)) |
| `crates/mercury-extensions` | Browser extensions without the engine: reading and verifying `.crx` and `.xpi` packages, the manifest, the update-check model and the permission model ([details](extensions.md)) |
| `crates/mercury-tab-snapshots` | Small pictures of the open tabs, for the Orbit view, kept in memory only: the shrink to at most 480 by 300 pixels, the store under a 128 MB cap and the rules for when a picture is taken ([details](servo-integration.md#tab-snapshots)) |
| `crates/mercury-option-keys` | The ⌥ group-key state machine, a pure module with injected time: quick ⌥ + letter passes to the page, a 0.4 s hold opens the "Switch group" card, letter then digit then ⌥ up commits. Nothing wires it into the keyboard yet |
| `crates/mercury-toolbar` | The toolbar's items and their order, as data: the item kinds and their stored ids, the leading and trailing regions around the address field with the rules that keep them valid and repair a damaged or newer file, and customise-mode undo. No engine and no Slint |
| `crates/mercury-release` | Writes, signs and checks the update manifest (`update.json`) that each release carries |
| `crates/mercury-credits` | The credits tool: writes the page of licence texts, copyright lines, notices and MPL source pointers for every crate built into the app, and checks that every crate can be credited ([details](licence-compliance.md#the-credits-page-and-its-tool)) |
| `crates/mercury-servo-patches` | The tool that vendors, patches, checks and upgrades the crates in `third_party/` |
| `crates/mercury-iconset` | A build tool: renders the app icon's SVG into the macOS iconset |
| `crates/mercury-devtools` | Development and CI tools in Rust: the loopback server for `tests/`, the smoke test's screenshot checker, the CI scripts' helpers |
| `third_party` | Vendored crates, each the published crate plus Mercury's exported patch in `third_party/patches/`: `gaol`, `surfman`, `servo-canvas`, `servo-default-resources` (so that Mercury's own error pages can be used), the `servo-script`, `servo-script-bindings`, `servo-media-streams` and `servo-media-gstreamer` crates patched for camera and microphone, the engine base (`servo`, `servo-config`, `stylo_static_prefs`, the three message crates, `servo-net`, `servo-webgl`, `servo-layout`, `servo-layout-api`: preferences, the message scaffold, backports from post-0.8 Servo, SpiderMonkey 153.7.0 through `servo-script-webcrypto`), and the other crates (Servo's, and Slint's winit backend), vendored unchanged and kept ready for patches. `vendor.toml` lists them, `make servo-patches-check` checks them, and each has a `MERCURY.md` explaining the change |
| `scripts/macos` | GStreamer set-up, the app bundle, signing and their tests |
| `scripts/ci`, `.github/workflows` | Continuous integration, release builds and the documentation deploy |
| `scripts/dev`, `.opencode` | The build slots (`build-slot.sh`) and the disk guard plugin and skill that the AI coding agents work under ([setup](setup.md#build-slots)) |
| `spikes/mse` | A research spike, not part of the app and not built by `make`: a Cargo workspace of its own that plays MSE-style streams through GStreamer's `msesrc`, to decide whether it can back `MediaSource`; build and run it only through `spikes/mse/run.sh` |
| `tests/pages` | Local test pages for rendering, media, dialogs, controls and canvas |
| `docs` | This MkDocs site and its screenshots |
| `crates/mercury-toolbar` | **In preview, unmerged.** The toolbar's items and their order, as data: the item kinds and their stored ids, the leading and trailing regions around the address field with the rules that keep them valid and repair a damaged or newer file, and customise-mode undo. No engine and no Slint |
| `crates/mercury-containers` | **In preview, unmerged.** The container model: isolated cookie and storage jars per tab, container identity (name, colour, icon presets) and the tab-to-container map. No engine, window or disk |
| `crates/mercury-autofill` | **In preview, unmerged.** The pure model behind autofill: what a form field is for, and which saved login, address, card or remembered value to offer first |
| `crates/mercury-backup` | **In preview, unmerged.** One-file profile backup and restore: a consistent database copy, the settings and session files, optional password encryption (Argon2id and AES-256-GCM), and the daily scheduling and pruning rules |
| `crates/mercury-page-extras` | **In preview, unmerged.** The pure models of the page-extras group: bookmark all tabs, sorting, bulk edit, tags and keywords, bookmarklets and buttons, notes, hide-UI and share modes, page watches and the library hub |
| `crates/mercury-profiles` | **In preview, unmerged.** The profile registry: named, coloured identities, each with its own data directory, stored in `profiles.json` with path confinement and the normal, guest and private mode rules |
| `crates/mercury-app-launcher` | **In preview, unmerged.** The model of a Mercury web app and of the Dock apps generated for profiles and web apps: manifest parsing, installability, bundle identity, the generated `Info.plist` and `launch.json`, and the tiny launcher executable |
| `crates/mercury-spotlight-model` | **In preview, unmerged.** The CoreSpotlight model for history and bookmarks, platform-free: index eligibility, stable identifiers, title cleaning and caps, the snapshot and its diff, and the per-profile index and domain names |
| `crates/mercury-capture` | **In preview, unmerged.** Everything about a screenshot, a full-page picture, a QR code or recognised text that needs no window, engine or AppKit: the checked RGBA frame, stitching and the scroll plan, QR matrices, OCR reading order, and the export and pasteboard seams |
| `crates/mercury-boosts` | **In preview, unmerged.** What you change on a site as data: Boosts (per-site CSS, zapped elements, a site font) and user style sheets and scripts, with matching, limits, validation and the JSON form |
| `crates/mercury-panes` | **In preview, unmerged.** The pure layout model of split view, glance and web panels: a pane tree with split ratios, focus order and rectangle layout, and the panel and glance descriptions. No engine, window or disk |
| `crates/mercury-workspaces` | **In preview, unmerged.** Workspaces ("spaces") inside one window: named tab sets, the Essentials pins every workspace shares, and the mapping between the model and the saved session |
| `crates/mercury-webrtc` | **In preview, unmerged.** WebRTC backends behind the backend-neutral `PeerBackend` trait: a fake backend now, with the libwebrtc and GStreamer `webrtcbin` backends planned |

A row marked **In preview, unmerged** is the direct wave's work on its own lane: the crate is not in `origin/integration` yet, so it is not part of the workspace this guide otherwise describes.

`mercury-store`, `mercury-passwords`, `mercury-password-manager`, `mercury-downloads` and `mercury-import` are libraries with their own tests, and the app's history, bookmarks, downloads, saved-logins and import windows use them.

## Rules that apply everywhere

- Product code is Rust and Slint only. No new Python, Node or other scripting-language code, in the browser or in its tooling: write tools in Rust, or in POSIX shell when it is a few lines of glue. JavaScript is allowed only where it must run inside a page through Servo. The repository's own tools are in `crates/mercury-devtools`. No Swift or Objective-C source either: call Apple frameworks from Rust through `objc2`.
- Reuse first. Before writing a feature, look for working code: a library, a Servo backport or pull request, or another browser's code under a compatible licence. Don't rewrite a working library just to change its language. C and C++ libraries (GStreamer and SpiderMonkey, for example) are linked and called from Rust through a binding crate or FFI; each gets an entry in `THIRD-PARTY-NOTICES.md` and its licence text in `LICENSES/`. LGPL libraries are linked dynamically only, and GPL libraries are never linked or bundled.
- Only `talaria-servo` names Servo types, apart from the rendering and keyboard glue in `mercury-desktop` that already does.
- `talaria-core` depends on nothing but `url`, and does no I/O and never reads the clock.
- Every new file names its licence: an SPDX header for PolyForm Noncommercial 1.0.0, or an entry in `REUSE.toml` for files that can't hold a comment. Never change an existing file's licence. `CONTRIBUTING.md` in the repository has the exact rules. Call Mercury source-available, never open source.
- Code copied or adapted from another project goes in a file of its own that names the source repository, tag or commit, path and licence at the top, gets an entry in `THIRD-PARTY-NOTICES.md`, and keeps the upstream licence: MPL-2.0, or a permissive one (Apache-2.0, MIT, BSD-2-Clause, BSD-3-Clause) with the upstream copyright notice kept and the licence text in `LICENSES/`. Never port GPL or LGPL code; take ideas only. Never paste outside code into a PolyForm file.
- Build, lint and test in release mode, so that one set of Servo artefacts serves all three.
- Make platform limits visible instead of claiming support that isn't there.
