// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The subset of the web app manifest Mercury uses, parsed defensively.
//!
//! Manifest data is untrusted page content: the input is size-limited, the URLs must be
//! http(s), and every missing or invalid member falls back to a defined value instead of
//! failing the whole manifest.

use serde_json::Value;
use url::Url;

/// The largest manifest read. A real one is a few KiB.
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
/// The most icons kept from one manifest.
pub const MAX_ICONS: usize = 32;
/// The most sizes kept from one icon entry.
pub const MAX_ICON_SIZES: usize = 16;
/// The most characters kept from the display name.
pub const MAX_APP_NAME_CHARS: usize = 256;
/// The most characters kept from a colour or mime type.
pub const MAX_SHORT_TEXT_CHARS: usize = 128;

/// A parsed web app manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebAppManifest {
    /// Where the manifest was fetched from (relative members resolve against it).
    pub manifest_url: Url,
    /// The page that linked the manifest (the installability origin is the document's,
    /// which need not be the manifest's: a manifest may be served from a CDN).
    pub document_url: Url,
    /// The app's entry point, resolved and http(s).
    pub start_url: Url,
    /// The URL space the app owns; the start URL's directory when the manifest says nothing.
    pub scope: Url,
    /// The manifest's own `id`, if it gave one (a string, trimmed, size-limited).
    pub id: Option<String>,
    /// The display name: `name`, else `short_name`, else the start URL's host.
    pub name: String,
    /// `short_name`, if it gave one.
    pub short_name: Option<String>,
    /// How the app asks to be shown.
    pub display: DisplayMode,
    /// The icons, in the manifest's order, invalid ones dropped.
    pub icons: Vec<ManifestIcon>,
    /// The theme colour, as given (see [`parse_hex_colour`]).
    pub theme_color: Option<String>,
    /// The background colour, as given.
    pub background_color: Option<String>,
}

/// How a web app asks to be displayed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayMode {
    /// An ordinary browser page (the default): not installable as an app.
    #[default]
    Browser,
    /// The app window with a minimal set of controls.
    MinimalUi,
    /// The app window without browser controls.
    Standalone,
    /// The app window filling the screen.
    Fullscreen,
}

/// One icon of a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestIcon {
    /// The icon's address (http or https).
    pub src: Url,
    /// The sizes it declares; empty when it declared none it could use.
    pub sizes: Vec<IconSize>,
    /// Its mime type, if declared.
    pub mime_type: Option<String>,
}

impl ManifestIcon {
    /// The largest declared size, or zero when none was declared.
    pub fn largest(&self) -> u32 {
        self.sizes
            .iter()
            .map(|size| size.width.max(size.height))
            .max()
            .unwrap_or(0)
    }
}

/// A declared icon size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconSize {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// Why a manifest cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// Larger than [`MAX_MANIFEST_BYTES`].
    #[error("the manifest is {bytes} bytes; at most {MAX_MANIFEST_BYTES} are read")]
    TooLarge {
        /// How large it was.
        bytes: usize,
    },
    /// Not JSON.
    #[error("the manifest is not JSON: {0}")]
    NotJson(#[from] serde_json::Error),
    /// JSON, but not an object.
    #[error("the manifest is not a JSON object")]
    NotAnObject,
    /// A start URL that is not a URL.
    #[error("the manifest's start URL is not a web address: {0}")]
    StartUrl(String),
    /// A start URL that is a URL but not http(s).
    #[error("the manifest's start URL {0} is not http or https")]
    StartUrlNotHttp(String),
}

