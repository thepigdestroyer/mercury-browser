/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: A11Y-2 EE6-B. Text runs for the accessibility tree: one walk of the fragment tree per
//! update collects the `Fragment::Text` rectangles of every laid-out text run, and each text node
//! (and text control) turns its fragments into `TextRun` children of its `Label`.
//!
//! A text node is `Role::Label` whose value is its rendered text (D-EE6-1); its children are the
//! runs, one per line-box fragment (or more, when a fragment is split at 255 characters). AccessKit
//! exposes no platform text without `TextRun` descendants of a `Label` (a11y-2 finding F1), so the
//! runs carry the text, the per-grapheme character lengths, the word starts and, within the caps of
//! D-EE6-4, the per-grapheme positions and widths.
//!
//! Advances come from the glyph walk of the fragment (a glyph may cover several characters: its
//! advance is spread evenly over them; a word separator also gets the fragment's justification
//! adjustment). Rendered text and DOM offsets come from `SharedTextRunData`: its `text_content` is
//! the inline formatting context's transformed text and `map_transformed_offset_to_dom_offset`
//! maps a character offset there back to the originating DOM text node.

use std::ops::Range;
use std::sync::Arc;

use accesskit::{ActionData, NodeId, Role, TextDirection, TextPosition, TextSelection};
use app_units::Au;
use layout_api::{AccessibilitySelection, LayoutNode};
use rustc_hash::FxHashMap;
use script::layout_dom::ServoLayoutNode;
use servo_base::text::{AssumeUnder4GB, RangeAny, Utf32CodeUnits};
use style::dom::NodeInfo;
use style::dom::OpaqueNode;

use super::accessibility_node::{AccessibilityNode, DirtyState, LocalAccessibilityDamage};
use super::accessibility_tree::{AccessibilityTree, AccessibilityUpdate};
use super::{AccessibilityContext, dom_adapter};
use crate::cell::WeakRefCell;
use crate::dom::NodeExt;
use crate::fragment_tree::Fragment;
use crate::flow::inline::text_run::SharedTextRunData;
use mercury_a11y::text::{RunSpec, SelectionSpec, TextPositionSpec, clip_selection};

/// Every text fragment of one update's fragment tree, by the text run it came from.
pub(super) type TextFragments = FxHashMap<*const SharedTextRunData, Vec<TextFragmentInfo>>;

/// One line-box fragment of a text run, in the coordinates [`crate::accessibility`] uses.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextFragmentInfo {
    /// The fragment's rectangle in document space (CSS pixels).
    pub rect: accesskit::Rect,
    /// The characters of the fragment within its text run's transformed text.
    pub character_range: Range<usize>,
    /// One advance per character of `character_range` (justification included).
    pub advances: Vec<f32>,
    /// Whether the fragment's text runs right to left.
    pub rtl: bool,
}

/// Every text fragment of the fragment tree, by the text run it came from.
fn collect_text_fragments(context: &AccessibilityContext) -> TextFragments {
    let mut fragments: TextFragments = FxHashMap::default();
    let Some(fragment_tree) = context.layout_thread.fragment_tree() else {
        return fragments;
    };
    let _ = fragment_tree.find(|fragment, _level, parent_content_rect| -> Option<()> {
        let Fragment::Text(text) = fragment else {
            return None;
        };
        // The overflow marker (the ellipsis) belongs to no text node.
        if text.base.is_anonymous() || text.run_data.text_content.get().is_none() {
            return None;
        }
        let rect = text
            .base
            .rect()
            .translate(parent_content_rect.origin.to_vector());
        let rect = accesskit::Rect::new(
            rect.min_x().to_f32_px() as f64,
            rect.min_y().to_f32_px() as f64,
            rect.max_x().to_f32_px() as f64,
            rect.max_y().to_f32_px() as f64,
        );
        let character_range = text
            .run_data
            .map_dom_range_to_transformed_range(RangeAny::new(
                Some(text.character_range_in_dom_node.start),
                Some(text.character_range_in_dom_node.end),
            ));
        let character_range =
            character_range.start.0 as usize..character_range.end.0 as usize;
        let advances = advances_for_fragment(&text.glyphs, text.justification_adjustment);
        let rtl = is_rtl_text(&fragment_text(&text.run_data, &character_range));
        fragments
            .entry(Arc::as_ptr(&text.run_data))
            .or_default()
            .push(TextFragmentInfo {
                rect,
                character_range,
                advances,
                rtl,
            });
        None
    });
    for fragments in fragments.values_mut() {
        // Servo can emit separate glyph fragments for each word. AccessKit indexes
        // characters within a line, so join adjacent ranges in logical order.
        fragments.sort_by_key(|line| line.character_range.start);
        let mut lines: Vec<TextFragmentInfo> = Vec::new();
        for fragment in fragments.drain(..) {
            if let Some(line) = lines.last_mut()
                && line.character_range.end == fragment.character_range.start
                && line.rtl == fragment.rtl
                && (line.rect.y0 - fragment.rect.y0).abs() < 0.5
                && (line.rect.y1 - fragment.rect.y1).abs() < 0.5
            {
                line.rect = line.rect.union(fragment.rect);
                line.character_range.end = fragment.character_range.end;
                line.advances.extend(fragment.advances);
            } else {
                lines.push(fragment);
            }
        }
        *fragments = lines;
    }
    fragments
}

