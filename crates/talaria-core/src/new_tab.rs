// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The new tab start page's model (new-tab-start lane): the greeting, the search field's words
//! and the site tiles, with no clock and no store.
//!
//! The page shows the Mercury mark, a greeting, the search field and up to [`MAX_TILES`] tiles.
//! Pinned tiles (the Bookmarks Bar) come first in their own order, then the most visited pages.
//! Two entries of the same site are one tile: the first one wins (so a pinned site is never
//! shown twice), and a tile the user dismissed stays away for the session even when the store
//! hands it in again.
//!
//! The store supplies the rows (`mercury_store::Store::top_sites` and
//! `mercury_store::Store::pinned_tiles` in the desktop); this module owns what the page does
//! with them.

use std::collections::HashSet;

/// The most tiles the start page shows.
pub const MAX_TILES: usize = 8;

/// Where a tile came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TileSource {
    /// A tile pinned in the Bookmarks Bar: the user chose it.
    Pinned,
    /// A tile filled from the most visited pages.
    Frequent,
}

/// One tile of the start page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTabTile {
    /// The page's URL, as the store has it.
    pub url: String,
    /// What the tile is called: the bookmark's or the page's title.
    pub title: String,
    /// Where it came from.
    pub source: TileSource,
}

impl NewTabTile {
    /// A tile of `url`, titled `title`, from `source`. Both are trimmed and lose control, bidi
    /// and zero-width format characters: the page draws them, and a bidi override could
    /// otherwise reverse or hide what it draws.
    pub fn new(url: impl Into<String>, title: impl Into<String>, source: TileSource) -> Self {
        Self {
            url: url.into(),
            title: title.into(),
            source,
        }
        .cleaned()
    }

    /// The same tile with its URL and title trimmed and stripped of control, bidi and
    /// zero-width format characters.
    fn cleaned(mut self) -> Self {
        self.url = display_text(&self.url);
        self.title = display_text(&self.title);
        self
    }

    /// What identifies the tile's site: its [`host`](Self::host), else its URL. Two tiles with
    /// the same identity are one tile, and dismissing one dismisses the site.
    fn identity(&self) -> String {
        self.host().unwrap_or_else(|| self.url.clone())
    }

    /// The site the tile belongs to (the host, lower-cased, without a trailing dot), or `None`
    /// for a URL that has no host (`about:newtab`) or does not parse at all. Tiles of one site
    /// are one tile.
    pub fn host(&self) -> Option<String> {
        let parsed = url::Url::parse(&self.url).ok()?;
        let host = parsed
            .host_str()?
            .trim_end_matches('.')
            .to_ascii_lowercase();
        (!host.is_empty()).then_some(host)
    }

    /// The letter drawn on the tile: the first letter of the title, else of the host, else of
    /// the URL, upper-cased; `•` when there is nothing to take.
    pub fn initial(&self) -> String {
        let title = self.title.trim();
        let source = if title.is_empty() {
            self.host().unwrap_or_else(|| self.url.clone())
        } else {
            title.to_owned()
        };
        source
            .chars()
            .find(|c| c.is_alphanumeric())
            .and_then(|c| c.to_uppercase().next())
            .map(String::from)
            .unwrap_or_else(|| "•".to_owned())
    }
}

/// The start page's tiles for one window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewTabModel {
    pinned: Vec<NewTabTile>,
    frequent: Vec<NewTabTile>,
    dismissed: HashSet<String>,
}

impl NewTabModel {
    /// An empty model: no tiles.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the pinned source (the Bookmarks Bar, in its order). One tile per site: the
    /// first of a site wins, exactly as the shown row de-duplicates, so a shadowed duplicate
    /// cannot make moving or unpinning a pinned tile a no-op.
    pub fn set_pinned(&mut self, tiles: impl IntoIterator<Item = NewTabTile>) {
        let mut seen = HashSet::new();
        self.pinned = tiles
            .into_iter()
            .map(NewTabTile::cleaned)
            .filter(|tile| seen.insert(tile.identity()))
            .collect();
    }