impl WebAppManifest {
    /// Parses `bytes` fetched from `manifest_url`, for the page at `document_url` (the start
    /// URL's fallback).
    pub fn parse(
        bytes: &[u8],
        manifest_url: &Url,
        document_url: &Url,
    ) -> Result<Self, ManifestError> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(ManifestError::TooLarge { bytes: bytes.len() });
        }
        let value: Value = serde_json::from_slice(bytes)?;
        let object = value.as_object().ok_or(ManifestError::NotAnObject)?;

        let start_text = member_str(object, "start_url").unwrap_or(document_url.as_str());
        let start_url = manifest_url
            .join(start_text)
            .map_err(|_| ManifestError::StartUrl(start_text.to_owned()))?;
        if !is_http(&start_url) {
            return Err(ManifestError::StartUrlNotHttp(start_url.to_string()));
        }

        let scope = match member_str(object, "scope") {
            Some(text) => start_url
                .join(text)
                .unwrap_or_else(|_| directory(&start_url)),
            None => directory(&start_url),
        };
        let scope = if scope.origin() == start_url.origin() {
            scope
        } else {
            directory(&start_url)
        };

        let short_name = member_str(object, "short_name")
            .map(trim_to)
            .filter(|name| !name.is_empty());
        let name = member_str(object, "name")
            .map(trim_to)
            .filter(|name| !name.is_empty())
            .or_else(|| short_name.clone())
            .unwrap_or_else(|| trim_to(start_url.host_str().unwrap_or(start_url.as_str())));

        Ok(Self {
            manifest_url: manifest_url.clone(),
            document_url: document_url.clone(),
            start_url,
            scope,
            id: member_str(object, "id")
                .map(trim_to)
                .filter(|id| !id.is_empty()),
            name,
            short_name,
            display: display_mode(object),
            icons: icons(object, manifest_url),
            theme_color: member_str(object, "theme_color")
                .map(|text| truncate(text.trim(), MAX_SHORT_TEXT_CHARS)),
            background_color: member_str(object, "background_color")
                .map(|text| truncate(text.trim(), MAX_SHORT_TEXT_CHARS)),
        })
    }

    /// The largest icon declared as a PNG (by mime type or by file extension), if any.
    pub fn largest_png_icon(&self) -> Option<&ManifestIcon> {
        self.icons
            .iter()
            .filter(|icon| icon.mime_type.as_deref() == Some("image/png") || is_png(&icon.src))
            .filter(|icon| !icon.sizes.is_empty())
            .max_by_key(|icon| icon.largest())
    }
}

/// Whether `url` is http or https.
pub fn is_http(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// The directory part of `url` (up to and including the last `/`), without query or fragment.
pub fn directory(url: &Url) -> Url {
    let mut url = url.clone();
    let path = url.path().to_owned();
    let cut = path.rfind('/').map_or(1, |slash| slash + 1);
    url.set_path(&path[..cut]);
    url.set_query(None);
    url.set_fragment(None);
    url
}

/// `#rgb` or `#rrggbb` as RGB.
pub fn parse_hex_colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    // A colour is ASCII hex only. Checking that before slicing keeps a multi-byte string
    // (say `#aéabc`) from splitting a character and panicking.
    if !hex.is_ascii() {
        return None;
    }
    let digit = |text: &str| u8::from_str_radix(text, 16).ok();
    match hex.len() {
        3 => {
            let mut bytes = [0; 3];
            for (index, character) in hex.char_indices() {
                let value = digit(&format!("{character}{character}"))?;
                bytes[index] = value;
            }
            Some(bytes)
        }
        6 => Some([digit(&hex[0..2])?, digit(&hex[2..4])?, digit(&hex[4..6])?]),
        _ => None,
    }
}

fn member_str<'object>(
    object: &'object serde_json::Map<String, Value>,
    name: &str,
) -> Option<&'object str> {
    object.get(name).and_then(Value::as_str)
}

/// Trims and truncates to [`MAX_APP_NAME_CHARS`] characters.
fn trim_to(text: &str) -> String {
    truncate(text.trim(), MAX_APP_NAME_CHARS)
}

