// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The reader page: an [`Article`] as a complete, script-free HTML document.
//!
//! The page is served by the `mercury-reader:` protocol handler, so it has an
//! origin of its own. It carries no script and no page-supplied style: the CSS is
//! the constant below, the article content goes through the sanitiser again (in
//! case the caller built the [`Article`] by hand), and every value that came from
//! the page is escaped.

use crate::extract::Article;
use crate::html::{escape_attribute, escape_text};
use crate::sanitize::{SanitizeOptions, sanitize};

/// The reader's colour scheme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReaderTheme {
    /// The page's own choice, through `prefers-color-scheme`.
    #[default]
    Auto,
    /// Dark text on white.
    Light,
    /// Dark text on warm paper.
    Sepia,
    /// Light text on near-black.
    Dark,
}

impl ReaderTheme {
    /// The `data-theme` value.
    pub fn name(self) -> &'static str {
        match self {
            ReaderTheme::Auto => "auto",
            ReaderTheme::Light => "light",
            ReaderTheme::Sepia => "sepia",
            ReaderTheme::Dark => "dark",
        }
    }
}

/// The reader's typeface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReaderFont {
    /// A serif stack.
    #[default]
    Serif,
    /// A sans-serif stack.
    Sans,
}

impl ReaderFont {
    /// The CSS font stack.
    pub fn stack(self) -> &'static str {
        match self {
            ReaderFont::Serif => "Georgia, 'Iowan Old Style', 'Times New Roman', serif",
            ReaderFont::Sans => {
                "-apple-system, BlinkMacSystemFont, 'Helvetica Neue', Arial, sans-serif"
            }
        }
    }
}

/// How the reader page looks. Every value is clamped when it is rendered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReaderStyle {
    /// The colour scheme.
    pub theme: ReaderTheme,
    /// The typeface.
    pub font: ReaderFont,
    /// Text size in pixels, clamped to 12..=32.
    pub font_size_px: u8,
    /// Line height in tenths (16 is 1.6), clamped to 12..=22.
    pub line_height_tenths: u8,
    /// The column width in pixels, clamped to 400..=1200.
    pub max_width_px: u16,
}

impl ReaderStyle {
    /// The default: automatic theme, serif, 18 px, 1.6, 680 px.
    pub fn new() -> Self {
        Self {
            theme: ReaderTheme::Auto,
            font: ReaderFont::Serif,
            font_size_px: 18,
            line_height_tenths: 16,
            max_width_px: 680,
        }
    }

    /// The text size, clamped.
    pub fn font_size(&self) -> u8 {
        self.font_size_px.clamp(12, 32)
    }

    /// The line height, clamped, as a CSS number.
    pub fn line_height(&self) -> String {
        format!(
            "{}.{}",
            self.line_height_tenths.clamp(12, 22) / 10,
            self.line_height_tenths.clamp(12, 22) % 10
        )
    }

    /// The column width, clamped.
    pub fn max_width(&self) -> u16 {
        self.max_width_px.clamp(400, 1200)
    }
}

/// An article about to become a reader page.
#[derive(Clone, Debug)]
pub struct ReaderPage<'a> {
    article: &'a Article,
    style: ReaderStyle,
}

impl<'a> ReaderPage<'a> {
    /// A page for `article` in the default style.
    pub fn new(article: &'a Article) -> Self {
        Self {
            article,
            style: ReaderStyle::new(),
        }
    }

    /// Sets the style.
    pub fn style(mut self, style: ReaderStyle) -> Self {
        self.style = style;
        self
    }

    /// The reading time in minutes (at 230 words a minute, at least one).
    pub fn reading_minutes(&self) -> usize {
        self.article.word_count.div_ceil(230).max(1)
    }

    /// Whether the table of contents is shown: at least three level 2 or 3
    /// headings.
    pub fn shows_toc(&self) -> bool {
        self.article
            .toc
            .iter()
            .filter(|heading| matches!(heading.level, 2 | 3))
            .count()
            >= 3
    }