    /// Replaces the most-visited source (best first).
    pub fn set_frequent(&mut self, tiles: impl IntoIterator<Item = NewTabTile>) {
        self.frequent = tiles.into_iter().map(NewTabTile::cleaned).collect();
    }

    /// The tiles the page draws: pinned first in their order, then most visited, one per
    /// site, dismissed ones left out, at most [`MAX_TILES`].
    pub fn tiles(&self) -> Vec<NewTabTile> {
        let mut seen = HashSet::new();
        let mut tiles = Vec::new();
        for tile in self.pinned.iter().chain(&self.frequent) {
            let identity = tile.identity();
            if self.dismissed.contains(&identity) {
                continue;
            }
            if !seen.insert(identity) {
                continue;
            }
            tiles.push(tile.clone());
            if tiles.len() == MAX_TILES {
                break;
            }
        }
        tiles
    }

    /// Pins a shown most-visited tile: it leaves the frequent source and goes to the end of the
    /// pinned ones. `false` when the tile is not shown (unknown, dismissed, hidden behind
    /// another tile of its site) or already pinned.
    pub fn pin(&mut self, url: &str) -> bool {
        let url = display_text(url);
        let Some(shown) = self.tiles().into_iter().find(|tile| tile.url == url) else {
            return false;
        };
        if shown.source == TileSource::Pinned {
            return false;
        }
        let Some(index) = self.frequent.iter().position(|tile| tile.url == url) else {
            return false;
        };
        let mut tile = self.frequent.remove(index);
        tile.source = TileSource::Pinned;
        self.pinned.push(tile);
        true
    }

    /// Unpins a shown pinned tile, which goes back to the most-visited source so it is not
    /// lost. `false` when the tile is not shown or is not pinned.
    pub fn unpin(&mut self, url: &str) -> bool {
        let url = display_text(url);
        let Some(shown) = self.tiles().into_iter().find(|tile| tile.url == url) else {
            return false;
        };
        if shown.source != TileSource::Pinned {
            return false;
        }
        let Some(index) = self.pinned.iter().position(|tile| tile.url == url) else {
            return false;
        };
        let mut tile = self.pinned.remove(index);
        tile.source = TileSource::Frequent;
        if !self.frequent.iter().any(|tile| tile.url == url) {
            self.frequent.insert(0, tile);
        }
        true
    }

    /// Hides a shown tile's site for the rest of the session. `false` when it is not shown
    /// (already dismissed, or unknown).
    pub fn dismiss(&mut self, url: &str) -> bool {
        let url = display_text(url);
        let Some(tile) = self.tiles().into_iter().find(|tile| tile.url == url) else {
            return false;
        };
        self.dismissed.insert(tile.identity())
    }

    /// Moves a shown pinned tile. Indices are positions in the visible row, so a pinned tile
    /// beyond [`MAX_TILES`] cannot be moved, and `false` when either is out of bounds.
    pub fn move_pinned(&mut self, from: usize, to: usize) -> bool {
        let shown: Vec<String> = self
            .tiles()
            .into_iter()
            .filter(|tile| tile.source == TileSource::Pinned)
            .map(|tile| tile.url)
            .collect();
        if from >= shown.len() || to >= shown.len() {
            return false;
        }
        let from_index = self.pinned.iter().position(|tile| tile.url == shown[from]);
        let to_index = self.pinned.iter().position(|tile| tile.url == shown[to]);
        let (Some(from_index), Some(to_index)) = (from_index, to_index) else {
            return false;
        };
        let tile = self.pinned.remove(from_index);
        self.pinned.insert(to_index, tile);
        true
    }
}

/// `text` trimmed and without control, bidi or zero-width format characters.
fn display_text(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|character| {
            !character.is_control()
                && !is_bidi_control(*character)
                && !is_invisible_format(*character)
        })
        .collect()
}