/// Truncates to `limit` characters on a character boundary.
fn truncate(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn display_mode(object: &serde_json::Map<String, Value>) -> DisplayMode {
    match member_str(object, "display") {
        Some("standalone") => DisplayMode::Standalone,
        Some("minimal-ui") => DisplayMode::MinimalUi,
        Some("fullscreen") => DisplayMode::Fullscreen,
        _ => DisplayMode::Browser,
    }
}

fn icons(object: &serde_json::Map<String, Value>, manifest_url: &Url) -> Vec<ManifestIcon> {
    let Some(entries) = object.get("icons").and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|entry| {
            let src = entry.get("src").and_then(Value::as_str)?;
            let src = manifest_url.join(src).ok()?;
            if !is_http(&src) {
                return None;
            }
            let sizes = entry
                .get("sizes")
                .and_then(Value::as_str)
                .map(parse_sizes)
                .unwrap_or_default();
            let mime_type = entry
                .get("type")
                .and_then(Value::as_str)
                .map(|mime| truncate(mime, MAX_SHORT_TEXT_CHARS));
            Some(ManifestIcon {
                src,
                sizes,
                mime_type,
            })
        })
        .take(MAX_ICONS)
        .collect()
}

fn parse_sizes(sizes: &str) -> Vec<IconSize> {
    sizes
        .split_whitespace()
        .filter_map(|size| {
            let (width, height) = size.split_once('x')?;
            Some(IconSize {
                width: width.parse().ok()?,
                height: height.parse().ok()?,
            })
        })
        .take(MAX_ICON_SIZES)
        .collect()
}