/// One advance per character from a glyph walk, as `(character_count, advance, is_word_separator)`
/// per glyph: a glyph's advance is spread evenly over the characters it covers, and a word
/// separator also gets the justification adjustment. A glyph that covers no character (several
/// glyphs for one character) contributes nothing.
fn advances_from_glyphs(
    glyphs: impl Iterator<Item = (usize, f32, bool)>,
    justification_adjustment: f32,
) -> Vec<f32> {
    let mut advances = Vec::new();
    for (count, advance, is_word_separator) in glyphs {
        if count == 0 {
            continue;
        }
        let advance = advance + if is_word_separator {
            justification_adjustment
        } else {
            0.0
        };
        let share = advance / count as f32;
        advances.extend(std::iter::repeat_n(share, count));
    }
    advances
}

/// One advance per character of the fragment's glyphs.
fn advances_for_fragment(
    glyphs: &[Arc<fonts::ShapedTextSlice>],
    justification_adjustment: Au,
) -> Vec<f32> {
    advances_from_glyphs(
        glyphs
            .iter()
            .flat_map(|slice| slice.glyphs())
            .map(|glyph| {
                (
                    glyph.character_count().0 as usize,
                    glyph.advance().to_f32_px(),
                    glyph.char_is_word_separator(),
                )
            }),
        justification_adjustment.to_f32_px(),
    )
}

/// The rendered text of a fragment range, from the text run's transformed text.
fn fragment_text(run_data: &SharedTextRunData, character_range: &Range<usize>) -> String {
    let Some(text_content) = run_data.text_content.get() else {
        return String::new();
    };
    let range_in_ifc = run_data.character_range_in_ifc_text.start.0 as usize
        + character_range.start
        ..run_data.character_range_in_ifc_text.start.0 as usize + character_range.end;
    let start = Utf32CodeUnits(range_in_ifc.start as u32)
        .to_utf8_code_units_in(AssumeUnder4GB, text_content)
        .0 as usize;
    let end = Utf32CodeUnits(range_in_ifc.end as u32)
        .to_utf8_code_units_in(AssumeUnder4GB, text_content)
        .0 as usize;
    text_content.get(start..end).unwrap_or_default().to_string()
}

/// Whether the first strong character of the text is right to left (Hebrew, Arabic, Syriac,
/// Thaana, N'Ko, and their presentation forms): the direction of the fragment's text.
fn is_rtl_text(text: &str) -> bool {
    text.chars()
        .find(|character| character.is_alphabetic())
        .is_some_and(|character| {
            matches!(
                character as u32,
                0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF
            )
        })
}

/// The text of a text node as layout rendered it (whitespace collapsed, `text-transform`
/// applied), or `None` when it has no rendered text at all.
pub(super) fn text_value(dom_node: &ServoLayoutNode<'_>) -> Option<String> {
    dom_node
        .layout_data()?
        .rendered_text(RangeAny::full())
}

