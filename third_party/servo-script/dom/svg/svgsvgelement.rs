/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::rc::Rc;

use atomic_refcell::AtomicRefCell;
use base64::Engine as _;
use cssparser::Parser;
use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix, local_name, ns};
use js::context::{JSContext, NoGC};
use js::rust::HandleObject;
use layout_api::SVGElementData;
use servo_url::ServoUrl;
use style::attr::{AttrValue, parse_double};
use style::color::AbsoluteColor;
use style::parser::ParserContext;
use style::properties::{ComputedValues, LonghandId};
use style::str::char_is_whitespace;
use style::stylesheets::Origin;
use style::values::computed::{SVGPaint, SVGPaintKind};
use style::values::specified::LengthPercentage;
use style_traits::{CssStringWriter, ParsingMode, ToCss};
use uuid::Uuid;
use xml5ever::serialize::TraversalScope;

use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::codegen::Bindings::NodeBinding::NodeMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{DomRoot, LayoutDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::console::Console;
use crate::dom::document::Document;
use crate::dom::element::attributes::storage::AttrRef;
use crate::dom::element::{AttributeMutation, Element};
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::node::{
    ChildrenMutation, CloneChildrenFlag, Node, NodeDamage, NodeTraits, UnbindContext,
};
use crate::dom::svg::svggraphicselement::SVGGraphicsElement;

/// Mercury: the inherited properties, other than colors, that are copied from the page's styles
/// onto the serialized SVG.
const INHERITED_PRESENTATION_PROPERTIES: [(LonghandId, &str); 14] = [
    (LonghandId::FillOpacity, "fill-opacity"),
    (LonghandId::FillRule, "fill-rule"),
    (LonghandId::StrokeWidth, "stroke-width"),
    (LonghandId::StrokeOpacity, "stroke-opacity"),
    (LonghandId::StrokeLinecap, "stroke-linecap"),
    (LonghandId::StrokeLinejoin, "stroke-linejoin"),
    (LonghandId::StrokeMiterlimit, "stroke-miterlimit"),
    (LonghandId::StrokeDasharray, "stroke-dasharray"),
    (LonghandId::StrokeDashoffset, "stroke-dashoffset"),
    (LonghandId::Visibility, "visibility"),
    (LonghandId::FontFamily, "font-family"),
    (LonghandId::FontSize, "font-size"),
    (LonghandId::FontStyle, "font-style"),
    (LonghandId::FontWeight, "font-weight"),
];

fn computed_value_to_css(style: &ComputedValues, property: LonghandId) -> Option<String> {
    let mut css = CssStringWriter::new();
    style
        .computed_or_resolved_value(property, None, &mut css)
        .ok()?;
    Some(css)
}

/// The SVG rasterizer only understands legacy sRGB colors. Paint servers return `None`, which
/// leaves the author's own `url()` reference in place.
fn paint_to_css(paint: &SVGPaint, current_color: &AbsoluteColor) -> Option<String> {
    match &paint.kind {
        SVGPaintKind::None => Some("none".to_owned()),
        SVGPaintKind::Color(color) if color.is_currentcolor() => Some("currentColor".to_owned()),
        SVGPaintKind::Color(color) => Some(
            color
                .resolve_to_absolute(current_color)
                .into_srgb_legacy()
                .to_css_string(),
        ),
        _ => None,
    }
}

fn inherited_presentation_attributes(
    style: &ComputedValues,
) -> Vec<(&'static str, Option<String>)> {
    let color = style.get_inherited_text().color;
    let svg = style.get_inherited_svg();
    let mut attributes = vec![
        ("fill", paint_to_css(&svg.fill, &color)),
        ("stroke", paint_to_css(&svg.stroke, &color)),
        ("color", Some(color.into_srgb_legacy().to_css_string())),
    ];
    attributes.extend(
        INHERITED_PRESENTATION_PROPERTIES
            .iter()
            .map(|(property, name)| (*name, computed_value_to_css(style, *property))),
    );
    attributes
}

fn declares(declaration: &str, property: &str) -> bool {
    declaration
        .split_once(':')
        .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(property))
}

