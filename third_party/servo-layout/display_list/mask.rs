/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Mercury: painting of `mask-image`.
//!
//! WebRender clips with the red channel of a mask image that covers a rectangle once. CSS masks
//! have several layers, each tiled and positioned like a background, and use alpha. So the layers
//! are flattened into a single-channel bitmap the size of the border box, which becomes the clip.

use std::sync::Arc;

use net_traits::image_cache::Image as CachedImage;
use paint_api::{CrossProcessPaintApi, SerializableImageData};
use parking_lot::Mutex;
use pixels::{PixelFormat, RasterImage};
use servo_arc::Arc as ServoArc;
use servo_base::generic_channel::GenericSharedMemory;
use servo_base::id::WebViewId;
use style::dom::OpaqueNode;
use style::properties::ComputedValues;
use style::values::computed::image::Image;
use webrender_api::units::{DeviceIntSize, LayoutPoint, LayoutRect, LayoutSize};
use webrender_api::{self as wr, ImageDescriptor, ImageDescriptorFlags, ImageFormat, ImageKey};

use super::background::{TileLayout, get_cyclic, layout_tiles};
use super::gradient::GradientSampler;
use super::{BuilderForBoxFragment, DisplayListBuilder};
use crate::context::ResolvedImage;
use crate::replaced::NaturalSizes;

/// Bigger masks are stretched by WebRender. They are nearly always gradients, where this does
/// not show.
const MAX_BITMAP_SIZE: f32 = 1024.0;

/// The most samples per axis taken from a mask image that is being scaled down.
const MAX_SAMPLES: f32 = 8.0;

#[derive(Clone)]
pub(crate) struct ClipMask {
    pub border_rect: LayoutRect,
    padding_rect: LayoutRect,
    content_rect: LayoutRect,
    style: ServoArc<ComputedValues>,
    node: Option<OpaqueNode>,
}

impl ClipMask {
    pub(super) fn new(builder: &BuilderForBoxFragment<'_>) -> Self {
        Self {
            border_rect: builder.border_rect,
            padding_rect: *builder.padding_rect(),
            content_rect: *builder.content_rect(),
            style: builder.fragment.style().clone(),
            node: builder.fragment.base.tag.map(|tag| tag.node),
        }
    }
}

enum LayerImage {
    /// Not loaded, broken or `none`: the layer is transparent black.
    Transparent,
    Raster(RasterImage),
    Gradient,
    Color(wr::ColorF),
}

/// Everything that the pixels of a mask bitmap depend on.
struct MaskKey {
    style: ServoArc<ComputedValues>,
    size: DeviceIntSize,
    border_size: LayoutSize,
    padding_rect: LayoutRect,
    content_rect: LayoutRect,
    images: Vec<Option<Arc<Vec<u8>>>>,
}

impl PartialEq for MaskKey {
    fn eq(&self, other: &Self) -> bool {
        if self.size != other.size ||
            self.border_size != other.border_size ||
            self.padding_rect != other.padding_rect ||
            self.content_rect != other.content_rect ||
            self.images.len() != other.images.len()
        {
            return false;
        }
        let same_images = self
            .images
            .iter()
            .zip(&other.images)
            .all(|pair| match pair {
                (Some(ours), Some(theirs)) => Arc::ptr_eq(ours, theirs),
                (None, None) => true,
                _ => false,
            });
        if !same_images {
            return false;
        }
        if ServoArc::ptr_eq(&self.style, &other.style) {
            return true;
        }
        let (ours, theirs) = (self.style.get_svg(), other.style.get_svg());
        ours.mask_image == theirs.mask_image &&
            ours.mask_mode == theirs.mask_mode &&
            ours.mask_repeat == theirs.mask_repeat &&
            ours.mask_position_x == theirs.mask_position_x &&
            ours.mask_position_y == theirs.mask_position_y &&
            ours.mask_clip == theirs.mask_clip &&
            ours.mask_origin == theirs.mask_origin &&
            ours.mask_size == theirs.mask_size &&
            ours.mask_composite == theirs.mask_composite &&
            self.style.get_inherited_text().color == other.style.get_inherited_text().color
    }
}

