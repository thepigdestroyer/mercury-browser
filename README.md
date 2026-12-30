<p align="center">
  <img src="docs/assets/readme-banner.svg" width="100%" alt="Mercury Browser: a Rust browser built on Servo">
</p>

<p align="center">
  <a href="https://github.com/thepigdestroyer/mercury-browser/actions/workflows/ci.yml?query=branch%3Amaster"><img src="https://github.com/thepigdestroyer/mercury-browser/actions/workflows/ci.yml/badge.svg?branch=master" alt="Continuous integration on master"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20(Apple%20Silicon%3B%20Intel%20from%20source)-2a1f4f" alt="Platform: macOS on Apple Silicon, and on Intel when built from source">
  <img src="https://img.shields.io/badge/engine-Servo%200.9-ff8a2f" alt="Engine: Servo 0.9">
  <img src="https://img.shields.io/badge/status-preview-orange" alt="Status: preview">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-PolyForm%20Noncommercial%20%2B%20MPL--2.0-blue" alt="License: PolyForm Noncommercial 1.0.0 and MPL-2.0"></a>
</p>

<p align="center">
  <a href="https://thepigdestroyer.github.io/mercury-browser/"><strong>Documentation</strong></a>
  ·
  <a href="docs/developer-guide/hands-on-checklist.md"><strong>Hands-on checklist</strong></a>
  ·
  <a href="https://github.com/thepigdestroyer/mercury-browser/releases"><strong>Releases</strong></a>
</p>

