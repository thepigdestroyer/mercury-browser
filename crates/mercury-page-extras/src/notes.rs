// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Notes (MD38): Markdown notes kept per page, quoting the page selection into one, and the
//! small block parser the notes panel renders.
//!
//! A note belongs to a page (its URL and title) or is free (an empty URL). Bodies are
//! Markdown text; [`blocks`] parses a deliberately small subset - every line stays text, no
//! HTML is ever produced. The store (`notes` table) and the panel come later; this is the
//! model they will hold.

/// Identifies one note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NoteId(pub u64);

/// One note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// The note.
    pub id: NoteId,
    /// The page it belongs to; empty for a free note.
    pub page_url: String,
    /// The page's title when it was last touched.
    pub page_title: String,
    /// The Markdown body.
    pub body: String,
    /// When it was created, in milliseconds since the Unix epoch.
    pub created_at_ms: i64,
    /// When it was last changed, in milliseconds since the Unix epoch.
    pub updated_at_ms: i64,
}

/// The longest note body kept, in chars.
pub const MAX_NOTE_CHARS: usize = 100_000;
/// The longest selection quoted at once, in chars.
pub const MAX_QUOTE_CHARS: usize = 10_000;

/// The notes, in memory. Ids grow from 1 and are never reused.
#[derive(Debug, Default)]
pub struct Notes {
    next_id: u64,
    notes: Vec<Note>,
}

impl Notes {
    /// No notes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a note for a page (empty URL: a free note) and returns its id. The body is cut
    /// to [`MAX_NOTE_CHARS`].
    pub fn add(&mut self, page_url: &str, page_title: &str, body: &str, now_ms: i64) -> NoteId {
        self.next_id += 1;
        let id = NoteId(self.next_id);
        self.notes.push(Note {
            id,
            page_url: page_url.to_owned(),
            page_title: page_title.to_owned(),
            body: cut(body, MAX_NOTE_CHARS),
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
        });
        id
    }

    /// One note.
    pub fn get(&self, id: NoteId) -> Option<&Note> {
        self.notes.iter().find(|note| note.id == id)
    }

    /// Replaces a note's body (cut to [`MAX_NOTE_CHARS`]) and stamps the change; false for an
    /// unknown id.
    pub fn set_body(&mut self, id: NoteId, body: &str, now_ms: i64) -> bool {
        let Some(note) = self.notes.iter_mut().find(|note| note.id == id) else {
            return false;
        };
        note.body = cut(body, MAX_NOTE_CHARS);
        note.updated_at_ms = now_ms;
        true
    }

    /// Removes a note; whether it existed.
    pub fn remove(&mut self, id: NoteId) -> bool {
        let before = self.notes.len();
        self.notes.retain(|note| note.id != id);
        self.notes.len() != before
    }

