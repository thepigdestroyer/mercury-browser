/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: the CSP navigation check kind (PERM-1, EC19).

//! Mercury's part of the Content Security Policy navigation checks (PERM-1,
//! EC19). The check itself is in `csp.rs`; this file decides its kind, so the
//! decision can be unit-tested without a document.

use content_security_policy::NavigationCheckType;

/// The pre-navigation check kind of a navigation (CSP §6.6.2.4,
/// "directive pre-navigation check").
///
/// A form submission is checked against `form-action`; every other navigation
/// is not. The `LoadData` of a submission is marked in
/// `HTMLFormElement::submit`.
pub(crate) fn navigation_check_type(is_form_submission: bool) -> NavigationCheckType {
    if is_form_submission {
        NavigationCheckType::FormSubmission
    } else {
        NavigationCheckType::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissionspolicy_a_form_submission_is_checked_against_form_action() {
        assert_eq!(
            navigation_check_type(true),
            NavigationCheckType::FormSubmission
        );
        assert_eq!(navigation_check_type(false), NavigationCheckType::Other);
    }
}