#[dom_struct]
pub(crate) struct SVGSVGElement {
    svggraphicselement: SVGGraphicsElement,
    #[no_trace]
    uuid: Uuid,
    viewbox_ratio: Cell<Option<f32>>,
    // The XML source of subtree rooted at this SVG element, serialized into
    // a base64 encoded `data:` url. This is cached to avoid recomputation
    // on each layout and must be invalidated when the subtree changes.
    #[no_trace]
    cached_serialized_data_url: AtomicRefCell<Option<Result<ServoUrl, ()>>>,
}

impl SVGSVGElement {
    fn new_inherited(
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGSVGElement {
        SVGSVGElement {
            svggraphicselement: SVGGraphicsElement::new_inherited(local_name, prefix, document),
            uuid: Uuid::new_v4(),
            viewbox_ratio: Default::default(),
            cached_serialized_data_url: Default::default(),
        }
    }

    #[cfg_attr(crown, allow(crown::unrooted_must_root))]
    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<SVGSVGElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(SVGSVGElement::new_inherited(local_name, prefix, document)),
            document,
            proto,
        )
    }

    /// Returns whether the serialized source changed, in which case the element needs a new layout.
    pub(crate) fn serialize_and_cache_subtree(&self, cx: &mut js::context::JSContext) -> bool {
        let source = self.serialize_subtree(cx);
        if *self.cached_serialized_data_url.borrow() == Some(source.clone()) {
            return false;
        }
        self.invalidate_cached_serialized_subtree_and_rasterization_result(cx.no_gc());
        *self.cached_serialized_data_url.borrow_mut() = Some(source);
        true
    }

    fn serialize_subtree(&self, cx: &mut js::context::JSContext) -> Result<ServoUrl, ()> {
        let document_fragment = self.owner_document().CreateDocumentFragment(cx);
        let cloned_node = Node::clone(
            cx,
            self.upcast(),
            None,
            CloneChildrenFlag::CloneChildren,
            None,
        );
        if document_fragment
            .upcast::<Node>()
            .AppendChild(cx, &cloned_node)
            .is_err()
        {
            error!("Unable to clone SVG tree");
            return Err(());
        }

        self.apply_computed_styles(cx, self.upcast(), &cloned_node);
        self.process_use_elements(cx, &cloned_node);

        let xml_source: String = cloned_node
            .xml_serialize(TraversalScope::IncludeNode)
            .map_err(|_| ())?
            .into();
        let base64_encoded_source = base64::engine::general_purpose::STANDARD.encode(xml_source);
        let data_url = format!("data:image/svg+xml;base64,{base64_encoded_source}");
        ServoUrl::parse(&data_url)
            .map_err(|error| error!("Unable to parse serialized SVG data url: {error}"))
    }

    /// Mercury: the serialized SVG is rasterized as a separate document that never sees the page's
    /// stylesheets, so `fill`, `stroke`, `color` and friends set from CSS were lost and icons came
    /// out black. Copy the computed values onto the clone as presentation attributes, which are
    /// not subject to `style-src` and still lose to any `<style>` inside the SVG itself.
    fn apply_computed_styles(&self, cx: &mut JSContext, original_root: &Node, cloned_root: &Node) {
        let nodes: Vec<_> = original_root
            .traverse_preorder(ShadowIncluding::No)
            .zip(cloned_root.traverse_preorder(ShadowIncluding::No))
            .collect();
        for (original, clone) in nodes {
            let (Some(original), Some(clone)) =
                (original.downcast::<Element>(), clone.downcast::<Element>())
            else {
                continue;
            };
            // Elements inside a `display: none` sprite have no style. They keep the author's
            // attributes and inherit the rest from the `<use>` element that shows them.
            let Some(style) = original.style_without_reflow() else {
                continue;
            };

            let is_outer_svg = original.upcast::<Node>() == self.upcast::<Node>();
            let parent_attributes = if is_outer_svg {
                None
            } else {
                original
                    .upcast::<Node>()
                    .GetParentElement()
                    .and_then(|parent| parent.style_without_reflow())
                    .map(|style| inherited_presentation_attributes(&style))
            };

            let author_style = clone.get_string_attribute(&local_name!("style"));
            let author_style = author_style.str().to_owned();
            let is_specified = |name: &str| {
                clone.has_attribute(&LocalName::from(name)) ||
                    author_style.split(';').any(|declaration| declares(declaration, name))
            };

            let mut attributes = Vec::new();
            for (index, (name, value)) in inherited_presentation_attributes(&style)
                .into_iter()
                .enumerate()
            {
                let inherited = parent_attributes
                    .as_ref()
                    .is_some_and(|parent| parent[index].1 == value);
                if let Some(value) = value &&
                    (!inherited || is_specified(name))
                {
                    attributes.push((name, value));
                }
            }

            // The outer `<svg>` is a box in the page, so layout already applies these to it.
            if !is_outer_svg {
                if style.get_box().display.is_none() {
                    attributes.push(("display", "none".to_owned()));
                }
                if let Some(opacity) = computed_value_to_css(&style, LonghandId::Opacity) &&
                    (opacity != "1" || is_specified("opacity"))
                {
                    attributes.push(("opacity", opacity));
                }
            }

            // Inline declarations would win over the attributes, and may use `var()` or color
            // syntax that the rasterizer cannot read.
            let remaining_style = author_style
                .split(';')
                .filter(|declaration| {
                    !attributes
                        .iter()
                        .any(|(name, _)| declares(declaration, name))
                })
                .collect::<Vec<_>>()
                .join(";");
            if remaining_style != author_style {
                clone.set_attribute(
                    cx,
                    &local_name!("style"),
                    AttrValue::String(remaining_style),
                );
            }
            for (name, value) in attributes {
                clone.set_attribute(cx, &LocalName::from(name), AttrValue::String(value));
            }
        }
    }

    fn process_use_elements(&self, cx: &mut JSContext, root_node: &Node) {
        for node in root_node.traverse_preorder(ShadowIncluding::No) {
            if let Some(element) = node.downcast::<Element>() &&
                element.local_name() == &local_name!("use")
            {
                self.process_single_use_element(cx, element, root_node)
            }
        }
    }

    fn process_single_use_element(
        &self,
        cx: &mut JSContext,
        use_element: &Element,
        root_node: &Node,
    ) {
        let href = use_element.get_string_attribute(&local_name!("href"));
        let Some(id_string) = href.str().strip_prefix("#").map(DOMString::from) else {
            return;
        };

        let document = self.upcast::<Node>().owner_doc();
        let Some(referenced_element) = document.GetElementById(cx, id_string) else {
            return;
        };
        let referenced_node = referenced_element.upcast::<Node>();

        // Don't use this node if it doesn't have an `<svg>` ancestor.
        if !referenced_node
            .inclusive_ancestors_unrooted(cx.no_gc(), ShadowIncluding::No)
            .any(|ancestor| ancestor.is::<SVGSVGElement>())
        {
            return;
        };

        // Don't use this node if it already exists within the same `<svg>` element.
        if referenced_node
            .inclusive_ancestors_unrooted(cx.no_gc(), ShadowIncluding::No)
            .any(|ancestor| *ancestor == self.upcast())
        {
            return;
        };

        let cloned_node = Node::clone(
            cx,
            referenced_node,
            None,
            CloneChildrenFlag::CloneChildren,
            None,
        );
        self.apply_computed_styles(cx, referenced_node, &cloned_node);
        let _ = root_node.AppendChild(cx, &cloned_node);
    }

    fn invalidate_cached_serialized_subtree_and_rasterization_result(&self, no_gc: &NoGC) {
        let owner_window = self.owner_window();
        owner_window
            .image_cache()
            .evict_rasterized_image(&self.uuid);
        if let Some(Ok(url)) = &*self.cached_serialized_data_url.borrow() {
            owner_window.layout_mut().remove_cached_image(url);
            owner_window.image_cache().evict_completed_image(
                url,
                owner_window.origin().immutable(),
                &None,
            );
        }

        *self.cached_serialized_data_url.borrow_mut() = None;
        self.upcast::<Node>().dirty(no_gc, NodeDamage::Other);
    }

    /// <https://www.w3.org/TR/SVG11/coords.html#ViewBoxAttribute>
    pub fn ratio_from_view_box(&self, view_box: Option<&DOMString>) -> Option<f32> {
        let view_box = view_box?;

        let view_box_str = view_box.str();
        let mut iter = view_box_str
            .split(|c| char_is_whitespace(c) || c == ',')
            .filter(|part| !part.is_empty());
        let _min_x = iter.next().and_then(|string| parse_double(string).ok())?;
        let _min_y = iter.next().and_then(|string| parse_double(string).ok())?;

        let width = iter.next().and_then(|string| parse_double(string).ok())?;
        if width == 0f64 {
            return None;
        }
        let height = iter.next().and_then(|string| parse_double(string).ok())?;
        if height == 0f64 {
            return None;
        }
        if width < 0f64 || height < 0f64 {
            Console::error_to_console(
                &self.global(),
                "ViewBox does not have valid dimension".into(),
            );
            return None;
        }

        if iter.next().is_none() {
            Some(width as f32 / height as f32)
        } else {
            None
        }
    }
}