fn is_png(url: &Url) -> bool {
    url.path().to_ascii_lowercase().ends_with(".png")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("a test URL")
    }

    fn parse(json: &str) -> WebAppManifest {
        WebAppManifest::parse(
            json.as_bytes(),
            &url("https://docs.example.com/manifest.webmanifest"),
            &url("https://docs.example.com/page"),
        )
        .expect("a valid manifest")
    }

    #[test]
    fn a_minimal_manifest_gets_the_documented_fallbacks() {
        let manifest = parse(r#"{"name":"Docs","start_url":"/app"}"#);
        assert_eq!(manifest.start_url, url("https://docs.example.com/app"));
        assert_eq!(manifest.scope, url("https://docs.example.com/"));
        assert_eq!(manifest.name, "Docs");
        assert_eq!(manifest.display, DisplayMode::Browser);
        assert!(manifest.icons.is_empty());
    }

    #[test]
    fn the_name_falls_back_to_short_name_then_the_host() {
        assert_eq!(parse(r#"{"short_name":"D","start_url":"/app"}"#).name, "D");
        assert_eq!(parse(r#"{"start_url":"/app"}"#).name, "docs.example.com");
    }

    #[test]
    fn the_scope_defaults_to_the_start_urls_directory() {
        let manifest = parse(r#"{"start_url":"/deep/app/"}"#);
        assert_eq!(manifest.scope, url("https://docs.example.com/deep/app/"));
    }

    #[test]
    fn a_cross_origin_scope_falls_back_to_the_start_urls_directory() {
        let manifest = parse(r#"{"start_url":"/app/","scope":"https://elsewhere.test/"}"#);
        assert_eq!(manifest.scope, url("https://docs.example.com/app/"));
    }

    #[test]
    fn display_modes_are_parsed_and_unknown_ones_are_a_browser_page() {
        assert_eq!(
            parse(r#"{"start_url":"/","display":"standalone"}"#).display,
            DisplayMode::Standalone
        );
        assert_eq!(
            parse(r#"{"start_url":"/","display":"minimal-ui"}"#).display,
            DisplayMode::MinimalUi
        );
        assert_eq!(
            parse(r#"{"start_url":"/","display":"fullscreen"}"#).display,
            DisplayMode::Fullscreen
        );
        assert_eq!(
            parse(r#"{"start_url":"/","display":"browser"}"#).display,
            DisplayMode::Browser
        );
        assert_eq!(
            parse(r#"{"start_url":"/","display":"something-new"}"#).display,
            DisplayMode::Browser
        );
    }

    #[test]
    fn icons_resolve_against_the_manifest_and_invalid_ones_are_dropped() {
        let manifest = parse(
            r#"{"start_url":"/","icons":[
                {"src":"/icons/small.png","sizes":"32x32","type":"image/png"},
                {"src":"icons/large.png","sizes":"512x512 256x256","type":"image/png"},
                {"src":"file:///etc/passwd","sizes":"1024x1024"},
                {"src":"https://[not-a-host","sizes":"10x10"},
                {"sizes":"10x10"}
            ]}"#,
        );
        assert_eq!(manifest.icons.len(), 2);
        assert_eq!(
            manifest.icons[0].src,
            url("https://docs.example.com/icons/small.png")
        );
        assert_eq!(
            manifest.icons[1].src,
            url("https://docs.example.com/icons/large.png")
        );
        assert_eq!(manifest.icons[1].sizes.len(), 2);
    }

    #[test]
    fn the_largest_png_icon_wins() {
        let manifest = parse(
            r#"{"start_url":"/","icons":[
                {"src":"/a.svg","sizes":"1024x1024","type":"image/svg+xml"},
                {"src":"/b.png","sizes":"256x256","type":"image/png"},
                {"src":"/c.png","sizes":"512x512"}
            ]}"#,
        );
        assert_eq!(
            manifest.largest_png_icon().map(|icon| icon.src.clone()),
            Some(url("https://docs.example.com/c.png"))
        );
    }

    #[test]
    fn colours_are_read_and_hex_parsed() {
        let manifest = parse(r##"{"start_url":"/","theme_color":"#1a73e8"}"##);
        assert_eq!(manifest.theme_color.as_deref(), Some("#1a73e8"));
        assert_eq!(parse_hex_colour("#1a73e8"), Some([0x1a, 0x73, 0xe8]));
        assert_eq!(parse_hex_colour("#abc"), Some([0xaa, 0xbb, 0xcc]));
        assert_eq!(parse_hex_colour("rebeccapurple"), None);
        assert_eq!(parse_hex_colour("#12345"), None);
    }

    #[test]
    fn a_multibyte_colour_is_refused_instead_of_panicking() {
        // Every one of these used to be able to split a character at a byte slice (or would
        // have been read as hex); none of them is a colour.
        for text in [
            "#aéabc", "#ééé", "#é1234", "#12é45", "#1234é", "#aé", "#éa", "#🎨abc",
        ] {
            assert_eq!(parse_hex_colour(text), None, "{text:?} should be refused");
        }
    }

    #[test]
    fn a_start_url_that_is_not_a_url_is_refused() {
        let result = WebAppManifest::parse(
            br#"{"start_url":"https://[not-a-host"}"#,
            &url("https://docs.example.com/manifest.json"),
            &url("https://docs.example.com/"),
        );
        assert!(matches!(result, Err(ManifestError::StartUrl(_))));
    }

    #[test]
    fn a_start_url_that_is_not_http_is_refused() {
        let result = WebAppManifest::parse(
            br#"{"start_url":"file:///etc/passwd"}"#,
            &url("https://docs.example.com/manifest.json"),
            &url("https://docs.example.com/"),
        );
        assert!(matches!(result, Err(ManifestError::StartUrlNotHttp(_))));
    }

    #[test]
    fn oversize_and_non_json_inputs_are_refused() {
        let oversize = vec![b' '; MAX_MANIFEST_BYTES + 1];
        let result = WebAppManifest::parse(
            &oversize,
            &url("https://docs.example.com/manifest.json"),
            &url("https://docs.example.com/"),
        );
        assert!(matches!(result, Err(ManifestError::TooLarge { .. })));

        let result = WebAppManifest::parse(
            b"not json",
            &url("https://docs.example.com/manifest.json"),
            &url("https://docs.example.com/"),
        );
        assert!(matches!(result, Err(ManifestError::NotJson(_))));

        let result = WebAppManifest::parse(
            b"[]",
            &url("https://docs.example.com/manifest.json"),
            &url("https://docs.example.com/"),
        );
        assert!(matches!(result, Err(ManifestError::NotAnObject)));
    }
}