struct CachedMask {
    key: MaskKey,
    image_key: ImageKey,
    last_used: u64,
}

struct CachedMasks {
    paint_api: CrossProcessPaintApi,
    generation: u64,
    masks: Vec<CachedMask>,
}

/// The mask bitmaps that have been uploaded for one `Document`.
pub(crate) struct MaskImageCache {
    webview_id: WebViewId,
    cached: Mutex<CachedMasks>,
}

impl MaskImageCache {
    pub(crate) fn new(paint_api: CrossProcessPaintApi, webview_id: WebViewId) -> Self {
        Self {
            webview_id,
            cached: Mutex::new(CachedMasks {
                paint_api,
                generation: 0,
                masks: Vec::new(),
            }),
        }
    }

    fn get_or_create(&self, key: MaskKey, draw: impl FnOnce() -> Vec<u8>) -> Option<ImageKey> {
        let mut cached = self.cached.lock();
        let generation = cached.generation;
        if let Some(mask) = cached.masks.iter_mut().find(|mask| mask.key == key) {
            mask.last_used = generation;
            return Some(mask.image_key);
        }

        let image_key = cached
            .paint_api
            .generate_image_key_blocking(self.webview_id)?;
        cached.paint_api.add_image(
            image_key,
            ImageDescriptor::new(
                key.size.width,
                key.size.height,
                ImageFormat::R8,
                ImageDescriptorFlags::empty(),
            ),
            SerializableImageData::Raw(GenericSharedMemory::from_bytes(&draw())),
            false,
        );
        cached.masks.push(CachedMask {
            key,
            image_key,
            last_used: generation,
        });
        Some(image_key)
    }

    /// Delete the bitmaps that the display list which was just sent does not use. This has to
    /// come after sending it, as the one before may still need them.
    pub(crate) fn delete_unused(&self) {
        let CachedMasks {
            paint_api,
            generation,
            masks,
        } = &mut *self.cached.lock();
        masks.retain(|mask| {
            let used = mask.last_used == *generation;
            if !used {
                paint_api.delete_image(mask.image_key);
            }
            used
        });
        *generation += 1;
    }
}

impl Drop for MaskImageCache {
    fn drop(&mut self) {
        let cached = self.cached.get_mut();
        for mask in &cached.masks {
            cached.paint_api.delete_image(mask.image_key);
        }
    }
}

