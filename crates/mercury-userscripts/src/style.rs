// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The `/* ==UserStyle== ... ==/UserStyle== */` metadata block (Stylus UserCSS) and the
//! `@-moz-document` targets of a user style (Stylish).

use crate::metadata::MetadataError;

/// What a user style says. Every value is text: nothing is fetched or run here.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StyleMetadata {
    pub name: String,
    pub namespace: Option<String>,
    pub version: Option<String>,
    /// `domain("...")` targets (a domain and its subdomains).
    pub domains: Vec<String>,
    /// `url("...")` targets.
    pub urls: Vec<String>,
    /// `url-prefix("...")` targets.
    pub url_prefixes: Vec<String>,
    /// `regexp("...")` targets, parsed and kept so the shell can report them: the engine has no
    /// RE2, so they are never run.
    pub regexps: Vec<String>,
}

/// The lines of a metadata block, or all of `source` when the block is absent.
fn block_or_source<'a>(source: &'a str) -> Vec<&'a str> {
    source.lines().map(str::trim).collect()
}

/// Read the targets of every `@-moz-document` prelude in `source`.
fn moz_document_targets(source: &str) -> Vec<(String, String)> {
    let mut targets = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find("@-moz-document") {
        let after = &rest[at + "@-moz-document".len()..];
        let Some(brace) = after.find('{') else {
            break;
        };
        let prelude = &after[..brace];
        let mut target = prelude;
        while let Some(open) = target.find('(') {
            let name = target[..open].trim().trim_matches(',').trim();
            let Some(close) = target[open..].find(')') else {
                break;
            };
            let argument = target[open + 1..open + close]
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            targets.push((name.to_owned(), argument.to_owned()));
            target = &target[open + close + 1..];
        }
        rest = &after[brace + 1..];
    }
    targets
}

/// Parse the metadata block and the `@-moz-document` targets of `source`.
///
/// The `==UserStyle==` block is optional when the style has `@-moz-document` targets (the old
/// Stylish format); with neither, the error is [`MetadataError::NoBlock`].
pub fn parse_style_metadata(source: &str) -> Result<StyleMetadata, MetadataError> {
    let mut metadata = StyleMetadata::default();
    let targets = moz_document_targets(source);
    let has_block = source.contains("==UserStyle==");

    if has_block {
        for line in block_or_source(source) {
            let Some((key, value)) = crate::metadata::key_value(line) else {
                continue;
            };
            match key.as_str() {
                "name" => metadata.name = value,
                "namespace" => metadata.namespace = Some(value),
                "version" => metadata.version = Some(value),
                _ => {}
            }
        }
    } else if targets.is_empty() {
        return Err(MetadataError::NoBlock);
    }

    for (kind, argument) in targets {
        match kind.as_str() {
            "domain" => metadata.domains.push(argument),
            "url" => metadata.urls.push(argument),
            "url-prefix" => metadata.url_prefixes.push(argument),
            "regexp" => metadata.regexps.push(argument),
            _ => {}
        }
    }

    if metadata.name.is_empty() {
        metadata.name = "Unnamed style".to_owned();
    }
    Ok(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLE: &str = r#"
/* ==UserStyle==
@name           Example Style
@namespace      https://example.com
@version        2.0
==/UserStyle== */

@-moz-document domain("example.com"), url("https://example.org/page"), url-prefix("http://prefix.example.net/"), regexp("^https?://regex\.example/") {
    body { background: black; }
}
"#;

    #[test]
    fn the_block_and_every_target_kind_are_read() {
        let metadata = parse_style_metadata(STYLE).expect("the style parses");
        assert_eq!(metadata.name, "Example Style");
        assert_eq!(metadata.namespace.as_deref(), Some("https://example.com"));
        assert_eq!(metadata.version.as_deref(), Some("2.0"));
        assert_eq!(metadata.domains, vec!["example.com"]);
        assert_eq!(metadata.urls, vec!["https://example.org/page"]);
        assert_eq!(metadata.url_prefixes, vec!["http://prefix.example.net/"]);
        assert_eq!(metadata.regexps, vec!["^https?://regex\\.example/"]);
    }

    #[test]
    fn the_old_style_without_a_block_still_parses_its_targets() {
        let metadata =
            parse_style_metadata("@-moz-document domain(\"old.example\") { a { color: red; } }")
                .expect("the style parses");
        assert_eq!(metadata.name, "Unnamed style");
        assert_eq!(metadata.domains, vec!["old.example"]);
    }

    #[test]
    fn neither_a_block_nor_a_target_is_an_error() {
        assert_eq!(parse_style_metadata("body {}"), Err(MetadataError::NoBlock));
    }

    #[test]
    fn several_moz_document_blocks_accumulate() {
        let metadata = parse_style_metadata(
            "@-moz-document domain(\"a.example\") { a {} }\n@-moz-document url(\"https://b.example/\") { b {} }",
        )
        .unwrap();
        assert_eq!(metadata.domains, vec!["a.example"]);
        assert_eq!(metadata.urls, vec!["https://b.example/"]);
    }
}
