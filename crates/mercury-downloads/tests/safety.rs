// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The safety rules: dangerous file types, insecure sources, and the service lists' answers.

use std::path::Path;

use mercury_downloads::safety::{
    Assessment, Danger, ListAnswer, NoLists, SafetyLists, assess, is_dangerous_file, is_insecure,
    is_unsafe_to_open,
};
use url::Url;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

/// A list that blocks one host, for tests.
struct FakeList {
    blocked_host: &'static str,
    reason: &'static str,
}

impl SafetyLists for FakeList {
    fn check(&self, url: &Url) -> ListAnswer {
        if url.host_str() == Some(self.blocked_host) {
            ListAnswer::Blocked(self.reason.to_owned())
        } else {
            ListAnswer::Unlisted
        }
    }
}

#[test]
fn plain_http_is_insecure_but_https_and_localhost_are_not() {
    assert!(is_insecure(&url("http://example.com/a.zip")));
    assert!(is_insecure(&url("http://files.example.net/a.zip?x=1")));
    assert!(!is_insecure(&url("https://example.com/a.zip")));
    // Loopback is potentially trustworthy: no warning, as for the HTTPS-only rules.
    assert!(!is_insecure(&url("http://localhost:8000/a.zip")));
    assert!(!is_insecure(&url("http://LOCALHOST:8000/a.zip")));
    assert!(!is_insecure(&url("http://127.0.0.1:8000/a.zip")));
    assert!(!is_insecure(&url("http://127.1.2.3/a.zip")));
    assert!(!is_insecure(&url("http://[::1]:8000/a.zip")));
    // Other schemes are not "insecure http".
    assert!(!is_insecure(&url("file:///Users/me/a.zip")));
}

#[test]
fn programs_installers_and_scripts_are_dangerous_downloads() {
    for name in [
        "Setup.app",
        "installer.pkg",
        "x.mpkg",
        "run.command",
        "tool.terminal",
        "a.scpt",
        "b.workflow",
        "game.exe",
        "a.msi",
        "b.bat",
        "c.cmd",
        "d.jar",
        "e.ps1",
        "f.vbs",
        "g.sh",
        "h.py",
        "i.dylib",
        "j.kext",
        "k.mobileconfig",
        "l.appimage",
        "m.desktop",
        "n.deb",
        "o.rpm",
        "p.webloc",
        "q.url",
        "r.inetloc",
        "Setup.App",
        "X.EXE",
    ] {
        assert!(is_dangerous_file(name, None), "{name}");
    }
    // Ordinary downloads are not.
    for name in [
        "report.pdf",
        "photo.png",
        "archive.zip",
        "disk.dmg",
        "notes.txt",
        "song.mp3",
        "page.html",
        "drawing.svg",
        "no-extension",
    ] {
        assert!(!is_dangerous_file(name, None), "{name}");
    }
}

#[test]
fn a_type_without_an_extension_is_judged_by_its_mime_type() {
    assert!(is_dangerous_file("setup", Some("application/x-msdownload")));
    assert!(is_dangerous_file("a", Some("application/x-dosexec")));
    assert!(is_dangerous_file("b", Some("application/x-executable")));
    assert!(is_dangerous_file("c", Some("application/x-sh")));
    assert!(is_dangerous_file("d", Some("application/java-archive")));
    assert!(!is_dangerous_file("e", Some("application/zip")));
    assert!(!is_dangerous_file("f", Some("image/png")));
    assert!(!is_dangerous_file("g", None));
    // A known-safe extension wins over a scary MIME type: the name is what will be saved.
    assert!(!is_dangerous_file(
        "photo.png",
        Some("application/x-msdownload")
    ));
}

#[test]
fn some_files_get_no_open_button() {
    for name in [
        "Setup.app",
        "install.sh",
        "page.html",
        "page.HTM",
        "drawing.svg",
        "link.webloc",
        "profile.mobileconfig",
        "game.exe",
    ] {
        assert!(is_unsafe_to_open(Path::new(name)), "{name}");
    }
    for name in ["report.pdf", "photo.png", "archive.zip", "notes.txt"] {
        assert!(!is_unsafe_to_open(Path::new(name)), "{name}");
    }
}

#[test]
fn an_assessment_combines_the_type_the_source_and_the_lists() {
    let safe = assess(
        &url("https://example.com/photo.png"),
        "photo.png",
        Some("image/png"),
        &NoLists,
    );
    assert_eq!(safe, Assessment::default());
    assert!(!safe.is_dangerous());

    let both = assess(
        &url("http://example.com/Setup.app.zip"),
        "Setup.app.zip",
        None,
        &NoLists,
    );
    assert!(both.insecure);
    assert_eq!(both.danger, None, "a zip is not dangerous by type");

    let executable = assess(
        &url("https://example.com/Setup.app"),
        "Setup.app",
        None,
        &NoLists,
    );
    assert!(!executable.insecure);
    assert_eq!(executable.danger, Some(Danger::Executable));
    assert!(executable.is_dangerous());

    let insecure_installer = assess(&url("http://example.com/x.pkg"), "x.pkg", None, &NoLists);
    assert!(insecure_installer.insecure);
    assert_eq!(insecure_installer.danger, Some(Danger::Executable));

    // A list's answer is the danger that is shown, and it wins over the type.
    let list = FakeList {
        blocked_host: "malware.example.net",
        reason: "a known dangerous site",
    };
    let listed = assess(
        &url("https://malware.example.net/Setup.app"),
        "Setup.app",
        None,
        &list,
    );
    assert_eq!(
        listed.danger,
        Some(Danger::Listed("a known dangerous site".into()))
    );
    assert!(!listed.insecure);
    // The same list leaves other URLs to the type rule.
    let unlisted = assess(
        &url("https://example.com/Setup.app"),
        "Setup.app",
        None,
        &list,
    );
    assert_eq!(unlisted.danger, Some(Danger::Executable));
    // A blocked ordinary file is still listed as dangerous.
    let blocked_zip = assess(
        &url("https://malware.example.net/a.zip"),
        "a.zip",
        Some("application/zip"),
        &list,
    );
    assert_eq!(
        blocked_zip.danger,
        Some(Danger::Listed("a known dangerous site".into()))
    );
}