/// Whether `character` is a zero-width format character that draws nothing (category Cf, which
/// [`char::is_control`] does not cover): the zero-width space, a byte-order mark and a soft
/// hyphen. The zero-width joiner and non-joiner are not here: they shape emoji and scripts.
fn is_invisible_format(character: char) -> bool {
    matches!(character, '\u{00AD}' | '\u{200B}' | '\u{FEFF}')
}

/// Whether `character` is a bidi control: a mark, embedding, override or isolate that can
/// reverse or hide the order of what is drawn after it.
fn is_bidi_control(character: char) -> bool {
    matches!(
        character,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// The greeting over the search field, by the local hour (0..=23; anything else is night).
pub fn greeting(hour: u8) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=22 => "Good evening",
        _ => "Good night",
    }
}

/// The search field's placeholder for a search engine named `engine_name` (empty when none).
pub fn search_placeholder(engine_name: &str) -> String {
    if engine_name.is_empty() {
        "Search or enter an address".to_owned()
    } else {
        format!("Search with {engine_name} or enter an address")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(url: &str, title: &str, source: TileSource) -> NewTabTile {
        NewTabTile::new(url, title, source)
    }

    #[test]
    fn the_greeting_follows_the_hour_and_wraps_at_midnight() {
        assert_eq!(greeting(5), "Good morning");
        assert_eq!(greeting(11), "Good morning");
        assert_eq!(greeting(12), "Good afternoon");
        assert_eq!(greeting(17), "Good afternoon");
        assert_eq!(greeting(18), "Good evening");
        assert_eq!(greeting(22), "Good evening");
        assert_eq!(greeting(23), "Good night");
        assert_eq!(greeting(0), "Good night");
        assert_eq!(greeting(4), "Good night");
        // An hour that is not a clock still answers.
        assert_eq!(greeting(255), "Good night");
    }

    #[test]
    fn the_placeholder_names_the_engine() {
        assert_eq!(
            search_placeholder("DuckDuckGo"),
            "Search with DuckDuckGo or enter an address"
        );
        assert_eq!(search_placeholder(""), "Search or enter an address");
    }

    #[test]
    fn tiles_are_pinned_first_then_most_visited_one_per_site() {
        let mut model = NewTabModel::new();
        model.set_pinned([tile("https://news.example/", "News", TileSource::Pinned)]);
        model.set_frequent([
            tile("https://news.example/a", "News story", TileSource::Frequent),
            tile("https://a.example/", "A", TileSource::Frequent),
            tile("https://a.example/other", "A again", TileSource::Frequent),
            tile("about:newtab", "Not a URL", TileSource::Frequent),
        ]);
        let tiles = model.tiles();
        let urls: Vec<&str> = tiles.iter().map(|tile| tile.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://news.example/",
                "https://a.example/",
                "about:newtab"
            ]
        );
        assert_eq!(tiles[0].source, TileSource::Pinned);
        assert_eq!(
            tile("https://a.example/x", "X", TileSource::Frequent)
                .host()
                .as_deref(),
            Some("a.example")
        );
        assert_eq!(
            tile("https://A.Example./x", "X", TileSource::Frequent)
                .host()
                .as_deref(),
            Some("a.example")
        );
        assert_eq!(tile("about:newtab", "N", TileSource::Frequent).host(), None);
        assert_eq!(
            tile("https://a.example/x", "Ace", TileSource::Frequent).initial(),
            "A"
        );
        assert_eq!(
            tile("about:newtab", "", TileSource::Frequent).initial(),
            "A"
        );
        assert_eq!(tile("", "", TileSource::Frequent).initial(), "•");
    }

    #[test]
    fn the_tile_row_is_capped_and_pinned_tiles_are_never_cut() {
        let mut model = NewTabModel::new();
        let pinned: Vec<NewTabTile> = (0..MAX_TILES + 2)
            .map(|i| tile(&format!("https://p{i}.example/"), "P", TileSource::Pinned))
            .collect();
        model.set_pinned(pinned);
        model.set_frequent(
            (0..MAX_TILES)
                .map(|i| tile(&format!("https://f{i}.example/"), "F", TileSource::Frequent)),
        );
        assert_eq!(model.tiles().len(), MAX_TILES);
        assert!(
            model
                .tiles()
                .iter()
                .all(|tile| tile.source == TileSource::Pinned)
        );
    }

    #[test]
    fn a_tile_can_be_pinned_unpinned_dismissed_and_moved() {
        let mut model = NewTabModel::new();
        model.set_frequent([
            tile("https://a.example/", "A", TileSource::Frequent),
            tile("https://b.example/", "B", TileSource::Frequent),
        ]);
        assert!(model.pin("https://a.example/"));
        assert!(model.pin("https://b.example/"));
        assert!(!model.pin("https://unknown.example/"));
        assert_eq!(model.tiles()[0].url, "https://a.example/");
        assert_eq!(model.tiles()[0].source, TileSource::Pinned);

        assert!(model.move_pinned(0, 1));
        assert_eq!(model.tiles()[0].url, "https://b.example/");
        assert!(!model.move_pinned(0, 2));

        assert!(model.unpin("https://b.example/"));
        assert!(!model.unpin("https://b.example/"));

        assert!(model.dismiss("https://a.example/"));
        // A refresh does not bring it back.
        model.set_frequent([tile("https://a.example/", "A", TileSource::Frequent)]);
        assert!(
            model
                .tiles()
                .iter()
                .all(|tile| tile.url != "https://a.example/")
        );
        assert!(!model.dismiss("https://a.example/"));
    }

    #[test]
    fn titles_and_urls_are_trimmed_and_stripped_of_control_and_bidi_characters() {
        let tile = NewTabTile::new(
            "  https://a.example/\u{202E}\n ",
            "\u{202E}Evil\u{0007} Title\t",
            TileSource::Frequent,
        );
        assert_eq!(tile.url, "https://a.example/");
        assert_eq!(tile.title, "Evil Title");
        // The bidi override cannot hide the real host either.
        assert_eq!(tile.host().as_deref(), Some("a.example"));
        assert_eq!(tile.initial(), "E");
    }

    #[test]
    fn dismissing_a_site_hides_it_under_another_url() {
        let mut model = NewTabModel::new();
        model.set_frequent([
            tile("https://news.example/one", "One", TileSource::Frequent),
            tile("https://other.example/", "Other", TileSource::Frequent),
        ]);
        assert!(model.dismiss("https://news.example/one"));
        // The same site under a different URL stays away: dismissal is per site, like
        // de-duplication.
        model.set_frequent([
            tile("https://news.example/two", "Two", TileSource::Frequent),
            tile("https://other.example/", "Other", TileSource::Frequent),
        ]);
        assert!(
            model
                .tiles()
                .iter()
                .all(|tile| tile.host().as_deref() != Some("news.example"))
        );
        assert!(!model.dismiss("https://news.example/three"));
    }

    #[test]
    fn pin_and_unpin_act_on_the_shown_row_and_unpinning_keeps_the_tile() {
        let mut model = NewTabModel::new();
        model.set_frequent([
            tile("https://a.example/", "A", TileSource::Frequent),
            tile("https://a.example/hidden", "A hidden", TileSource::Frequent),
            tile("https://b.example/", "B", TileSource::Frequent),
        ]);
        // The second a.example is not shown (one tile per site), so it cannot be pinned.
        assert!(!model.pin("https://a.example/hidden"));
        assert!(model.pin("https://a.example/"));
        // Already pinned: pinning it again changes nothing.
        assert!(!model.pin("https://a.example/"));
        assert_eq!(model.tiles()[0].source, TileSource::Pinned);

        // Unpinning puts it back in the row instead of dropping it.
        assert!(model.unpin("https://a.example/"));
        assert!(
            model
                .tiles()
                .iter()
                .any(|tile| tile.url == "https://a.example/")
        );
        assert_eq!(model.tiles()[0].url, "https://a.example/");
        assert_eq!(model.tiles()[0].source, TileSource::Frequent);
        assert!(!model.unpin("https://a.example/"));
    }

    #[test]
    fn an_empty_pinned_source_leaves_the_most_visited_row() {
        let mut model = NewTabModel::new();
        assert!(model.tiles().is_empty());
        model.set_pinned([]);
        model.set_frequent([tile("https://a.example/", "A", TileSource::Frequent)]);
        let tiles = model.tiles();
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].source, TileSource::Frequent);
        // Nothing can be moved or unpinned in an empty pinned row.
        assert!(!model.move_pinned(0, 0));
        assert!(!model.unpin("https://a.example/"));
    }

    #[test]
    fn a_whitespace_only_title_is_no_title() {
        let tile = NewTabTile::new("https://a.example/x", "   ", TileSource::Frequent);
        assert_eq!(tile.title, "");
        // The initial falls back to the host when the title has nothing to take.
        assert_eq!(tile.initial(), "A");
    }

    #[test]
    fn zero_width_format_characters_are_stripped_and_joiners_are_kept() {
        let tile = NewTabTile::new(
            "https://a.example/\u{200B}",
            "A\u{200B}B\u{FEFF}C\u{00AD}D\u{200D}E\u{200C}F",
            TileSource::Frequent,
        );
        assert_eq!(tile.url, "https://a.example/");
        // Zero-width space, BOM and soft hyphen draw nothing; ZWJ and ZWNJ shape text.
        assert_eq!(tile.title, "ABCD\u{200D}E\u{200C}F");
    }

    #[test]
    fn moving_a_pinned_tile_past_a_shadowed_duplicate_moves_the_shown_row() {
        let mut model = NewTabModel::new();
        model.set_pinned([
            tile("https://a.example/one", "A one", TileSource::Pinned),
            tile("https://a.example/two", "A two", TileSource::Pinned),
            tile("https://b.example/", "B", TileSource::Pinned),
        ]);
        assert_eq!(model.tiles().len(), 2);
        assert!(model.move_pinned(0, 1));
        let tiles = model.tiles();
        let urls: Vec<&str> = tiles.iter().map(|tile| tile.url.as_str()).collect();
        assert_eq!(urls, ["https://b.example/", "https://a.example/one"]);
    }

    #[test]
    fn unpinning_a_tile_with_a_shadowed_duplicate_unpins_the_shown_tile() {
        let mut model = NewTabModel::new();
        model.set_pinned([
            tile("https://a.example/one", "A one", TileSource::Pinned),
            tile("https://a.example/two", "A two", TileSource::Pinned),
            tile("https://b.example/", "B", TileSource::Pinned),
        ]);
        assert!(model.unpin("https://a.example/one"));
        let tiles = model.tiles();
        // The shown tile for the site is no longer pinned: no duplicate takes its place.
        assert!(
            tiles
                .iter()
                .all(|tile| tile.host().as_deref() != Some("a.example")
                    || tile.source != TileSource::Pinned)
        );
        assert!(
            tiles
                .iter()
                .any(|tile| tile.url == "https://a.example/one"
                    && tile.source == TileSource::Frequent)
        );
    }

    #[test]
    fn moving_pinned_tiles_respects_the_visible_row_and_max_tiles() {
        let mut model = NewTabModel::new();
        let pinned: Vec<NewTabTile> = (0..MAX_TILES + 2)
            .map(|i| tile(&format!("https://p{i}.example/"), "P", TileSource::Pinned))
            .collect();
        model.set_pinned(pinned);

        // Only the first MAX_TILES are shown; the ones past the cap cannot be moved.
        assert!(model.move_pinned(0, MAX_TILES - 1));
        assert_eq!(model.tiles()[MAX_TILES - 1].url, "https://p0.example/");
        assert!(!model.move_pinned(0, MAX_TILES));
        assert!(!model.move_pinned(MAX_TILES, 0));
    }
}