impl DisplayListBuilder<'_> {
    pub(super) fn define_mask_clip(
        &mut self,
        spatial_id: wr::SpatialId,
        mask: &ClipMask,
    ) -> wr::ClipId {
        // A reference to an SVG `<mask>` element is not supported. Showing the element without
        // its mask is better than not showing it at all.
        if mask
            .style
            .get_svg()
            .mask_image
            .0
            .iter()
            .any(is_mask_element_reference)
        {
            let everything =
                LayoutRect::new(LayoutPoint::splat(-1.0e7), LayoutPoint::splat(1.0e7));
            return self.wr().define_clip_rect(spatial_id, everything);
        }

        match self.mask_image_key(mask) {
            Some(image) => self.wr().define_clip_image_mask(
                spatial_id,
                wr::ImageMask {
                    image,
                    rect: mask.border_rect,
                },
                &[],
                wr::FillRule::Nonzero,
            ),
            None => self.wr().define_clip_rect(spatial_id, LayoutRect::zero()),
        }
    }

    /// Returns `None` if the mask hides the whole element.
    fn mask_image_key(&self, mask: &ClipMask) -> Option<ImageKey> {
        let border_size = mask.border_rect.size();
        if border_size.is_empty() {
            return None;
        }
        let ratio = self.device_pixel_ratio.get();
        let bitmap_length =
            |length: f32| (length * ratio).ceil().clamp(1.0, MAX_BITMAP_SIZE) as i32;
        let size = DeviceIntSize::new(
            bitmap_length(border_size.width),
            bitmap_length(border_size.height),
        );

        let to_local = -mask.border_rect.min.to_vector();
        let border_rect = LayoutRect::from_size(border_size);
        let padding_rect = mask.padding_rect.translate(to_local);
        let content_rect = mask.content_rect.translate(to_local);

        let svg = mask.style.get_svg();
        let mut images = Vec::with_capacity(svg.mask_image.0.len());
        let mut layouts = Vec::with_capacity(svg.mask_image.0.len());
        for (index, image) in svg.mask_image.0.iter().enumerate() {
            use style::computed_values::mask_clip::single_value::T as Clip;
            use style::computed_values::mask_origin::single_value::T as Origin;

            let painting_area = match get_cyclic(&svg.mask_clip.0, index) {
                Clip::ContentBox => content_rect,
                Clip::PaddingBox => padding_rect,
                _ => border_rect,
            };
            let positioning_area = match get_cyclic(&svg.mask_origin.0, index) {
                Origin::ContentBox => content_rect,
                Origin::PaddingBox => padding_rect,
                Origin::BorderBox => border_rect,
            };
            let layout = |natural_sizes| {
                layout_tiles(
                    painting_area,
                    positioning_area,
                    natural_sizes,
                    get_cyclic(&svg.mask_size.0, index),
                    get_cyclic(&svg.mask_repeat.0, index),
                    get_cyclic(&svg.mask_position_x.0, index),
                    get_cyclic(&svg.mask_position_y.0, index),
                )
            };

            let (image, tiles) = match self.image_resolver.resolve_image(mask.node, image) {
                Ok(ResolvedImage::Image { image, size, .. }) => {
                    let tiles = layout(NaturalSizes::from_width_and_height(size.width, size.height));
                    let raster = tiles
                        .as_ref()
                        .and_then(|tiles| self.rasterize_mask_image(image, tiles, mask.node));
                    (
                        raster.map_or(LayerImage::Transparent, LayerImage::Raster),
                        tiles,
                    )
                },
                Ok(ResolvedImage::Gradient(_)) => {
                    (LayerImage::Gradient, layout(NaturalSizes::empty()))
                },
                Ok(ResolvedImage::Color(color)) => (
                    LayerImage::Color(super::rgba(mask.style.resolve_color(color))),
                    layout(NaturalSizes::empty()),
                ),
                Err(_) => (LayerImage::Transparent, None),
            };
            images.push(image);
            layouts.push(tiles.map(|tiles| (painting_area, tiles)));
        }

        if images
            .iter()
            .all(|image| matches!(image, LayerImage::Transparent))
        {
            return None;
        }

        let key = MaskKey {
            style: mask.style.clone(),
            size,
            border_size,
            padding_rect,
            content_rect,
            images: images
                .iter()
                .map(|image| match image {
                    LayerImage::Raster(raster) => Some(raster.bytes.clone()),
                    _ => None,
                })
                .collect(),
        };
        self.image_resolver.mask_images.get_or_create(key, || {
            draw_mask(&mask.style, &images, &layouts, size, border_size)
        })
    }

    fn rasterize_mask_image(
        &self,
        image: CachedImage,
        tiles: &TileLayout,
        node: Option<OpaqueNode>,
    ) -> Option<RasterImage> {
        match image {
            CachedImage::Raster(raster) => Some((*raster).clone()),
            CachedImage::Vector(vector) => {
                let size = (tiles.tile_size * self.device_pixel_ratio.get()).ceil();
                self.image_resolver.rasterize_vector_image(
                    vector.id,
                    DeviceIntSize::new(size.width as i32, size.height as i32),
                    node?,
                    vector.svg_id,
                )
            },
        }
    }
}

