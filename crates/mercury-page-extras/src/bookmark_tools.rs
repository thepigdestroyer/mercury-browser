// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Bookmark tools (MI07, MI08, MI09): bookmarking every tab, sorting a folder, bulk-editing
//! titles, tags, keyword/nickname expansion and the bookmarks bar's drop target.
//!
//! Everything is a pure function of data the merged bookmarks code already has
//! ([`BookmarkNode`], [`BookmarkImport`]): no store, no window, no clock. The date in a folder
//! title is formatted by the caller.

use mercury_store::{BookmarkId, BookmarkImport, BookmarkKind, BookmarkNode};

use crate::encoding::encode_component;

/// One open page to bookmark, as the tab strip knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPage {
    /// The tab's title; may be empty.
    pub title: String,
    /// The page's URL.
    pub url: String,
}

/// Whether a tab's URL can become a bookmark: non-empty once trimmed, and not a
/// `javascript:` or `data:` URL (the two the app never stores as a bookmark target). The
/// star's own page rule stays the authority at the call site.
pub fn is_bookmarkable(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() {
        return false;
    }
    let scheme = url
        .split_once(':')
        .map_or("", |(scheme, _)| scheme)
        .to_ascii_lowercase();
    scheme != "javascript" && scheme != "data"
}

/// Bookmarks every tab of the window into one new folder (MI07), in tab order, at the end of
/// Other Bookmarks. Skips a tab that cannot be bookmarked ([`is_bookmarkable`]); returns
/// `None` when nothing is left (nothing is created) or when a GUID could not be made.
///
/// GUIDs are asked for in pre-order: the folder first, then its children. `now_ms` is the
/// folder's and the entries' added date; an empty `folder_title` is named "Tabs". Titles are
/// kept as given (the store cuts them) and duplicates are kept: two tabs are two entries.
pub fn bookmark_all_tabs(
    pages: &[OpenPage],
    folder_title: &str,
    guid: &mut impl FnMut() -> Option<String>,
    now_ms: i64,
) -> Option<BookmarkImport> {
    let folder_guid = guid()?;
    let children = pages
        .iter()
        .filter(|page| is_bookmarkable(&page.url))
        .map(|page| {
            Some(BookmarkImport::Bookmark {
                title: page.title.trim().to_owned(),
                url: page.url.trim().to_owned(),
                guid: guid()?,
                added_at_ms: Some(now_ms),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    if children.is_empty() {
        return None;
    }
    let title = match folder_title.trim() {
        "" => "Tabs".to_owned(),
        title => title.to_owned(),
    };
    Some(BookmarkImport::Folder {
        title,
        guid: folder_guid,
        added_at_ms: Some(now_ms),
        children,
    })
}

/// How a folder is sorted (MI08).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// By title, case-insensitive.
    Title,
    /// By URL for bookmarks (by title for folders and separators), case-insensitive.
    Url,
    /// Oldest added first.
    AddedOldestFirst,
    /// Newest added first.
    AddedNewestFirst,
}

/// The children of a folder in the order `key` puts them, as ids (MI08).
///
/// Separators keep their index: the runs between them are sorted independently, so a
/// separator still divides what it divided. Comparison is case-insensitive and the sort is
/// stable, so an equal key keeps the previous order. A folder and a bookmark sort together.
pub fn sort_order(children: &[BookmarkNode], key: SortKey) -> Vec<BookmarkId> {
    let text = |node: &BookmarkNode| match (key, &node.kind) {
        (SortKey::Url, BookmarkKind::Bookmark { url }) => url.to_lowercase(),
        _ => node.title.to_lowercase(),
    };
    // One key per child, keeping the child's index so separators can stay put.
    let mut keys: Vec<(usize, String, i64)> = children
        .iter()
        .enumerate()
        .map(|(index, node)| (index, text(node), node.added_at_ms))
        .collect();
    let compare = |a: &(usize, String, i64), b: &(usize, String, i64)| {
        let by_text = a.1.cmp(&b.1);
        match key {
            SortKey::Title | SortKey::Url => by_text.then(a.2.cmp(&b.2)).then(a.0.cmp(&b.0)),
            SortKey::AddedOldestFirst => a.2.cmp(&b.2).then(by_text).then(a.0.cmp(&b.0)),
            SortKey::AddedNewestFirst => b.2.cmp(&a.2).then(by_text).then(a.0.cmp(&b.0)),
        }
    };
    let mut start = 0;
    for index in 0..=children.len() {
        let separator = children
            .get(index)
            .is_some_and(|node| matches!(node.kind, BookmarkKind::Separator));
        if separator || index == children.len() {
            keys[start..index].sort_by(compare);
            start = index + 1;
        }
    }
    keys.into_iter()
        .map(|(index, _, _)| children[index].id)
        .collect()
}

/// What a bulk edit (MI08) changes in every selected title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BulkEdit {
    /// Put before the title.
    pub prefix: Option<String>,
    /// Put after it.
    pub suffix: Option<String>,
    /// Replaced with [`replace`](Self::replace), literally and case-sensitively, everywhere.
    pub find: Option<String>,
    /// The replacement; without it `find` changes nothing.
    pub replace: Option<String>,
}

/// The new titles `edit` gives the entries (MI08), in the order given: find/replace first,
/// then the prefix and suffix. Separators are skipped, and so is an entry whose title would
/// not change. Titles are not cut here: the store cuts on write.
pub fn bulk_edited_titles(children: &[BookmarkNode], edit: &BulkEdit) -> Vec<(BookmarkId, String)> {
    children
        .iter()
        .filter(|node| !matches!(node.kind, BookmarkKind::Separator))
        .filter_map(|node| {
            let mut title = node.title.clone();
            if let (Some(find), Some(replace)) = (&edit.find, &edit.replace)
                && !find.is_empty()
            {
                title = title.replace(find.as_str(), replace);
            }
            if let Some(prefix) = &edit.prefix {
                title.insert_str(0, prefix);
            }
            if let Some(suffix) = &edit.suffix {
                title.push_str(suffix);
            }
            (title != node.title).then_some((node.id, title))
        })
        .collect()
}

/// The longest tag kept, in chars.
pub const MAX_TAG_CHARS: usize = 40;
/// The most tags one bookmark keeps.
pub const MAX_TAGS: usize = 20;

/// Tags from input (MI08): split on commas and whitespace, trimmed, empty ones dropped,
/// deduped case-insensitively (the first spelling wins), each cut to [`MAX_TAG_CHARS`] chars,
/// at most [`MAX_TAGS`].
pub fn parse_tags(input: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for raw in input.split(|c: char| c == ',' || c.is_whitespace()) {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let tag: String = raw.chars().take(MAX_TAG_CHARS).collect();
        if tags.iter().any(|existing| same_tag(existing, &tag)) {
            continue;
        }
        tags.push(tag);
        if tags.len() == MAX_TAGS {
            break;
        }
    }
    tags
}

/// `existing` followed by the tags of `input` it does not already have (MI08), keeping the
/// existing order and the [`MAX_TAGS`] cap.
pub fn merge_tags(existing: &[String], input: &str) -> Vec<String> {
    let mut tags: Vec<String> = existing.iter().take(MAX_TAGS).cloned().collect();
    for tag in parse_tags(input) {
        if tags.len() == MAX_TAGS {
            break;
        }
        if tags.iter().any(|existing| same_tag(existing, &tag)) {
            continue;
        }
        tags.push(tag);
    }
    tags
}

/// Two tag spellings that are the same tag (case-insensitive, full Unicode lowercase).
fn same_tag(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A bookmark that answers to a keyword or nickname in the address bar (MI08).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeywordBookmark<'a> {
    /// The keyword or nickname; one without whitespace.
    pub keyword: &'a str,
    /// The URL it opens; `%s` is the query's place.
    pub url: &'a str,
}

/// What the address bar opens for `input` because a bookmark's keyword starts it (MI08).
///
/// `keyword` alone opens the URL as it is; `keyword query` fills `%s` with the
/// percent-encoded query, or, with no `%s`, appends it as `q` (`?q=` or `&q=`). The longest
/// matching keyword wins, case-insensitively, and an exact-case match wins a tie; a keyword
/// with whitespace never matches. `None` when no bookmark's keyword starts the input.
pub fn expand_keyword(bookmarks: &[KeywordBookmark<'_>], input: &str) -> Option<String> {
    let input = input.trim();
    let (word, rest) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
    let query = rest.trim();
    let lowered = word.to_lowercase();
    let best = bookmarks
        .iter()
        .filter(|bookmark| {
            !bookmark.keyword.is_empty()
                && !bookmark.keyword.contains(char::is_whitespace)
                && bookmark.keyword.to_lowercase() == lowered
        })
        .max_by_key(|bookmark| (bookmark.keyword.chars().count(), bookmark.keyword == word))?;
    if query.is_empty() {
        return Some(best.url.to_owned());
    }
    let encoded = encode_component(query);
    if best.url.contains("%s") {
        return Some(best.url.replace("%s", &encoded));
    }
    let separator = if best.url.ends_with('?') || best.url.ends_with('&') {
        ""
    } else if best.url.contains('?') {
        "&"
    } else {
        "?"
    };
    Some(format!("{}{separator}q={encoded}", best.url))
}

/// Where a drag onto the bookmarks bar lands (MI09).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    /// Before the button at this index of what the bar shows (the count: after the last).
    Before(usize),
    /// Into the overflow "»" popup.
    Overflow,
}

/// The bar drop target for a pointer at `x` pixels (MI09), from [`bar_layout`]'s data: the
/// shown buttons' `positions` and their measured `widths`, and where the overflow button
/// starts when it is shown. A pointer is before a button while it is left of its middle.
///
/// [`bar_layout`]: the desktop's `bookmarks::layout::bar_layout`; the app passes its result.
pub fn drop_target(
    x: f32,
    positions: &[f32],
    widths: &[Option<f32>],
    overflow_at: Option<f32>,
) -> DropTarget {
    for (index, position) in positions.iter().enumerate() {
        let width = widths.get(index).copied().flatten().unwrap_or(0.0);
        if x < position + width / 2.0 {
            return DropTarget::Before(index);
        }
    }
    match overflow_at {
        Some(overflow_x) if x >= overflow_x => DropTarget::Overflow,
        _ => DropTarget::Before(positions.len()),
    }
}

#[cfg(test)]
mod tests {
    use mercury_store::BookmarkKind::Folder;

    use super::*;

    fn node(id: i64, title: &str, kind: BookmarkKind, added_at_ms: i64) -> BookmarkNode {
        BookmarkNode {
            id: BookmarkId(id),
            guid: format!("guid{id:08}"),
            parent: None,
            position: 0,
            title: title.to_owned(),
            kind,
            added_at_ms,
            modified_at_ms: 0,
        }
    }

    fn bookmark(id: i64, title: &str, url: &str, added_at_ms: i64) -> BookmarkNode {
        node(
            id,
            title,
            BookmarkKind::Bookmark {
                url: url.to_owned(),
            },
            added_at_ms,
        )
    }

    fn folder(id: i64, title: &str, added_at_ms: i64) -> BookmarkNode {
        node(id, title, Folder, added_at_ms)
    }

    fn separator(id: i64) -> BookmarkNode {
        node(id, "", BookmarkKind::Separator, 0)
    }

    fn page(title: &str, url: &str) -> OpenPage {
        OpenPage {
            title: title.to_owned(),
            url: url.to_owned(),
        }
    }

    #[test]
    fn bookmarkable_urls_are_real_page_urls() {
        assert!(is_bookmarkable("https://a.test/"));
        assert!(is_bookmarkable(" file:///tmp/a.html "));
        assert!(!is_bookmarkable("   "));
        assert!(!is_bookmarkable("javascript:alert(1)"));
        assert!(!is_bookmarkable("JavaScript:alert(1)"));
        assert!(!is_bookmarkable("data:text/html,hi"));
        assert!(is_bookmarkable("https://a.test/?next=javascript:x"));
    }

    #[test]
    fn all_tabs_become_one_folder_in_tab_order() {
        let pages = [
            page("A", "https://a.test/"),
            page("", "https://untitled.test/"),
            page("Script", "javascript:alert(1)"),
            page("Empty", "  "),
            page("B", "https://b.test/"),
            page("A again", "https://a.test/"),
        ];
        let mut next = 0;
        let mut guid = || {
            next += 1;
            Some(format!("g{next}"))
        };
        let tree = bookmark_all_tabs(&pages, "Tabs from today", &mut guid, 1234).unwrap();
        let BookmarkImport::Folder {
            title,
            guid,
            added_at_ms,
            children,
        } = tree
        else {
            panic!("a folder");
        };
        assert_eq!(
            (title.as_str(), guid.as_str(), added_at_ms),
            ("Tabs from today", "g1", Some(1234))
        );
        let entries = children
            .iter()
            .map(|child| match child {
                BookmarkImport::Bookmark {
                    title,
                    url,
                    guid,
                    added_at_ms,
                } => (title.as_str(), url.as_str(), guid.as_str(), *added_at_ms),
                _ => panic!("a bookmark"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            entries,
            vec![
                ("A", "https://a.test/", "g2", Some(1234)),
                ("", "https://untitled.test/", "g3", Some(1234)),
                ("B", "https://b.test/", "g4", Some(1234)),
                ("A again", "https://a.test/", "g5", Some(1234)),
            ]
        );
    }

    #[test]
    fn all_tabs_with_nothing_bookmarkable_creates_nothing() {
        let mut guid = || Some("g".to_owned());
        assert_eq!(
            bookmark_all_tabs(&[page("S", "javascript:x")], "Tabs", &mut guid, 1),
            None
        );
    }

    #[test]
    fn all_tabs_needs_a_guid_per_node() {
        let pages = [page("A", "https://a.test/"), page("B", "https://b.test/")];
        let mut left = 1;
        let mut guid = || {
            left -= 1;
            (left >= 0).then(|| format!("g{left}"))
        };
        assert_eq!(bookmark_all_tabs(&pages, "Tabs", &mut guid, 1), None);
    }

    #[test]
    fn an_empty_folder_title_is_named() {
        let mut guid = || Some("g".to_owned());
        let tree = bookmark_all_tabs(&[page("A", "https://a.test/")], "  ", &mut guid, 1).unwrap();
        assert!(matches!(tree, BookmarkImport::Folder { title, .. } if title == "Tabs"));
    }

    #[test]
    fn sorting_by_title_is_case_insensitive_and_stable() {
        let children = vec![
            bookmark(1, "beta", "https://b.test/", 10),
            folder(2, "Alpha", 20),
            bookmark(3, "Beta", "https://a.test/", 30),
            bookmark(4, "alpha", "https://c.test/", 40),
        ];
        let order = sort_order(&children, SortKey::Title);
        assert_eq!(
            order,
            vec![BookmarkId(2), BookmarkId(4), BookmarkId(1), BookmarkId(3)]
        );
    }

    #[test]
    fn sorting_by_url_uses_the_folder_title_for_a_folder() {
        let children = vec![
            bookmark(1, "x", "https://z.test/", 10),
            folder(2, "M", 20),
            bookmark(3, "y", "https://a.test/", 30),
        ];
        let order = sort_order(&children, SortKey::Url);
        assert_eq!(order, vec![BookmarkId(3), BookmarkId(1), BookmarkId(2)]);
    }

    #[test]
    fn sorting_by_date_goes_both_ways() {
        let children = vec![
            bookmark(1, "a", "https://a.test/", 30),
            bookmark(2, "b", "https://b.test/", 10),
            bookmark(3, "c", "https://c.test/", 20),
        ];
        assert_eq!(
            sort_order(&children, SortKey::AddedOldestFirst),
            vec![BookmarkId(2), BookmarkId(3), BookmarkId(1)]
        );
        assert_eq!(
            sort_order(&children, SortKey::AddedNewestFirst),
            vec![BookmarkId(1), BookmarkId(3), BookmarkId(2)]
        );
    }

    #[test]
    fn sorting_keeps_separators_in_place() {
        let children = vec![
            bookmark(1, "b", "https://b.test/", 1),
            separator(2),
            bookmark(3, "d", "https://d.test/", 2),
            bookmark(4, "a", "https://a.test/", 3),
        ];
        let order = sort_order(&children, SortKey::Title);
        assert_eq!(
            order,
            vec![BookmarkId(1), BookmarkId(2), BookmarkId(4), BookmarkId(3)]
        );
        let children = vec![separator(1)];
        assert_eq!(sort_order(&children, SortKey::Title), vec![BookmarkId(1)]);
    }

    #[test]
    fn a_bulk_edit_changes_only_what_it_must() {
        let children = vec![
            bookmark(1, "Rust", "https://rust.test/", 1),
            folder(2, "Docs", 2),
            bookmark(3, "same", "https://u.test/", 3),
            separator(4),
        ];
        let edit = BulkEdit {
            prefix: Some("! ".to_owned()),
            suffix: Some(" !".to_owned()),
            find: Some("u".to_owned()),
            replace: Some("U".to_owned()),
        };
        assert_eq!(
            bulk_edited_titles(&children, &edit),
            vec![
                (BookmarkId(1), "! RUst !".to_owned()),
                (BookmarkId(2), "! Docs !".to_owned()),
                (BookmarkId(3), "! same !".to_owned()),
            ]
        );
        let plain = BulkEdit {
            find: Some("same".to_owned()),
            ..BulkEdit::default()
        };
        assert!(bulk_edited_titles(&children, &plain).is_empty());
    }

    #[test]
    fn tags_split_dedupe_and_are_capped() {
        assert_eq!(
            parse_tags(" work, Work  home ,,  "),
            vec!["work".to_owned(), "home".to_owned()]
        );
        assert_eq!(parse_tags(""), Vec::<String>::new());
        let long = "x".repeat(100);
        assert_eq!(parse_tags(&long)[0].chars().count(), MAX_TAG_CHARS);
        let many = (0..30)
            .map(|n| format!("t{n}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(parse_tags(&many).len(), MAX_TAGS);
    }

    #[test]
    fn merging_tags_keeps_the_existing_order_and_cap() {
        let existing = vec!["b".to_owned(), "a".to_owned()];
        assert_eq!(
            merge_tags(&existing, "c A d"),
            vec![
                "b".to_owned(),
                "a".to_owned(),
                "c".to_owned(),
                "d".to_owned()
            ]
        );
        let full = (0..MAX_TAGS)
            .map(|n| format!("t{n}"))
            .collect::<Vec<String>>();
        assert_eq!(merge_tags(&full, "new"), full);
    }

    #[test]
    fn a_keyword_opens_its_url_and_fills_the_query() {
        let bookmarks = vec![
            KeywordBookmark {
                keyword: "rust",
                url: "https://doc.rust-lang.org/std/?search=%s",
            },
            KeywordBookmark {
                keyword: "mdn",
                url: "https://developer.mozilla.org/",
            },
        ];
        assert_eq!(
            expand_keyword(&bookmarks, "rust Vec"),
            Some("https://doc.rust-lang.org/std/?search=Vec".to_owned())
        );
        assert_eq!(
            expand_keyword(&bookmarks, "RUST a b"),
            Some("https://doc.rust-lang.org/std/?search=a%20b".to_owned())
        );
        assert_eq!(
            expand_keyword(&bookmarks, "rust"),
            Some("https://doc.rust-lang.org/std/?search=%s".to_owned())
        );
        assert_eq!(
            expand_keyword(&bookmarks, "mdn css grid"),
            Some("https://developer.mozilla.org/?q=css%20grid".to_owned())
        );
        assert_eq!(
            expand_keyword(&bookmarks, "mdn"),
            Some("https://developer.mozilla.org/".to_owned())
        );
        assert_eq!(expand_keyword(&bookmarks, "python docs"), None);
        assert_eq!(expand_keyword(&bookmarks, "rus docs"), None);
    }

    #[test]
    fn a_keyword_with_a_question_mark_appends_with_an_ampersand() {
        let bookmarks = [KeywordBookmark {
            keyword: "k",
            url: "https://a.test/?x=1",
        }];
        assert_eq!(
            expand_keyword(&bookmarks, "k q"),
            Some("https://a.test/?x=1&q=q".to_owned())
        );
        let bookmarks = [KeywordBookmark {
            keyword: "k",
            url: "https://a.test/?",
        }];
        assert_eq!(
            expand_keyword(&bookmarks, "k q"),
            Some("https://a.test/?q=q".to_owned())
        );
    }

    #[test]
    fn the_longest_keyword_wins_and_a_spaced_one_never_matches() {
        let bookmarks = vec![
            KeywordBookmark {
                keyword: "r",
                url: "https://short.test/",
            },
            KeywordBookmark {
                keyword: "rust",
                url: "https://long.test/",
            },
            KeywordBookmark {
                keyword: "two words",
                url: "https://spaced.test/",
            },
        ];
        assert_eq!(
            expand_keyword(&bookmarks, "rust x"),
            Some("https://long.test/?q=x".to_owned())
        );
        assert_eq!(
            expand_keyword(&bookmarks, "two words"),
            None,
            "a spaced keyword is not a keyword"
        );
    }

    #[test]
    fn a_drop_lands_before_the_button_under_the_pointer() {
        // Three shown buttons at 0, 104 and 208, each 100 wide; overflow at 312.
        let positions = [0.0, 104.0, 208.0];
        let widths = [Some(100.0), Some(100.0), Some(100.0), Some(100.0)];
        assert_eq!(
            drop_target(-5.0, &positions, &widths, Some(312.0)),
            DropTarget::Before(0)
        );
        assert_eq!(
            drop_target(49.0, &positions, &widths, Some(312.0)),
            DropTarget::Before(0)
        );
        assert_eq!(
            drop_target(51.0, &positions, &widths, Some(312.0)),
            DropTarget::Before(1)
        );
        assert_eq!(
            drop_target(250.0, &positions, &widths, Some(312.0)),
            DropTarget::Before(2)
        );
        assert_eq!(
            drop_target(300.0, &positions, &widths, Some(312.0)),
            DropTarget::Before(3)
        );
        assert_eq!(
            drop_target(320.0, &positions, &widths, Some(312.0)),
            DropTarget::Overflow
        );
        assert_eq!(
            drop_target(320.0, &positions, &widths, None),
            DropTarget::Before(3)
        );
        assert_eq!(drop_target(5.0, &[], &[], None), DropTarget::Before(0));
    }
}
