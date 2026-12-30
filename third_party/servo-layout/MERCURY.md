# Patched servo-layout 0.9.0

This directory vendors `servo-layout` 0.9.0 under its own licence (`MPL-2.0` in its `Cargo.toml`).
It is the crate exactly as published on crates.io (checksum
`14cae69b05fe40c703915e9ae7634e44979af661dcfe33df8ae0f82a0c1b04d1`), built from https://github.com/servo/servo at commit
`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, path `components/layout`,
plus Mercury's changes in `third_party/patches/servo-layout.patch`.
`third_party/vendor.toml` records where it came from.

`mercury-servo-patches diff servo-layout` shows the changes. Each changed file carries
a `Mercury:` comment at every change; `make servo-patches-check` fails without one.

## Changes

Changes made by lane K0 (engine base, 19 Nov 2026).

### Caret in contenteditable (servo/servo#48253) — `flow/inline/text_run.rs`, `flow/inline/construct.rs`, `dom.rs`, `display_list/mod.rs`

- **What:** backport of servo/servo#48253 "Render caret inside of contenteditable elements" (merge commit `cd332167d`).
  `SharedTextRunData::paints_caret` is an `AtomicBool` (`text_run.rs`, set in `construct.rs` from
  `text_node_paints_caret`), written by `DOMLayoutData::set_text_run_selection(range, new_paints_caret)` (`dom.rs`) and read
  with `Ordering::Relaxed` where the caret rectangle is pushed (`display_list/mod.rs`, about line 1578), so the caret
  follows selection changes without rebuilding the text run. Needs the matching `servo-layout-api` and `servo-script`
  hunks.
- **Why:** before this only `<input>` and `<textarea>` drew a caret; Mercury turns on contenteditable editing.
- **Tested by:** `tests/pages/compat-editing.html` in a normal, focused window (the caret box at the top shows a red blinking
  caret). **Not by a `--screenshot` run:** that is a background window, the WebView has no system focus and
  `display_list/mod.rs` (line about 1583) never paints a caret then; the page prints `document.hasFocus()` (false in a screenshot
  run, checked on 20 Nov: no caret at delays 400, 1600 and 2800 ms) so the missing caret is not mistaken for a failure. The
  blink itself has not been seen in K0: no screen capture was possible in the integration session.
- **Drop when:** the Servo bump that contains PR #48253 (B1).

## Changes: page accessibility (lane a11y-1, 21 Nov 2026)

`accessibility/geometry.rs` snapshots spatial ancestry while the layout node is live.
`accessibility_node.rs` and `accessibility_tree.rs` reuse it for scroll translations. A scroll
update cannot safely turn an opaque DOM identifier back into a layout node. Exercise this with
`make test-a11y-pages`, including the ARIA grid and fixed-position cases.

### Roles, names, states, values, relations and iframes in the accessibility tree (EE2-EE4, EE7) — `accessibility/{accessibility_node,accessibility_tree,mod}.rs`, new `accessibility/{dom_adapter,semantics,frames}.rs`

- **What:** upstream gives a node one of 16 HTML roles (35 ARIA roles through a safe list), a name for headings and links
  only, and nothing else. `dom_adapter.rs` lets the engine-free crate `mercury-a11y` read the layout DOM
  (`a11y_dom::{Document, Node, Rendering}` and `mercury_a11y::HostState` over `ServoLayoutNode`);
  `semantics.rs` calls `mercury_a11y::compute` and copies the result onto the `AccessibilityNode` (keeping children,
  bounds, transform and the hidden flag), maps relations to AccessKit node ids (unresolved ones are retried, never a
  panic) and recomputes the nodes whose name depends on a node that changed; `frames.rs` gives an `<iframe>` node
  the `tree_id` of its document, so the node is the graft (decision D11). `accessibility_node.rs` and
  `accessibility_tree.rs` have hook lines tagged `Mercury:` (the old name-from-descendants code is removed; layout's
  `display: none` and the semantic hide are two flags).
- **Why:** VoiceOver needs roles, names, states and values to read a page, and iframes to be part of the tree.
- **Upstream:** `accessibility/accessibility_node.rs` `update_properties_from_dom_node`, `update_node_local`,
  `HTML_ELEMENT_ROLE_MAPPINGS`, `NAME_FROM_CONTENTS_ROLES` (0.8.0 lines 348-440, 770-866).
- **Tested by:** the pure logic by `crates/mercury-a11y` tests (light pool); the glue by the `headless_servo_*` tests in
  `crates/talaria-servo/tests/a11y_pages.rs` and `a11y_frames.rs`, which have not been run (they need a GL context).
- **Drop when:** upstream servo#46241 (roles) and its name, state and iframe follow-ups land.
Changes made by lane txt-1 (text, 21 Nov 2026): typed highlights (EB7), ordered lists and counters (ED5), `text-overflow` (ED7).

All test files named below are run by the workspace member `crates/mercury-engine-tests` (its `[[test]]` targets point at them);
`rustfmt.toml` (new, Servo's own settings) keeps `cargo fmt --all` from rewriting them.

### Typed highlights (EB7) — new `highlights.rs`, `flow/inline/text_run.rs`, `flow/inline/construct.rs`, `dom.rs`, `display_list/mod.rs`, `lib.rs`, `tests/highlights.rs`

- **What:** the arithmetic of painting typed highlights (`highlights.rs`: the UA colours, mapping DOM offsets to the laid-out
  text through the offset map, the `::first-letter` windowing, placing segments on glyphs widened to whole clusters, decoration
  rectangles, device-pixel snapping); `SharedTextRunData::highlights` beside `selection` (`text_run.rs`, the field only);
  `DOMLayoutData::set_text_run_highlights` with the same `::first-letter` guard as the selection (`dom.rs`); the initial value
  of a run from `LayoutNode::text_node_highlights` (`construct.rs`: `push_text` keeps its signature and delegates to
  `push_text_with_highlights`, so `construct_modern.rs` is untouched); `placed_text_highlights` and
  `build_display_list_for_text_highlights` in `display_list/mod.rs`, called before `build_display_list_for_text_selection`
  (backgrounds: find `#FFFF00`, active find `#FF9632`, text fragment `#FFE500`, under the glyphs and the selection rectangle) and
  after the glyphs (decorations: composition 1 CSS px underline, selected clause 2 px, in the text colour; spelling and grammar
  waves through `push_line`). The selection path (`selection`, `paints_caret`, `build_display_list_for_text_selection`) is unchanged.
  `lib.rs`: `pub mod highlights;` (public for `tests/highlights.rs`).