/// `mask: url(#id)` parses as an image, resolved against the URL of the document.
fn is_mask_element_reference(image: &Image) -> bool {
    let Image::Url(url) = image else {
        return false;
    };
    url.url().is_some_and(|url| {
        url.scheme() != "data" &&
            url.fragment().is_some() &&
            !url.path().to_ascii_lowercase().ends_with(".svg")
    })
}

fn draw_mask(
    style: &ComputedValues,
    images: &[LayerImage],
    layouts: &[Option<(LayoutRect, TileLayout)>],
    size: DeviceIntSize,
    border_size: LayoutSize,
) -> Vec<u8> {
    use style::computed_values::mask_composite::single_value::T as Composite;
    use style::computed_values::mask_mode::single_value::T as Mode;

    let svg = style.get_svg();
    let pixel_size = LayoutSize::new(
        border_size.width / size.width as f32,
        border_size.height / size.height as f32,
    );
    let mut result = vec![0.0f32; (size.width * size.height) as usize];

    // Each layer is composited onto the ones below it, which come after it in the list.
    for (index, (image, layout)) in images.iter().zip(layouts).enumerate().rev() {
        let luminance = matches!(get_cyclic(&svg.mask_mode.0, index), Mode::Luminance);
        let source = layout.as_ref().and_then(|(_, tiles)| {
            LayerSource::new(style, &svg.mask_image.0[index], image, tiles, luminance)
        });
        let composite = if index == images.len() - 1 {
            Composite::Add
        } else {
            *get_cyclic(&svg.mask_composite.0, index)
        };

        for y in 0..size.height {
            for x in 0..size.width {
                let point = LayoutPoint::new(
                    (x as f32 + 0.5) * pixel_size.width,
                    (y as f32 + 0.5) * pixel_size.height,
                );
                let value = match (&source, layout) {
                    (Some(source), Some((painting_area, tiles)))
                        if painting_area.contains(point) =>
                    {
                        tiles
                            .position_in_tile(point)
                            .map_or(0.0, |point| source.sample(point, pixel_size))
                    },
                    _ => 0.0,
                };
                let below = &mut result[(y * size.width + x) as usize];
                *below = match composite {
                    Composite::Add => value + *below * (1.0 - value),
                    Composite::Subtract => value * (1.0 - *below),
                    Composite::Intersect => value * *below,
                    Composite::Exclude => value * (1.0 - *below) + *below * (1.0 - value),
                };
            }
        }
    }

    result
        .into_iter()
        .map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect()
}

impl TileLayout {
    fn position_in_tile(&self, point: LayoutPoint) -> Option<LayoutPoint> {
        if !self.bounds.contains(point) {
            return None;
        }
        let mut position = (point - self.bounds.min).to_point();
        if self.repeat {
            position.x %= self.tile_size.width + self.tile_spacing.width;
            position.y %= self.tile_size.height + self.tile_spacing.height;
        }
        (position.x < self.tile_size.width && position.y < self.tile_size.height)
            .then_some(position)
    }
}

fn mask_value(color: wr::ColorF, luminance: bool) -> f32 {
    if luminance {
        (0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b) * color.a
    } else {
        color.a
    }
}

enum LayerSource {
    Bitmap {
        values: Vec<u8>,
        width: usize,
        height: usize,
        tile_size: LayoutSize,
    },
    Gradient(GradientSampler, bool),
    Constant(f32),
}

impl LayerSource {
    fn new(
        style: &ComputedValues,
        specified: &Image,
        image: &LayerImage,
        tiles: &TileLayout,
        luminance: bool,
    ) -> Option<Self> {
        match image {
            LayerImage::Transparent => None,
            LayerImage::Color(color) => Some(Self::Constant(mask_value(*color, luminance))),
            LayerImage::Gradient => {
                let Image::Gradient(gradient) = specified else {
                    return None;
                };
                Some(Self::Gradient(
                    GradientSampler::new(style, gradient, tiles.tile_size),
                    luminance,
                ))
            },
            LayerImage::Raster(raster) => {
                let frame = raster.first_frame();
                if frame.width == 0 || frame.height == 0 {
                    return None;
                }
                Some(Self::Bitmap {
                    values: mask_values(raster.format, frame.bytes, luminance),
                    width: frame.width as usize,
                    height: frame.height as usize,
                    tile_size: tiles.tile_size,
                })
            },
        }
    }

