// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Renders the new tab start page headlessly with Slint's software renderer: the mark, the
//! greeting and the search field are drawn, each tile is drawn and reports its index, an empty
//! tile row draws nothing, and focusing the search field keeps the page (and its tiles) under
//! it (MC34). Set `MERCURY_UI_RENDER_DIR` to also save each rendering as a PNG.

#![cfg(feature = "test-support")]

use std::cell::RefCell;
use std::rc::Rc;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, ModelRc, PhysicalSize, VecModel};

slint::slint! {
    import { NewTabPage, NewTabTileData } from "../ui/new-tab/new-tab-page.slint";
    import { ChromePalette, ChromeTheme } from "../ui/theme/chrome-palette.slint";

    export { ChromePalette, ChromeTheme }

    export component Harness inherits Window {
        in-out property <string> search-text;
        in property <string> greeting: "Good morning";
        in property <string> placeholder: "Search with DuckDuckGo or enter an address";
        in property <[NewTabTileData]> tiles;
        out property <bool> field-focused: page.field-focused;
        callback navigate(string);
        callback tile-activated(int);

        public function focus-search() {
            page.focus-search();
        }

        width: 900px;
        height: 600px;
        background: ChromePalette.content-background;

        page := NewTabPage {
            width: parent.width;
            height: parent.height;
            greeting: root.greeting;
            search-placeholder: root.placeholder;
            search-text <=> root.search-text;
            tiles: root.tiles;
            navigate(text) => {
                root.navigate(text);
            }
            tile-activated(index) => {
                root.tile-activated(index);
            }
        }
    }
}

struct TestPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

const WIDTH: u32 = 900;
const HEIGHT: u32 = 600;

// The page's layout at 900x600 (see new-tab-page.slint): the 580 px column starts at x 160 and
// y 76; the mark row is 84 px, the greeting 40, the search field 48, each separated by 11 px.
/// The tile row's top edge; a tile's square is the first 60 px of its 88 px height.
const TILES_TOP: u32 = 281;
/// The vertical middle of a tile square.
const TILE_MIDDLE: u32 = TILES_TOP + 30;

fn tile(title: &str, url: &str, initial: &str) -> NewTabTileData {
    NewTabTileData {
        title: title.into(),
        url: url.into(),
        source: 1,
        initial: initial.into(),
    }
}

fn tiles(tiles: Vec<NewTabTileData>) -> ModelRc<NewTabTileData> {
    ModelRc::new(VecModel::from(tiles))
}

struct Fixture {
    window: Rc<MinimalSoftwareWindow>,
    harness: Harness,
    calls: Rc<RefCell<Vec<String>>>,
}

impl Fixture {
    fn new() -> Self {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(TestPlatform(window.clone())))
            .expect("the platform is set once");
        let harness = Harness::new().expect("the harness builds");
        window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
        harness.show().expect("the harness shows");
        let calls = Rc::new(RefCell::new(Vec::new()));
        let navigated = Rc::clone(&calls);
        harness.on_navigate(move |text| navigated.borrow_mut().push(format!("navigate {text}")));
        let activated = Rc::clone(&calls);
        harness.on_tile_activated(move |index| {
            activated.borrow_mut().push(format!("tile {index}"));
        });
        Self {
            window,
            harness,
            calls,
        }
    }

    fn settle(&self) {
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            let _ = self.render();
        }
    }

    fn render(&self) -> Vec<PremultipliedRgbaColor> {
        self.window.request_redraw();
        let mut buffer = vec![PremultipliedRgbaColor::default(); (WIDTH * HEIGHT) as usize];
        self.window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, WIDTH as usize);
        });
        buffer
    }

    fn background(&self) -> (u8, u8, u8) {
        let colour = self
            .harness
            .global::<ChromePalette>()
            .get_content_background();
        (colour.red(), colour.green(), colour.blue())
    }

    fn save(&self, name: &str) {
        self.settle();
        let pixels = self.render();
        if let Some(directory) = std::env::var_os("MERCURY_UI_RENDER_DIR") {
            let bytes = pixels
                .iter()
                .flat_map(|pixel| [pixel.red, pixel.green, pixel.blue, 255])
                .collect::<Vec<_>>();
            let path = std::path::Path::new(&directory).join(format!("{name}.png"));
            image::save_buffer(
                &path,
                &bytes,
                WIDTH,
                HEIGHT,
                image::ExtendedColorType::Rgba8,
            )
            .expect("the PNG is written");
        }
    }

    fn at(&self, pixels: &[PremultipliedRgbaColor], x: u32, y: u32) -> PremultipliedRgbaColor {
        pixels[(y * WIDTH + x) as usize]
    }

    /// How many pixels in the rectangle differ from the page background.
    fn drawn(
        &self,
        pixels: &[PremultipliedRgbaColor],
        left: u32,
        top: u32,
        right: u32,
        bottom: u32,
    ) -> usize {
        let background = self.background();
        let mut count = 0;
        for y in top..bottom {
            for x in left..right {
                let pixel = self.at(pixels, x, y);
                let differs = (i32::from(pixel.red) - i32::from(background.0)).abs() > 2
                    || (i32::from(pixel.green) - i32::from(background.1)).abs() > 2
                    || (i32::from(pixel.blue) - i32::from(background.2)).abs() > 2;
                if differs {
                    count += 1;
                }
            }
        }
        count
    }

    fn click(&self, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        self.window
            .dispatch_event(WindowEvent::PointerMoved { position });
        self.window.dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        self.window.dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        self.settle();
    }

    fn key(&self, text: &str) {
        self.window
            .dispatch_event(WindowEvent::KeyPressed { text: text.into() });
        self.window
            .dispatch_event(WindowEvent::KeyReleased { text: text.into() });
        self.settle();
    }

    fn take_calls(&self) -> Vec<String> {
        std::mem::take(&mut self.calls.borrow_mut())
    }
}

