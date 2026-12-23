// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Picking a profile from the command line's `--profile <name-or-id>`.

use crate::name::ProfileId;
use crate::profile::Profile;
use crate::registry::Registry;

/// Why `--profile` named no single profile.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SelectError {
    /// No id and no name match.
    #[error("there is no profile called {spec:?}; available: {available}")]
    Unknown {
        /// What the command line said.
        spec: String,
        /// The names and ids, for the message.
        available: String,
    },
    /// Several profiles have that name (ignoring case).
    #[error("more than one profile is named {spec:?} ({ids}); give the id instead")]
    Ambiguous {
        /// What the command line said.
        spec: String,
        /// The matching ids.
        ids: String,
    },
}

/// The profile named by `spec`: an exact id first, then an exact name ignoring case.
pub fn select<'registry>(
    registry: &'registry Registry,
    spec: &str,
) -> Result<&'registry Profile, SelectError> {
    if let Ok(id) = ProfileId::parse(spec)
        && let Some(profile) = registry.get(&id)
    {
        return Ok(profile);
    }
    let named = registry
        .profiles()
        .iter()
        .filter(|profile| profile.name.as_str().to_lowercase() == spec.to_lowercase())
        .collect::<Vec<_>>();
    match named.as_slice() {
        [profile] => Ok(profile),
        [] => Err(SelectError::Unknown {
            spec: spec.to_owned(),
            available: registry
                .profiles()
                .iter()
                .map(|profile| format!("{} ({})", profile.name, profile.id))
                .collect::<Vec<_>>()
                .join(", "),
        }),
        many => Err(SelectError::Ambiguous {
            spec: spec.to_owned(),
            ids: many
                .iter()
                .map(|profile| profile.id.to_string())
                .collect::<Vec<_>>()
                .join(", "),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::ProfileColour;
    use crate::name::ProfileName;
    use crate::profile::{Profile, RelativeDirectory};

    #[test]
    fn a_profile_is_selected_by_id_or_by_name_ignoring_case() {
        let mut registry = Registry::synthesized();
        let work = registry
            .create(
                ProfileName::new("Work").expect("a name"),
                ProfileColour::Red,
            )
            .expect("a new profile");

        assert_eq!(select(&registry, work.as_str()).expect("by id").id, work);
        assert_eq!(select(&registry, "WORK").expect("by name").id, work);
        assert_eq!(
            select(&registry, "default").expect("the default id").id,
            ProfileId::default_profile()
        );
        assert_eq!(
            select(&registry, "Default").expect("the default name").id,
            ProfileId::default_profile()
        );
    }

    #[test]
    fn an_unknown_name_lists_what_exists() {
        let registry = Registry::synthesized();
        let error = select(&registry, "Nope").expect_err("nothing is named Nope");
        let SelectError::Unknown { available, .. } = error else {
            panic!("expected an unknown profile");
        };
        assert!(available.contains("Default (default)"));
    }

    #[test]
    fn an_ambiguous_name_is_refused_and_lists_the_ids() {
        let first = ProfileId::parse("0123456789abcdef0123456789abcdef").expect("an id");
        let second = ProfileId::parse("fedcba9876543210fedcba9876543210").expect("an id");
        let entry = |id: &ProfileId, label: &str, directory: &str| Profile {
            id: id.clone(),
            name: ProfileName::new(label).expect("a name"),
            colour: ProfileColour::Red,
            directory: RelativeDirectory::new(directory).expect("a directory"),
        };
        // The public API refuses duplicate names; a registry can still hold them from an
        // older or edited file, so selection must handle them.
        let registry = Registry::for_test(
            vec![
                Profile::default_profile(),
                entry(&first, "Work", "Profiles/first"),
                entry(&second, "wORK", "Profiles/second"),
            ],
            ProfileId::default_profile(),
        );

        let error = select(&registry, "work").expect_err("two profiles are named Work");
        let SelectError::Ambiguous { spec, ids } = error else {
            panic!("expected an ambiguous profile");
        };
        assert_eq!(spec, "work");
        assert!(ids.contains(first.as_str()), "{ids}");
        assert!(ids.contains(second.as_str()), "{ids}");

        // The id still selects exactly one of them.
        assert_eq!(select(&registry, first.as_str()).expect("by id").id, first);
    }

    #[test]
    fn an_id_wins_over_a_name_that_looks_like_it() {
        let mut registry = Registry::synthesized();
        let id = registry
            .create(
                ProfileName::new("Work").expect("a name"),
                ProfileColour::Red,
            )
            .expect("a new profile");
        registry
            .rename(&id, ProfileName::new("home").expect("a name"))
            .expect("a rename");
        let home = registry
            .create(
                ProfileName::new("Other").expect("a name"),
                ProfileColour::Blue,
            )
            .expect("a new profile");
        // A name that is exactly another profile's id still resolves to the id's profile.
        assert_eq!(select(&registry, home.as_str()).expect("by id").id, home);
    }
}
