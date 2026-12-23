// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The login item (MM15): "Open Mercury Browser at login", off until the user ticks the box.
//! The system holds the state; nothing is stored in the settings.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LoginItemStatus {
    NotRegistered,
    Enabled,
    RequiresApproval,
    NotFound,
    Unavailable(&'static str),
}

pub(crate) trait LoginItemService {
    fn status(&self) -> LoginItemStatus;
    fn register(&self) -> Result<(), String>;
    fn unregister(&self) -> Result<(), String>;
}

/// A service that is never available: automated runs and unsupported platforms.
pub(crate) struct RefusingLoginItem {
    reason: &'static str,
}

impl RefusingLoginItem {
    pub(crate) const fn new(reason: &'static str) -> Self {
        Self { reason }
    }
}

impl LoginItemService for RefusingLoginItem {
    fn status(&self) -> LoginItemStatus {
        LoginItemStatus::Unavailable(self.reason)
    }

    fn register(&self) -> Result<(), String> {
        Err(self.reason.to_owned())
    }

    fn unregister(&self) -> Result<(), String> {
        Err(self.reason.to_owned())
    }
}

/// A login item that records its calls and keeps its status in memory.
pub(crate) struct FakeLoginItem {
    status: RefCell<LoginItemStatus>,
    calls: RefCell<Vec<&'static str>>,
    approval_needed: Cell<bool>,
    failure: RefCell<Option<String>>,
}

impl FakeLoginItem {
    pub(crate) fn new(status: LoginItemStatus) -> Self {
        Self {
            status: RefCell::new(status),
            calls: RefCell::new(Vec::new()),
            approval_needed: Cell::new(false),
            failure: RefCell::new(None),
        }
    }

    /// `register` leaves `RequiresApproval` instead of `Enabled`.
    #[cfg(test)]
    pub(crate) fn requires_approval(&self) {
        self.approval_needed.set(true);
    }

    /// `register` and `unregister` fail with `message`.
    #[cfg(test)]
    pub(crate) fn fail_with(&self, message: &str) {
        *self.failure.borrow_mut() = Some(message.to_owned());
    }

    /// `"register"` and `"unregister"`, in order.
    #[cfg(test)]
    pub(crate) fn calls(&self) -> Vec<&'static str> {
        self.calls.borrow().clone()
    }
}

impl LoginItemService for FakeLoginItem {
    fn status(&self) -> LoginItemStatus {
        self.status.borrow().clone()
    }

    fn register(&self) -> Result<(), String> {
        self.calls.borrow_mut().push("register");
        if let Some(message) = self.failure.borrow().clone() {
            return Err(message);
        }
        *self.status.borrow_mut() = if self.approval_needed.get() {
            LoginItemStatus::RequiresApproval
        } else {
            LoginItemStatus::Enabled
        };
        Ok(())
    }

