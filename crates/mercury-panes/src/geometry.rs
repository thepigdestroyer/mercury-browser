// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Rectangles, sizes and the axis a split divides along.

/// The axis a split divides along.
///
/// `Horizontal` puts the two panes side by side (a vertical divider, the first pane on the
/// left); `Vertical` stacks them (a horizontal divider, the first pane on top).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// A direction of the keyboard focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// A width and height in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// Whether either side is zero or less, so no pane can be shown.
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }
}

/// An axis-aligned rectangle in logical pixels, `x` and `y` from the window's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn size(self) -> Size {
        Size::new(self.width, self.height)
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// The middle of both sides, the point a directional focus compares.
    pub fn center(self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Splits the rectangle in two along `axis`, the first part getting `fraction`
    /// (0.0 to 1.0, clamped) of the length.
    pub fn split(self, axis: Axis, fraction: f32) -> (Rect, Rect) {
        let fraction = fraction.clamp(0.0, 1.0);
        match axis {
            Axis::Horizontal => {
                let first = self.width * fraction;
                (
                    Rect::new(self.x, self.y, first, self.height),
                    Rect::new(self.x + first, self.y, self.width - first, self.height),
                )
            }
            Axis::Vertical => {
                let first = self.height * fraction;
                (
                    Rect::new(self.x, self.y, self.width, first),
                    Rect::new(self.x, self.y + first, self.width, self.height - first),
                )
            }
        }
    }

    /// Whether the point is inside: the left and top edges belong to the rectangle, the
    /// right and bottom ones do not, so a divider never belongs to both panes.
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_horizontal_split_gives_the_first_rect_the_ratio_share_of_the_width() {
        let rect = Rect::new(0.0, 0.0, 1000.0, 500.0);
        let (first, second) = rect.split(Axis::Horizontal, 0.25);
        assert_eq!(first, Rect::new(0.0, 0.0, 250.0, 500.0));
        assert_eq!(second, Rect::new(250.0, 0.0, 750.0, 500.0));
    }

    #[test]
    fn a_vertical_split_gives_the_first_rect_the_ratio_share_of_the_height() {
        let rect = Rect::new(10.0, 20.0, 400.0, 200.0);
        let (first, second) = rect.split(Axis::Vertical, 0.25);
        assert_eq!(first, Rect::new(10.0, 20.0, 400.0, 50.0));
        assert_eq!(second, Rect::new(10.0, 70.0, 400.0, 150.0));
    }

    #[test]
    fn a_split_clamps_the_fraction() {
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(rect.split(Axis::Horizontal, -1.0).0.width, 0.0);
        assert_eq!(rect.split(Axis::Horizontal, 2.0).1.width, 0.0);
    }

    #[test]
    fn the_edges_of_a_rect_are_half_open() {
        let rect = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert!(rect.contains(10.0, 20.0));
        assert!(rect.contains(109.9, 69.9));
        assert!(!rect.contains(110.0, 40.0));
        assert!(!rect.contains(50.0, 70.0));
        assert!(!rect.contains(9.9, 40.0));
    }

    #[test]
    fn the_center_is_the_middle_of_both_sides() {
        assert_eq!(Rect::new(10.0, 20.0, 100.0, 50.0).center(), (60.0, 45.0));
    }

    #[test]
    fn an_empty_size_has_no_area() {
        assert!(Size::new(0.0, 10.0).is_empty());
        assert!(Size::new(10.0, -1.0).is_empty());
        assert!(!Size::new(1.0, 1.0).is_empty());
    }
}