impl<'dom> LayoutDom<'dom, SVGSVGElement> {
    pub(crate) fn data(self) -> SVGElementData<'dom> {
        let svg_id = self.unsafe_get().uuid;
        let element = self.upcast::<Element>();
        let width = element.get_attr_for_layout(&ns!(), &local_name!("width"));
        let height = element.get_attr_for_layout(&ns!(), &local_name!("height"));
        let view_box_ratio = self.unsafe_get().viewbox_ratio.get();
        SVGElementData {
            source: self
                .unsafe_get()
                .cached_serialized_data_url
                .borrow()
                .clone(),
            width,
            height,
            view_box_ratio,
            svg_id,
        }
    }
}

impl VirtualMethods for SVGSVGElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGGraphicsElement>() as &dyn VirtualMethods)
    }

    fn attribute_mutated(
        &self,
        cx: &mut js::context::JSContext,
        attr: AttrRef<'_>,
        mutation: AttributeMutation,
    ) {
        self.super_type()
            .unwrap()
            .attribute_mutated(cx, attr, mutation);

        self.invalidate_cached_serialized_subtree_and_rasterization_result(cx.no_gc());
    }

    fn attribute_affects_presentational_hints(&self, attr: AttrRef<'_>) -> bool {
        match attr.local_name() {
            &local_name!("width") | &local_name!("height") => true,
            _ => self
                .super_type()
                .unwrap()
                .attribute_affects_presentational_hints(attr),
        }
    }

    fn parse_plain_attribute(&self, name: &LocalName, value: DOMString) -> AttrValue {
        match *name {
            local_name!("width") | local_name!("height") => {
                let value = &value.str();
                let parser = &mut Parser::new(value);
                let doc = self.owner_document();
                let url = doc.url().into_url().into();
                let context = ParserContext::new(
                    Origin::Author,
                    &url,
                    None,
                    ParsingMode::ALLOW_UNITLESS_LENGTH,
                    doc.quirks_mode(),
                    /* namespaces = */ Default::default(),
                    None,
                    None,
                    /* attr_taint = */ Default::default(),
                );
                let val = LengthPercentage::parse_quirky(
                    &context,
                    parser,
                    style::values::specified::AllowQuirks::Always,
                );
                AttrValue::LengthPercentage(value.to_string(), val.ok())
            },

            local_name!("viewBox") => {
                let viewbox_ratio = self.ratio_from_view_box(Some(&value));
                self.viewbox_ratio.set(viewbox_ratio);
                self.super_type()
                    .unwrap()
                    .parse_plain_attribute(name, value)
            },
            _ => self
                .super_type()
                .unwrap()
                .parse_plain_attribute(name, value),
        }
    }

    fn children_changed(&self, cx: &mut JSContext, mutation: &ChildrenMutation) {
        if let Some(super_type) = self.super_type() {
            super_type.children_changed(cx, mutation);
        }

        self.invalidate_cached_serialized_subtree_and_rasterization_result(cx.no_gc());
    }

    fn unbind_from_tree(&self, cx: &mut js::context::JSContext, context: &UnbindContext<'_>) {
        if let Some(s) = self.super_type() {
            s.unbind_from_tree(cx, context);
        }

        self.invalidate_cached_serialized_subtree_and_rasterization_result(cx.no_gc());
    }
}