    fn sample(&self, point: LayoutPoint, pixel_size: LayoutSize) -> f32 {
        match self {
            Self::Constant(value) => *value,
            Self::Gradient(gradient, luminance) => mask_value(gradient.sample(point), *luminance),
            Self::Bitmap {
                values,
                width,
                height,
                tile_size,
            } => {
                let scale_x = *width as f32 / tile_size.width;
                let scale_y = *height as f32 / tile_size.height;
                let step_x = pixel_size.width * scale_x;
                let step_y = pixel_size.height * scale_y;
                let samples_x = step_x.round().clamp(1.0, MAX_SAMPLES);
                let samples_y = step_y.round().clamp(1.0, MAX_SAMPLES);

                let mut total = 0.0;
                for row in 0..samples_y as usize {
                    let offset = (row as f32 + 0.5) / samples_y - 0.5;
                    let y = point.y * scale_y + offset * step_y;
                    for column in 0..samples_x as usize {
                        let offset = (column as f32 + 0.5) / samples_x - 0.5;
                        let x = point.x * scale_x + offset * step_x;
                        total += bilinear(values, *width, *height, x, y);
                    }
                }
                total / (samples_x * samples_y)
            },
        }
    }
}

/// The bytes of an image are premultiplied, so the luminance already includes the alpha.
fn mask_values(format: PixelFormat, bytes: &[u8], luminance: bool) -> Vec<u8> {
    let luma = |r: u8, g: u8, b: u8| {
        (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32).round() as u8
    };
    match (format, luminance) {
        (PixelFormat::K8, true) => bytes.to_vec(),
        (PixelFormat::K8, false) => vec![255; bytes.len()],
        (PixelFormat::KA8, true) => bytes.chunks_exact(2).map(|pixel| pixel[0]).collect(),
        (PixelFormat::KA8, false) => bytes.chunks_exact(2).map(|pixel| pixel[1]).collect(),
        (PixelFormat::RGB8, true) => bytes
            .chunks_exact(3)
            .map(|pixel| luma(pixel[0], pixel[1], pixel[2]))
            .collect(),
        (PixelFormat::RGB8, false) => vec![255; bytes.len() / 3],
        (PixelFormat::RGBA8, true) => bytes
            .chunks_exact(4)
            .map(|pixel| luma(pixel[0], pixel[1], pixel[2]))
            .collect(),
        (PixelFormat::BGRA8, true) => bytes
            .chunks_exact(4)
            .map(|pixel| luma(pixel[2], pixel[1], pixel[0]))
            .collect(),
        (PixelFormat::RGBA8 | PixelFormat::BGRA8, false) => {
            bytes.chunks_exact(4).map(|pixel| pixel[3]).collect()
        },
    }
}

/// `x` and `y` are in pixels of the image, where the center of the first one is at 0.5.
fn bilinear(values: &[u8], width: usize, height: usize, x: f32, y: f32) -> f32 {
    let x = (x - 0.5).clamp(0.0, (width - 1) as f32);
    let y = (y - 0.5).clamp(0.0, (height - 1) as f32);
    let (left, top) = (x as usize, y as usize);
    let (right, bottom) = ((left + 1).min(width - 1), (top + 1).min(height - 1));
    let (x, y) = (x - left as f32, y - top as f32);
    let at = |x: usize, y: usize| values[y * width + x] as f32 / 255.0;
    let top = at(left, top) * (1.0 - x) + at(right, top) * x;
    let bottom = at(left, bottom) * (1.0 - x) + at(right, bottom) * x;
    top * (1.0 - y) + bottom * y
}