// One test: Slint's platform is global to the process.
#[test]
fn the_start_page_draws_its_parts_and_answers_the_field_and_the_tiles() {
    let fixture = Fixture::new();
    let harness = &fixture.harness;
    harness.set_tiles(tiles(Vec::new()));
    fixture.settle();

    // The mark and the greeting are drawn; with no tiles the row under the search is empty.
    let pixels = fixture.render();
    assert!(
        fixture.drawn(&pixels, 410, 78, 490, 154) > 100,
        "the mark is drawn"
    );
    assert!(
        fixture.drawn(&pixels, 200, 173, 700, 209) > 20,
        "the greeting is drawn"
    );
    assert_eq!(
        fixture.drawn(&pixels, 160, TILES_TOP, 740, TILES_TOP + 88),
        0
    );
    fixture.save("new-tab-empty");

    // One tile: drawn at the centre of the column, and a click reports it.
    harness.set_tiles(tiles(vec![tile(
        "Mercury",
        "https://mercury.example/",
        "M",
    )]));
    fixture.settle();
    let centre = 160 + 290; // half of the 580 px column
    let pixels = fixture.render();
    assert!(fixture.drawn(&pixels, centre - 34, TILES_TOP, centre + 34, TILES_TOP + 60) > 500);
    // What one tile contributes to the row, to compare a full row against below.
    let one_tile = fixture.drawn(&pixels, 160, TILES_TOP, 740, TILES_TOP + 60);
    fixture.click(centre as f32, TILE_MIDDLE as f32);
    assert_eq!(fixture.take_calls(), ["tile 0"]);

    // Three tiles, laid out 68 px wide with 8 px gaps from x 340: the first and the last.
    harness.set_tiles(tiles(vec![
        tile("One", "https://one.example/", "O"),
        tile("Two", "https://two.example/", "T"),
        tile("Three", "https://three.example/", "T"),
    ]));
    fixture.settle();
    fixture.save("new-tab-three-tiles");
    fixture.click(374.0, TILE_MIDDLE as f32);
    fixture.click(374.0 + 2.0 * 76.0, TILE_MIDDLE as f32);
    assert_eq!(fixture.take_calls(), ["tile 0", "tile 2"]);

    // MC34: focusing the search field keeps the page under it, and the tiles still answer.
    let before = fixture.drawn(&fixture.render(), 160, TILES_TOP, 740, TILES_TOP + 88);
    harness.invoke_focus_search();
    fixture.settle();
    assert!(harness.get_field_focused());
    let after = fixture.drawn(&fixture.render(), 160, TILES_TOP, 740, TILES_TOP + 88);
    assert_eq!(
        before, after,
        "the focused field does not take the page away"
    );
    fixture.click(374.0, TILE_MIDDLE as f32);
    assert_eq!(fixture.take_calls(), ["tile 0"]);

    // Typing reaches the model through the two-way binding; Return navigates.
    fixture.key("h");
    assert_eq!(harness.get_search_text(), "h");
    fixture.key("i");
    assert_eq!(harness.get_search_text(), "hi");
    fixture.save("new-tab-typed");
    fixture.window.dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Return.into(),
    });
    fixture.settle();
    assert_eq!(fixture.take_calls(), ["navigate hi"]);

    // The page in the light theme still draws (the mark is the palette's accent fill).
    harness
        .global::<ChromePalette>()
        .set_theme(ChromeTheme::Light);
    fixture.settle();
    let pixels = fixture.render();
    assert!(fixture.drawn(&pixels, 410, 78, 490, 154) > 100);
    fixture.save("new-tab-light");

    // A full row of MAX_TILES (8) tiles: every tile is drawn and the first and the last still
    // report their own index, so the row neither overflows nor loses a tile.
    let max = 8_usize;
    harness.set_tiles(tiles(
        (0..max)
            .map(|i| tile(&format!("Site {i}"), &format!("https://s{i}.example/"), "S"))
            .collect(),
    ));
    fixture.settle();
    let pixels = fixture.render();
    let full_row = fixture.drawn(&pixels, 160, TILES_TOP, 740, TILES_TOP + 60);
    // One tile would leave `full_row` at about `one_tile`: a full row must draw many more.
    assert!(
        full_row > one_tile * 4,
        "all {max} tiles are drawn ({full_row} px against one tile's {one_tile})"
    );
    fixture.save("new-tab-max-tiles");
    fixture.click(192.0, TILE_MIDDLE as f32);
    fixture.click(708.0, TILE_MIDDLE as f32);
    assert_eq!(fixture.take_calls(), ["tile 0", "tile 7"]);
}