Mercury is a desktop web browser written in Rust. [Servo](https://servo.org/) renders the pages. [Slint](https://slint.dev/) draws everything around them: windows, menus, dialogs. What we're after is a complete everyday browser for the Mac with no Chromium and no WebKit anywhere underneath.

It began life as a fork of [Hermes Browser](https://github.com/KaykCaputo/hermes-browser) written by Kayk Caputo, and some Hermes code is still here. Most of what you'll find was rewritten or added after the fork; the platform changed, the engine is newer (Servo 0.9 with Mercury's own patches), and the interface has been rebuilt with five themes, two layouts (Mercury, with a tab bar that floats over the page, and Classic, with a tab strip), and dedicated Settings, Protections, Site Data, Print and Import windows. Think of it as a separate project with Hermes as an ancestor rather than a Hermes variant. [Origins](#origins) details what came from where.

Why the name? Well, Mercury was the Roman name for Hermes, the messenger god, and the browser core is called **Talaria** after his winged sandals.

<p align="center">
  <img src="docs/screenshots/mercury-new-tab.png" width="49%" alt="Mercury Browser's new tab page in Dark mode">
  <img src="docs/screenshots/mercury-servo.png" width="49%" alt="servo.org open in Mercury Browser in Dark mode">
</p>

> [!IMPORTANT]
> This is a preview. Use a separate profile and avoid sensitive browsing. `master` is the default branch. Some features are still experimental or have only a library implementation.

> [!WARNING]
> Web pages run in separate Servo content processes confined by macOS Seatbelt by default (`--no-sandbox` disables it for diagnostics). There's no Apple Developer ID behind the app yet: it's signed ad hoc, so macOS complains the first time you open it (signed update verification is built in via **About Mercury Browser → Check for updates**).

## Scope

Mercury is (eventually) meant to be a full browser, not a demo shell around an engine. It should have what people expect from Safari, Firefox or Chrome: tabs, history, bookmarks, downloads, saved logins, permission prompts, find in page, media controls, settings and an orderly quit. All of it drawn natively and running on one engine that isn't Blink, Gecko or WebKit.

Some scoping limits are deliberately small for now:

- macOS comes first, Apple Silicon in particular. I started this project with myself in mind as an end user and what I have is a MacBook. Intel Macs build and run it from source too (the Mac I develop on now is one); only the packaged app and disk image are Apple Silicon only. Linux still compiles and CI tests, though I haven't checked the newest rounds of work there by hand, and Windows isn't being built right now and is a low priority ATM.
- Mercury uses the released `servo` crate (0.9.0). Engine changes live in `third_party/` as patches with a note explaining each change.
- Privacy is the default. Ads and trackers are blocked out of the box, an outside service only hears from Mercury when a feature needs one (and you can turn that feature off; the filter-list update, at most once a day, is one), and nothing collects crash reports.
- Printing uses Mercury's [print pipeline](docs/developer-guide/printing.md). [Extension support](docs/developer-guide/extensions.md) is experimental. DRM is unavailable.

## Aims

1. **A complete browser on an independent engine.** You shouldn't need to fall back to another browser for everyday browsing. The exception is sites that depend on engine features Servo doesn't have yet, will update as those get added.
2. **Native and quiet.** A real macOS menu bar, macOS file panels, Keychain storage for passwords, Now Playing integration. Windows never steal focus or make noise on their own.
3. **An interface of its own, and yours to shape.** The current windows still follow the look Mercury inherited from Hermes. A complete redesign will replace them, and it will be far more customisable than a typical browser: themes, layouts, and a toolbar arranged the way you want it.
4. **Safe defaults.** No click, no pop-up. The same goes for file pickers and handing a link to another app. Permission requests are out in the open, and your answer lasts for the session unless you tell Mercury to keep it.
5. **Small, reviewable changes.** Every feature gets its own branch and starts with tests; someone other than its author reviews it, and it merges only once the full checks pass. How all of that works is in the developer guide.
6. **Upstream-friendly.** Engine bugs found along the way are written up with file and line references, so they can be fixed in Servo itself.

## How it fits together

```mermaid
flowchart TB
  subgraph app["apps/mercury-desktop: the macOS app"]
    ui["mercury-ui<br/>Slint windows, tab strip, settings, dialogs"]
    shell["window, menu bar, shortcuts,<br/>file panels, orderly quit"]
  end
  core["talaria-core<br/>tabs, navigation, commands, events"]
  web["talaria-servo<br/>web views, content blocking,<br/>permissions, media"]
  security["mercury-site-security<br/>error pages, certificate exceptions,<br/>safe host names"]
  servo[("Servo 0.9<br/>plus patches in third_party/")]
  subgraph data["profile data"]
    store["mercury-store<br/>history and bookmarks (SQLite)"]
    settings["mercury-settings"]
    passwords["mercury-passwords<br/>macOS Keychain"]
    manager["mercury-password-manager<br/>list, edit, import, fill"]
    downloads["mercury-downloads"]
    import["mercury-import<br/>Chromium, Firefox, bookmark files"]
    filters["mercury-filter-lists<br/>ad and tracker lists,<br/>updated in the background"]
  end
  ui --- shell
  shell --> core --> web --> servo
  shell --> data
  manager --> passwords
  web --> security
  servo --> gpu["Metal through WGPU"]
  servo --> media["GStreamer 1.28"]
```

| Part | What it does |
| --- | --- |
| `apps/mercury-desktop` | The application: window, menus, shortcuts, file panels, start-up and an orderly quit on every path |
| `crates/mercury-ui` | The Slint interface: tab strip, address bar, settings window, dialogs, pickers, and the history, bookmarks, downloads, find, import and site information views |
| `crates/talaria-core` | Browser logic with no engine inside: tabs, navigation, commands and events, testable with fake web views |
| `crates/talaria-servo` | The bridge to Servo: web views, content blocking, permission and dialog requests, media |
| `crates/mercury-store` | History and bookmarks in SQLite, with search and address-bar suggestions |
| `crates/mercury-site-settings` | What the user decided per site, as data: origin patterns, allow, block and ask with lifetimes, protocol handlers |
| `crates/mercury-settings` | Settings, search engines and their keywords |
| `crates/mercury-passwords` | Saved logins in the macOS Keychain, a password generator, CSV import and export |
| `crates/mercury-passkeys` | Passkeys: Mercury's built-in manager (Keychain storage, Touch ID verification, software authenticator), USB security keys and credential-exchange (CXF) import and export, wired into desktop management UI |
| `crates/mercury-password-manager` | The password manager's logic between the Keychain crate and the Settings window: the list, editing, CSV import and export, the Touch ID gate, manual fill and saving HTTP sign-ins |
| `crates/mercury-downloads` | The download engine: fetching files, resuming after an interruption, stopping cleanly at quit |
| `crates/mercury-import` | Reading history and bookmarks from Chromium-based browsers, Firefox and bookmark files |
| `crates/mercury-devtools` | Development and CI tools: the loopback server for `tests/`, the smoke test's screenshot checker and the CI scripts' helpers |
| `crates/mercury-filter-lists` | The ad and tracker filter lists as data files: the manifest and its SHA-256 checks, the compiled engine's cache and the background updates |
| `crates/mercury-site-security` | Site security with no engine inside: safe display of host names, Mercury's network, certificate and crash error pages, and certificate-exception requests |
| `crates/mercury-appearance` | How Mercury looks, as data: the palettes and the contrast rules each one must pass, the tab-group colours and the resolving of the stored appearance settings into values for the interface, with no engine and no Slint |
| `crates/mercury-pdf` | The PDF viewer without PDFium, the engine or the interface toolkit: the protocol with the helper process, the client, the helper's serve loop and the model of what to draw |
| `crates/mercury-pdfium` | The PDFium backend of the PDF viewer and the helper process's entry point (`mercury-browser --pdf-worker`); PDFium is loaded at run time from a prebuilt library, not linked |
| `crates/mercury-credits` | A build tool: writes `credits.html`, the licence texts of every crate built into the app, and checks that every crate can be credited (`make credits-check`) |
| `crates/mercury-proxy` | Which proxy Mercury uses, with no engine inside: the system's proxy settings, the choice between them and the `http_proxy`, `https_proxy` and `no_proxy` variables, and the one function that gives any other HTTP client (downloads, the PDF viewer's fetch) the same proxy as Servo |
| `crates/mercury-option-keys` | The ⌥ group-key state machine with no engine inside: from the keys, the focus and the groups it says whether a key goes to the page, which group or tab to switch to, and when the tab bar shows the groups' keys; time is passed in, so it is tested without a clock |
| `crates/mercury-toolbar` | The toolbar's items and their order, as data: the item kinds and their `settings.json` ids, the leading and trailing regions around the address field with the rules that keep them valid and repair a damaged or newer file, and customise-mode undo; no engine and no Slint |
| `crates/mercury-iconset` | A build tool: renders the app icon's SVG into the macOS iconset (`scripts/macos/make-icns.sh`) |
| `crates/mercury-release` | A release tool: writes and signs the update manifest (`update.json`) published with each release |
| `crates/mercury-servo-patches` | A build tool: vendors a Servo crate exactly as published, exports Mercury's changes to it as a patch and checks them (`make servo-patches-check`) |
| `third_party/` | Patched copies of a few dependencies, and Servo crates vendored as published so they can be patched, each with a `MERCURY.md` explaining the change |

## Where things stand

The table tracks development areas. An implementation can be present in the workspace while its desktop controls, platform checks or default activation are still pending.

| Area | Status | Notes |
| --- | --- | --- |
| Page rendering, GPU compositing through Metal, GPU canvas and WebGL | ✅ Done | |
| Tabs, pages that open tabs, pop-up blocking, pages closing their own tab | ✅ Done | Pop-ups need a click in the page |
| Address bar, seven search engines with keywords such as `@wikipedia` | ✅ Done | DuckDuckGo by default |
| Settings window: search, appearance (five themes, Light/Dark/System), tab groups, home page, clearing data on exit | ✅ Done | The Appearance and Tab groups sections are in |
| Page dialogs, permission prompts, HTTP sign-in | ✅ Done | Prompts never take the keyboard from you |
| Site information: padlock and popover, error pages for network and certificate problems, safe display of look-alike host names, HTTPS-only mode | ✅ Done | Typed `http://` addresses try HTTPS first. HTTPS-only is a setting, off by default. No certificate details yet (Servo doesn't give them) |
| Native drop-down menus, colour picker, macOS file panel, right-click menu | ✅ Done | Pickers open only after a click |
| macOS menu bar, Tools menu and About window | ✅ Done | Includes **Tools** menu for Mercury Tools windows and **Check for updates** in About |
| Quitting cleanly from the window, ⌘Q, the Dock, log-out or a terminal signal | ✅ Done | |
| Audio and video through GStreamer 1.28, bundled with the app | ✅ Done | |
| Media Source Extensions (MSE): fMP4 and WebM through GStreamer | ✅ Done | On by default (`MSE_ON_BY_DEFAULT = true`; `MERCURY_DEV_MSE=0` disables it). All 11 real-window MSE pages (`basic`, `split-av`, `switch`, `seek`, `remove`, `quota`, `object-url`, `abort`, `tracks`, `underrun`, `quality`) and 96 `mercury-mse-gst` pipeline tests pass on macOS Apple Silicon |
| Ad and tracker blocking at the network level | ✅ Done | EasyList, EasyPrivacy and Brave lists |
| Network privacy: third-party cookies blocked, Global Privacy Control sent first, the proxy applied to every hop | ✅ Done | The network policy keeps no record of what a page loads; a request without a partition key counts as third party |
| System proxy settings and an HTTP disk cache | ✅ Done | |
| Password storage in the Keychain, profile import, download engine | ✅ Done | Their windows are in the rows below |
| Passwords in Settings: search, edit, generate, CSV import and export, fill a login by hand, save HTTP sign-ins | ✅ Done | Touch ID or your login password first to show, copy or export one; copied secrets block script clipboard reads until cleared. Nothing is filled or saved on its own yet |
| Session restore and reopening closed tabs | ✅ Done | |
| History window, address-bar suggestions and inline completion | ✅ Done | Includes keyboard scrolling for screen readers |
| Bookmarks bar and manager, import and export | ✅ Done | Includes keyboard scrolling for screen readers |
| Import window for other browsers' data | ✅ Done | Chromium-based browsers and Firefox |
| Downloads list, saving links and pages | ✅ Done | |
| Find in page | ✅ Done | |
| PDF viewer: PDFs open in the tab, drawn from pages that PDFium renders in a helper process | ✅ Done | No forms, no annotations, no screen-reader access to the page text |
| Links opened from other apps and a second launch | ✅ Done | |
| Tab audio indicator, mute, and macOS Now Playing | ✅ Done | |
| Pinned tabs, dragging to reorder, tab search, duplicate tab, close other tabs | ✅ Done | |
| Tab groups: the floating tab bar, with a planet for each group | ✅ Done | Switch, make, rename, recolour and close groups, and move tabs between them |
| Themes: Signal (default), Forest, Abyss, Glacier and Ember, light and dark, plus the Private palette | ✅ Done | Applies across the redesigned interface, windows and layout switcher |
| Text input: IME composition, marked text, clauses and replacement ranges | ✅ Done | macOS input methods and `contenteditable` |
| ⌥ group switching, with the groups' keys shown on the tab bar | ✅ Done | |
| View source, with highlighting, and a site's images following the network policy | ✅ Done | |
| HSTS preload list, and the tool that refreshes it | ✅ Done | |
| Cut, copy, paste and Async Clipboard (`navigator.clipboard`) | ✅ Done | Frame-gated and activation-checked; password-manager secrets on the pasteboard refuse script reads automatically |
| Camera and microphone | ✅ Done | macOS only. Video calls (WebRTC) aren't supported |
| Location | ✅ Done | macOS `CoreLocationSource` with frame checks and permission prompt. Automated runs leave the system provider off |
| Filter lists as separate files, updated in the background | ✅ Done | |
| Servo patches: safety checks, frame identity, permissions policy, accessibility tree, network/cookie/cache policy, HSTS, per-host certificate exceptions, site data, printing, view source, MSE, smooth scrolling, CSS counters/ellipsis/line-clamp, form-fill hooks and leave-page prompts | ✅ Done | Carried as vendored patches on Servo 0.9.0 in `third_party/` |
| Customisable interface | ✅ Done | Five selectable themes, two layouts, tab-group controls and Toolbar Customisation in Mercury Tools |
| Screen-reader labels for Mercury's own windows (toolbar, tabs, address bar, menus, dialogs, Settings and the other windows) | ✅ Done | Long-list keyboard scrolling added (history, bookmarks manager), covered by automated snapshots, verified with `a11y_real_adapter --gpu` (21/21 pass), and verified live via macOS `AXUIElement` on the bundled v0.3.0 Apple Silicon app across Menu Bar, Main Window, Settings, and Mercury Tools (3 windows, 168 nodes) |
| Accessibility of web pages (a screen reader reading what a page says) | ✅ Done | Implemented (roles, names, states, values, actions, iframes, character/line text runs, caret and text selection, live regions and `ariaNotify`, tables, geometry/scroll transforms, damage coalescing and macOS `MercuryPageAccessibility` graft), verified by 80 headless Servo page tests and live macOS `AXUIElement` grafting into `AXWebArea` on the bundled v0.3.0 Apple Silicon app |
| Signed update verification | ✅ Done | **About Mercury Browser → Check for updates** fetches and verifies `update.json` + `update.json.minisig` against embedded minisign public key(s) with multi-key rotation support and version monotonicity |
| Phishing & malware protection | ✅ Done | Local community feeds (OpenPhish + URLhaus) downloaded and cached locally with zero browsing URLs sent to third parties; manageable in **Tools → Security & Services…** |
| Search suggestions (DuckDuckGo) | ✅ Done | Opt-in (off by default, disabled in private windows, never sends URLs); toggleable in **Tools → Security & Services…** |
| Password breach checks (HIBP k-anonymity) | ✅ Done | Sends only a 5-character SHA-1 prefix with `Add-Padding: true` to Have I Been Pwned; available in **Tools → Security & Services…** |
| On-demand page translation | ✅ Done | Configurable LibreTranslate-compatible endpoint (HTTPS or local loopback) with instant restore-original in **Tools → Security & Services…** |
| Permissions policy (location, async clipboard, notifications and gated features) | ✅ Done | Frame and origin policy checks active for geolocation, async clipboard and notifications |
| Protection panel: what a site tried and what was blocked | ✅ Done | Global and per-site shields, category toggles and weekly tally |
| Site settings and site data: one place for each site's permissions and data | ✅ Done | Per-site permissions, zoom, sound, autoplay, site-data viewer and forget-on-close |
| Omnibox: open tabs, recent searches, instant answers, `@` scopes and modifier-Return | ✅ Done | |
| Printing and full-page screenshots | ✅ Done | macOS print panel, Linux CUPS, original PDF printing and full-page PNG capture |
| Developer tools: per-tab console window and remote debugging server | ✅ Done | Optional remote debugging via `servo-devtools` 0.9 |
| Tab organisation, gestures, navigation basics and download safety | ✅ Done | Multi-select tabs, saved group presets, idle auto-close, trackpad swipe, history popups, Open File, quit warning and per-file-type download rules |
| macOS integration: Share sheet, Services and Open at Login | ✅ Done | |
| Media extras: video context-menu actions and save video frame | ✅ Done | |
| Private windows | ✅ Done | Temporary profile wiped on exit, dedicated Private palette and private link cleaning |
| Energy saver: idle tab sleeping, occlusion throttling and Low Power Mode | ✅ Done | |
| Link cleaning: tracking-parameter stripping and Copy clean link | ✅ Done | |
| Containers | 🟡 Partly | Containers and tabs opened in one are in **Tools → Workspaces & Containers…**. A container only labels its tabs so far: they share cookies and sign-ins with every other tab |
| Workspaces | 🟡 Partly | Workspaces are made, switched and deleted in **Tools → Workspaces & Containers…** (`mercury-workspaces`). Switching does not change which tabs are shown yet |
| Split view | 🟡 Partly | The panes are modelled in `mercury-panes`; nothing in the interface opens a split yet |
| Autofill | 🟡 Partly | Address and card profiles are kept in **Tools → Autofill Profiles…**; Mercury does not fill them into pages yet |
| Backup | ✅ Done | Encrypted profile backup/inspect/restore (`mercury-backup`) wired into **Tools → Backup, Profiles & Web Apps…** |
| Reader mode and reading list | ✅ Done | `mercury-reader` wired into **Tools → Reading List & Reader…** and **Tools → Toggle Reader Mode** |
| Tab capture and sharing | 🟡 Partly | Full-page screenshots are in the File menu. Capturing part of a page and QR codes are in `mercury-capture`, with no way to start them yet |
| Toolbar customisation | 🟡 Partly | Which buttons show and in what order is chosen in **Tools → Workspaces & Containers…** and saved (`mercury-toolbar`). The toolbar does not follow it yet |
| Page extras and boosts | 🟡 Partly | Boosts, notes and bookmarklets work in **Tools → Boosts, Notes & Watches…** (`mercury-boosts`, `mercury-page-extras`). Watched pages are listed there but not checked for changes yet |
| Profiles and web apps | ✅ Done | `mercury-profiles` and `mercury-app-launcher` wired into **Tools → Backup, Profiles & Web Apps…** |
| Notifications | ✅ Done | Web Notifications permission prompt, sanitization/rate-limiting and native macOS/Linux delivery wired into the engine event pump |
| Passkeys and extensions | ✅ Done | Desktop manager UI, Keychain/Touch ID storage, CXF import/export, secure-context `navigator.credentials` / `PublicKeyCredential` WebAuthn DOM bridge with browser-authoritative origin/RP-ID checks, unpacked/CRX extension loading, DNR rules and automatic content-script injection in **Tools → Passkeys, Extensions & Spotlight…** |
| Spotlight integration | ✅ Done | `mercury-spotlight-model` wired to macOS CoreSpotlight and Handoff delegate via **Tools → Passkeys, Extensions & Spotlight…** |
| Content process sandbox (macOS Seatbelt) | ✅ Done | Enabled by default on macOS (`CONTENT_SANDBOX_DEFAULT_ON = true`, `--no-sandbox` diagnostic override). Verified live on Apple Silicon with HTTPS browsing, CoreAudio/AudioToolbox and VideoToolbox hardware decoding, all 55 fake camera/microphone capture checks, and all 21 Seatbelt process security tests |
| macOS disk image and Linux archive | ✅ Done | Published on [GitHub Releases](https://github.com/thepigdestroyer/mercury-browser/releases) with SHA-256 checksums, signed `update.json`, artifact attestations and LGPL sources |
| Release verification | ✅ Done | Release workflow signs `update.json` with minisign and attests build provenance; browser verifies signatures in **About Mercury Browser → Check for updates** |
| macOS releases signed with a Developer ID and notarised | 🗓️ Planned | Needs an Apple Developer ID |

## Problems and limits

**From the engine**

- Adaptive streaming (MSE) is enabled by default (`MERCURY_DEV_MSE=0` disables it). DRM (EME) is unavailable, and playback depends on the codecs bundled with GStreamer.
- Passkey management (Keychain/Touch ID + CXF + secure-context `navigator.credentials` WebAuthn bridge) and extension loading/DNR/content-script injection are wired. Camera and microphone capture on macOS does not enable WebRTC video calls.
- Mercury's engine patches add frame and Permissions Policy checks; Async Clipboard (`navigator.clipboard`) is frame- and activation-gated and refuses script reads while a password secret is on the pasteboard.
- Mercury offers a certificate exception only for local addresses without HSTS. It trusts one certificate for one hostname until you remove the exception in **Settings → Site data** or quit Mercury. Public sites have no exception option.
- "Leave this page?" shows up on reloads and ordinary navigations. Closing a tab skips it.
- Refuse a navigation while a page is still loading and the page can get stranded in its loading state, because Servo has already stopped it by the time it asks Mercury.
- The [content sandbox](docs/developer-guide/sandbox.md) is enabled by default on macOS (Seatbelt); Linux content sandboxing is not yet implemented.
- Site compatibility is whatever Servo implements. Expect the odd page to look or behave differently than it does elsewhere.
- CSS masks work with images and gradients. A mask that points at an SVG `<mask>` element is ignored, and the element is shown whole.

**From where Mercury is right now**

- The PDF viewer shows pages, finds and copies text and follows links; it has no forms and no annotations, and a screen reader cannot read the text of a PDF page. PDFium comes as a prebuilt library without V8 and without XFA, so no JavaScript inside a PDF runs.
- There's no Apple Developer ID yet. Hence the ad hoc signature and the warning on first launch.
- Signed update checking is built into **About Mercury Browser → Check for updates** (verifying `update.json` and `update.json.minisig` against embedded minisign public key(s) with key-rotation support), and opens the verified release download page; automatic self-updating in place is not built.
- Releases carry an ad-hoc signed macOS disk image (Apple Silicon only) and a Linux x86-64 archive, with SHA-256 checksums, signed `update.json`, LGPL sources and build-provenance attestations ([how to check them](docs/user-guide/installation.md#verify-a-download)). Neither is notarised. An Intel Mac builds the app from source with `make run`; `make app-macos` is Apple Silicon only.
- Building is heavy. A cold build compiles the whole of Servo and wants 15–20 GB free while it runs.
- Saved logins sit in the Keychain and you can fill one in by hand (right-click the password field), but Mercury doesn't fill them in or save the ones you type into a page's sign-in form on its own. That needs engine hooks, which are on the patch list.
- Camera, microphone and system location access are macOS only.

## What's still pending

- Separate cookies and storage for the tabs of a container.
- A way to open a split view, to capture part of a page and to show an address as a QR code.
- Filling saved address and card profiles into pages.
- Showing only the tabs of the current workspace, a toolbar that follows the chosen layout, and checking watched pages for changes.
- Developer ID signing and notarisation of the macOS release, once there is an Apple Developer ID.

## Quick start

### Download for macOS (Apple Silicon)

Download the latest build from [GitHub Releases](https://github.com/thepigdestroyer/mercury-browser/releases/latest) (macOS Apple Silicon `.dmg` and Linux x86-64 `.tar.gz`, with `.sha256` checksums):

1. Download `Mercury-Browser-<version>-macos-arm64.dmg` from the [latest release](https://github.com/thepigdestroyer/mercury-browser/releases/latest). It needs an M1 or later and macOS 13 Ventura or later. To check the download first, see [Verify a download](docs/user-guide/installation.md#verify-a-download).
2. Open the disk image and drag **Mercury Browser** onto **Applications**.
3. Open it the first time. The app is signed ad hoc and **not notarised by Apple**, so macOS blocks the first launch; choose **Done**, then allow it once:
   - on macOS 13 or 14: Control-click (or right-click) Mercury Browser in Applications, choose **Open**, then **Open** again;
   - on any version, including macOS 15 and later where right-click → Open no longer works: **System Settings → Privacy & Security**, scroll to **Security**, click **Open Anyway**, confirm, and open the app again.

The full steps, and what to do if macOS says the app is damaged, are in [Install Mercury](docs/user-guide/installation.md#the-first-launch-allowing-mercury-past-gatekeeper).

### Build on macOS (Apple Silicon and Intel)

You'll need the Xcode command-line tools and [rustup](https://rustup.rs/). The Rust version is pinned in `rust-toolchain.toml` and installs itself on the first build. Servo's build scripts also need `uv`, or Python 3.11 or later, on your `PATH`.

```bash
git clone https://github.com/thepigdestroyer/mercury-browser.git
cd mercury-browser
git checkout master
make gstreamer-macos
make run
make app-macos
```

`make gstreamer-macos` downloads and unpacks GStreamer 1.28.9 for this user only, `make run` builds and starts the optimised browser, and `make app-macos` builds `dist/Mercury Browser.app`.

The steps are the same on an Intel Mac apart from the last, and nothing needs Homebrew:

- If you have no Homebrew, install [`uv` with its standalone installer](https://docs.astral.sh/uv/getting-started/installation/) and let it fetch a Python for Servo's code generator (`uv python install 3.12`). Make sure `~/.local/bin` is on your `PATH`.
- `make gstreamer-macos` fetches GStreamer's universal packages, so it is the same on both kinds of Mac. `make ci-tools` downloads the pinned `shellcheck`, `actionlint` and `cargo-deny` for either.
- The GitHub CLI (`gh`) is optional.
- `make app-macos` and the disk image are Apple Silicon only. On an Intel Mac, start the browser with `make run`.

### Linux

On Debian and Ubuntu, this installs the packages CI uses, then builds and starts Mercury:

```bash
make install-linux-deps
make run
```

On other distributions, install the equivalent compiler, Fontconfig, X11, Wayland and GStreamer development packages.

## Everyday commands

| Command | What it does |
| --- | --- |
| `make doctor` | Check the tools a build needs |
| `make check` | Type-check every target and feature |
| `make fmt` | Format the code |
| `make lint` | Clippy with warnings as errors |
| `make test` | The full test suite |
| `make test-servo-net` | The vendored servo-net tests (part of `make test`) |
| `make qa` | Formatting, lint and tests together |
| `make build-release` | Build the optimised workspace |
| `make app-macos` | Build the macOS app bundle |
| `make package-macos` | Build the app bundle and its disk image |
| `make test-bundle-macos` | Check the bundle's contents and signature |
| `make test-capture-macos` | Check camera and microphone capture with fake devices |
| `make ci-tools` | Download the pinned shellcheck, actionlint and cargo-deny |
| `make deny` | Dependency licences and advisories |
| `make lint-scripts` | Shell scripts and workflows, and the licence headers |
| `make servo-patches-check` | Check `third_party/` against the published crates |
| `make docs` | Build the documentation site |

## Keyboard shortcuts (macOS)

| Shortcut | Action |
| --- | --- |
| `⌘T` / `⌘W` | New tab / close tab |
| `⌘L` | Go to the address bar |
| `⌘R` / `⇧⌘R` | Reload / reload bypassing the cache |
| `⌘P` / `⌘I` | Print / Page Info |
| `⇧⌘N` | New private window |
| `⌥⌘E` / `⌘E` | Open or close the tab bar's list / use selection for Find |
| `⌘[` or `⌘←` / `⌘]` or `⌘→` | Back / forward |
| `⌃Tab` or `⇧⌘]` / `⌃⇧Tab` or `⇧⌘[` | Next tab / previous tab |
| `⌘1` … `⌘8`, `⌘9` | Go to a tab, go to the last tab |
| `⌘=` / `⌘-` / `⌘0` | Zoom in / zoom out / actual size |
| `⇧⌘T` | Reopen the last closed tab |
| `⇧⌘A` / `⌥⌘W` | Search tabs / close other tabs |
| `⌘F` / `⌘G` / `⇧⌘G` | Find in the page / next match / previous match |
| `⌘D` / `⇧⌘B` / `⌥⌘B` | Bookmark this page / show or hide the bookmarks bar / bookmarks manager |
| `⌘Y` / `⇧⌘⌫` | History / clear browsing data |
| `⇧⌘J` / `⌘S` | Downloads / save the page |
| `⇧⌘M` | Mute or unmute the active tab |
| `⌘,` | Settings |
| `⌘Q` | Quit |

## Documentation

The full documentation is a searchable site at [thepigdestroyer.github.io/mercury-browser](https://thepigdestroyer.github.io/mercury-browser/), built from [`docs/`](docs/index.md):

- the **user guide** covers installation, browsing, downloads, media, the camera and microphone, privacy and troubleshooting;
- the **developer guide** covers setup, architecture, the Servo integration, testing, vendored patches, releases and contributing;
- the **[hands-on checklist](docs/developer-guide/hands-on-checklist.md)** lists what to try by hand on each build, because automated runs can't click, log out or use real devices.

## Contributing

Bug reports, reduced test cases, tests, documentation fixes and focused pull requests are all welcome. Before you send a change, run:

```bash
make qa
```

If a page breaks, try it in Servo's own `servoshell` first. If it breaks there too, the fix belongs in Servo.

Mercury's own tools are Rust or POSIX shell, not scripts in another language: the loopback server for the test pages, the smoke test's screenshot checker and the CI helpers live in `crates/mercury-devtools`. Servo's own build scripts still need Python, as above.

Contributions are accepted under the terms in [CONTRIBUTING.md](CONTRIBUTING.md). They come in under the licence of the files they change, and you agree that I can also offer your contribution under a commercial licence.

The `.opencode/` folder holds project tooling for the AI coding agents used in development: a disk guard that limits how many builds run at once and deletes build output after every round, plus the skill that tells the agents how to work with it.

## Origins

Mercury was originally forked from [Hermes Browser](https://github.com/KaykCaputo/hermes-browser) by Kayk Caputo, a Linux-first browser shell around Servo 0.7. Thanks to Kayk for the starting point. The first tab model, the bridge to Servo and the Slint window all began in Hermes, and Hermes's 38 commits are the first of more than 2,000 on the `master` branch.

Everything since has been Mercury's own work. It moved to a new platform (macOS, on Apple Silicon first and now Intel too) and a newer engine (Servo 0.9, with its own patches), and it gained new crates for history, bookmarks, settings, passwords, downloads, import, site security, filter lists and releases, along with most of the features listed above. Much of the inherited code was rewritten along the way. The interface has since been rebuilt with custom themes, tab groups, layout switching and dedicated desktop panels. The files that came from Hermes keep the MPL-2.0 licence Hermes used; see [License](#license).

## License

Mercury Browser is source-available, and free for non-commercial use. Read it, fork it, change it and share your changes for personal use, study, research, hobby projects, or use by a charity, school, public research body or government. Making money from it, or using it in or for a commercial product or service, needs a commercial licence from me: open an issue to ask.

Two licences cover the code, and every file says which one applies in an `SPDX-License-Identifier` line at the top (files that can't hold a comment are listed in [`REUSE.toml`](REUSE.toml)):

- **[PolyForm Noncommercial 1.0.0](LICENSES/PolyForm-Noncommercial-1.0.0.md)** for everything written for Mercury. Copyright © 2026 Mrinal Joshi and the Mercury Browser contributors.
- **[Mozilla Public License 2.0](LICENSES/MPL-2.0.txt)** for the files that came from Hermes Browser or contain code from it (Copyright © 2026 Kayk Caputo), for files adapted from other MPL-2.0 projects such as Servo, and for Mercury's changes to those files.

[LICENSE](LICENSE) explains the split and [NOTICE](NOTICE) has the copyright notice. Versions published before 17 November 2026 were released entirely under the MPL-2.0 and stay available under it. Third-party dependencies, vendored code in `third_party/` and the bundled filter lists keep their own licences and notices. The macOS app also bundles LGPL libraries (GStreamer, FFmpeg, GLib, proxy-libintl and libnice) as separate dynamic libraries, and each release attaches their source. It also bundles libjpeg-turbo: this software is based in part on the work of the Independent JPEG Group.

The frame bridges in `apps/mercury-desktop/src/rendering/` follow Slint's Servo example, and the macOS bridge adapts its `metal.rs` (https://github.com/slint-ui/slint, tag `v1.17.1`, MIT, © SixtyFPS GmbH); see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) and [LICENSES/MIT-slint-examples.txt](LICENSES/MIT-slint-examples.txt).
