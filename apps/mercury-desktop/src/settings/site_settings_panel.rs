// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The "Site settings" section of the settings window and the browser behind it: the defaults
//! of every per-site setting, the rules that apply to the active site, and the protocol
//! handlers. Every edit goes through `SiteSettingsHandle`, which journals it to the profile
//! database; the window is filled again from the model after each one.

use std::rc::Weak;

use mercury_site_settings::{Axis, DataRule, Origin, OriginPattern, Setting, Value, ValueKind};
use mercury_ui::{SettingsWindow, SiteHandlerRow, SiteSettingAxisRow, SiteSettingRuleRow};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::settings::SettingsHandle;
use crate::site_settings::{self, SiteSettingsHandle};

/// What the choices of an axis are called, in the order the combos show them. `zoom` is the
/// current zoom, so that a level between the steps is offered too.
fn choices(axis: Axis, zoom: u16) -> Vec<String> {
    let labels: &[&str] = match axis.kind() {
        ValueKind::Permission => &["Ask", "Allow", "Block"],
        ValueKind::Toggle => &["Allow", "Block"],
        ValueKind::Autoplay => &["Allow", "Block with sound", "Block"],
        ValueKind::Zoom => return crate::settings::edit::zoom_labels(zoom),
        ValueKind::Data => &[
            "Follow the global setting",
            "Keep",
            "Clear on exit",
            "Forget on close",
            "Block",
        ],
    };
    labels.iter().map(|label| (*label).to_owned()).collect()
}

/// The value a choice index of `axis` stands for; `zoom` is the current zoom, whose list the
/// index was read from.
fn value_at(axis: Axis, index: usize, zoom: u16) -> Option<Value> {
    Some(match axis.kind() {
        ValueKind::Permission => {
            Value::Permission(*[Setting::Ask, Setting::Allow, Setting::Block].get(index)?)
        }
        ValueKind::Toggle => Value::Permission(*[Setting::Allow, Setting::Block].get(index)?),
        ValueKind::Autoplay => Value::Autoplay(
            *[
                mercury_site_settings::AutoplayPolicy::Allow,
                mercury_site_settings::AutoplayPolicy::BlockAudible,
                mercury_site_settings::AutoplayPolicy::Block,
            ]
            .get(index)?,
        ),
        ValueKind::Zoom => Value::Zoom(*crate::settings::edit::zoom_choices(zoom).get(index)?),
        ValueKind::Data => Value::Data(
            *[
                DataRule::FollowGlobal,
                DataRule::Keep,
                DataRule::ClearOnExit,
                DataRule::ForgetOnClose,
                DataRule::Block,
            ]
            .get(index)?,
        ),
    })
}

/// The choice index of `value` for `axis`.
fn index_of(axis: Axis, value: Value) -> i32 {
    let found = match (axis.kind(), value) {
        (ValueKind::Permission, Value::Permission(setting)) => {
            [Setting::Ask, Setting::Allow, Setting::Block]
                .iter()
                .position(|choice| *choice == setting)
        }
        (ValueKind::Toggle, Value::Permission(setting)) => [Setting::Allow, Setting::Block]
            .iter()
            .position(|choice| *choice == setting),
        (ValueKind::Autoplay, Value::Autoplay(policy)) => [
            mercury_site_settings::AutoplayPolicy::Allow,
            mercury_site_settings::AutoplayPolicy::BlockAudible,
            mercury_site_settings::AutoplayPolicy::Block,
        ]
        .iter()
        .position(|choice| *choice == policy),
        (ValueKind::Zoom, Value::Zoom(percent)) => crate::settings::edit::zoom_choices(percent)
            .iter()
            .position(|choice| *choice == percent),
        (ValueKind::Data, Value::Data(rule)) => [
            DataRule::FollowGlobal,
            DataRule::Keep,
            DataRule::ClearOnExit,
            DataRule::ForgetOnClose,
            DataRule::Block,
        ]
        .iter()
        .position(|choice| *choice == rule),
        _ => None,
    };
    found.map_or(0, |index| i32::try_from(index).unwrap_or(0))
}

/// "Camera", "Site data", ...
fn axis_label(axis: Axis) -> String {
    let mut label = axis.id().replace('_', " ");
    if let Some(first) = label.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    label
}

