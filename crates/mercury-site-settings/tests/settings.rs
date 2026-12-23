// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Rules, how a question about a site is answered, lists, loading and the journal.

use mercury_site_settings::{
    AutoplayPolicy, Axis, DataRule, Error, HOUR_MS, Lifetime, LoadReport, MAX_RULES, Origin,
    OriginPattern, Setting, SiteSettings, Source, Value,
};
use mercury_store::{
    ProtocolHandlerRow, SiteSettingChange, SiteSettingRow, SiteSettingsSnapshot, Store,
};

const NOW: i64 = 1_700_000_000_000;

fn origin(text: &str) -> Origin {
    Origin::parse(text).unwrap_or_else(|error| panic!("{text}: {error:?}"))
}

fn pattern(text: &str) -> OriginPattern {
    OriginPattern::parse(text).unwrap_or_else(|error| panic!("{text}: {error:?}"))
}

fn allow() -> Value {
    Value::Permission(Setting::Allow)
}

fn block() -> Value {
    Value::Permission(Setting::Block)
}

fn row(pattern: &str, axis: &str, value: &str) -> SiteSettingRow {
    SiteSettingRow {
        pattern: pattern.into(),
        axis: axis.into(),
        qualifier: String::new(),
        value: value.into(),
        set_at: NOW - 1_000,
        expires_at: None,
        last_used_at: None,
        revoke_exempt: false,
    }
}

fn snapshot(rows: Vec<SiteSettingRow>) -> SiteSettingsSnapshot {
    SiteSettingsSnapshot {
        rows,
        handlers: Vec::new(),
        meta: Vec::new(),
    }
}

#[test]
fn an_empty_model_answers_with_the_builtin_defaults() {
    let model = SiteSettings::new();
    let site = origin("https://example.com");
    let resolved = model.resolve(Some(&site), Axis::Camera, NOW);
    assert_eq!(resolved.value, Value::Permission(Setting::Ask));
    assert_eq!(resolved.source, Source::Builtin);
    assert_eq!(model.zoom_percent(Some(&site), NOW), 100);
    assert_eq!(
        model.autoplay(Some(&site), NOW),
        AutoplayPolicy::BlockAudible
    );
    assert_eq!(model.data_rule(Some(&site), NOW), DataRule::FollowGlobal);
    assert_eq!(
        model.permission(Some(&site), Axis::Popups, NOW),
        Setting::Block
    );
    assert_eq!(model.permission(None, Axis::Camera, NOW), Setting::Ask);
}