    fn unregister(&self) -> Result<(), String> {
        self.calls.borrow_mut().push("unregister");
        if let Some(message) = self.failure.borrow().clone() {
            return Err(message);
        }
        *self.status.borrow_mut() = LoginItemStatus::NotRegistered;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LoginItemOutcome {
    Enabled,
    Disabled,
    NeedsApproval,
    Failed(String),
}

/// What the Settings row shows for a status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LoginItemRow {
    pub(crate) checked: bool,
    pub(crate) enabled: bool,
    pub(crate) note: Option<String>,
    pub(crate) needs_approval_link: bool,
}

pub(crate) fn describe(status: &LoginItemStatus) -> LoginItemRow {
    match status {
        LoginItemStatus::NotRegistered => LoginItemRow {
            checked: false,
            enabled: true,
            note: None,
            needs_approval_link: false,
        },
        LoginItemStatus::Enabled => LoginItemRow {
            checked: true,
            enabled: true,
            note: None,
            needs_approval_link: false,
        },
        LoginItemStatus::RequiresApproval => LoginItemRow {
            checked: true,
            enabled: true,
            note: Some(
                "Allow Mercury Browser in System Settings ▸ General ▸ Login Items.".to_owned(),
            ),
            needs_approval_link: true,
        },
        LoginItemStatus::NotFound => LoginItemRow {
            checked: false,
            enabled: true,
            note: None,
            needs_approval_link: false,
        },
        LoginItemStatus::Unavailable(reason) => LoginItemRow {
            checked: false,
            enabled: false,
            note: Some((*reason).to_owned()),
            needs_approval_link: false,
        },
    }
}

/// Turns the login item on or off and says what happened.
///
/// Off does nothing when nothing is registered. On does nothing when it is already on (or
/// waiting for approval: registering again would not change that). A failure leaves the
/// system's state alone and reports the service's message.
pub(crate) fn set_login_item(service: &dyn LoginItemService, on: bool) -> LoginItemOutcome {
    let status = service.status();
    if let LoginItemStatus::Unavailable(reason) = status {
        return LoginItemOutcome::Failed(reason.to_owned());
    }
    if on {
        match status {
            LoginItemStatus::Enabled => return LoginItemOutcome::Enabled,
            LoginItemStatus::RequiresApproval => return LoginItemOutcome::NeedsApproval,
            _ => {}
        }
        if let Err(message) = service.register() {
            return LoginItemOutcome::Failed(message);
        }
    } else {
        match status {
            LoginItemStatus::NotRegistered | LoginItemStatus::NotFound => {
                return LoginItemOutcome::Disabled;
            }
            _ => {
                if let Err(message) = service.unregister() {
                    return LoginItemOutcome::Failed(message);
                }
            }
        }
    }
    match service.status() {
        LoginItemStatus::Enabled => LoginItemOutcome::Enabled,
        LoginItemStatus::RequiresApproval => LoginItemOutcome::NeedsApproval,
        LoginItemStatus::NotRegistered | LoginItemStatus::NotFound => LoginItemOutcome::Disabled,
        LoginItemStatus::Unavailable(reason) => LoginItemOutcome::Failed(reason.to_owned()),
    }
}

/// The `.app` directory that holds `executable`, if it runs from an application bundle.
///
/// `…/Mercury Browser.app/Contents/MacOS/mercury-browser` is in `…/Mercury Browser.app`;
/// `…/target/release/mercury-browser` is not.
pub(crate) fn app_bundle_path(executable: &Path) -> Option<PathBuf> {
    let mut path = executable.parent();
    while let Some(directory) = path {
        if directory
            .extension()
            .is_some_and(|extension| extension == "app")
        {
            return Some(directory.to_path_buf());
        }
        path = directory.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(status: LoginItemStatus) -> LoginItemRow {
        describe(&status)
    }

    #[test]
    fn the_rows_describe_every_status() {
        assert_eq!(
            row(LoginItemStatus::NotRegistered),
            LoginItemRow {
                checked: false,
                enabled: true,
                note: None,
                needs_approval_link: false,
            }
        );
        assert_eq!(
            row(LoginItemStatus::Enabled),
            LoginItemRow {
                checked: true,
                enabled: true,
                note: None,
                needs_approval_link: false,
            }
        );
        assert_eq!(
            row(LoginItemStatus::RequiresApproval),
            LoginItemRow {
                checked: true,
                enabled: true,
                note: Some(
                    "Allow Mercury Browser in System Settings ▸ General ▸ Login Items.".to_owned()
                ),
                needs_approval_link: true,
            }
        );
        assert_eq!(
            row(LoginItemStatus::NotFound),
            LoginItemRow {
                checked: false,
                enabled: true,
                note: None,
                needs_approval_link: false,
            }
        );
        assert_eq!(
            row(LoginItemStatus::Unavailable("automated run")),
            LoginItemRow {
                checked: false,
                enabled: false,
                note: Some("automated run".to_owned()),
                needs_approval_link: false,
            }
        );
    }

    #[test]
    fn turning_on_registers_once() {
        let fake = FakeLoginItem::new(LoginItemStatus::NotRegistered);
        assert_eq!(set_login_item(&fake, true), LoginItemOutcome::Enabled);
        assert_eq!(fake.calls(), vec!["register"]);
        assert_eq!(fake.status(), LoginItemStatus::Enabled);

        // Already on: nothing more.
        assert_eq!(set_login_item(&fake, true), LoginItemOutcome::Enabled);
        assert_eq!(fake.calls(), vec!["register"]);
    }

    #[test]
    fn turning_on_with_approval_pending_says_so() {
        let fake = FakeLoginItem::new(LoginItemStatus::NotRegistered);
        fake.requires_approval();
        assert_eq!(set_login_item(&fake, true), LoginItemOutcome::NeedsApproval);
        assert_eq!(fake.status(), LoginItemStatus::RequiresApproval);

        // Waiting for approval: the box stays checked, and on does not register again.
        assert_eq!(set_login_item(&fake, true), LoginItemOutcome::NeedsApproval);
        assert_eq!(fake.calls(), vec!["register"]);
    }

    #[test]
    fn turning_off_unregisters_only_when_registered() {
        let fake = FakeLoginItem::new(LoginItemStatus::NotRegistered);
        assert_eq!(set_login_item(&fake, false), LoginItemOutcome::Disabled);
        assert!(fake.calls().is_empty());

        let fake = FakeLoginItem::new(LoginItemStatus::Enabled);
        assert_eq!(set_login_item(&fake, false), LoginItemOutcome::Disabled);
        assert_eq!(fake.calls(), vec!["unregister"]);
        assert_eq!(fake.status(), LoginItemStatus::NotRegistered);

        let fake = FakeLoginItem::new(LoginItemStatus::RequiresApproval);
        assert_eq!(set_login_item(&fake, false), LoginItemOutcome::Disabled);
        assert_eq!(fake.calls(), vec!["unregister"]);
    }

    #[test]
    fn a_failing_service_is_reported_and_changes_nothing() {
        let fake = FakeLoginItem::new(LoginItemStatus::NotRegistered);
        fake.fail_with("boom");
        assert_eq!(
            set_login_item(&fake, true),
            LoginItemOutcome::Failed("boom".to_owned())
        );
        assert_eq!(fake.status(), LoginItemStatus::NotRegistered);

        let fake = FakeLoginItem::new(LoginItemStatus::Enabled);
        fake.fail_with("boom");
        assert_eq!(
            set_login_item(&fake, false),
            LoginItemOutcome::Failed("boom".to_owned())
        );
        assert_eq!(fake.status(), LoginItemStatus::Enabled);
    }

    #[test]
    fn an_unavailable_service_registers_nothing() {
        let fake = FakeLoginItem::new(LoginItemStatus::Unavailable("only an app can"));
        assert_eq!(
            set_login_item(&fake, true),
            LoginItemOutcome::Failed("only an app can".to_owned())
        );
        assert!(fake.calls().is_empty());
        assert!(!row(fake.status()).enabled);
    }

    #[test]
    fn a_bare_executable_is_not_an_app() {
        assert_eq!(
            app_bundle_path(Path::new("/x/target/release/mercury-browser")),
            None
        );
        assert_eq!(
            app_bundle_path(Path::new(
                "/Applications/Mercury Browser.app/Contents/MacOS/mercury-browser"
            )),
            Some(PathBuf::from("/Applications/Mercury Browser.app"))
        );
        assert_eq!(app_bundle_path(Path::new("mercury-browser")), None);
    }
}
