// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The planets' pictures. `scripts/art/planets.py` draws them; here they are scaled to the
//! screen's own pixels, because a picture that the renderer has to scale looks blurred.

use std::cell::RefCell;
use std::collections::HashMap;

use image::ImageFormat;
use image::imageops::{self, FilterType};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Where a planet is drawn. Each place has its own size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Bar,
    SmallBar,
    Swatch,
    Line,
}

impl Place {
    fn part_of_full_size(self) -> f32 {
        match self {
            Place::Bar => 1.0,
            Place::SmallBar => 0.5,
            Place::Swatch => 0.8,
            Place::Line => 0.6,
        }
    }
}

struct Planet {
    name: &'static str,
    /// The width of its picture in the full bar. A ringed planet's ball is half as wide.
    size: f32,
    light: &'static [u8],
    dark: &'static [u8],
}

macro_rules! planets {
    ($($name:literal $size:literal),* $(,)?) => {
        [$(Planet {
            name: $name,
            size: $size,
            light: include_bytes!(concat!("../../assets/planets/light/", $name, ".png")),
            dark: include_bytes!(concat!("../../assets/planets/dark/", $name, ".png")),
        }),*]
    };
}

/// One for each preset colour, and last the grey one that takes on a colour of the user's own.
static PLANETS: [Planet; 15] = planets![
    "blue" 32.0,
    "amber" 58.0,
    "orchid" 36.0,
    "mint" 56.0,
    "rose" 32.0,
    "lime" 34.0,
    "plum" 34.0,
    "teal" 36.0,
    "salmon" 38.0,
    "sky" 34.0,
    "brown" 36.0,
    "violet" 54.0,
    "green" 36.0,
    "slate" 38.0,
    "custom" 34.0,
];

/// The planet of a colour, given by its stored name: a preset's id or `#rrggbb`.
fn planet(colour: &str) -> &'static Planet {
    PLANETS
        .iter()
        .find(|planet| planet.name == colour)
        .unwrap_or(&PLANETS[PLANETS.len() - 1])
}

pub(super) fn size(colour: &str) -> f32 {
    planet(colour).size
}

#[derive(Default)]
pub(super) struct Pictures(RefCell<HashMap<(String, bool, u32), Image>>);

impl Pictures {
    /// Enough for every preset in every place; colours of the user's own are endless.
    const MOST: usize = 256;

    pub(super) fn get(&self, colour: &str, dark: bool, place: Place, scale: f32) -> Image {
        let planet = planet(colour);
        let pixels = (planet.size * place.part_of_full_size() * scale)
            .round()
            .clamp(1.0, 512.0) as u32;
        let key = (colour.to_owned(), dark, pixels);
        let mut made = self.0.borrow_mut();
        if let Some(picture) = made.get(&key) {
            return picture.clone();
        }
        if made.len() >= Self::MOST {
            made.clear();
        }
        let picture = draw(planet, dark, pixels, tint(colour));
        made.insert(key, picture.clone());
        picture
    }
}

fn tint(colour: &str) -> Option<[f32; 3]> {
    let value = u32::from_str_radix(colour.strip_prefix('#')?, 16).ok()?;
    let part = |shift: u32| ((value >> shift) & 0xff) as f32 / 255.0;
    Some([part(16), part(8), part(0)])
}

/// A grey of the grey planet in the colour `tint`: the middle grey becomes the colour itself.
fn tinted(grey: u8, tint: [f32; 3]) -> [u8; 3] {
    let light = f32::from(grey) / 255.0;
    tint.map(|part| {
        let part = if light < 0.5 {
            part * light * 2.0
        } else {
            part + (1.0 - part) * (light - 0.5) * 1.6
        };
        (part * 255.0).round().clamp(0.0, 255.0) as u8
    })
}

fn draw(planet: &Planet, dark: bool, pixels: u32, tint: Option<[f32; 3]>) -> Image {
    let bytes = if dark { planet.dark } else { planet.light };
    let Ok(picture) = image::load_from_memory_with_format(bytes, ImageFormat::Png) else {
        return Image::default();
    };
    let mut picture = picture.into_rgba8();
    for pixel in picture.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let [r, g, b] = tint.map_or([r, g, b], |tint| tinted(r, tint));
        // Weighted by coverage, so that scaling leaves no dark line round the edge.
        let weigh = |part: u8| ((u32::from(part) * u32::from(a) + 127) / 255) as u8;
        pixel.0 = [weigh(r), weigh(g), weigh(b), a];
    }
    let scaled = imageops::resize(&picture, pixels, pixels, FilterType::Lanczos3);
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(pixels, pixels);
    for (to, from) in buffer.make_mut_slice().iter_mut().zip(scaled.pixels()) {
        let [r, g, b, a] = from.0;
        // The filter can overshoot, and a weighted colour may not exceed its coverage.
        *to = Rgba8Pixel::new(r.min(a), g.min(a), b.min(a), a);
    }
    Image::from_rgba8_premultiplied(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(picture: &Image) -> SharedPixelBuffer<Rgba8Pixel> {
        picture
            .to_rgba8_premultiplied()
            .expect("the picture has pixels")
    }

    #[test]
    fn every_preset_has_a_planet() {
        for preset in &mercury_appearance::group_colour::PRESETS {
            assert_eq!(planet(preset.id).name, preset.id);
        }
        assert_eq!(planet("#12ab9f").name, "custom");
        assert_eq!(planet("no such colour").name, "custom");
    }

    #[test]
    fn a_picture_has_the_screens_own_pixels() {
        let pictures = Pictures::default();
        for dark in [false, true] {
            for planet in &PLANETS {
                for (place, scale) in [(Place::Bar, 2.0), (Place::SmallBar, 2.0), (Place::Bar, 1.0)]
                {
                    let made = pixels(&pictures.get(planet.name, dark, place, scale));
                    let side = (planet.size * place.part_of_full_size() * scale) as u32;
                    assert_eq!(
                        (made.width(), made.height()),
                        (side, side),
                        "{}",
                        planet.name
                    );
                    let middle = made.as_slice()[(side * (side / 2) + side / 2) as usize];
                    assert!(middle.a > 250, "{} has a hole", planet.name);
                    assert_eq!(made.as_slice()[0].a, 0, "{} fills its corner", planet.name);
                    assert!(
                        made.as_slice().iter().all(|p| p.r.max(p.g).max(p.b) <= p.a),
                        "{} is brighter than its coverage",
                        planet.name
                    );
                }
            }
        }
    }

    #[test]
    fn a_colour_of_the_users_own_colours_the_grey_planet() {
        let made = pixels(&Pictures::default().get("#d02030", false, Place::Bar, 2.0));
        let sum = made.as_slice().iter().fold([0u64; 3], |sum, p| {
            [
                sum[0] + u64::from(p.r),
                sum[1] + u64::from(p.g),
                sum[2] + u64::from(p.b),
            ]
        });
        assert!(
            sum[0] > sum[1] * 3 / 2 && sum[0] > sum[2] * 3 / 2,
            "{sum:?}"
        );
    }

    #[test]
    fn a_picture_is_made_once() {
        let pictures = Pictures::default();
        let first = pictures.get("brown", false, Place::Bar, 2.0);
        assert_eq!(first, pictures.get("brown", false, Place::Bar, 2.0));
        assert_eq!(pictures.0.borrow().len(), 1);
    }
}