    /// Renders the complete page.
    pub fn render(&self) -> String {
        let article = self.article;
        let style = self.style;
        let base = (!article.url.is_empty()).then(|| article.url.clone());
        let content = sanitize(&article.content_html, &SanitizeOptions { base_url: base });

        let mut page = String::with_capacity(content.len() + 4096);
        page.push_str("<!doctype html>\n<html lang=\"");
        page.push_str(&escape_attribute(
            article.language.as_deref().unwrap_or("en"),
        ));
        page.push_str("\" data-theme=\"");
        page.push_str(style.theme.name());
        page.push_str("\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<title>");
        page.push_str(&escape_text(&article.title));
        page.push_str("</title>\n<style>\n");
        page.push_str(CSS);
        page.push_str("</style>\n</head>\n<body>\n<main class=\"reader\" style=\"--reader-width: ");
        page.push_str(&style.max_width().to_string());
        page.push_str("px; --reader-font-size: ");
        page.push_str(&style.font_size().to_string());
        page.push_str("px; --reader-line-height: ");
        page.push_str(&style.line_height());
        page.push_str("; --reader-font: ");
        page.push_str(style.font.stack());
        page.push_str("\">\n<header class=\"reader-header\">\n<h1>");
        page.push_str(&escape_text(&article.title));
        page.push_str("</h1>\n<p class=\"reader-meta\">");
        let mut meta = Vec::new();
        if let Some(site) = &article.site_name {
            meta.push(format!(
                "<span class=\"reader-site\">{}</span>",
                escape_text(site)
            ));
        }
        if let Some(byline) = &article.byline {
            meta.push(format!(
                "<span class=\"reader-byline\">{}</span>",
                escape_text(byline)
            ));
        }
        let minutes = self.reading_minutes();
        meta.push(format!(
            "<span class=\"reader-time\">{minutes} min read</span>"
        ));
        page.push_str(&meta.join(" · "));
        page.push_str("</p>\n</header>\n");

        if self.shows_toc() {
            page.push_str(
                "<nav class=\"reader-toc\" aria-label=\"Contents\">\n<h2>Contents</h2>\n<ol>\n",
            );
            for heading in &article.toc {
                if !matches!(heading.level, 2 | 3) {
                    continue;
                }
                page.push_str("<li class=\"reader-toc-level-");
                page.push_str(&heading.level.to_string());
                page.push_str("\"><a href=\"#");
                page.push_str(&escape_attribute(&heading.id));
                page.push_str("\">");
                page.push_str(&escape_text(&heading.text));
                page.push_str("</a></li>\n");
            }
            page.push_str("</ol>\n</nav>\n");
        }

        page.push_str("<article class=\"reader-article\">\n");
        page.push_str(&content);
        page.push_str("\n</article>\n</main>\n</body>\n</html>\n");
        page
    }
}

const CSS: &str = r#"
:root {
  color-scheme: light;
  --bg: #ffffff; --fg: #1a1a1a; --muted: #5f5f5f; --link: #1a5fb4; --rule: #dddddd;
  --code-bg: #f4f4f4;
}
html[data-theme="sepia"] {
  --bg: #f4ecd8; --fg: #3b2f1e; --muted: #7a6a4f; --link: #8a5a00; --rule: #d8cbb0;
  --code-bg: #eadfc6;
}
html[data-theme="dark"] {
  color-scheme: dark;
  --bg: #121212; --fg: #e8e8e8; --muted: #a0a0a0; --link: #8ab4f8; --rule: #333333;
  --code-bg: #1e1e1e;
}
@media (prefers-color-scheme: dark) {
  html[data-theme="auto"] {
    color-scheme: dark;
    --bg: #121212; --fg: #e8e8e8; --muted: #a0a0a0; --link: #8ab4f8; --rule: #333333;
    --code-bg: #1e1e1e;
  }
}
* { box-sizing: border-box; }
html { background: var(--bg); color: var(--fg); }
body { margin: 0; }
.reader {
  max-width: var(--reader-width); margin: 0 auto; padding: 48px 24px 96px;
  font-family: var(--reader-font); font-size: var(--reader-font-size);
  line-height: var(--reader-line-height);
}
.reader-header h1 { font-size: 1.8em; line-height: 1.2; margin: 0 0 8px; }
.reader-meta { color: var(--muted); font-size: 0.85em; margin: 0 0 32px; }
.reader-toc {
  border: 1px solid var(--rule); border-radius: 6px; padding: 8px 20px 12px;
  margin: 0 0 40px; font-size: 0.95em;
}
.reader-toc h2 { font-size: 1em; text-transform: uppercase; letter-spacing: 0.08em; color: var(--muted); }
.reader-toc ol { margin: 0; padding-left: 20px; }
.reader-toc-level-3 { margin-left: 16px; }
.reader-article h1, .reader-article h2, .reader-article h3,
.reader-article h4, .reader-article h5, .reader-article h6 { line-height: 1.25; margin: 1.6em 0 0.5em; }
.reader-article p { margin: 0 0 1em; }
.reader-article a { color: var(--link); }
.reader-article img { max-width: 100%; height: auto; }
.reader-article blockquote {
  margin: 1em 0; padding: 0 0 0 16px; border-left: 3px solid var(--rule); color: var(--muted);
}
.reader-article pre, .reader-article code { background: var(--code-bg); border-radius: 4px; }
.reader-article code { padding: 0.1em 0.3em; font-size: 0.9em; }
.reader-article pre { padding: 12px; overflow-x: auto; }
.reader-article pre code { padding: 0; }
.reader-article table { border-collapse: collapse; max-width: 100%; }
.reader-article td, .reader-article th { border: 1px solid var(--rule); padding: 6px 8px; }
.reader-article hr { border: 0; border-top: 1px solid var(--rule); margin: 2em 0; }
"#;