    /// Appends a selection to the page's most recently updated note as a Markdown quote,
    /// creating a note when the page has none. Every line is quoted (`> `, or `>` when
    /// empty); a selection that is only whitespace does nothing and returns `None`. The
    /// selection is cut to [`MAX_QUOTE_CHARS`] and the note to [`MAX_NOTE_CHARS`].
    pub fn quote_selection(
        &mut self,
        page_url: &str,
        page_title: &str,
        selection: &str,
        now_ms: i64,
    ) -> Option<NoteId> {
        let selection = selection.trim();
        if selection.is_empty() {
            return None;
        }
        let selection = cut(selection, MAX_QUOTE_CHARS);
        let quoted = selection
            .lines()
            .map(|line| {
                let line = line.trim_end();
                if line.is_empty() {
                    ">".to_owned()
                } else {
                    format!("> {line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let id = match self.for_page(page_url).first() {
            Some(note) => note.id,
            None => self.add(page_url, page_title, "", now_ms),
        };
        let note = self.notes.iter_mut().find(|note| note.id == id)?;
        let mut body = note.body.trim_end().to_owned();
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&quoted);
        note.body = cut(&body, MAX_NOTE_CHARS);
        note.updated_at_ms = now_ms;
        Some(id)
    }

    /// The page's notes, most recently updated first.
    pub fn for_page(&self, page_url: &str) -> Vec<&Note> {
        let mut notes = self
            .notes
            .iter()
            .filter(|note| note.page_url == page_url)
            .collect::<Vec<_>>();
        sort_newest_first(&mut notes);
        notes
    }

    /// Every note, most recently updated first.
    pub fn all(&self) -> Vec<&Note> {
        let mut notes = self.notes.iter().collect::<Vec<_>>();
        sort_newest_first(&mut notes);
        notes
    }

    /// The notes whose body, page title or URL holds every word of `query`
    /// (case-insensitive), most recently updated first; an empty query matches nothing.
    pub fn search(&self, query: &str) -> Vec<&Note> {
        let words = query
            .split_whitespace()
            .map(|word| word.to_lowercase())
            .collect::<Vec<_>>();
        if words.is_empty() {
            return Vec::new();
        }
        let mut notes = self
            .notes
            .iter()
            .filter(|note| {
                let haystack =
                    format!("{}\n{}\n{}", note.body, note.page_title, note.page_url).to_lowercase();
                words.iter().all(|word| haystack.contains(word))
            })
            .collect::<Vec<_>>();
        sort_newest_first(&mut notes);
        notes
    }
}

fn sort_newest_first(notes: &mut [&Note]) {
    notes.sort_by(|a, b| {
        b.updated_at_ms
            .cmp(&a.updated_at_ms)
            .then_with(|| b.id.cmp(&a.id))
    });
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// One block of a note, as the panel draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// A heading (`#` to `######`) and its text.
    Heading {
        /// 1 to 6.
        level: u8,
        /// The text after the hashes.
        text: String,
    },
    /// A run of lines joined into one paragraph.
    Paragraph(String),
    /// A block quote's lines, joined with `\n`.
    Quote(String),
    /// A fenced code block's lines, joined with `\n`.
    Code(String),
    /// A list item.
    ListItem {
        /// Nesting by indentation (0 to 4).
        depth: u8,
        /// Whether it is `1.` (ordered) or `-`/`*`/`+`.
        ordered: bool,
        /// The item's text.
        text: String,
    },
    /// A `---`, `***` or `___` rule.
    Rule,
}

/// The blocks of a Markdown note (MD38): ATX headings, fenced code, block quotes, unordered
/// and ordered list items, rules, and blank-line separated paragraphs. There is no inline
/// markup and no HTML: every line is kept as text, so a renderer shows `<b>` literally.
pub fn blocks(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut quote: Vec<&str> = Vec::new();
    let mut code: Option<Vec<&str>> = None;
    for line in markdown.lines() {
        let line = line.trim_end();
        if let Some(code_lines) = &mut code {
            if line.trim_start().starts_with("```") {
                blocks.push(Block::Code(code_lines.join("\n")));
                code = None;
            } else {
                code_lines.push(line);
            }
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let content = line.trim_start();
        if content.starts_with("```") {
            flush(&mut blocks, &mut paragraph, &mut quote);
            code = Some(Vec::new());
        } else if content.is_empty() {
            flush(&mut blocks, &mut paragraph, &mut quote);
        } else if let Some((level, text)) = heading(content) {
            flush(&mut blocks, &mut paragraph, &mut quote);
            blocks.push(Block::Heading { level, text });
        } else if matches!(content, "---" | "***" | "___") {
            flush(&mut blocks, &mut paragraph, &mut quote);
            blocks.push(Block::Rule);
        } else if let Some(text) = content.strip_prefix('>') {
            if !paragraph.is_empty() {
                flush(&mut blocks, &mut paragraph, &mut quote);
            }
            quote.push(text.trim_start());
        } else if let Some((ordered, text)) = list_item(content) {
            flush(&mut blocks, &mut paragraph, &mut quote);
            blocks.push(Block::ListItem {
                depth: u8::try_from(indent / 2).unwrap_or(4).min(4),
                ordered,
                text,
            });
        } else {
            if !quote.is_empty() {
                flush(&mut blocks, &mut paragraph, &mut quote);
            }
            paragraph.push(content);
        }
    }
    if let Some(code_lines) = code {
        blocks.push(Block::Code(code_lines.join("\n")));
    }
    flush(&mut blocks, &mut paragraph, &mut quote);
    blocks
}

fn flush(blocks: &mut Vec<Block>, paragraph: &mut Vec<&str>, quote: &mut Vec<&str>) {
    if !quote.is_empty() {
        blocks.push(Block::Quote(quote.join("\n")));
        quote.clear();
    }
    if !paragraph.is_empty() {
        blocks.push(Block::Paragraph(paragraph.join(" ")));
        paragraph.clear();
    }
}

fn heading(content: &str) -> Option<(u8, String)> {
    let hashes = content.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = content[hashes..].trim_start();
    Some((u8::try_from(hashes).ok()?, rest.to_owned()))
}

fn list_item(content: &str) -> Option<(bool, String)> {
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = content.strip_prefix(marker) {
            return Some((false, rest.to_owned()));
        }
    }
    let digits = content.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0
        && let Some(rest) = content[digits..].strip_prefix(". ")
    {
        return Some((true, rest.to_owned()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_added_edited_and_removed() {
        let mut notes = Notes::new();
        let first = notes.add("https://a.test/", "A", "one", 10);
        let second = notes.add("https://b.test/", "B", "two", 20);
        assert_ne!(first, second);
        assert!(notes.set_body(first, "one changed", 30));
        assert!(!notes.set_body(NoteId(99), "x", 40));
        assert_eq!(notes.get(first).unwrap().body, "one changed");
        assert_eq!(notes.get(first).unwrap().updated_at_ms, 30);
        assert!(notes.remove(second));
        assert!(!notes.remove(second));
        assert_eq!(notes.all().len(), 1);
    }

    #[test]
    fn a_notes_page_list_is_newest_change_first() {
        let mut notes = Notes::new();
        let old = notes.add("https://a.test/", "A", "x", 10);
        let other_page = notes.add("https://b.test/", "B", "y", 20);
        let new = notes.add("https://a.test/", "A", "z", 30);
        assert_eq!(
            notes
                .for_page("https://a.test/")
                .iter()
                .map(|note| note.id)
                .collect::<Vec<_>>(),
            vec![new, old]
        );
        assert_eq!(
            notes.all().iter().map(|note| note.id).collect::<Vec<_>>(),
            vec![new, other_page, old]
        );
    }

    #[test]
    fn a_selection_is_quoted_into_the_pages_latest_note() {
        let mut notes = Notes::new();
        let id = notes
            .quote_selection("https://a.test/", "A", "first line\nsecond  \n\nlast", 10)
            .unwrap();
        assert_eq!(
            notes.get(id).unwrap().body,
            "> first line\n> second\n>\n> last"
        );
        let id_again = notes
            .quote_selection("https://a.test/", "A", "more", 20)
            .unwrap();
        assert_eq!(id, id_again);
        assert_eq!(
            notes.get(id).unwrap().body,
            "> first line\n> second\n>\n> last\n\n> more"
        );
        assert_eq!(
            notes.quote_selection("https://a.test/", "A", "  \n ", 30),
            None
        );
        let other = notes
            .quote_selection("https://b.test/", "B", "x", 40)
            .unwrap();
        assert_ne!(other, id);
    }

    #[test]
    fn a_selection_and_a_note_are_capped() {
        let mut notes = Notes::new();
        let long = "x".repeat(MAX_QUOTE_CHARS + 100);
        let id = notes
            .quote_selection("https://a.test/", "A", &long, 1)
            .unwrap();
        let body = &notes.get(id).unwrap().body;
        assert_eq!(body.chars().filter(|c| *c == 'x').count(), MAX_QUOTE_CHARS);
        let long = "y".repeat(MAX_NOTE_CHARS + 100);
        assert!(notes.set_body(id, &long, 2));
        assert_eq!(notes.get(id).unwrap().body.chars().count(), MAX_NOTE_CHARS);
    }

    #[test]
    fn search_needs_every_word_in_the_body_the_title_or_the_url() {
        let mut notes = Notes::new();
        notes.add(
            "https://rust.test/",
            "Rust docs",
            "borrowing and lifetimes",
            1,
        );
        notes.add("https://other.test/", "Other", "nothing here", 2);
        assert_eq!(notes.search("borrow lifetime").len(), 1);
        assert_eq!(notes.search("RUST").len(), 1);
        assert_eq!(notes.search("rust nothing").len(), 0);
        assert_eq!(notes.search("   ").len(), 0);
    }

    #[test]
    fn blocks_parse_the_subset() {
        let markdown = "# Title\n\nfirst line\nsecond\n\n> quoted\n> more\n\n- one\n  * two\n1. three\n\n```\ncode <b>\n```\n\n---\n\nplain <b>html</b>";
        assert_eq!(
            blocks(markdown),
            vec![
                Block::Heading {
                    level: 1,
                    text: "Title".to_owned()
                },
                Block::Paragraph("first line second".to_owned()),
                Block::Quote("quoted\nmore".to_owned()),
                Block::ListItem {
                    depth: 0,
                    ordered: false,
                    text: "one".to_owned()
                },
                Block::ListItem {
                    depth: 1,
                    ordered: false,
                    text: "two".to_owned()
                },
                Block::ListItem {
                    depth: 0,
                    ordered: true,
                    text: "three".to_owned()
                },
                Block::Code("code <b>".to_owned()),
                Block::Rule,
                Block::Paragraph("plain <b>html</b>".to_owned()),
            ]
        );
    }

    #[test]
    fn an_unclosed_fence_runs_to_the_end_and_a_dash_line_is_a_rule() {
        assert_eq!(blocks("```\nx\ny"), vec![Block::Code("x\ny".to_owned())]);
        assert_eq!(
            blocks("---\n- item"),
            vec![
                Block::Rule,
                Block::ListItem {
                    depth: 0,
                    ordered: false,
                    text: "item".to_owned()
                }
            ]
        );
        assert_eq!(
            blocks("####### seven"),
            vec![Block::Paragraph("####### seven".to_owned())]
        );
        assert_eq!(
            blocks("#"),
            vec![Block::Heading {
                level: 1,
                text: String::new()
            }]
        );
    }
}