- **Why:** composition underlines now, and a base for find in page, text fragments and spell check.
- **Tested by:** `tests/highlights.rs` (19 pure tests: overlaps, clipping, astral characters, `text-transform` offset maps;
  16 before lane txt-1b, which added three for right-to-left placement),
  run by `make test`. Painting was not seen in a window.
- **Limits:** right-to-left text is placed from its right end since lane txt-1b (`place_segments_with_direction`; the
  fragment's `is_rtl` comes from its bidi level); vertical text is still walked as if its inline axis were horizontal;
  a `Custom` highlight has no colour yet. The decoration rectangles also know a vertical line (`LineOrientation`, lane
  txt-1b): the composition underline is a vertical bar on the block-end side in a vertical writing mode
  (`decoration_rects`), and the find backgrounds span the line box across the block axis.
- **Drop when:** never as a whole.

### Selection on replaced elements (servo/servo#49613) — `replaced.rs`

- **What:** backport of servo/servo#49613 (merge commit `af5f54ba7`, sabbCodes, 14 Nov 2026): `ReplacedContentKind::paints_selection_highlight`
  (everything except audio, iframe and canvas), used by `ReplacedContents::new` and `set_selection`. Needs the `servo-script` hunks.
- **Why:** a collapsed selection no longer tints an image; a canvas never does.
- **Drop when:** the Servo bump that contains #49613 (B1).

### UA widgets are not selected (servo/servo#49885) — `stylesheets/user-agent.css`

- **What:** hand-port of servo/servo#49885 (merge commit `afc9224b1`, Martin Robinson, 13 Nov 2026): `input[type=file]` joins the
  `user-select: none` list. (The published diff did not apply: K0's marker comment sits between its import lines.) Needs the
  `servo-script` traversal hunk.
- **Drop when:** the Servo bump that contains #49885 (B1).

### Ordered lists and CSS counters (ED5) — new `counters.rs`, `counter_walk.rs`, `counter_styles.rs`; `lists.rs`, `dom_traversal.rs`, `context.rs`, `layout_impl.rs`, `lib.rs`, tests

- **What:** a counter pass computes the value of every CSS counter once per layout that needs it. `counters.rs` is the algorithm
  (CSS Lists 3 scopes, `reversed()` starts, the implicit `list-item` counter, HTML `<ol start reversed>`, `<ul>`/`<menu>`/`<dir>`
  and `<li value>`) on plain input with no Servo type. `counter_walk.rs` (new: the walker, `CounterState`, `update_counters`; `lists.rs` keeps only the hooks `make_marker`, `marker_string` and `generate_counter_representation`) walks the styled DOM in box-construction order (element, `::marker`
  of a numbered item, `::before`, flat-tree children, `::after`), feeds the pass, and keeps the last table in
  `LayoutThread::counters` and `LayoutContext::counter_table`. `make_marker` reads the number of its list item and
  `generate_pseudo_element_content` reads `counter()` and `counters()`. `counter_styles.rs` writes a value in every predefined
  counter style Stylo accepts (55; numeric, alphabetic, symbolic, cyclic, fixed, additive, the longhand CJK styles, Ethiopic) with
  range, `pad`, `negative`, suffix and the fallback to `decimal`/`cjk-decimal`. **The hook** (`layout_impl.rs`, `Mercury: ED5` at each
  of five hunks, 24 lines): `update_counters` runs after the style traversal and before box construction; it computes the table on
  the first layout, or when a restyle left `Relayout` or box damage and either the last table had something that shows a counter
  or the damaged elements have to do with counters. When a place that the old and the new table both know shows another number,
  every box is rebuilt (`box_tree = None`, `Relayout` damage from the environment, the path of a device change), because box
  damage only rebuilds elements whose style changed; since lane txt-1b the boxes of the flat tree are also removed from the
  DOM's box slots first (`unset_all_boxes`), because box tree construction reuses the boxes it finds there and would otherwise
  keep the old markers. `layout.css.counters.enabled=true` is in Mercury's `STYLO_PREFS`.
- **Why:** every `<ol>` showed "0." and `counter()` showed 0 (`lists.rs`: "assume a value of 0").
- **Upstream:** servo/servo#30365 and #48194 ("layout: Give list items their ordinal number.", open on 20 Nov 2026; four of 55 styles,
  no named counters). Nothing from #48194 is used. `counter-set` is `engine = "gecko"` in Stylo 0.23 (ED6); `@counter-style` is ED31.
  `counters.rs` and `counter_styles.rs` are new MPL-2.0 files written from CSS Lists 3 and CSS Counter Styles 3 with Gecko's
  `nsCounterManager.cpp` and `CounterStyleManager.cpp` translated where it saved work (named at the top of each, and in
  `THIRD-PARTY-NOTICES.md`). No Ladybird code is copied.
- **Tested by:** `tests/counter_styles.rs` (29) and `tests/counters.rs` (44 and one ignored measurement), both engine-free, run by
  `make test` through the workspace member `crates/mercury-engine-tests` (`servo-layout` has dev-dependencies and is not a member);
  `tests/pages/compat-lists.html` for the engine (27 cases). The pass over a 10,000-item `<ol>` takes 2.1 ms (213 ns per item;
  7.1 ms with `counters()` in every marker), measured on prepared input on this Mac.
- **Script changes:** since lane txt-1b, `<ol start|reversed>` and `<li value>` changed by script renumber too:
  `attribute_mutated` in `htmlolistelement.rs`/`htmllielement.rs` dirties the node (the pass reads them from the DOM, not
  from a style property) and `scan_dirty_region` treats an HTML list element as counter-relevant.
  `servo/tests/mercury_lists.rs` changes the attributes of a loaded page and reads the x of the text after the number of
  an item that shows the counter. A change of `counter-reset`/`counter-increment` by style already renumbered.
- **Drop when:** a Servo bump contains upstream counters (follow #30365): drop `counters.rs`, `counter_styles.rs`, the adapter in
  `lists.rs` and the hook; keep `compat-lists.html`.

### `text-overflow: ellipsis | <string>` (servo/servo#42394, hand-ported) — new `ellipsis.rs` and `flow/inline/elision_policy.rs`; `fragment_tree/fragment.rs`, `flow/inline/line.rs`, `flow/inline/mod.rs`, `flow/inline/text_run.rs`, `display_list/{mod,hit_test,stacking_context,paint_traversal}.rs`, `query.rs`, `lib.rs`

- **What:** hand-port of the layout half of servo/servo#42394 "text-overflow: ellipsis" (RichardTjokroutomo, open since
  March 2026) onto 0.8's layout; the published diff failed on every layout file, and its Stylo half is not needed (see
  `engine_prefs.rs`). A line that overflows a block with `overflow-x: hidden | clip` and `text-overflow: ellipsis | "<string>"`
  (end side) has its text cut at a cluster boundary and a marker placed behind what is left.
  `InlineFormattingContextLayout::line_elision` (`flow/inline/mod.rs`) decides per line from the length the line breaker
  measured; `LineItemLayout::elide_text_run` (`flow/inline/line.rs`) wraps each text run of such a line in the new
  `Fragment::ElidedText` (the whole text fragment plus the number of kept glyphs) and, at the first run that is cut, places the
  marker (an anonymous `TextFragment` shaped with the block's font, the last child of the line). `display_list/mod.rs` paints only
  the kept glyphs, `hit_test.rs` hits only them (the pull request's TODO), `paint_traversal.rs` gets the arms and
  `PaintTraversalHandler::visit_elided_text` (default: the whole text). `ellipsis.rs` is the pure arithmetic (`cut_point`,
  `keep_within`, `group_clusters`, `end_side`; only `Au` in its signatures); `end_side` translates the end-side choice of Gecko's
  `layout/generic/TextOverflow.cpp` (MPL-2.0). `flow/inline/elision_policy.rs` is the `overflow` policy on its own (it depends on
  `style` only): which `overflow-x` values elide, which are scroll ports, and whether the glyphs after the cut are dropped.
  `layout.css.text-overflow.enabled=true` is in Mercury's `STYLO_PREFS`.
- **Differences from the pull request (on purpose):** positions are measured in line coordinates with the padding, border and
  margin of every open inline box counted; the cut never splits a glyph cluster; the condition is any `overflow-x` other
  than `visible` (a scroll port clips too; `hidden | clip` only before lane txt-1b) in a horizontal writing mode (not
  "not visible" and `display: flow`); `<string>` values work and three full stops stand in when the
  font has no U+2026; RTL elides the left end; `scrollWidth` of an elided fragment is the whole text. A scroll port
  (`overflow-x: auto | scroll`) keeps all of its text painted and hittable, with the marker placed at the cut as a
  marker (Gecko does the same, w3c/csswg-drafts#10418): dropping the glyphs there would leave blank space that the box
  still scrolls to. Only `hidden | clip` drop them, where the user cannot reach the text. Hit tests skip elided text.
- **Why:** truncated titles on YouTube, Gmail, GitHub and Reddit run on instead (R14d ED7, P0).
- **Known limits:** atomic inlines are never hidden; vertical writing modes are not elided (the elision arithmetic runs along
  the inline axis, which is vertical there, while the shaped marker and the glyphs are painted along the horizontal axis);
  the second value of the two-value syntax is parsed and ignored; the marker is not clipped to the content box; in a
  scroll port the marker is placed in the content (it moves with the text when scrolled) instead of staying at the
  scrollport edge as Gecko's does, because the engine has no scroll-position-dependent painting.
- **Grapheme clusters:** the cut never falls inside a user-perceived character. `ellipsis::group_clusters_in_text` takes the text
  of the fragment (read from the inline formatting context's text, `line.rs::text_of_fragment`) and keeps the glyphs of one
  extended grapheme cluster together (UAX 29 through the `unicode-segmentation` crate, a new dependency of `servo-layout`: MIT OR
  Apache-2.0, already in the lock through Servo's other crates): an emoji ZWJ sequence, a flag, an emoji with a skin-tone modifier,
  an Indic conjunct, a decomposed Hangul syllable, CR LF, and a ligature over several graphemes. The glyph rule (a glyph with no
  character or no advance joins the one before) stays as the fallback and as a second reason to join; if the characters of the
  text and of the glyphs disagree, the text is not used.
- **Tested by:** `tests/ellipsis.rs` (24 pure tests) and `tests/elision_policy.rs` (3 pure tests: `visible` does not elide,
  `hidden | clip` drop the glyphs, `auto | scroll` keep them), run by `make test` through `crates/mercury-engine-tests`;
  `tests/pages/compat-ellipsis.html` (14 rows, manual).
- **Drop when:** the Servo bump that contains #42394 (or its successor): restore `fragment.rs`, `line.rs`, `inline/mod.rs`,
  `display_list/{mod,hit_test,stacking_context,paint_traversal}.rs`, `query.rs`, `text_run.rs`; delete `ellipsis.rs` and its test.

## Changes made by lane lay-2 (layout, 9 Dec 2026): line-clamp (ED8), author appearance (ED32)

### `line-clamp` (ED8) — new `line_clamp.rs`; `flow/inline/mod.rs`, `lib.rs`, `tests/line_clamp.rs`

- **What:** `line-clamp: <integer> [<string> | none]?` on a block container limits the inline formatting
  context it lays out to that many line boxes: the IFC counts the non-phantom lines it places, its block
  size is the block size of the kept lines, and the rest of the inline content is dropped. The last kept
  line is elided with the clamp's marker (an ellipsis, the author's string, or nothing for
  `line-clamp: <integer> none`) through the `text-overflow` code of lane txt-1 (`ellipsis.rs`, the
  `LineElision` path in `flow/inline/line.rs`), even when `overflow-x` is not hidden or clip.
  `line_clamp.rs` is the pure decision part (`LineClamp`, `ClampMarker`) with no Stylo or Servo type in it;
  the hook in `flow/inline/mod.rs` reads the computed `line-clamp` from the containing block's style,
  keeps `lines_placed` and `clamped` on `InlineFormattingContextLayout`, and stops the item loop in
  `layout()` once the clamp is reached. `layout.css.line-clamp.enabled` is in Mercury's `STYLO_PREFS`.
- **Why:** `-webkit-line-clamp` is the standard multi-line truncation for card titles, feed items and
  message previews; Stylo 0.23 parses it but layout ignored it, so clamped text ran on for every line.
- **Upstream:** no implementation found (servo/servo#30365 is counters; no line-clamp PR was found).
  Gecko's `nsBlockFrame` line-clamp handling and Blink's LayoutNG block flow are the design references.
  The legacy `display: -webkit-box` form is not handled: Stylo 0.23 parses `-webkit-box` only in its
  Gecko build.
- **Gap:** the clamp counts the lines of the element's own inline formatting context, not the lines of
  nested block-level descendants (CSS Overflow 4 clamps across descendants); and a last line that fits
  is clamped but not ellipsised, because the `text-overflow` marker is placed only in front of a cut run.
- **Tested by:** `tests/line_clamp.rs` (pure, run by `make test` through `crates/mercury-engine-tests`);
  `tests/pages/compat-line-clamp.html`.
- **Drop when:** a Servo release implements `line-clamp` (follow the CSS Overflow 4 work upstream); then
  delete `line_clamp.rs` and its test and restore `flow/inline/mod.rs`.

### Author `appearance: none` hides the select chevron (ED32) — `dom_traversal.rs`; the marker is in `servo-script`'s `htmlselectelement.rs`

- **What:** `appearance` (and `-webkit-appearance`) is parsed and computed from author CSS when
  `layout.css.appearance.enabled` is on (Mercury's `STYLO_PREFS`). The select's UA chevron is a `<div>`
  with a background image inside the select's UA shadow tree; `servo-script` marks it with
  `data-servo-ua-decoration`, and `dom_traversal.rs` builds no box for a marked element when the UA widget
  host's used `appearance` is `Appearance::None` (the flat-tree parent chain is walked up to
  `is_root_of_user_agent_widget`). Without `appearance: none` nothing changes.
- **Why:** `select { appearance: none; background-image: … }` showed both the author's arrow and Servo's
  (servo/servo#46211); `appearance` was behind a Stylo pref Mercury never set.
- **Upstream:** none.
- **Gap:** the UA border and background of controls cannot be made conditional on a computed property in
  a stylesheet, so only the chevron reacts to `appearance: none`; the other UA widget chrome of 0.8 is
  not a shadow tree.
- **Tested by:** `tests/pages/compat-appearance.html` (the computed values; the chevron is visual).
- **Drop when:** Servo implements `appearance` for its UA widgets.
## Changes: smooth scrolling (lane scr-1, 10 Dec 2026)

### The `scroll-behavior` query (ED20) — `query.rs`, `layout_impl.rs`

- **What:** `query.rs` gets `process_scroll_behavior_query(node: Option<ServoLayoutNode<'_>>) ->
  ScrollBehaviorQueryResponse`: the node's box style `get_box().scroll_behavior` (`Auto` with no box).
  `layout_impl.rs` implements `Layout::query_scroll_behavior` next to `query_scrolling_area`, and
  `QueryMsg::ScrollBehaviorQuery` sits in the `Self::empty()` group of `ReflowPhases::necessary` (a
  style query: no stacking context tree).
- **Why:** see `third_party/servo-layout-api/MERCURY.md`.
- **Upstream:** nothing (Servo has no smooth scrolling yet).
- **Tested by:** the engine test `mercury_scrolling` (`scroll_behavior_css_animates`).
- **Drop when:** Servo implements smooth scrolling and its own version of this query.

## Changes: scroll anchoring (lane scr-1, 10 Dec 2026)

### The scroll-anchoring selection and offset core (ED21) — new `scroll_anchoring.rs`, `lib.rs`, `tests/scroll_anchoring.rs`

- **What:** `AnchorKey` (a `Tag::to_display_list_fragment_id()`), `AnchorRect`/`AnchorPoint` (`euclid`
  rectangles in `Au`), `AnchorCandidate`, `select_anchor` (the first fully visible, non-excluded
  candidate in tree order, else the first partially visible one, `None` when nothing intersects the
  scrollport) and `anchored_offset` (`current + (new - old)`, per axis). `lib.rs` gets
  `mod scroll_anchoring;`. The module carries `#![allow(dead_code)]` until the fragment-tree adapter
  lands (SCR-1 T6).
- **Why:** content inserted above the viewport must not push the visible content away; the pure core is
  what the unit tests can run without an engine.
- **Upstream:** nothing yet in Servo 0.8 (CSS Scroll Anchoring 1 §2.1; Gecko's
  `ScrollAnchorContainer::FindAnchor`).
- **Tested by:** `tests/scroll_anchoring.rs` (5 pure tests, run by `make test` through
  `crates/mercury-engine-tests`): full beats partial, first partial, exclusion, nothing visible, and the
  offset delta in both axes and signs.
- **Drop when:** upstream implements scroll anchoring.

### The anchor snapshot across a reflow (ED21) — new `scroll_anchor_snapshot.rs`, `layout_impl.rs`, `servo-config` pref

- **What:** `lib.rs` gets `mod scroll_anchor_snapshot;`.
  `ScrollAnchorSnapshot::capture(fragment_tree, scroll_tree)` walks the old fragment tree in
  tree order, one candidate per box fragment (key `Tag::to_display_list_fragment_id()`, border-box rect in
  the scroller's content coordinates), switching to a new scroller at each fragment with a
  `generated_scroll_tree_node_id`; a fragment is excluded with its subtree by `overflow-anchor: none`
  (when T5 lands), `position: fixed`, `DO_NOT_PAINT` or `IS_OUTSIDE_LIST_ITEM_MARKER`. Per scroller it
  keeps the anchor chosen by `select_anchor` against the scrollport (`clip_rect` size at the node's
  offset, in content space). `adjust(fragment_tree, scroll_tree, suppressed)` finds each anchor in the
  new tree, requires the same scroller, computes `anchored_offset` and writes it with
  `ScrollTree::set_scroll_offset_for_node_with_external_scroll_id`; it returns the applied (clamped,
  absolute) offsets. `LayoutThread` captures in `restyle_and_build_trees` just before the fragment tree
  is replaced, adjusts right after `build_stacking_context_tree_for_reflow` succeeds and sends each
  offset to paint with `PaintApi::scroll_node_by_delta`, and suppresses a scroller for that pass when
  script scrolled it (`ReflowGoal::UpdateScrollNode`) or the renderer did
  (`set_scroll_offsets_from_renderer`). `servo-config` gets `layout_css_scroll_anchoring_enabled`
  (default true). The adapter is its own file because `scroll_anchoring.rs` is compiled into the pure
  test target, where this crate's fragment tree types do not exist.
- **Why:** content inserted above the viewport (an image loading, a banner, a font swap) must not push
  the visible content away; a script or user scroll must not be undone by it.
- **Upstream:** none (Servo has no scroll anchoring).
- **Tested by:** the engine test `mercury_scrolling` (`content_inserted_above_the_viewport_is_anchored`,
  `inner_scroller_is_anchored`, `script_scroll_is_not_re_anchored`, `removed_anchor_does_not_jump`,
  `scroll_anchoring_pref_off_does_not_anchor`).
- **Drop when:** upstream implements scroll anchoring.

### The Roman numeral read-back test counts in a signed total (train 23 integration, 10 Dec 2026)

- **What:** `tests/counter_styles.rs::every_roman_numeral_from_1_to_3999_reads_back_to_its_value` accumulates in `i64`
  instead of `u32`; the expected values are unchanged.
- **Why:** a subtractive pair (XL for 40) subtracts before it adds, so the unsigned total underflowed and panicked in a
  debug build (`cargo test --workspace` on Linux CI runs without `--release`).
- **Tested by:** the test itself, run by `cargo test -p mercury-engine-tests --test counter_styles`.
- **Drop when:** with the counter styles work.

## Changes: page accessibility (lane a11y-2, A11Y-2 scaffold)

The scaffold adds the engine glue as stubs that return the neutral value. Each hook line calls one stub; the
tasks that fill them in are named in each entry.

### Text-run hook in `update_children_from_dom_node` — `accessibility/accessibility_node.rs`, new `accessibility/text_runs.rs`

- **What:** `update_children_from_dom_node` calls `text_runs::update_children(...)` before it walks the DOM children. The
  stub changes nothing. Filled in by A11Y-2 task 10 (EE6-B): text runs as children of a label.
- **Why:** the hook must sit where the child list is built, so the runs are kept in the same update as their label.
- **Tested by:** `cargo check` of this crate (the stub compiles); the engine tests with task 10.
- **Drop when:** the text-run work is merged upstream, or the lane is dropped.

### Text-value hook in `update_properties_from_dom_node` — `accessibility/accessibility_node.rs`, new `accessibility/text_runs.rs`

- **What:** the text branch calls `text_runs::text_value(dom_node)` and sets the value when it returns `Some`. The stub
  returns `None`, so the old `text_content()` branch still runs. Filled in by A11Y-2 task 10.
- **Why:** a text run's value must come from the rendered text (after `text-transform`), not the DOM text.
- **Tested by:** `cargo check`; the engine tests with task 10.
- **Drop when:** as above.

### Bounds hook in `update_node_from_layout` — `accessibility/accessibility_node.rs`, new `accessibility/geometry.rs`

- **What:** `update_node_from_layout` asks `geometry::bounds_for(self, dom_node, context)` for
  this node's bounds and keeps the answer in preference to the box-area query. `bounds_for` is
  the union of the node's border boxes, transformed by the reference-frame transforms of the
  stacking context tree (`reference_frame_transform` walks the scroll tree, multiplies only
  `ReferenceFrame` nodes - each conjugated by its `frame_origin_for_query`, `T(o)·M·T(-o)`, as
  `ScrollTree::cumulative_node_transform_inner` does - adds every `Sticky` node's own offset, and
  never a scroll offset), as an axis-aligned `accesskit::Rect`. A
  `display: contents` node has no box: it is flagged from its style and, at the end of every
  `update_subtree` that reaches it, `geometry::contents_bounds` sets its bounds to the union of its
  children's, so nested contents nodes resolve bottom-up and a partial update (only
  `DescendantHasDamage`, no DOM node of its own) cannot leave them stale. `set_scroll_offset`
  takes the scroll tree node being applied and a predicate: a subtree whose spatial chain does not
  contain that scroll node (a `position: fixed` header, however deep) gets the inverse translation
  at its outermost node so the composed transform stays identity, and each node keeps the
  transform of every scroller that reached it (by scroller index) so a re-apply is idempotent and
  nested scrollers compose (`AccessibilityTree::handle_pending_scroll_updates` finds the scroll
  node by its external id). Text runs get the same reference-frame transform.
- **Why:** a node's bounds must come from its fragments, including nodes whose box has no area
  of its own (the `TODO(#47164)` case), a rotated element must have its AABB placed around its own
  origin, and a fixed header must not drift when the page scrolls.
- **Tested by:** `cargo check` of this crate; the pure helpers in `crates/mercury-a11y/tests/geometry.rs`;
  the engine tests `crates/talaria-servo/tests/a11y_geometry.rs` (`headless_servo_*`, run by
  `make test-a11y-pages` where Servo can render).
- **Drop when:** upstream resolves #47163, #47164 and #47166.

### Update-gate hook in `update_tree` — `accessibility/accessibility_tree.rs`, new `accessibility/damage.rs`

- **What:** `update_tree` builds the `AccessibilityUpdate`, marks whether it is layout-only (no
  DOM damage, no action, no announcement, no focus change) and asks `damage::gate(self, &mut update)`
  before it walks anything: a layout-only update that comes less than 250 ms after the last sent
  one is dropped, but its damage is kept (`DamageGate::pending_layout_damage`): the next call puts
  `Layout` damage on the root (so every node's bounds are recomputed, scoped or not) and sends, and
  `handle_accessibility_tree_update` re-arms `force_accessibility_update_if_active` while it is
  pending, so script schedules another rendering opportunity instead of losing the trailing edge
  (`UpdateGate` from `mercury_a11y::gate`). A first tree, a focus change, a DOM change,
  an action and an announcement always flush. The other half is scoping: the layout-roots path in
  `layout_impl.rs` calls `damage::note_layout_roots`, which puts `Layout` damage on the laid-out
  roots instead of the document root, so the tree updates only those subtrees.
- **Why:** a page that changes every frame must not send a tree update every frame, and the last
  frame must still arrive.
- **Tested by:** the pure `UpdateGate` tests in `crates/mercury-a11y/tests/gate.rs`;
  `crates/talaria-servo/tests/a11y_perf.rs` (`headless_servo_layout_only_damage_is_coalesced` and
  the printed counters, run by hand where Servo can render).
- **Drop when:** upstream coalesces accessibility updates itself.

### Live-region hook in `update_tree` — `accessibility/accessibility_tree.rs`, new `accessibility/live.rs`

- **What:** `update_tree` calls `live::finish(self, &mut update, announcements)`, where `announcements`
  are the `ariaNotify()` announcements drained from the reflow request into `AccessibilityContext`.
  `live.rs` keeps the regions it has seen, their last source text and a 20-per-second speech budget
  (`mercury_a11y::live::Announcer`). A live node gets AccessKit's `live` and `live_atomic`; its
  source text is the DOM subtree's text (never its own `value`/`label`, which hold the previous
  announcement and are cleared when nothing is spoken), and the text spoken by
  `Announcer::observe` (nothing on first sight, the whole text of an atomic region, the added text
  otherwise, nothing while `aria-busy`) becomes the node's `value` and `label` for that update. A
  generic container with `aria-live` gets `Status`/`Alert` as its platform role
  (`mercury_a11y::live::platform_role`), or the consumer filter would exclude it. Each
  announcement becomes a transient `Alert` (`priority: "high"`) or `Status` child of the root with a
  fresh node id, `live`, `value` and `label`; the next update removes it. A removed subtree's
  descendant ids are released from the region bookkeeping as well. The helpers this needs in
  the tree's own files: `AccessibilityNode::{set_live, push_child, remove_child}`,
  `AccessibilityTree::{opaque_for_id, root_node, create_synthetic_node}` and the shared
  `next_node_id`.
- **Why:** live regions must reach the platform adapter as `live` nodes in the same update as the
  change, and loading a page must stay silent (the value is held back on first sight).
- **Tested by:** the pure rules in `crates/mercury-a11y/tests/{live,announce}.rs`; engine
  `crates/talaria-servo/tests/a11y_live.rs` (`headless_servo_*`, run by `make test-a11y-pages` where
  Servo can render).
- **Drop when:** upstream implements live regions and an announcement API.

### Text runs for the accessibility tree (EE6-B) — `accessibility/text_runs.rs`, `accessibility/{accessibility_node,accessibility_tree,dom_adapter,semantics}.rs`, `dom.rs`, `layout_impl.rs`

- **What:** `text_runs.rs` walks the fragment tree once per accessibility update that needs text
  (`FragmentTree::find`; `layout_impl.rs` gains a `fragment_tree()` accessor) and collects every
  `Fragment::Text` rectangle, its character range and its per-character advances (a glyph's advance
  spread over the characters it covers, plus the justification adjustment on word separators),
  keyed by `Arc::as_ptr(&run_data)` (`dom.rs` `NodeExt::text_run_data`). A text node becomes a
  `Label` (D-EE6-1, `semantics.rs`) whose value is layout's rendered text; its `TextRun` children
  come from `mercury_a11y::text::build_runs` (one per line fragment, split at AccessKit's 255
  characters, capped per D-EE6-4 with counters in `UpdateCounters`). `accessibility_node.rs` owns
  the synthetic run children (`text_run_children`, reconciled after the DOM child diff) and threads
  the `AccessibilityContext` into `update_children_from_dom_node`. A text control gets its
  widget's text runs flattened onto it (`dom_adapter::text_control_text_nodes`); a password gets
  none (D7). `accessibility_tree.rs` shares one node-id counter and creates and drops the
  synthetic nodes.
- **Why:** AccessKit's platform adapters expose no text without `TextRun` descendants of a `Label`
  (a11y-2 finding F1), and a screen reader needs geometry, character lengths and word starts to
  read, navigate and select text.
- **Upstream:** `accessibility/accessibility_node.rs` `update_properties_from_dom_node` (the raw
  text-node value), `update_children_from_dom_node`; open servo#47164 (text fragments) and #49870
  (rendered text of hidden whitespace).
- **Tested by:** `crates/mercury-a11y` tests (light); `headless_servo_*` tests in
  `crates/talaria-servo/tests/a11y_text.rs` with `tests/pages/a11y/text-runs-*.html` and
  `text-controls.html` (they need a GL context).
- **Drop when:** upstream servo#47164 (and its text-run follow-ups) land.

### Selection on the text runs (EE6-C) — `accessibility/text_runs.rs`, `accessibility/{accessibility_node,accessibility_tree}.rs`, `accessibility/mod.rs`, `layout_impl.rs`

- **What:** the runs keep their specs (DOM offsets per character) so `text_runs::apply_selection` clips
  the reflow's `AccessibilitySelection` (from `accessibility/mod.rs`'s context, filled by
  `layout_impl.rs` from the reflow request) onto a `Label`'s runs or maps a text control's range,
  setting `text_selection` on the node; a `SetTextSelection` action's run positions are translated
  to DOM offsets in `AccessibilityUpdate::finalize`.
- **Why:** AccessKit's selection is `TextPosition`s in the text runs; script needs DOM offsets back.
- **Upstream:** none in 0.8.
- **Tested by:** the engine selection tests in `crates/talaria-servo/tests/a11y_text.rs` (they need a GL context).
- **Drop when:** upstream resolves servo#47164 and handles accessibility selection itself.

### Table hook in `update_tree` — `accessibility/accessibility_tree.rs`, new `accessibility/tables.rs`

- **What:** `update_tree` calls `tables::finish(self, &mut update)`. For every damaged table (the
  table, a row or a cell changed) it builds `mercury_a11y::tables::analyze_table` once and copies
  the counts onto the table, the indices, spans and index texts onto the cells, `aria-sort` onto
  the header cells, and a `headers` attribute onto the cells' `labelled_by`. A layout table (the
  Firefox heuristic) gets `LayoutTable`/`LayoutTableRow`/`LayoutTableCell` roles. A list item gets
  `position_in_set`/`size_of_set` and a `ListMarker` child (its text from
  `HostState::list_marker_text`: the list style and the item's position; the counter pass's number
  is not reachable from the adapter, so `start`/`value` are not applied). The marker child is kept
  apart from the DOM children like the text runs: `AccessibilityNode::detach_list_marker` runs
  before the DOM child diff, `append_list_marker` puts it back after it. `AccessibilityNode` also
  gains `with_accesskit_node`, the one way the glue changes an AccessKit node in place.
- **Why:** tables and lists need their row, column and position data in the same update as their
  cells.
- **Tested by:** the pure `crates/mercury-a11y/tests/{tables,lists,layout_table}.rs`; engine
  `crates/talaria-servo/tests/a11y_tables.rs` (pages `tables-data.html`, `tables-layout.html`,
  `tables-aria-grid.html`, `lists.html`; `headless_servo_*`, run by `make test-a11y-pages` where
  Servo can render).
- **Drop when:** upstream maps the table model itself.

## Changes: masks and restyled inline SVG (lane visual-fixes, 30 Dec 2026)

### `mask-image` is painted — new `display_list/mask.rs`; `display_list/{mod,background,clip,gradient,stacking_context}.rs`, `style_ext.rs`, `context.rs`, `layout_impl.rs`

- **What:** an element with a `mask-image` gets a stacking context and a clip. The mask layers are flattened into one
  single-channel bitmap of the border box, which WebRender uses as an image mask (it samples the red channel).
  `MaskImageCache` keeps the bitmaps between display lists. `layout_tiles` (`background.rs`) and `resolve`
  (`gradient.rs`) are the existing background and gradient calculations, split out so that masks can share them.
- **Why:** without it an icon drawn as a masked background is a solid square, as on Wikipedia.
- **Limits:** a reference to an SVG `<mask>` element is ignored and the element is shown unmasked. `mask-border` is not
  supported. Bitmaps are at most 1024 pixels on a side.
- **Tested by:** `test_mask_*` in `third_party/servo/tests/mercury_paint.rs` (`make engine-tests`).
- **Drop when:** Servo paints `mask-image`.

### A restyled inline SVG is serialized again — `traversal.rs`, `context.rs`

- **What:** restyling an element in the SVG namespace queues its outer `<svg>` for serialization. The queue has no duplicates.
- **Why:** the serialized copy has computed styles in it (see `servo-script`), so it goes stale on a hover or theme change.
- **Also:** `svg > * { display: none }` is gone from `stylesheets/servo.css`. An `<svg>` is replaced content, so its
  children get no boxes without it, and with it they had no computed styles to copy.
- **Tested by:** `test_inline_svg_is_painted_again_when_its_style_changes` in the same file.
- **Drop when:** Servo lays out inline SVG itself.

### A table cell keeps its `vertical-align` when its content changes
- **Where:** `IndependentFormattingContext::rebuild` in `formatting_contexts.rs`.
- **What:** a rebuilt context keeps `is_table_cell`, which `construct_contents` always sets to false.
- **Why:** when a script replaced a cell's content, the new content moved to the top of the cell. GitHub's file list
  does this for every commit message and date.
- **Tested by:** `test_table_cell_stays_centred_when_a_script_replaces_its_content` in
  `third_party/servo/tests/mercury_paint.rs`.
- **Drop when:** Servo keeps the flag itself.

## Removing this directory
Remove the `[patch.crates-io]` entry in the root `Cargo.toml`, the entry in
`third_party/vendor.toml`, `third_party/patches/servo-layout.patch` and this directory
once Mercury no longer needs to change the crate.
