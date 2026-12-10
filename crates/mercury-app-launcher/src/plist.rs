// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The `Info.plist` of a *generated* Dock app bundle.
//!
//! This is not the Mercury application's own `Info.plist` (that template belongs to the
//! application bundle). A generated bundle is a separate app with its own identifier, its own
//! icon and its own URL types, so LaunchServices treats it as an app of its own.

/// The keys of one generated bundle's `Info.plist`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleInfo {
    /// The bundle identifier, unique per profile or web app.
    pub identifier: String,
    /// `CFBundleName`, also the Dock name: `Mercury <Name>`.
    pub name: String,
    /// The executable in `Contents/MacOS`.
    pub executable: String,
    /// `CFBundleShortVersionString` and `CFBundleVersion`.
    pub version: String,
    /// `LSMinimumSystemVersion`.
    pub minimum_system_version: String,
    /// `CFBundleIconFile` (without `.icns`).
    pub icon_file: String,
    /// The URL schemes this app can open (http and https make it a browser choice).
    pub url_schemes: Vec<String>,
    /// The human-readable copyright, if any.
    pub copyright: Option<String>,
}

impl BundleInfo {
    /// The fixed keys of a generated bundle; the caller chooses the identifier and name.
    pub fn new(
        identifier: String,
        name: String,
        version: String,
        minimum_system_version: String,
    ) -> Self {
        Self {
            identifier,
            name,
            executable: "mercury-app-launcher".to_owned(),
            version,
            minimum_system_version,
            icon_file: "AppIcon".to_owned(),
            url_schemes: vec!["http".to_owned(), "https".to_owned()],
            copyright: None,
        }
    }

    /// The plist as XML, ready to write to `Contents/Info.plist`.
    pub fn to_plist(&self) -> String {
        let mut plist = String::new();
        plist.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        plist.push_str(
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
        );
        plist.push_str("<plist version=\"1.0\">\n<dict>\n");
        key(&mut plist, "CFBundleExecutable", &self.executable);
        key(&mut plist, "CFBundleIconFile", &self.icon_file);
        key(&mut plist, "CFBundleIdentifier", &self.identifier);
        key(&mut plist, "CFBundleInfoDictionaryVersion", "6.0");
        key(&mut plist, "CFBundleName", &self.name);
        key(&mut plist, "CFBundleDisplayName", &self.name);
        key(&mut plist, "CFBundlePackageType", "APPL");
        key(&mut plist, "CFBundleShortVersionString", &self.version);
        key(&mut plist, "CFBundleVersion", &self.version);
        plist.push_str("\t<key>CFBundleSupportedPlatforms</key>\n\t<array>\n\t\t<string>MacOSX</string>\n\t</array>\n");
        key(
            &mut plist,
            "LSMinimumSystemVersion",
            &self.minimum_system_version,
        );
        plist.push_str("\t<key>NSHighResolutionCapable</key>\n\t<true/>\n");
        key(&mut plist, "NSPrincipalClass", "NSApplication");
        if let Some(copyright) = &self.copyright {
            key(&mut plist, "NSHumanReadableCopyright", copyright);
        }
        if !self.url_schemes.is_empty() {
            plist.push_str("\t<key>CFBundleURLTypes</key>\n\t<array>\n\t\t<dict>\n");
            plist.push_str(
                "\t\t\t<key>CFBundleURLName</key>\n\t\t\t<string>Web site URL</string>\n",
            );
            plist.push_str("\t\t\t<key>CFBundleTypeRole</key>\n\t\t\t<string>Viewer</string>\n");
            plist.push_str("\t\t\t<key>CFBundleURLSchemes</key>\n\t\t\t<array>\n");
            for scheme in &self.url_schemes {
                plist.push_str(&format!(
                    "\t\t\t\t<string>{}</string>\n",
                    escape_xml(scheme)
                ));
            }
            plist.push_str("\t\t\t</array>\n\t\t</dict>\n\t</array>\n");
        }
        plist.push_str("</dict>\n</plist>\n");
        plist
    }
}

fn key(plist: &mut String, name: &str, value: &str) {
    plist.push_str(&format!(
        "\t<key>{}</key>\n\t<string>{}</string>\n",
        escape_xml(name),
        escape_xml(value)
    ));
}

/// Escapes text for an XML text node or attribute.
///
/// Characters XML 1.0 cannot represent at all (most C0 controls, U+FFFE, U+FFFF) are dropped:
/// escaping cannot make them legal, and a plist containing them is rejected whole by
/// `plutil`/LaunchServices. Manifest names are untrusted and may contain them.
pub fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            character if !is_xml_character(character) => {}
            character => escaped.push(character),
        }
    }
    escaped
}

/// Whether `character` may appear in an XML 1.0 document (the `Char` production).
fn is_xml_character(character: char) -> bool {
    matches!(
        character,
        '\u{9}' | '\u{A}' | '\u{D}'
            | '\u{20}'..='\u{D7FF}'
            | '\u{E000}'..='\u{FFFD}'
            | '\u{10000}'..='\u{10FFFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> BundleInfo {
        BundleInfo::new(
            "io.github.thepigdestroyer.mercury-browser.profile.default".to_owned(),
            "Mercury Work".to_owned(),
            "0.2.0".to_owned(),
            "13.0".to_owned(),
        )
    }

    #[test]
    fn the_plist_names_the_app_its_identifier_and_its_browser_urls() {
        let plist = info().to_plist();
        assert!(plist.starts_with("<?xml version=\"1.0\""));
        assert!(plist.contains("<key>CFBundleIdentifier</key>"));
        assert!(plist.contains(
            "<string>io.github.thepigdestroyer.mercury-browser.profile.default</string>"
        ));
        assert!(plist.contains("<key>CFBundleName</key>\n\t<string>Mercury Work</string>"));
        assert!(plist.contains("<string>http</string>"));
        assert!(plist.contains("<string>https</string>"));
        assert!(
            plist
                .contains("<key>CFBundleExecutable</key>\n\t<string>mercury-app-launcher</string>")
        );
        assert!(plist.ends_with("</plist>\n"));
    }

    #[test]
    fn names_are_xml_escaped() {
        let mut info = info();
        info.name = "Mercury <A & B> \"quoted\"".to_owned();
        let plist = info.to_plist();
        assert!(plist.contains("Mercury &lt;A &amp; B&gt; &quot;quoted&quot;"));
        assert!(!plist.contains("Mercury <A"));
        assert_eq!(escape_xml("a'b"), "a&apos;b");
    }

    #[test]
    fn control_characters_are_dropped_so_the_plist_stays_valid() {
        assert_eq!(escape_xml("a\u{1}b\u{0}c"), "abc");
        assert_eq!(
            escape_xml("keep\ttab\nand newline"),
            "keep\ttab\nand newline"
        );
        assert_eq!(escape_xml("a\u{FFFE}b\u{FFFF}c"), "abc");

        let mut info = info();
        info.name = "Mercury\u{1}Work".to_owned();
        let plist = info.to_plist();
        assert!(!plist.contains('\u{1}'));
        assert!(plist.contains("<string>MercuryWork</string>"));
    }

    #[test]
    fn a_bundle_without_urls_has_no_url_types() {
        let mut info = info();
        info.url_schemes.clear();
        assert!(!info.to_plist().contains("CFBundleURLTypes"));
    }
}