#[test]
fn the_more_specific_rule_wins() {
    let mut model = SiteSettings::new();
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("site rule");
    model
        .set(
            &pattern("*.a.example.com"),
            Axis::Camera,
            block(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("subdomain rule");
    model
        .set(
            &pattern("https://x.a.example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("origin rule");

    assert_eq!(
        model.permission(Some(&origin("https://b.example.com")), Axis::Camera, NOW),
        Setting::Allow
    );
    assert_eq!(
        model.permission(Some(&origin("https://y.a.example.com")), Axis::Camera, NOW),
        Setting::Block
    );
    assert_eq!(
        model.permission(Some(&origin("https://x.a.example.com")), Axis::Camera, NOW),
        Setting::Allow
    );
}

#[test]
fn the_user_default_applies_until_a_site_has_its_own_rule() {
    let mut model = SiteSettings::new();
    model
        .set_default(Axis::Camera, block(), NOW)
        .expect("default");
    let other = origin("https://other.org");
    assert_eq!(model.default_for(Axis::Camera, NOW), block());
    assert_eq!(
        model.permission(Some(&other), Axis::Camera, NOW),
        Setting::Block
    );

    model
        .set(
            &pattern("site:other.org"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("site rule");
    assert_eq!(
        model.permission(Some(&other), Axis::Camera, NOW),
        Setting::Allow
    );
}

#[test]
fn the_resolution_reports_the_rule_it_came_from() {
    let mut model = SiteSettings::new();
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("site rule");
    let resolved = model.resolve(Some(&origin("https://example.com")), Axis::Camera, NOW);
    match resolved.source {
        Source::Rule(view) => {
            assert_eq!(view.pattern, pattern("site:example.com"));
            assert_eq!(view.axis, Axis::Camera);
            assert_eq!(view.value, allow());
            assert_eq!(view.set_at, NOW);
        }
        Source::Builtin => panic!("expected a rule"),
    }
}

#[test]
fn a_timed_rule_applies_up_to_its_end_and_no_further() {
    let mut model = SiteSettings::new();
    let site = origin("https://example.com");
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::for_duration(NOW, HOUR_MS),
            NOW,
        )
        .expect("timed rule");
    assert_eq!(
        model.permission(Some(&site), Axis::Camera, NOW + HOUR_MS - 1),
        Setting::Allow
    );
    assert_eq!(
        model.permission(Some(&site), Axis::Camera, NOW + HOUR_MS),
        Setting::Ask
    );
    assert_eq!(model.rules(NOW + HOUR_MS).len(), 0);
}

#[test]
fn a_this_visit_rule_is_never_written() {
    let mut model = SiteSettings::new();
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::ThisVisit,
            NOW,
        )
        .expect("this-visit rule");
    assert_eq!(
        model.permission(Some(&origin("https://example.com")), Axis::Camera, NOW),
        Setting::Allow
    );
    assert!(!model.has_pending_changes());
}

#[test]
fn a_permanent_rule_is_journaled_once_per_change() {
    let mut model = SiteSettings::new();
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("rule");
    let changes = model.take_changes();
    assert_eq!(changes.len(), 1);
    match &changes[0] {
        SiteSettingChange::Put(row) => {
            assert_eq!(row.pattern, "site:example.com");
            assert_eq!(row.axis, "camera");
            assert_eq!(row.value, "allow");
            assert_eq!(row.set_at, NOW);
            assert_eq!(row.expires_at, None);
        }
        other => panic!("unexpected change {other:?}"),
    }
    assert!(!model.has_pending_changes());
}

#[test]
fn a_timed_rule_is_journaled_with_its_end() {
    let mut model = SiteSettings::new();
    let end = NOW + HOUR_MS;
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Until(end),
            NOW,
        )
        .expect("timed rule");
    match model.take_changes().as_slice() {
        [SiteSettingChange::Put(row)] => assert_eq!(row.expires_at, Some(end)),
        other => panic!("unexpected changes {other:?}"),
    }
}

#[test]
fn set_refuses_a_value_the_axis_does_not_take() {
    let mut model = SiteSettings::new();
    let site = pattern("site:example.com");
    assert_eq!(
        model.set(
            &site,
            Axis::Camera,
            Value::Zoom(100),
            Lifetime::Permanent,
            NOW
        ),
        Err(Error::ValueDoesNotFit)
    );
    assert_eq!(
        model.set(
            &site,
            Axis::Popups,
            Value::Permission(Setting::Ask),
            Lifetime::Permanent,
            NOW
        ),
        Err(Error::ValueDoesNotFit)
    );
    assert_eq!(
        model.set(
            &site,
            Axis::Zoom,
            Value::Zoom(600),
            Lifetime::Permanent,
            NOW
        ),
        Err(Error::ValueDoesNotFit)
    );
    assert_eq!(
        model.set(
            &site,
            Axis::SiteData,
            Value::Data(DataRule::FollowGlobal),
            Lifetime::Permanent,
            NOW
        ),
        Err(Error::ValueDoesNotFit)
    );
    assert!(!model.has_pending_changes());
    assert!(model.rules(NOW).is_empty());
}

#[test]
fn set_refuses_a_lifetime_that_has_already_ended() {
    let mut model = SiteSettings::new();
    assert_eq!(
        model.set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Until(NOW),
            NOW
        ),
        Err(Error::LifetimeEnded)
    );
}

#[test]
fn an_external_link_rule_needs_a_scheme_and_other_axes_refuse_one() {
    let mut model = SiteSettings::new();
    let site = pattern("site:example.com");
    assert_eq!(
        model.set(
            &site,
            Axis::ExternalLinks,
            allow(),
            Lifetime::Permanent,
            NOW
        ),
        Err(Error::QualifierRequired)
    );
    assert_eq!(
        model.set_qualified(
            &site,
            Axis::Camera,
            "mailto",
            allow(),
            Lifetime::Permanent,
            NOW
        ),
        Err(Error::QualifierNotAllowed)
    );
    assert_eq!(
        model.set_qualified(
            &site,
            Axis::ExternalLinks,
            "Mailto",
            allow(),
            Lifetime::Permanent,
            NOW
        ),
        Err(Error::InvalidQualifier)
    );
    model
        .set_qualified(
            &site,
            Axis::ExternalLinks,
            "mailto",
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("mailto rule");
    let site_origin = origin("https://example.com");
    assert_eq!(
        model
            .resolve_qualified(Some(&site_origin), Axis::ExternalLinks, "mailto", NOW)
            .value,
        allow()
    );
    assert_eq!(
        model
            .resolve_qualified(Some(&site_origin), Axis::ExternalLinks, "tel", NOW)
            .source,
        Source::Builtin
    );
}

#[test]
fn remove_reports_whether_there_was_a_rule_and_journals_only_stored_ones() {
    let mut model = SiteSettings::new();
    let site = pattern("site:example.com");
    model
        .set(&site, Axis::Camera, allow(), Lifetime::ThisVisit, NOW)
        .expect("visit rule");
    assert!(model.remove(&site, Axis::Camera, ""));
    assert!(!model.remove(&site, Axis::Camera, ""));
    assert!(!model.has_pending_changes());

    model
        .set(&site, Axis::Camera, allow(), Lifetime::Permanent, NOW)
        .expect("permanent rule");
    model.take_changes();
    assert!(model.remove(&site, Axis::Camera, ""));
    assert_eq!(
        model.take_changes(),
        vec![SiteSettingChange::Remove {
            pattern: "site:example.com".into(),
            axis: "camera".into(),
            qualifier: String::new(),
        }]
    );
}

#[test]
fn reset_pattern_removes_only_that_pattern_and_journals_it() {
    let mut model = SiteSettings::new();
    let site = pattern("site:example.com");
    model
        .set(&site, Axis::Camera, allow(), Lifetime::Permanent, NOW)
        .expect("camera");
    model
        .set(&site, Axis::Microphone, block(), Lifetime::Permanent, NOW)
        .expect("microphone");
    model
        .set(
            &pattern("site:other.org"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("other");
    model.take_changes();

    assert_eq!(model.reset_pattern(&site), 2);
    assert_eq!(model.rules(NOW).len(), 1);
    assert_eq!(
        model.take_changes(),
        vec![SiteSettingChange::RemovePattern {
            pattern: "site:example.com".into(),
        }]
    );
    assert_eq!(model.reset_pattern(&site), 0);
    assert!(!model.has_pending_changes());
}

#[test]
fn reset_all_clears_every_rule_including_the_default() {
    let mut model = SiteSettings::new();
    model
        .set_default(Axis::Camera, block(), NOW)
        .expect("default");
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("site");
    model.take_changes();
    model.reset_all();
    assert!(model.rules(NOW).is_empty());
    assert_eq!(model.take_changes(), vec![SiteSettingChange::RemoveAll]);
}

#[test]
fn effective_for_origin_lists_the_rules_that_apply_to_it_without_the_default() {
    let mut model = SiteSettings::new();
    model
        .set_default(Axis::Camera, block(), NOW)
        .expect("default");
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("site");
    model
        .set(
            &pattern("site:example.com"),
            Axis::Zoom,
            Value::Zoom(125),
            Lifetime::Permanent,
            NOW,
        )
        .expect("zoom");
    model
        .set(
            &pattern("site:other.org"),
            Axis::Microphone,
            block(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("elsewhere");

    let views = model.effective_for_origin(&origin("https://example.com"), NOW);
    let axes: Vec<Axis> = views.iter().map(|view| view.axis).collect();
    assert_eq!(axes, vec![Axis::Camera, Axis::Zoom]);
    assert_eq!(views[0].value, allow());
    assert_eq!(views[1].value, Value::Zoom(125));
}

#[test]
fn rules_for_axis_include_the_default_under_the_all_sites_pattern() {
    let mut model = SiteSettings::new();
    model
        .set_default(Axis::Camera, block(), NOW)
        .expect("default");
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("site");
    model
        .set(
            &pattern("site:example.com"),
            Axis::Microphone,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("microphone");

    let camera = model.rules_for_axis(Axis::Camera, NOW);
    let patterns: Vec<String> = camera.iter().map(|view| view.pattern.to_string()).collect();
    assert_eq!(
        patterns,
        vec!["*".to_owned(), "site:example.com".to_owned()]
    );
    assert_eq!(
        model
            .rules_for_pattern(&pattern("site:example.com"), NOW)
            .len(),
        2
    );
}

#[test]
fn load_builds_rules_and_counts_what_it_cannot_use() {
    let mut expiring = row("site:old.org", "camera", "allow");
    expiring.expires_at = Some(NOW - 1);
    let mut snapshot = snapshot(vec![
        row("site:example.com", "camera", "allow"),
        row("*", "zoom", "zoom:125"),
        row("site:example.com", "teleport", "allow"),
        row("site:example.com", "popups", "ask"),
        row("not a pattern", "camera", "allow"),
        expiring,
    ]);
    snapshot.meta.push(("import_done".into(), "1".into()));
    snapshot.handlers.push(ProtocolHandlerRow {
        scheme: "mailto".into(),
        origin: "https://mail.a.com".into(),
        url_template: "https://mail.a.com/?to=%s".into(),
        title: "Mail".into(),
        added_at: NOW,
        last_used_at: None,
        is_default: true,
    });

    let (mut model, report) = SiteSettings::load(snapshot, NOW);
    assert_eq!(
        report,
        LoadReport {
            loaded: 2,
            expired: 1,
            ignored: 3,
        }
    );
    assert_eq!(
        model.permission(Some(&origin("https://example.com")), Axis::Camera, NOW),
        Setting::Allow
    );
    assert_eq!(
        model.zoom_percent(Some(&origin("https://anywhere.net")), NOW),
        125
    );
    assert_eq!(model.handler_count(), 1);
    assert_eq!(model.meta("import_done"), Some("1"));
    assert_eq!(
        model.take_changes(),
        vec![SiteSettingChange::Remove {
            pattern: "site:old.org".into(),
            axis: "camera".into(),
            qualifier: String::new(),
        }]
    );
}

#[test]
fn load_leaves_unusable_rows_in_the_file_and_never_turns_them_into_rules() {
    let bad_value = row("site:example.com", "camera", "zoom:125");
    let (model, report) = SiteSettings::load(snapshot(vec![bad_value]), NOW);
    assert_eq!(report.ignored, 1);
    assert!(model.rules(NOW).is_empty());
    assert!(!model.has_pending_changes());
}

#[test]
fn reset_pattern_also_removes_rows_this_build_cannot_read() {
    let (mut model, report) = SiteSettings::load(
        snapshot(vec![row("site:example.com", "teleport", "allow")]),
        NOW,
    );
    assert_eq!(report.ignored, 1);
    assert_eq!(model.reset_pattern(&pattern("site:example.com")), 0);
    assert_eq!(
        model.take_changes(),
        vec![SiteSettingChange::RemovePattern {
            pattern: "site:example.com".into(),
        }]
    );
}

#[test]
fn load_stops_at_the_cap() {
    let rows: Vec<SiteSettingRow> = (0..MAX_RULES + 5)
        .map(|i| row(&format!("https://h{i}.example"), "camera", "allow"))
        .collect();
    let (model, report) = SiteSettings::load(snapshot(rows), NOW);
    assert_eq!(report.loaded, MAX_RULES);
    assert_eq!(report.ignored, 5);
    assert_eq!(model.rules(NOW).len(), MAX_RULES);
}

#[test]
fn set_over_the_cap_is_an_error_and_replacing_is_not() {
    let rows: Vec<SiteSettingRow> = (0..MAX_RULES)
        .map(|i| row(&format!("https://h{i}.example"), "camera", "allow"))
        .collect();
    let (mut model, report) = SiteSettings::load(snapshot(rows), NOW);
    assert_eq!(report.loaded, MAX_RULES);

    let extra = pattern("https://extra.example");
    assert_eq!(
        model.set(&extra, Axis::Camera, allow(), Lifetime::Permanent, NOW),
        Err(Error::TooManyRules)
    );
    let existing = pattern("https://h0.example");
    model
        .set(&existing, Axis::Camera, block(), Lifetime::Permanent, NOW)
        .expect("replacing a rule at the cap");
}

#[test]
fn a_non_canonical_spelling_of_a_rule_is_rewritten() {
    let mut store = Store::open_in_memory().expect("store");
    store
        .apply_site_setting_changes(&[
            SiteSettingChange::Put(row("*.a.com", "camera", "allow")),
            SiteSettingChange::Put(row("https://b.com:443", "camera", "allow")),
        ])
        .expect("apply");
    let (mut model, report) =
        SiteSettings::load(store.site_settings_snapshot().expect("snap"), NOW);
    assert_eq!(report.loaded, 2);
    assert_eq!(
        model.permission(Some(&origin("https://x.a.com")), Axis::Camera, NOW),
        Setting::Allow
    );

    store
        .apply_site_setting_changes(&model.take_changes())
        .expect("apply the rewrite");
    let patterns: Vec<String> = store
        .site_settings_snapshot()
        .expect("snap")
        .rows
        .into_iter()
        .map(|row| row.pattern)
        .collect();
    assert_eq!(patterns, ["https://b.com", "site:a.com"]);

    assert!(model.remove(&pattern("site:a.com"), Axis::Camera, ""));
    store
        .apply_site_setting_changes(&model.take_changes())
        .expect("apply the removal");
    let (reloaded, _) = SiteSettings::load(store.site_settings_snapshot().expect("snap"), NOW);
    assert_eq!(
        reloaded.permission(Some(&origin("https://x.a.com")), Axis::Camera, NOW),
        Setting::Ask,
        "a removed rule must not come back from its old spelling"
    );
}

#[test]
fn a_duplicate_spelling_of_a_key_is_removed() {
    let mut store = Store::open_in_memory().expect("store");
    store
        .apply_site_setting_changes(&[
            SiteSettingChange::Put(row("*.a.com", "camera", "allow")),
            SiteSettingChange::Put(row("site:a.com", "camera", "block")),
        ])
        .expect("apply");
    let (mut model, _) = SiteSettings::load(store.site_settings_snapshot().expect("snap"), NOW);
    assert_eq!(model.rules(NOW).len(), 1);
    assert_eq!(
        model.permission(Some(&origin("https://a.com")), Axis::Camera, NOW),
        Setting::Allow,
        "the first spelling keeps its value"
    );

    store
        .apply_site_setting_changes(&model.take_changes())
        .expect("apply");
    let rows = store.site_settings_snapshot().expect("snap").rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].pattern, "site:a.com");
    assert_eq!(rows[0].value, "allow");
}

#[test]
fn a_non_canonical_spelling_of_a_handler_origin_is_rewritten() {
    let mut store = Store::open_in_memory().expect("store");
    store
        .apply_site_setting_changes(&[SiteSettingChange::PutHandler(ProtocolHandlerRow {
            scheme: "mailto".into(),
            origin: "https://mail.a.com:443".into(),
            url_template: "https://mail.a.com:443/?to=%s".into(),
            title: "Mail".into(),
            added_at: NOW,
            last_used_at: None,
            is_default: true,
        })])
        .expect("apply");
    let (mut model, report) =
        SiteSettings::load(store.site_settings_snapshot().expect("snap"), NOW);
    assert_eq!(report.ignored, 0);
    let canonical = origin("https://mail.a.com");
    store
        .apply_site_setting_changes(&model.take_changes())
        .expect("apply the rewrite");

    assert!(model.remove_handler("mailto", &canonical));
    store
        .apply_site_setting_changes(&model.take_changes())
        .expect("apply the removal");
    let (reloaded, _) = SiteSettings::load(store.site_settings_snapshot().expect("snap"), NOW);
    assert!(
        reloaded.handlers_for("mailto").is_empty(),
        "a removed handler must not come back from its old origin spelling"
    );
}

#[test]
fn resetting_one_pattern_consumes_only_its_unknown_rows() {
    let (mut model, report) = SiteSettings::load(
        snapshot(vec![
            row("site:a.com", "teleport", "allow"),
            row("site:b.com", "teleport", "allow"),
        ]),
        NOW,
    );
    assert_eq!(report.ignored, 2);

    assert_eq!(model.reset_pattern(&pattern("site:c.com")), 0);
    assert!(
        !model.has_pending_changes(),
        "a pattern with no unknown rows must not be journaled"
    );

    assert_eq!(model.reset_pattern(&pattern("site:a.com")), 0);
    assert_eq!(
        model.take_changes(),
        vec![SiteSettingChange::RemovePattern {
            pattern: "site:a.com".into(),
        }]
    );
    assert_eq!(model.reset_pattern(&pattern("site:a.com")), 0);
    assert!(
        !model.has_pending_changes(),
        "the consumed unknown row must not be journaled twice"
    );

    assert_eq!(model.reset_pattern(&pattern("site:b.com")), 0);
    assert_eq!(
        model.take_changes(),
        vec![SiteSettingChange::RemovePattern {
            pattern: "site:b.com".into(),
        }]
    );
}

#[test]
fn every_pair_of_specificities_resolves_to_the_more_specific() {
    let site = origin("https://x.y.shop.a.com");
    let ladder = [
        OriginPattern::AllSites,
        pattern("site:a.com"),
        pattern("*.shop.a.com"),
        pattern("*.y.shop.a.com"),
        pattern("https://x.y.shop.a.com"),
    ];
    for (low_index, low) in ladder.iter().enumerate() {
        for high in ladder.iter().skip(low_index + 1) {
            let mut model = SiteSettings::new();
            model
                .set(low, Axis::Camera, block(), Lifetime::Permanent, NOW)
                .expect("less specific");
            model
                .set(high, Axis::Camera, allow(), Lifetime::Permanent, NOW)
                .expect("more specific");
            assert_eq!(
                model.permission(Some(&site), Axis::Camera, NOW),
                Setting::Allow,
                "{low} vs {high}"
            );
            match model.resolve(Some(&site), Axis::Camera, NOW).source {
                Source::Rule(view) => assert_eq!(view.pattern, *high, "{low} vs {high}"),
                Source::Builtin => panic!("{low} vs {high}: no rule answered"),
            }
        }
    }
}

#[test]
fn a_wildcard_and_a_site_pattern_are_one_key() {
    let mut model = SiteSettings::new();
    let wildcard = pattern("*.a.com");
    let site = pattern("site:a.com");
    assert_eq!(wildcard, site);
    model
        .set(&wildcard, Axis::Camera, block(), Lifetime::Permanent, NOW)
        .expect("wildcard");
    model
        .set(&site, Axis::Camera, allow(), Lifetime::Permanent, NOW)
        .expect("site");
    assert_eq!(model.rules(NOW).len(), 1);
    assert_eq!(
        model.permission(Some(&origin("https://x.a.com")), Axis::Camera, NOW),
        Setting::Allow
    );
}

#[test]
fn a_clock_moved_back_pauses_a_timed_rule() {
    let mut model = SiteSettings::new();
    let site = origin("https://example.com");
    model
        .set(
            &pattern("site:example.com"),
            Axis::Camera,
            allow(),
            Lifetime::Until(NOW + 2 * HOUR_MS),
            NOW + HOUR_MS,
        )
        .expect("timed rule");
    assert_eq!(
        model.permission(Some(&site), Axis::Camera, NOW),
        Setting::Ask,
        "before set_at the rule is paused, not extended"
    );
    assert_eq!(
        model.permission(Some(&site), Axis::Camera, NOW + HOUR_MS),
        Setting::Allow
    );
    assert_eq!(
        model.permission(Some(&site), Axis::Camera, NOW + 2 * HOUR_MS),
        Setting::Ask
    );
}

#[test]
fn a_rules_snapshot_round_trip_through_the_store_gives_equal_rules() {
    let mut model = SiteSettings::new();
    model
        .set(
            &pattern("site:a.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("camera");
    model
        .set(
            &pattern("*.x.a.com"),
            Axis::Zoom,
            Value::Zoom(125),
            Lifetime::Until(NOW + HOUR_MS),
            NOW,
        )
        .expect("zoom");
    model
        .set(
            &pattern("https://b.com"),
            Axis::Microphone,
            block(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("microphone");
    let mut store = Store::open_in_memory().expect("store");
    store
        .apply_site_setting_changes(&model.take_changes())
        .expect("apply");
    let (reloaded, report) = SiteSettings::load(store.site_settings_snapshot().expect("snap"), NOW);
    assert_eq!(report.loaded, 3);
    assert_eq!(reloaded.rules(NOW), model.rules(NOW));
}

#[test]
#[ignore = "benchmark: run by hand"]
fn resolve_over_50_000_rules_is_fast() {
    let mut model = SiteSettings::new();
    for i in 0..MAX_RULES {
        let pattern = pattern(&format!("https://h{i}.example"));
        model
            .set(&pattern, Axis::Camera, allow(), Lifetime::Permanent, NOW)
            .expect("rule");
    }
    let probe = origin("https://h25000.example");
    let runs = 100;
    let mut total = std::time::Duration::ZERO;
    for _ in 0..runs {
        let start = std::time::Instant::now();
        let resolved = model.resolve(Some(&probe), Axis::Camera, NOW);
        total += start.elapsed();
        assert!(matches!(resolved.source, Source::Rule(_)));
    }
    println!("mean resolve over {MAX_RULES} rules: {:?}", total / runs);
}

#[test]
fn restored_changes_go_back_ahead_of_newer_ones() {
    let mut model = SiteSettings::new();
    let first = SiteSettingChange::RemoveAll;
    model
        .set(
            &pattern("site:a.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("rule");
    model.restore_changes(vec![first.clone()]);
    let changes = model.take_changes();
    assert_eq!(changes[0], first);
    assert!(matches!(changes[1], SiteSettingChange::Put(_)));
}

#[test]
fn merging_a_load_keeps_rules_set_while_it_ran() {
    // What the rows on disk say: camera allowed for a.com, microphone blocked for b.com.
    let (stored, _) = SiteSettings::load(
        snapshot(vec![
            row("site:a.com", "camera", "allow"),
            row("site:b.com", "microphone", "block"),
        ]),
        NOW,
    );
    // What the user did while they were being read: a zoom, and a this-visit camera block
    // that must sit over the stored camera allow.
    let mut current = SiteSettings::new();
    let a = origin("https://www.a.com");
    current
        .set(
            &pattern("site:a.com"),
            Axis::Zoom,
            Value::Zoom(125),
            Lifetime::Permanent,
            NOW,
        )
        .expect("zoom");
    current
        .set(
            &OriginPattern::for_origin(&a),
            Axis::Camera,
            block(),
            Lifetime::ThisVisit,
            NOW,
        )
        .expect("camera");

    current.merge_loaded(stored);

    assert_eq!(current.zoom_percent(Some(&a), NOW), 125);
    assert_eq!(
        current.permission(Some(&a), Axis::Camera, NOW),
        Setting::Block
    );
    // The visit ends: the stored allow is still there beneath it.
    assert_eq!(current.end_visit(&a), 1);
    assert_eq!(
        current.permission(Some(&a), Axis::Camera, NOW),
        Setting::Allow
    );
    assert_eq!(
        current.permission(Some(&origin("https://b.com")), Axis::Microphone, NOW),
        Setting::Block
    );
}

#[test]
fn a_load_does_not_replace_a_rule_set_while_it_ran() {
    let (stored, _) = SiteSettings::load(snapshot(vec![row("site:a.com", "camera", "allow")]), NOW);
    let mut current = SiteSettings::new();
    current
        .set(
            &pattern("site:a.com"),
            Axis::Camera,
            block(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("rule");

    current.merge_loaded(stored);

    assert_eq!(
        current.permission(Some(&origin("https://a.com")), Axis::Camera, NOW),
        Setting::Block,
        "the answer given during the load wins over the snapshot"
    );
}

#[test]
fn a_load_does_not_remove_a_row_the_user_set_again_while_it_ran() {
    let expired = SiteSettingRow {
        expires_at: Some(NOW - 1),
        ..row("site:a.com", "camera", "allow")
    };
    let (stored, report) = SiteSettings::load(snapshot(vec![expired]), NOW);
    assert_eq!(report.expired, 1);
    let mut current = SiteSettings::new();
    current
        .set(
            &pattern("site:a.com"),
            Axis::Camera,
            allow(),
            Lifetime::Permanent,
            NOW,
        )
        .expect("rule");
    current.take_changes();

    current.merge_loaded(stored);

    assert!(
        current.take_changes().is_empty(),
        "the snapshot's removal is dropped: a newer rule holds the row"
    );
    assert_eq!(
        current.permission(Some(&origin("https://a.com")), Axis::Camera, NOW),
        Setting::Allow
    );
}
