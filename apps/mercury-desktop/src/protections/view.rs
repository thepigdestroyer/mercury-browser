// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The pure side of the protections UI: the model's values as the Slint structs, the display
//! names, the legacy migration and which sites an exception allows third-party cookies on.
//! Nothing here touches Slint state or the engine, so it is all unit-tested.

use std::collections::BTreeSet;

use mercury_protection::{
    Category, Effective, ExceptionList, LnaPolicy, ProtectionLevel, ProtectionSettings, Setting,
    Site, SiteException, TabCounters, WeekView,
};
use mercury_settings::Settings;
use mercury_ui::{ProtectionRow, ShieldCategoryRow, ShieldHostRow, ShieldsView};
use slint::{ModelRc, SharedString, VecModel};
use url::Url;

/// The panel's name for a category.
pub fn category_name(category: Category) -> &'static str {
    match category {
        Category::AdsAndTrackers => "Ads and trackers",
        Category::SocialTrackers => "Social trackers",
        Category::CrossSiteCookies => "Cross-site cookies",
        Category::Fingerprinting => "Fingerprinting protection",
        Category::Cryptominers => "Cryptominers",
        Category::CookieBanners => "Cookie banners",
        Category::BounceTracking => "Bounce tracking",
        Category::UrlCleaning => "Tracking parameters",
        Category::LocalNetwork => "Local network",
    }
}

/// The name of a setting.
pub fn setting_name(setting: Setting) -> &'static str {
    match setting {
        Setting::Off => "Off",
        Setting::Standard => "Standard",
        Setting::Strict => "Strict",
    }
}

/// The level as the window's combo index (0 Standard, 1 Strict, 2 Custom).
pub fn level_index(level: ProtectionLevel) -> i32 {
    match level {
        ProtectionLevel::Standard => 0,
        ProtectionLevel::Strict => 1,
        ProtectionLevel::Custom => 2,
    }
}

/// The level at a combo index; unknown indices are Standard.
pub fn level_at(index: i32) -> ProtectionLevel {
    match index {
        1 => ProtectionLevel::Strict,
        2 => ProtectionLevel::Custom,
        _ => ProtectionLevel::Standard,
    }
}

/// The setting at a combo index (0 Off, 1 Standard, 2 Strict); unknown indices are Standard.
pub fn setting_at(index: i32) -> Setting {
    match index {
        0 => Setting::Off,
        2 => Setting::Strict,
        _ => Setting::Standard,
    }
}

/// The setting as a combo index.
pub fn setting_index(setting: Setting) -> i32 {
    match setting {
        Setting::Off => 0,
        Setting::Standard => 1,
        Setting::Strict => 2,
    }
}

/// The LNA policy as a combo index (0 Block, 1 Ask).
pub fn lna_index(policy: LnaPolicy) -> i32 {
    match policy {
        LnaPolicy::Block => 0,
        LnaPolicy::Ask => 1,
    }
}

/// The LNA policy at a combo index; unknown indices are Block.
pub fn lna_at(index: i32) -> LnaPolicy {
    match index {
        1 => LnaPolicy::Ask,
        _ => LnaPolicy::Block,
    }
}

/// The Custom table's nine rows.
pub fn protection_rows(settings: &ProtectionSettings) -> Vec<ProtectionRow> {
    Category::ALL
        .into_iter()
        .map(|category| ProtectionRow {
            id: category.id().into(),
            name: category_name(category).into(),
            setting_index: setting_index(settings.custom.get(category)),
        })
        .collect()
}

/// The category with this stable id.
pub fn category_with_id(id: &str) -> Option<Category> {
    Category::from_id(id)
}

/// The panel's category rows: one per category, in the model's order, with the counts of the
/// tab's page and whether the site's exception overrides the setting.
pub fn shield_category_rows(
    effective: &Effective,
    exception: Option<&SiteException>,
    counters: Option<&TabCounters>,
) -> Vec<ShieldCategoryRow> {
    Category::ALL
        .into_iter()
        .map(|category| {
            let setting = effective.setting(category);
            ShieldCategoryRow {
                id: category.id().into(),
                name: category_name(category).into(),
                state: setting_name(setting).into(),
                active: setting.is_on(),
                count: i32::try_from(
                    counters.map_or(0, |counters| counters.by_category[category.index()]),
                )
                .unwrap_or(i32::MAX),
                overridden: exception.is_some_and(|e| e.overrides.get(category).is_some()),
            }
        })
        .collect()
}

