# Patched servo-layout-api 0.9.0

This directory vendors `servo-layout-api` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`fb0ffcdadcd444f975910031373304f0b1f6185aa9f09ae4079667690b8994b4`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/shared/layout`,
plus Mercury's changes in `third_party/patches/servo-layout-api.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-layout-api` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

The standalone test manifest enables `zeroize` derives for the published constellation traits.
`make vendored-tests` exercises this dependency outside the browser workspace.

Changes made by lane K0 (engine base, 19 Nov 2026).

### Caret in contenteditable (servo/servo#48253) — `lib.rs`

- **What:** backport of servo/servo#48253 "Render caret inside of contenteditable elements" (merge commit `cd332167d`).
  `GenericLayoutDataTrait::set_text_run_selection` takes a second argument, `new_paints_caret: bool` (`lib.rs`, about line
  94). Implemented in `servo-layout` (`dom.rs`) and called from `servo-script` (`dom/characterdata/characterdata.rs`).
- **Why:** see `third_party/servo-layout/MERCURY.md`.
- **Tested by:** `tests/pages/compat-editing.html`.
- **Drop when:** the Servo bump that contains PR #48253 (B1).

## Changes: page accessibility (lane a11y-1, 21 Nov 2026)

### `SUPPORTED_ARIA_ROLES` is no longer consulted — `accessibility.rs`

- **What:** a comment only. Layout no longer limits a node's role to the safe list; `mercury_a11y::roles` maps the whole
  ARIA role set. The statics stay for script's `computedRole`.
- **Drop when:** upstream servo#46241 lands.

## Changes: page accessibility (lane a11y-2, 9 Dec 2026)

### Announcements reach layout with the reflow request (EE8) — `accessibility.rs`, `lib.rs`

- **What:** new `Announcement { text: String, high: bool }` (an `ariaNotify()` call: its text and whether
  `priority` was `"high"`), and `ReflowRequestAccessibility` gains `announcements: Vec<Announcement>`.
  Script queues the announcements of the document's `AccessibilityData` and drains them into this field
  at reflow; layout turns each into a transient live node (see `servo-layout/MERCURY.md`).
- **Why:** there is no embedder API for announcements, so `ariaNotify()` and live text reach the
  platform adapter as ordinary tree updates.
- **Upstream:** none.
- **Tested by:** `crates/talaria-servo/tests/a11y_live.rs` (`headless_servo_*`, run by
  `make test-a11y-pages` where Servo can render).
- **Drop when:** upstream adds an announcement API to AccessKit or Servo.
Changes made by lane txt-1 (text, 21 Nov 2026).

### Typed highlights for text runs (EB7) — new `highlights.rs`, `lib.rs`, `layout_node.rs`

- **What:** new module `highlights.rs`: `HighlightKind` (`Composition`, `CompositionSelected`, `FindMatch`, `ActiveFindMatch`,
  `TextFragment`, `Spelling`, `Grammar`, `Custom(u32)`), `TextHighlight { kind, range }`, `TextHighlights = Vec<TextHighlight>`,
  `Decoration`/`DecorationSet`, `Segment` and `resolve_segments(run_range, highlights)`, which clips highlights to a text run,
  drops empty ones and splits overlaps: the winning background is `FindMatch < TextFragment < ActiveFindMatch` (`Custom` ranks
  below all), decorations stack and paint in the order composition, selected composition, spelling, grammar. `lib.rs`: the module,
  its re-exports, `malloc_size_of_is_0!` for the two plain types, and the trait method
  `GenericLayoutDataTrait::set_text_run_highlights(&self, TextHighlights) -> bool` next to `set_text_run_selection`.
  `layout_node.rs`: `LayoutNode::text_node_highlights` next to `text_node_selection`, so layout can ask for the initial value
  of a run it builds.
- **Why:** layout paints one range per text run (the selection). IME composition is underlined now; find in page, text fragments
  and spell check need typed ranges that script owns and layout only paints.
- **Upstream:** none (the CSS Custom Highlight API is not implemented in 0.8).
- **Tested by:** 13 unit tests in `highlights.rs` and `servo-layout/tests/highlights.rs`.
- **Drop when:** never as a whole; reconcile if upstream adds highlights.

## Changes: selection (lane a11y-2, 9 Dec 2026)

### The document and control selection at a reflow (EE6-C) — `accessibility.rs`, `lib.rs`

- **What:** `AccessibilitySelection { document: Option<DomSelectionEnds>, control: Option<ControlSelection> }`,
  `DomSelectionEnds { anchor, focus: (OpaqueNode, usize) }` (UTF-32 offsets in the node's text) and
  `ControlSelection { node, start, end, backward }`, plus `ReflowRequestAccessibility::selection`, filled by script
  (`accessibility_attributes::selection_state`) and read by layout's text runs.
- **Why:** a text selection reaches AccessKit on each touched `Label` and on a text control, so layout must see the
  document selection and the focused control's range (with its direction).
- **Upstream:** none in 0.8.
- **Tested by:** the engine selection tests of `crates/talaria-servo/tests/a11y_text.rs` (they need a GL context) and the
  pure mapping tests in `servo-layout`'s `text_runs.rs`.
- **Drop when:** upstream models accessibility selection in `ReflowRequestAccessibility`.
## Changes: smooth scrolling (lane scr-1, 10 Dec 2026)

### The `scroll-behavior` query (ED20) — `lib.rs`

- **What:** `ScrollBehaviorQueryResponse { Auto, Smooth }` next to `ScrollContainerResponse`,
  `QueryMsg::ScrollBehaviorQuery` and the trait method
  `Layout::query_scroll_behavior(&self, node: Option<TrustedNodeAddress>) -> ScrollBehaviorQueryResponse`
  next to `query_scrolling_area`. Implemented in `servo-layout` (`layout_impl.rs`, `query.rs`) and called
  from `servo-script` (`dom/window/window.rs`, `perform_a_scroll`).
- **Why:** `scrollTo({behavior: 'auto'})` must animate when the scroller's computed `scroll-behavior` is
  `smooth`. The property is Stylo's (behind `layout.css.scroll-behavior.enabled`), so script asks layout for
  the computed value instead of duplicating the style system.
- **Upstream:** nothing (Servo has no smooth scrolling yet).
- **Tested by:** the engine test `mercury_scrolling` (`scroll_behavior_css_animates`).
- **Drop when:** Servo implements smooth scrolling and its own version of this query.

## Removing this directory

Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-layout-api.patch` and this directory
once Mercury no longer needs to change the crate.