/// Reconcile a node's `TextRun` children with what layout has for it now.
///
/// For a text node the runs are its fragments; for a text control they are the fragments of its
/// user-agent widget's text nodes, flattened onto the control (the widget's wrapper elements are
/// not in the tree, a11y-1 M1, and a password has no widget text at all, D7). Nothing is done for
/// any other node. Unchanged runs keep their nodes, so an unchanged line sends no update.
pub(super) fn update_children(
    node: &mut AccessibilityNode,
    dom_node: &ServoLayoutNode<'_>,
    hidden: bool,
    context: &AccessibilityContext,
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    parent: WeakRefCell<AccessibilityNode>,
) -> LocalAccessibilityDamage {
    // Only text nodes and text controls own text runs. A text control that stopped being one
    // (an input that became a password, say) still reconciles, which drops its old runs.
    let is_text = dom_node.is_text_node();
    if !is_text && !dom_adapter::is_text_control(dom_node) {
        return LocalAccessibilityDamage::empty();
    }
    let run_data: Vec<Arc<SharedTextRunData>> = if is_text {
        dom_node.text_run_data().into_iter().collect()
    } else {
        dom_adapter::text_control_text_nodes(*dom_node)
            .into_iter()
            .filter_map(|text| text.text_run_data())
            .collect()
    };
    // A hidden node (layout or `aria-hidden`, its own or an ancestor's) gets no runs; neither
    // does one while the kill switch is off.
    if hidden || node.is_hidden() || !mercury_a11y::features::FEATURES.text_runs {
        return replace_runs(node, Vec::new(), tree, update, parent);
    }

    // One fragment tree walk per update that needs text (the update caches it).
    let fragments = match update.text_fragments.take() {
        Some(fragments) => fragments,
        None => collect_text_fragments(context),
    };
    let mut desired = Vec::new();
    // The runs of one text node share the reference-frame transform of its nearest box: the
    // fragment rectangles are document space, like the box bounds `bounds_for` transforms.
    let transform = super::geometry::reference_frame_transform_for_dom_node(dom_node, context);
    for run_data in &run_data {
        let Some(lines) = fragments.get(&Arc::as_ptr(run_data)) else {
            continue;
        };
        for line in lines {
            let text = fragment_text(run_data, &line.character_range);
            if text.is_empty() {
                continue;
            }
            let dom_offsets: Vec<usize> = (line.character_range.start..=line.character_range.end)
                .map(|offset| {
                    run_data
                        .map_transformed_offset_to_dom_offset(Utf32CodeUnits(offset as u32))
                        .0 as usize
                })
                .collect();
            let line_input = mercury_a11y::text::LineInput {
                text: &text,
                advances: &line.advances,
                dom_offsets: &dom_offsets,
                direction: if line.rtl {
                    mercury_a11y::text::Direction::RightToLeft
                } else {
                    mercury_a11y::text::Direction::LeftToRight
                },
                ends_with_hard_break: text.ends_with('\n'),
            };
            let build = mercury_a11y::text::build_runs(&line_input);
            if build.advances_mismatched {
                update.counters.text_run_advances_mismatched += 1;
            }
            for run in build.runs {
                if desired.len() >= mercury_a11y::text::MAX_RUNS_PER_TEXT_NODE {
                    update.counters.text_runs_dropped += 1;
                    continue;
                }
                let mut accesskit_node = accesskit::Node::new(Role::TextRun);
                accesskit_node.set_value(run.text.clone());
                accesskit_node.set_bounds(super::geometry::transform_bounds(line.rect, transform));
                accesskit_node.set_character_lengths(run.character_lengths.clone());
                accesskit_node.set_word_starts(run.word_starts.clone());
                accesskit_node.set_text_direction(match run.direction {
                    mercury_a11y::text::Direction::LeftToRight => TextDirection::LeftToRight,
                    mercury_a11y::text::Direction::RightToLeft => TextDirection::RightToLeft,
                    _ => TextDirection::LeftToRight,
                });
                let metric_graphemes = run.character_lengths.len();
                if update.counters.text_run_graphemes + metric_graphemes
                    <= mercury_a11y::text::MAX_METRIC_GRAPHEMES_PER_UPDATE
                    && let (Some(positions), Some(widths)) = (run.positions.clone(), run.widths.clone())
                {
                    update.counters.text_run_graphemes += metric_graphemes;
                    accesskit_node.set_character_positions(positions);
                    accesskit_node.set_character_widths(widths);
                } else {
                    update.counters.text_run_metrics_dropped += 1;
                }
                desired.push((accesskit_node, run));
            }
        }
    }
    update.text_fragments = Some(fragments);
    let mut damage = replace_runs(node, desired, tree, update, parent);
    damage.insert(apply_selection(node, &context.selection));
    damage
}

/// Make the node's `TextRun` children exactly `desired`, reusing the nodes of runs that did not
/// change. Returned damage says whether the children changed.
fn replace_runs(
    node: &mut AccessibilityNode,
    desired: Vec<(accesskit::Node, RunSpec)>,
    tree: &mut AccessibilityTree,
    update: &mut AccessibilityUpdate<'_>,
    parent: WeakRefCell<AccessibilityNode>,
) -> LocalAccessibilityDamage {
    let old: Vec<_> = node.text_run_children().to_vec();
    if old.len() == desired.len()
        && old
            .iter()
            .zip(&desired)
            .all(|(old, (desired, _))| old.borrow().accesskit_node() == desired)
    {
        node.append_text_run_children(old, parent);
        return LocalAccessibilityDamage::empty();
    }
    for old in old {
        tree.remove_synthetic_node(old.borrow().id());
    }
    let mut runs = Vec::with_capacity(desired.len());
    let mut specs = Vec::with_capacity(desired.len());
    for (accesskit_node, spec) in desired {
        let (_, run) = tree.create_synthetic_node(update);
        {
            let mut run = run.borrow_mut();
            run.replace_accesskit_node(accesskit_node);
            run.set_text_run_dom_offsets(spec.dom_offsets.clone());
            run.add_dirty_state(DirtyState::Updated);
            update.add(&mut run);
        }
        runs.push(run);
        specs.push(spec);
    }
    node.append_text_run_children(runs, parent);
    node.set_text_run_specs(specs);
    LocalAccessibilityDamage::SubtreeChanged
}