/// The blocked hosts as the panel lists them.
pub fn shield_host_rows(counters: Option<&TabCounters>) -> Vec<ShieldHostRow> {
    counters
        .map(|counters| {
            counters
                .hosts()
                .map(|host| ShieldHostRow {
                    host: host.host.into(),
                    category: category_name(host.category).into(),
                    count: i32::try_from(host.count).unwrap_or(i32::MAX),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Everything the shield and its panel show for one page. `site` is the page's site (the
/// engine's key when there is one); `available` is false for pages the protections do not
/// apply to (a new tab, a file, one of Mercury's own pages).
pub fn shields_view(
    available: bool,
    site: Option<&Site>,
    effective: &Effective,
    exception: Option<&SiteException>,
    counters: Option<&TabCounters>,
    week: &WeekView,
) -> ShieldsView {
    let total_blocked = counters.map_or(0, |counters| counters.total);
    ShieldsView {
        available,
        site: site
            .map(|site| SharedString::from(site.as_str()))
            .unwrap_or_else(|| SharedString::from("This page")),
        shields_down: effective.shields_down,
        level_index: level_index(effective.level),
        blocked: i32::try_from(total_blocked).unwrap_or(i32::MAX),
        week: i32::try_from(week.total).unwrap_or(i32::MAX),
        has_exception: exception.is_some(),
        categories: ModelRc::new(VecModel::from(shield_category_rows(
            effective, exception, counters,
        ))),
        hosts: ModelRc::new(VecModel::from(shield_host_rows(counters))),
    }
}

/// The first start after this lane: the old privacy switches become the protection block,
/// once. Returns whether it changed anything.
///
/// The marker (`ProtectionSettings::migrated_from_legacy`), not "the block looks default", is
/// what makes this one-shot: a user who turned Global Privacy Control back on after the
/// migration would otherwise match the default again and have the stale legacy value re-applied
/// on the next start. A block already changed from the default (a file written before the marker
/// existed) keeps its choice; only the marker is added.
pub fn migrate_legacy(settings: &mut Settings) -> bool {
    if settings.protection.migrated_from_legacy {
        return false;
    }
    if settings.protection == ProtectionSettings::default() {
        settings.protection = ProtectionSettings::from_legacy(
            settings.privacy.block_ads_and_trackers,
            settings.privacy.block_third_party_cookies,
            settings.privacy.global_privacy_control,
        );
    }
    settings.protection.migrated_from_legacy = true;
    true
}

/// The sites whose exception turns third-party cookies off (an allow): the effective
/// Cross-site cookies setting is not on (shields down, an override, or the level).
pub fn allowed_cookie_sites(
    settings: &ProtectionSettings,
    exceptions: &ExceptionList,
) -> BTreeSet<Site> {
    exceptions
        .iter()
        .filter(|exception| {
            !settings
                .resolve(exceptions, Some(&exception.site))
                .active(Category::CrossSiteCookies)
        })
        .map(|exception| exception.site.clone())
        .collect()
}

/// The URL that names a site for the network policy's per-site switch.
pub fn site_url(site: &Site) -> Option<Url> {
    Url::parse(&format!("https://{}/", site.as_str())).ok()
}

#[cfg(test)]
mod tests {
    use mercury_protection::{BlockEvent, Overrides, ResourceKind, TabKey, TabProtection};
    use slint::Model as _;

    use super::*;

    fn site(key: &str) -> Site {
        Site::from_key(key).expect("a site")
    }

    fn exception(key: &str, change: impl FnOnce(&mut SiteException)) -> SiteException {
        let mut exception = SiteException {
            site: site(key),
            shields_down: false,
            level: None,
            overrides: Overrides::default(),
            updated_at_ms: 0,
        };
        change(&mut exception);
        exception
    }

    #[test]
    fn every_category_has_a_name_in_the_model_s_order() {
        assert_eq!(Category::ALL.len(), 9);
        let names: BTreeSet<&str> = Category::ALL.into_iter().map(category_name).collect();
        assert_eq!(names.len(), Category::ALL.len(), "names are distinct");
        for category in Category::ALL {
            assert_eq!(category_with_id(category.id()), Some(category));
        }
        assert_eq!(category_with_id("telemetry"), None);
    }

    #[test]
    fn the_level_and_setting_indices_round_trip() {
        for level in [
            ProtectionLevel::Standard,
            ProtectionLevel::Strict,
            ProtectionLevel::Custom,
        ] {
            assert_eq!(level_at(level_index(level)), level);
        }
        for setting in [Setting::Off, Setting::Standard, Setting::Strict] {
            assert_eq!(setting_at(setting_index(setting)), setting);
        }
        for policy in [LnaPolicy::Block, LnaPolicy::Ask] {
            assert_eq!(lna_at(lna_index(policy)), policy);
        }
        // Unknown indices fall back rather than panic.
        assert_eq!(level_at(-1), ProtectionLevel::Standard);
        assert_eq!(setting_at(7), Setting::Standard);
        assert_eq!(lna_at(7), LnaPolicy::Block);
    }

    #[test]
    fn the_custom_rows_follow_the_custom_table() {
        let settings = ProtectionSettings {
            custom: mercury_protection::Categories::all(Setting::Standard)
                .with(Category::Cryptominers, Setting::Off),
            ..ProtectionSettings::default()
        };
        let rows = protection_rows(&settings);
        assert_eq!(rows.len(), Category::COUNT);
        assert_eq!(rows[0].id, "ads_and_trackers");
        assert_eq!(rows[0].name, "Ads and trackers");
        assert_eq!(rows[Category::Cryptominers.index()].setting_index, 0);
        assert_eq!(rows[Category::AdsAndTrackers.index()].setting_index, 1);
    }

    #[test]
    fn the_panel_shows_the_effective_table_counts_and_overrides() {
        let settings = ProtectionSettings::default();
        let mut list = ExceptionList::default();
        let e = exception("example.com", |e| {
            e.overrides
                .set(Category::AdsAndTrackers, Some(Setting::Off));
        });
        list.set(e.clone()).expect("room");
        let effective = settings.resolve(&list, Some(&site("example.com")));
        let mut tab_protection = TabProtection::default();
        for _ in 0..3 {
            tab_protection.record(&BlockEvent {
                tab: TabKey(1),
                category: Category::AdsAndTrackers,
                host: "ads.example".to_owned(),
                kind: ResourceKind::Script,
            });
        }
        let counters = tab_protection.counters(TabKey(1)).expect("counted").clone();

        let view = shields_view(
            true,
            Some(&site("example.com")),
            &effective,
            Some(&e),
            Some(&counters),
            &WeekView {
                total: 12,
                by_category: [0; Category::COUNT],
                per_day: [0; 7],
            },
        );

        assert!(view.available);
        assert_eq!(view.site, "example.com");
        assert!(!view.shields_down);
        assert_eq!(view.level_index, 0);
        assert_eq!(view.blocked, 3);
        assert_eq!(view.week, 12);
        assert!(view.has_exception);
        let categories = view.categories.iter().collect::<Vec<_>>();
        let ads = &categories[Category::AdsAndTrackers.index()];
        assert_eq!(ads.name, "Ads and trackers");
        assert_eq!(ads.state, "Off");
        assert!(!ads.active);
        assert_eq!(ads.count, 3);
        assert!(ads.overridden);
        let cookies = &categories[Category::CrossSiteCookies.index()];
        assert!(!cookies.overridden);
        let hosts = view.hosts.iter().collect::<Vec<_>>();
        assert_eq!(hosts.len(), 1, "one blocked host");
        assert_eq!(hosts[0].host, "ads.example");
        assert_eq!(hosts[0].count, 3);
    }

    #[test]
    fn a_page_without_a_site_is_named_this_page() {
        let effective = ProtectionSettings::default().resolve(&ExceptionList::default(), None);
        let view = shields_view(
            false,
            None,
            &effective,
            None,
            None,
            &WeekView {
                total: 0,
                by_category: [0; Category::COUNT],
                per_day: [0; 7],
            },
        );
        assert!(!view.available);
        assert_eq!(view.site, "This page");
        assert_eq!(view.blocked, 0);
        assert!(!view.has_exception);
    }

    #[test]
    fn the_host_rows_name_their_category() {
        let mut tab_protection = TabProtection::default();
        tab_protection.record(&BlockEvent {
            tab: TabKey(1),
            category: Category::LocalNetwork,
            host: "127.0.0.1".to_owned(),
            kind: ResourceKind::Script,
        });
        let counters = tab_protection.counters(TabKey(1)).expect("counted").clone();
        let rows = shield_host_rows(Some(&counters));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].host, "127.0.0.1");
        assert_eq!(rows[0].category, "Local network");
        assert_eq!(rows[0].count, 1);
    }

    #[test]
    fn the_legacy_switches_migrate_once() {
        let mut settings = Settings::default();
        assert!(migrate_legacy(&mut settings), "the marker is written");
        assert!(settings.protection.migrated_from_legacy);

        let mut settings = Settings::default();
        settings.privacy.block_ads_and_trackers = false;
        settings.privacy.global_privacy_control = false;
        assert!(migrate_legacy(&mut settings));
        assert_eq!(settings.protection.level, ProtectionLevel::Custom);
        assert_eq!(
            settings.protection.custom.get(Category::AdsAndTrackers),
            Setting::Off
        );
        assert!(!settings.protection.gpc);
        // A second start keeps what the user has since chosen.
        settings.protection.level = ProtectionLevel::Standard;
        assert!(!migrate_legacy(&mut settings));
        assert_eq!(settings.protection.level, ProtectionLevel::Standard);
    }

    #[test]
    fn the_legacy_migration_never_reverts_a_later_choice() {
        // The old GPC was off, so the migration turns it off...
        let mut settings = Settings::default();
        settings.privacy.global_privacy_control = false;
        assert!(migrate_legacy(&mut settings));
        assert!(!settings.protection.gpc);
        // ...the user then turns it back on, with everything else at its default,
        settings.protection.gpc = true;
        assert_eq!(
            settings.protection,
            ProtectionSettings {
                migrated_from_legacy: true,
                ..ProtectionSettings::default()
            }
        );
        // ...and a restart (the file saved and read again) keeps that choice.
        let saved = serde_json::to_string(&settings).expect("settings serialise");
        let mut restarted: Settings = serde_json::from_str(&saved).expect("settings read back");
        assert!(!migrate_legacy(&mut restarted), "it ran already");
        assert!(restarted.protection.gpc, "the user's later choice sticks");
    }

    #[test]
    fn a_block_written_before_the_marker_is_never_migrated_over() {
        // A file from the lane's first build, before the marker existed: the block holds a
        // choice (Strict) that the stale legacy switches would undo (they say GPC off, level
        // default).
        let mut settings = Settings {
            protection: ProtectionSettings {
                level: ProtectionLevel::Strict,
                ..ProtectionSettings::default()
            },
            ..Settings::default()
        };
        settings.privacy.global_privacy_control = false;
        assert!(migrate_legacy(&mut settings), "only the marker is added");
        assert_eq!(settings.protection.level, ProtectionLevel::Strict);
        assert!(settings.protection.gpc, "the block's value is kept");
        assert!(settings.protection.migrated_from_legacy);
        // And it never runs again, even when the block is put back at its default.
        settings.protection = ProtectionSettings {
            migrated_from_legacy: true,
            ..ProtectionSettings::default()
        };
        assert!(!migrate_legacy(&mut settings));
    }

    #[test]
    fn a_site_allows_third_party_cookies_when_its_cookie_setting_is_off() {
        let settings = ProtectionSettings::default();
        let mut list = ExceptionList::default();
        list.set(exception("a.example", |e| {
            e.overrides
                .set(Category::CrossSiteCookies, Some(Setting::Off));
        }))
        .expect("room");
        list.set(exception("b.example", |e| e.shields_down = true))
            .expect("room");
        list.set(exception("c.example", |_| {}))
            .expect("nothing stored");
        list.set(exception("d.example", |e| {
            e.level = Some(ProtectionLevel::Strict);
        }))
        .expect("room");

        let allowed = allowed_cookie_sites(&settings, &list);
        assert!(allowed.contains(&site("a.example")));
        assert!(allowed.contains(&site("b.example")));
        assert!(!allowed.contains(&site("d.example")));
        assert_eq!(allowed.len(), 2);
    }

    #[test]
    fn a_site_key_names_a_policy_url() {
        assert_eq!(
            site_url(&site("example.com")).map(|url| url.to_string()),
            Some("https://example.com/".to_owned())
        );
        assert_eq!(
            site_url(&site("[::1]")).map(|url| url.to_string()),
            Some("https://[::1]/".to_owned())
        );
    }

    #[test]
    fn the_panel_view_agrees_with_the_model() {
        let settings = ProtectionSettings::default();
        let list = ExceptionList::default();
        let effective = settings.resolve(&list, Some(&site("example.com")));
        let model = mercury_protection::panel_view(&effective, None, None);
        let view = shields_view(
            true,
            Some(&site("example.com")),
            &effective,
            None,
            None,
            &WeekView {
                total: 0,
                by_category: [0; Category::COUNT],
                per_day: [0; 7],
            },
        );
        assert_eq!(view.blocked as u64, model.total_blocked);
        assert_eq!(view.categories.row_count(), model.categories.len());
    }
}
