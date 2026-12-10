// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Forget-on-close (site-data lane): every tab close records the address it showed, and on
//! the next engine pump the sites whose rule says "forget when the last tab closes" lose
//! their cookies and web storage, once no open tab shows them any more.

use talaria_core::{BrowserController, SiteDataRules};
use talaria_servo::{ServoRuntime, origin_covers_site};

/// The host of an address, lowercased, without a trailing dot.
fn host(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()?
        .host_str()
        .map(|host| host.trim_end_matches('.').to_ascii_lowercase())
}

/// Whether no tab in `open` (addresses) belongs to the same site as `closed_host`: the same
/// host, a subdomain of either, or its parent domain. The engine stores data per site, so a
/// tab of `shop.example.com` keeps `example.com`'s data in use.
pub(crate) fn is_last_tab_of_site(open: &[&str], closed_host: &str) -> bool {
    let closed_host = closed_host.trim_end_matches('.').to_ascii_lowercase();
    if closed_host.is_empty() {
        return false;
    }
    !open.iter().filter_map(|url| host(url)).any(|tab_host| {
        tab_host == closed_host
            || tab_host.ends_with(&format!(".{closed_host}"))
            || closed_host.ends_with(&format!(".{tab_host}"))
    })
}

/// Forgets the sites of `closed` addresses that a rule covers and that no tab in `open`
/// shows any more. `clear` clears one host in the engine; returns how many sites were
/// forgotten (each host once).
pub(crate) fn forget_closed_sites_with(
    closed: Vec<String>,
    open: Vec<String>,
    rules: &SiteDataRules,
    mut clear: impl FnMut(&str),
) -> usize {
    let open = open.iter().map(String::as_str).collect::<Vec<_>>();
    let mut done: Vec<String> = Vec::new();
    for url in closed {
        let Some(host) = host(&url) else {
            continue;
        };
        if done.contains(&host) {
            continue;
        }
        if !rules.forgets_on_close(&host) || !is_last_tab_of_site(&open, &host) {
            continue;
        }
        clear(&host);
        done.push(host);
    }
    done.len()
}

/// Drains the controller's closed-tab queue and forgets the covered sites in the engine.
/// Returns how many sites were cleared.
pub(crate) fn forget_closed_sites(
    runtime: &ServoRuntime,
    controller: &mut BrowserController,
) -> usize {
    let closed = controller.take_closed_tab_urls();
    if closed.is_empty() {
        return 0;
    }
    let rules = controller.site_data_rules().clone();
    let open = controller
        .tabs()
        .map(|tab| tab.state().url().to_owned())
        .filter(|url| !url.is_empty())
        .collect::<Vec<_>>();
    let entries = runtime.site_data_entries();
    forget_closed_sites_with(closed, open, &rules, |host| {
        let origin = format!("https://{host}");
        let sites = entries
            .iter()
            .filter(|entry| origin_covers_site(&origin, &entry.site))
            .map(|entry| entry.site.clone())
            .collect::<Vec<_>>();
        if !sites.is_empty() {
            runtime.clear_sites(&sites);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(forget: &[&str]) -> SiteDataRules {
        SiteDataRules {
            keep_on_exit: Vec::new(),
            forget_on_close: forget
                .iter()
                .map(|host| format!("https://{host}"))
                .collect(),
        }
    }

    #[test]
    fn a_site_is_last_when_no_tab_shows_it_or_a_related_host() {
        assert!(!is_last_tab_of_site(&["https://a.test/x"], "a.test"));
        assert!(is_last_tab_of_site(&["https://b.test"], "a.test"));
        assert!(is_last_tab_of_site(&[], "a.test"));
        // Subdomains and parents are the same site to the engine's per-site storage.
        assert!(!is_last_tab_of_site(&["https://shop.a.test"], "a.test"));
        assert!(!is_last_tab_of_site(&["https://a.test"], "shop.a.test"));
        assert!(is_last_tab_of_site(&["https://nota.test"], "a.test"));
        assert!(!is_last_tab_of_site(&["https://a.test"], ""));
    }

    #[test]
    fn only_covered_last_tabs_are_cleared_once() {
        let mut cleared = Vec::new();
        let count = forget_closed_sites_with(
            vec![
                "https://a.test/one".to_owned(),
                "https://a.test/two".to_owned(),
                "https://b.test/".to_owned(),
                "https://c.test/".to_owned(),
            ],
            vec!["https://tab.c.test/".to_owned()],
            &rules(&["a.test", "c.test"]),
            |host| cleared.push(host.to_owned()),
        );

        assert_eq!(count, 1);
        assert_eq!(cleared, vec!["a.test"]);
    }

    #[test]
    fn nothing_is_cleared_without_a_rule() {
        let mut cleared = 0;
        forget_closed_sites_with(
            vec!["https://a.test/".to_owned()],
            Vec::new(),
            &SiteDataRules::default(),
            |_| cleared += 1,
        );
        assert_eq!(cleared, 0);
    }
}
