// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Reader mode, engine-free: HTML in, a clean reader page out.
//!
//! The pieces, each in its own module so that they can be written and tested apart:
//!
//! - [`html`]: a small tolerant HTML parser, tree and serialiser;
//! - [`extract`]: [`extract()`] finds the article in a page and returns an [`Article`];
//! - [`sanitize`]: [`sanitize()`] keeps only the reader-safe elements and attributes;
//! - [`render`]: [`ReaderPage`] turns an article into a complete reader page with
//!   [`ReaderStyle`] (theme, font, size, line height, width) and a table of contents;
//! - [`text_fragment`]: parsing and matching for `#:~:text=` links (the page half is a
//!   script; the matching half is here).
//!
//! Nothing here touches the network, the disk or a clock.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod extract;
pub mod html;
pub mod render;
pub mod sanitize;
pub mod shelf;
pub mod text_fragment;

pub use extract::{Article, Heading, extract};
pub use html::{Document, Element, Node, parse};
pub use render::{ReaderFont, ReaderPage, ReaderStyle, ReaderTheme};
pub use sanitize::{SanitizeOptions, sanitize};
pub use shelf::{
    READER_SCHEME, ReaderPageId, ReaderShelf, open_reader_page, parse_reader_url, reader_shelf,
};
pub use text_fragment::{TextFragment, match_fragment, parse_fragment_directives};
