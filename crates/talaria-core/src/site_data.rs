// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Per-site rules for cookies and site data (site-data lane): which sites are kept when the
//! browser clears them at exit, and which are forgotten when their last tab closes.
//!
//! The browser process owns the rules here, in plain data with no dependency on the settings
//! crate; the settings file stores the same two origin lists and hands them over when it
//! changes (`BrowserController::set_site_data_rules`).

/// Per-site rules for cookies and site data. Entries are http(s) origins
/// (`https://example.com`); an origin covers its host, its subdomains, and the parent domain
/// of its host (the engine stores data per site, not per origin).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiteDataRules {
    /// Kept when cookies and site data are cleared at exit (and at the next start).
    pub keep_on_exit: Vec<String>,
    /// Forgotten when their last tab closes.
    pub forget_on_close: Vec<String>,
}

impl SiteDataRules {
    /// Whether a site is kept when cookies and site data are cleared at exit.
    pub fn keeps_on_exit(&self, host: &str) -> bool {
        covers(&self.keep_on_exit, host)
    }

    /// Whether a site is forgotten when its last tab closes.
    pub fn forgets_on_close(&self, host: &str) -> bool {
        covers(&self.forget_on_close, host)
    }
}

/// Whether an entry of a rule list covers `host`: the entry's host is the same, a subdomain of
/// it, or a parent domain of it (an entry for `https://www.example.com` covers `example.com`'s
/// stored data, and one for `https://example.com` covers `shop.example.com`).
fn covers(entries: &[String], host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    entries.iter().any(|entry| {
        url::Url::parse(entry)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .is_some_and(|entry_host| {
                host == entry_host
                    || host.ends_with(&format!(".{entry_host}"))
                    // A rule for a subdomain covers the site the engine stores under its
                    // parent (`www.shop.example` for `shop.example`); a bare label such as
                    // `example` is no site and is never covered this way.
                    || (host.contains('.') && entry_host.ends_with(&format!(".{host}")))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(keep: &[&str], forget: &[&str]) -> SiteDataRules {
        SiteDataRules {
            keep_on_exit: keep.iter().map(|origin| (*origin).to_owned()).collect(),
            forget_on_close: forget.iter().map(|origin| (*origin).to_owned()).collect(),
        }
    }

    #[test]
    fn an_entry_covers_its_host_its_subdomains_and_its_parent_domain() {
        let rules = rules(&["https://example.com"], &["https://www.shop.example"]);

        for host in [
            "example.com",
            "a.example.com",
            "b.a.example.com",
            "Example.COM.",
        ] {
            assert!(rules.keeps_on_exit(host), "{host}");
        }
        for host in ["badexample.com", "example.org", "example.com.evil.org", ""] {
            assert!(!rules.keeps_on_exit(host), "{host:?}");
        }

        // The engine stores shop.example's data under the site `shop.example`, whichever
        // subdomain wrote it, so a rule for www.shop.example covers it.
        assert!(rules.forgets_on_close("shop.example"));
        assert!(rules.forgets_on_close("www.shop.example"));
        assert!(rules.forgets_on_close("a.www.shop.example"));
        assert!(!rules.forgets_on_close("example"));
        assert!(!rules.forgets_on_close("notshop.example"));
        assert!(!rules.forgets_on_close("example.com"));
    }

    #[test]
    fn nothing_is_covered_by_default() {
        let rules = SiteDataRules::default();
        assert!(!rules.keeps_on_exit("example.com"));
        assert!(!rules.forgets_on_close("example.com"));
    }
}