/// "Allow", "Block", "125%", ...
fn value_label(axis: Axis, value: Value) -> String {
    let zoom = match value {
        Value::Zoom(percent) => percent,
        _ => 100,
    };
    let index = usize::try_from(index_of(axis, value)).unwrap_or(0);
    choices(axis, zoom).get(index).cloned().unwrap_or_default()
}

/// One row per axis that takes no qualifier (the external-links rules are per scheme and shown
/// among the site's rules).
fn axes() -> impl Iterator<Item = Axis> {
    Axis::ALL
        .iter()
        .copied()
        .filter(|axis| !axis.takes_qualifier())
}

/// The zoom a value shows, for the list of choices.
fn zoom_of(value: Value) -> u16 {
    match value {
        Value::Zoom(percent) => percent,
        _ => 100,
    }
}

/// Whether something in the browser reads this axis today. The rest are stored (and shown)
/// but only the engine patches named in the lane report will make them act.
fn axis_enforced(axis: Axis) -> bool {
    !matches!(
        axis,
        Axis::Autoplay
            | Axis::Popups
            | Axis::SavePasswords
            | Axis::SiteData
            | Axis::ProtocolHandlers
            | Axis::ExternalLinks
    )
}

fn axis_rows(
    origin: Option<&Origin>,
    now: i64,
    site: &SiteSettingsHandle,
) -> Vec<SiteSettingAxisRow> {
    let model = site.settings();
    axes()
        .map(|axis| {
            let value = match origin {
                Some(origin) => model.resolve(Some(origin), axis, now).value,
                None => model.default_for(axis, now),
            };
            let label = match origin {
                Some(_) => format!("{} for this site", axis_label(axis)),
                None => axis_label(axis),
            };
            let label = if axis_enforced(axis) {
                label
            } else {
                format!("{label} (not yet enforced)")
            };
            SiteSettingAxisRow {
                id: axis.id().into(),
                label: label.into(),
                choices: ModelRc::new(VecModel::from(
                    choices(axis, zoom_of(value))
                        .into_iter()
                        .map(slint::SharedString::from)
                        .collect::<Vec<_>>(),
                )),
                choice_index: index_of(axis, value),
            }
        })
        .collect()
}

fn rule_rows(origin: &Origin, now: i64, site: &SiteSettingsHandle) -> Vec<SiteSettingRuleRow> {
    let model = site.settings();
    let own = OriginPattern::for_origin(origin);
    model
        .effective_for_origin(origin, now)
        .into_iter()
        .map(|rule| {
            let source = if rule.pattern == own {
                "This site".to_owned()
            } else if rule.pattern == OriginPattern::AllSites {
                "Your default".to_owned()
            } else {
                rule.pattern.to_string()
            };
            let mut label = axis_label(rule.axis);
            if !rule.qualifier.is_empty() {
                label = format!("{label} ({})", rule.qualifier);
            }
            label = format!("{label}: {}", value_label(rule.axis, rule.value));
            SiteSettingRuleRow {
                pattern: rule.pattern.to_string().into(),
                axis: rule.axis.id().into(),
                qualifier: rule.qualifier.into(),
                label: label.into(),
                source: source.into(),
            }
        })
        .collect()
}

/// Fills the section from the model and the active site.
pub(super) fn fill(window: &SettingsWindow) {
    let Some(site) = site_settings::handle() else {
        return;
    };
    let now = site_settings::now_ms();
    window.set_site_settings_defaults(ModelRc::new(VecModel::from(axis_rows(None, now, &site))));
    let shown = site_settings::active_origin();
    let origin = shown
        .as_deref()
        .and_then(|origin| Origin::parse(origin).ok());
    window.set_site_settings_site(shown.unwrap_or_default().into());
    window.set_site_settings_site_available(origin.is_some());
    let (rules, choices) = match &origin {
        Some(origin) => (
            rule_rows(origin, now, &site),
            axis_rows(Some(origin), now, &site),
        ),
        None => (Vec::new(), Vec::new()),
    };
    window.set_site_settings_site_rules(ModelRc::new(VecModel::from(rules)));
    window.set_site_settings_site_choices(ModelRc::new(VecModel::from(choices)));
    window.set_site_settings_handlers(ModelRc::new(VecModel::from(handler_rows(&site))));
}

