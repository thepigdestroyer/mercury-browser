// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Whether a page can be installed as a web app, and why not when it cannot.

use crate::manifest::WebAppManifest;

/// The answer for the Install menu entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installability {
    /// It can be installed.
    Installable,
    /// It cannot, for this reason.
    NotInstallable(InstallRefusal),
}

/// Why a page cannot be installed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InstallRefusal {
    /// The page has no manifest.
    #[error("this page has no web app manifest")]
    NoManifest,
    /// The manifest could not be parsed.
    #[error("its web app manifest cannot be used: {0}")]
    Unparsable(String),
    /// The manifest asks for an ordinary browser page.
    #[error("it asks to open as an ordinary browser page (display: browser)")]
    DisplayBrowser,
    /// The start URL is not on the page's origin.
    #[error("its start URL {0} is not on this page's site")]
    CrossOriginStart(String),
    /// The start URL is outside the app's scope.
    #[error("its start URL {0} is outside its scope {1}")]
    StartOutsideScope(String, String),
}

impl Installability {
    /// Whether it can be installed.
    pub fn is_installable(&self) -> bool {
        matches!(self, Self::Installable)
    }

    /// One sentence for the menu or the dialog.
    pub fn message(&self) -> String {
        match self {
            Self::Installable => "Install as an app".to_owned(),
            Self::NotInstallable(refusal) => refusal.to_string(),
        }
    }
}

/// Decides from the parsed manifest (or the parse error, as text).
pub fn installability(manifest: Result<&WebAppManifest, String>) -> Installability {
    let manifest = match manifest {
        Ok(manifest) => manifest,
        Err(error) => {
            return Installability::NotInstallable(InstallRefusal::Unparsable(error));
        }
    };
    if manifest.display == crate::manifest::DisplayMode::Browser {
        return Installability::NotInstallable(InstallRefusal::DisplayBrowser);
    }
    // W3C compares the start URL with the *document* the user is on, not with the manifest's
    // URL: a manifest may be served from a CDN.
    if manifest.start_url.origin() != manifest.document_url.origin() {
        return Installability::NotInstallable(InstallRefusal::CrossOriginStart(
            manifest.start_url.to_string(),
        ));
    }
    if !manifest
        .start_url
        .as_str()
        .starts_with(manifest.scope.as_str())
    {
        return Installability::NotInstallable(InstallRefusal::StartOutsideScope(
            manifest.start_url.to_string(),
            manifest.scope.to_string(),
        ));
    }
    Installability::Installable
}

#[cfg(test)]
mod tests {
    use url::Url;

    use super::*;

    fn manifest(json: &str, manifest_url: &str) -> WebAppManifest {
        WebAppManifest::parse(
            json.as_bytes(),
            &Url::parse(manifest_url).expect("a URL"),
            &Url::parse("https://docs.example.com/page").expect("a URL"),
        )
        .expect("a manifest")
    }

    #[test]
    fn a_standalone_manifest_on_its_own_site_is_installable() {
        let manifest = manifest(
            r#"{"start_url":"/app","display":"standalone"}"#,
            "https://docs.example.com/manifest.json",
        );
        assert_eq!(installability(Ok(&manifest)), Installability::Installable);
        assert!(installability(Ok(&manifest)).is_installable());
    }

    #[test]
    fn a_browser_display_is_not_installable() {
        let manifest = manifest(
            r#"{"start_url":"/app","display":"browser"}"#,
            "https://docs.example.com/manifest.json",
        );
        assert_eq!(
            installability(Ok(&manifest)),
            Installability::NotInstallable(InstallRefusal::DisplayBrowser)
        );
    }

    #[test]
    fn a_cross_origin_start_url_is_not_installable() {
        let manifest = manifest(
            r#"{"start_url":"https://elsewhere.test/app","display":"standalone"}"#,
            "https://docs.example.com/manifest.json",
        );
        assert!(matches!(
            installability(Ok(&manifest)),
            Installability::NotInstallable(InstallRefusal::CrossOriginStart(_))
        ));
    }

    #[test]
    fn a_manifest_hosted_elsewhere_is_fine_when_the_start_url_is_on_the_page_origin() {
        let manifest = WebAppManifest::parse(
            br#"{"start_url":"https://docs.example.com/app","display":"standalone"}"#,
            &Url::parse("https://cdn.example.net/manifest.json").expect("a URL"),
            &Url::parse("https://docs.example.com/page").expect("a URL"),
        )
        .expect("a manifest");
        assert_eq!(installability(Ok(&manifest)), Installability::Installable);
    }

    #[test]
    fn a_start_url_outside_the_scope_is_not_installable() {
        let outside = manifest(
            r#"{"start_url":"/app","scope":"/other/","display":"standalone"}"#,
            "https://docs.example.com/manifest.json",
        );
        assert!(matches!(
            installability(Ok(&outside)),
            Installability::NotInstallable(InstallRefusal::StartOutsideScope(_, _))
        ));

        let inside = manifest(
            r#"{"start_url":"/app/","scope":"/app/","display":"standalone"}"#,
            "https://docs.example.com/manifest.json",
        );
        assert_eq!(installability(Ok(&inside)), Installability::Installable);
    }

    #[test]
    fn an_unparsable_manifest_says_what_the_parser_said() {
        let message = "the manifest is not JSON".to_owned();
        assert_eq!(
            installability(Err(message.clone())),
            Installability::NotInstallable(InstallRefusal::Unparsable(message.clone()))
        );
        assert!(installability(Err(message)).message().contains("not JSON"));
    }
}
