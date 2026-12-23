// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The per-extension state every API namespace works on, and how the shell builds it.
//!
//! One [`ExtensionState`] belongs to one extension instance (a popup, a worker, a content
//! script's host): [`super::dispatch::ApiHost`] hands it out, and the dispatcher routes each
//! namespace to the piece it owns. The real browser backends (tab creation, storage on disk,
//! alarms) are the shell's; this state is their in-memory model.

use super::action::ActionState;
use super::alarms::AlarmScheduler;
use super::dispatch::ExtensionContext;
use super::dnr::DnrState;
use super::i18n::I18nCatalog;
use super::limits::Limits;
use super::menus::MenuRegistry;
use super::permissions_api::PermissionsApiState;
use super::runtime::{PlatformInfo, RuntimeState};
use super::storage::StorageAreaSet;
use super::tabs::TabModel;
use super::user_scripts::{UserScriptRegistry, UserScriptsAccess};
use super::views::SidePanelState;
use super::windows::WindowModel;

/// Everything one extension instance's API calls can touch.
#[derive(Debug)]
pub struct ExtensionState {
    /// The caps shared by every model.
    pub limits: Limits,
    /// `storage.*`.
    pub storage: StorageAreaSet,
    /// `runtime.*` (and the views open at once).
    pub runtime: RuntimeState,
    /// `tabs.*`.
    pub tabs: TabModel,
    /// `windows.*`.
    pub windows: WindowModel,
    /// `alarms.*`.
    pub alarms: AlarmScheduler,
    /// `i18n.*`.
    pub i18n: I18nCatalog,
    /// `permissions.*`, and the grants the other namespaces read.
    pub permissions: PermissionsApiState,
    /// `declarativeNetRequest.*`.
    pub dnr: DnrState,
    /// `action.*`.
    pub action: ActionState,
    /// `contextMenus.*`/`menus.*`.
    pub menus: MenuRegistry,
    /// `userScripts.*`.
    pub user_scripts: UserScriptRegistry,
    /// `sidePanel.*`.
    pub side_panel: SidePanelState,
}

impl ExtensionState {
    /// The state of a freshly installed extension at `now` (unix ms).
    ///
    /// `permission` is the extension's permission state (what the user granted).
    /// `i18n.ui_language` and `user_scripts.access` are the shell's to set afterwards.
    pub fn new(
        ctx: &ExtensionContext,
        permission: crate::permissions::ExtensionPermissionState,
        limits: Limits,
        now: i64,
    ) -> ExtensionState {
        let default_locale = ctx
            .manifest
            .default_locale
            .clone()
            .unwrap_or_else(|| "en".to_owned());
        ExtensionState {
            storage: StorageAreaSet::new(limits.clone()),
            runtime: RuntimeState::new(PlatformInfo::current(), limits.clone()),
            tabs: TabModel::new(limits.clone()),
            windows: WindowModel::new(limits.clone()),
            alarms: AlarmScheduler::new(now, limits.clone()),
            i18n: I18nCatalog::new(&default_locale, "en-US", limits.clone()),
            permissions: PermissionsApiState::new(permission),
            dnr: DnrState::new(
                Some(ctx.base_url.clone()),
                mercury_dnr::limits::Limits::default(),
            ),
            action: ActionState::new(limits.clone()),
            menus: MenuRegistry::new(limits.clone()),
            user_scripts: UserScriptRegistry::new(
                UserScriptsAccess::DeveloperModeOnly,
                limits.clone(),
            ),
            side_panel: SidePanelState::default(),
            limits,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::dispatch::InstallType;
    use crate::id::ExtensionId;
    use crate::manifest::{Manifest, ManifestLimits};
    use crate::permissions::{Defaults, ExtensionPermissionState};

    fn ctx() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            br#"{"manifest_version":3,"name":"T","version":"1","default_locale":"fr","permissions":["storage"]}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    #[test]
    fn a_new_state_has_every_model() {
        let ctx = ctx();
        let permission =
            ExtensionPermissionState::new(ctx.id.clone(), &ctx.manifest, &Defaults::default());
        let state = ExtensionState::new(&ctx, permission, Limits::default(), 1_000);
        assert_eq!(state.alarms.now, 1_000);
        assert_eq!(state.i18n.default_locale, "fr");
        assert!(
            state
                .permissions
                .state
                .api
                .contains(&crate::permissions::ApiPermission::Storage)
        );
        assert!(state.tabs.tabs.is_empty());
        assert!(state.dnr.enabled_rulesets().is_empty());
    }
}