/// The registered protocol handlers, one row each.
fn handler_rows(site: &SiteSettingsHandle) -> Vec<SiteHandlerRow> {
    site.settings()
        .handlers()
        .into_iter()
        .map(|handler| SiteHandlerRow {
            scheme: handler.scheme.into(),
            origin: handler.origin.to_string().into(),
            title: handler.title.into(),
            is_default: handler.is_default,
        })
        .collect()
}

/// The value a choice's label stands for.
fn value_for_label(axis: Axis, label: &str, zoom: u16) -> Option<Value> {
    let index = choices(axis, zoom)
        .iter()
        .position(|choice| choice == label)?;
    value_at(axis, index, zoom)
}

/// Applies one choice to the defaults (`origin: None`) or to the active site.
fn apply_choice(origin: Option<&Origin>, axis_id: &str, label: &str) {
    let Some(site) = site_settings::handle() else {
        return;
    };
    let Some(axis) = Axis::parse(axis_id) else {
        return;
    };
    let now = site_settings::now_ms();
    let zoom = match origin {
        Some(origin) => site.settings().resolve(Some(origin), Axis::Zoom, now).value,
        None => site.settings().default_for(Axis::Zoom, now),
    };
    let zoom = match zoom {
        Value::Zoom(percent) => percent,
        _ => 100,
    };
    let Some(value) = value_for_label(axis, label, zoom) else {
        return;
    };
    let pattern = origin.map_or(OriginPattern::AllSites, OriginPattern::for_origin);
    site.edit(|model| {
        // "Follow the global setting" is the absence of a rule, for a default too.
        if value == Value::Data(DataRule::FollowGlobal) {
            model.remove(&pattern, axis, "");
            return;
        }
        let result = if origin.is_some() {
            model.set(
                &pattern,
                axis,
                value,
                mercury_site_settings::Lifetime::Permanent,
                now,
            )
        } else {
            model.set_default(axis, value, now)
        };
        if let Err(error) = result {
            log::debug!("site settings: {axis:?} not changed: {error}");
        }
    });
}

/// Connects the section's callbacks. Call it once per window.
pub(super) fn connect(window: &SettingsWindow, handle: Weak<SettingsHandle>) {
    let window_weak = window.as_weak();

    let defaults = (handle.clone(), window_weak.clone());
    window.on_site_settings_default_changed(move |axis, value| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        apply_choice(None, axis.as_str(), value.as_str());
        refresh(&defaults.0, &defaults.1);
    });

    let site_change = (handle.clone(), window_weak.clone());
    window.on_site_settings_site_changed(move |axis, value| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let origin = site_settings::active_origin().and_then(|origin| Origin::parse(&origin).ok());
        apply_choice(origin.as_ref(), axis.as_str(), value.as_str());
        refresh(&site_change.0, &site_change.1);
    });

    let reset = (handle.clone(), window_weak.clone());
    window.on_site_settings_rule_reset(move |pattern, axis, qualifier| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(site), Ok(pattern), Some(axis)) = (
            site_settings::handle(),
            OriginPattern::parse(&pattern),
            Axis::parse(&axis),
        ) else {
            return;
        };
        site.edit(|model| {
            model.remove(&pattern, axis, &qualifier);
        });
        refresh(&reset.0, &reset.1);
    });

    let handler_default = (handle.clone(), window_weak.clone());
    window.on_site_settings_handler_default(move |scheme, origin| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(site), Ok(origin)) = (site_settings::handle(), Origin::parse(&origin)) else {
            return;
        };
        site.edit(|model| {
            model.set_default_handler(&scheme, &origin);
        });
        refresh(&handler_default.0, &handler_default.1);
    });

    let handler_remove = (handle, window_weak);
    window.on_site_settings_handler_remove(move |scheme, origin| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let (Some(site), Ok(origin)) = (site_settings::handle(), Origin::parse(&origin)) else {
            return;
        };
        site.edit(|model| {
            model.remove_handler(&scheme, &origin);
        });
        refresh(&handler_remove.0, &handler_remove.1);
    });
}

/// Fills the open window again after an edit.
fn refresh(handle: &Weak<SettingsHandle>, window: &slint::Weak<SettingsWindow>) {
    let (Some(handle), Some(window)) = (handle.upgrade(), window.upgrade()) else {
        return;
    };
    super::window::refresh(&handle);
    window.window().request_redraw();
}