/// The AccessKit text selection of this label or control from the selection this reflow carries:
/// the control's own range, or the document selection clipped to this node's runs. `None` when the
/// selection does not touch this node.
fn selection_for(
    node_opaque: Option<OpaqueNode>,
    selection: &AccessibilitySelection,
    runs: &[RunSpec],
    run_ids: &[NodeId],
) -> Option<TextSelection> {
    if runs.is_empty() {
        return None;
    }
    let text_length = runs.last().map(|run| run.dom_end).unwrap_or(0);
    let (dom_anchor, dom_focus) = if let Some(control) = &selection.control {
        if node_opaque != Some(control.node) {
            return None;
        }
        if control.backward {
            (control.end, control.start)
        } else {
            (control.start, control.end)
        }
    } else {
        let ends = selection.document.as_ref()?;
        let node = node_opaque?;
        if ends.anchor.0 == node {
            (ends.anchor.1, if ends.focus.0 == node { ends.focus.1 } else { text_length })
        } else if ends.focus.0 == node {
            (0, ends.focus.1)
        } else {
            // Both ends are in other nodes: this node is either inside the selection or outside
            // it, and the selection carries no order to tell (a limit; see MERCURY.md).
            return None;
        }
    };
    let clipped: SelectionSpec = clip_selection(runs, dom_anchor, dom_focus)?;
    Some(TextSelection {
        anchor: text_position(run_ids, clipped.anchor),
        focus: text_position(run_ids, clipped.focus),
    })
}

/// A run position as the AccessKit one: the id of the run's node.
fn text_position(run_ids: &[NodeId], position: TextPositionSpec) -> TextPosition {
    TextPosition {
        node: run_ids[position.run],
        character_index: position.character_index,
    }
}

/// Set (or clear) the node's AccessKit text selection from the selection this reflow carries.
pub(super) fn apply_selection(
    node: &mut AccessibilityNode,
    selection: &AccessibilitySelection,
) -> LocalAccessibilityDamage {
    let run_ids: Vec<NodeId> = node
        .text_run_children()
        .iter()
        .map(|run| run.borrow().id())
        .collect();
    let text_selection = selection_for(
        node.opaque_node(),
        selection,
        node.text_run_specs(),
        &run_ids,
    );
    node.set_text_selection(text_selection)
}

/// Translate a `SetTextSelection` action from positions in text runs into positions in the DOM:
/// each character index becomes a UTF-32 offset in the target's text (the value of a text control),
/// and the node becomes the action's target, which is all script needs. Other actions (and other
/// data) are returned as they are.
pub(super) fn action_data_in_dom_offsets(
    tree: &AccessibilityTree,
    request: &accesskit::ActionRequest,
) -> Option<ActionData> {
    let ActionData::SetTextSelection(text_selection) = request.data.as_ref()? else {
        return None;
    };
    let target = request.target_node;
    let translate = |position: &TextPosition| {
        let offset = tree
            .node_for_id(position.node)
            .map(|node| node.borrow().text_run_dom_offset(position.character_index))
            .unwrap_or(position.character_index);
        TextPosition {
            node: target,
            character_index: offset,
        }
    };
    Some(ActionData::SetTextSelection(TextSelection {
        anchor: translate(&text_selection.anchor),
        focus: translate(&text_selection.focus),
    }))
}

#[cfg(test)]
mod tests {
    use super::advances_from_glyphs;

    #[test]
    fn a_three_character_ligature_spreads_evenly() {
        let advances = advances_from_glyphs([(3, 9.0, false)].into_iter(), 0.0);
        assert_eq!(advances, [3.0, 3.0, 3.0]);
    }

    #[test]
    fn justification_is_added_per_word_separator() {
        let advances = advances_from_glyphs(
            [(1, 4.0, false), (1, 4.0, true), (2, 8.0, false)].into_iter(),
            2.0,
        );
        assert_eq!(advances, [4.0, 6.0, 4.0, 4.0]);
    }

    #[test]
    fn a_glyph_covering_no_character_contributes_nothing() {
        let advances = advances_from_glyphs([(0, 5.0, false), (1, 5.0, false)].into_iter(), 0.0);
        assert_eq!(advances, [5.0]);
    }
}
