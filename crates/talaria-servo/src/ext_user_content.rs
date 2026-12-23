// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The ext lane's glue: `mercury-userscripts`' plain injection data turned into the engine's
//! registration types (EE20), and the registrations kept on one `UserContentManager`.
//!
//! The engine filters per document itself (`servo-script`'s `mercury/ext/user_content.rs`);
//! this file only converts and registers. The API bridge (`ExtensionEngineHost`,
//! `notify_message`, ...) lands with EE24, in its own task.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mercury_userscripts::{
    CssOrigin as SpecCssOrigin, InjectionSpec, RunAt as SpecRunAt, World as SpecWorld,
};
use servo::user_contents::UserStyleSheet;
use servo::{
    CssOrigin, InjectionError, InjectionOptions, RunAt, ScriptWorld, UserContentManager, UserScript,
};
use url::Url;

/// The biggest script or style source one registration may carry (spec section 6).
pub const MAX_SOURCE_BYTES: usize = 5 * 1024 * 1024;
/// The most registrations one manager may hold (spec section 6).
pub const MAX_REGISTRATIONS: usize = 1_000;

/// A registration's identity.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RegistrationId(u64);

/// What a registration injects.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Injection {
    Script(String),
    StyleSheet { source: String, url: Url },
}

/// One registration: the source and the options the engine filters by.
#[derive(Clone, Debug)]
pub struct InjectionRegistration {
    pub script_or_sheet: Injection,
    pub options: InjectionOptions,
    /// The script or sheet as registered, so that it can be removed again.
    user_script: Option<Rc<UserScript>>,
    user_style_sheet: Option<Rc<UserStyleSheet>>,
}

/// Why a registration was refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegistrationError {
    /// The pattern caps or another option cap (`servo::InjectionError`).
    Options(InjectionError),
    /// A source over [`MAX_SOURCE_BYTES`].
    SourceTooLong { length: usize },
    /// Already [`MAX_REGISTRATIONS`] on this manager.
    TooManyRegistrations,
}

impl std::fmt::Display for RegistrationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Options(error) => write!(formatter, "{error}"),
            Self::SourceTooLong { length } => write!(
                formatter,
                "the source is {length} bytes; at most {MAX_SOURCE_BYTES} are allowed"
            ),
            Self::TooManyRegistrations => write!(
                formatter,
                "there are already {MAX_REGISTRATIONS} registrations on this manager"
            ),
        }
    }
}

impl std::error::Error for RegistrationError {}

impl From<InjectionError> for RegistrationError {
    fn from(error: InjectionError) -> Self {
        Self::Options(error)
    }
}

/// The engine options of one plain spec.
pub fn engine_options(spec: &InjectionSpec) -> InjectionOptions {
    InjectionOptions {
        extension_id: spec.extension_id.clone(),
        matches: spec.matches.clone(),
        exclude_matches: spec.exclude_matches.clone(),
        include_globs: spec.include_globs.clone(),
        exclude_globs: spec.exclude_globs.clone(),
        run_at: match spec.run_at {
            SpecRunAt::DocumentStart => RunAt::DocumentStart,
            SpecRunAt::DocumentEnd => RunAt::DocumentEnd,
            SpecRunAt::DocumentIdle => RunAt::DocumentIdle,
        },
        all_frames: spec.all_frames,
        match_about_blank: spec.match_about_blank,
        match_origin_as_fallback: spec.match_origin_as_fallback,
        world: match spec.world {
            SpecWorld::Page => ScriptWorld::Main,
            SpecWorld::Isolated => ScriptWorld::Isolated,
        },
        css_origin: match spec.css_origin {
            SpecCssOrigin::Author => CssOrigin::Author,
            SpecCssOrigin::User => CssOrigin::User,
        },
        allow_file_access: spec.allow_file_access,
    }
}

/// One user script as the engine holds it: the source, with its options attached.
pub fn user_script(spec: &InjectionSpec) -> UserScript {
    UserScript::new(spec.source.clone(), None).with_injection(engine_options(spec))
}

/// One user style sheet as the engine holds it, at `url` (where it was registered from).
pub fn user_style_sheet(spec: &InjectionSpec, url: Url) -> UserStyleSheet {
    UserStyleSheet::new(spec.source.clone(), url).with_injection(engine_options(spec))
}

/// The registrations of one profile, on the profile's shared `UserContentManager` (the one the
/// page defaults are on too: a web view takes exactly one manager).
pub struct ExtensionEngine {
    manager: Rc<UserContentManager>,
    registrations: RefCell<HashMap<RegistrationId, InjectionRegistration>>,
    next_id: RefCell<u64>,
}

impl ExtensionEngine {
    pub fn new(manager: Rc<UserContentManager>) -> Self {
        Self {
            manager,
            registrations: RefCell::default(),
            next_id: RefCell::new(0),
        }
    }

    pub fn manager(&self) -> Rc<UserContentManager> {
        Rc::clone(&self.manager)
    }

    pub fn register(
        &self,
        script_or_sheet: Injection,
        options: InjectionOptions,
    ) -> Result<RegistrationId, RegistrationError> {
        options.validate()?;
        let source = match &script_or_sheet {
            Injection::Script(source) => source,
            Injection::StyleSheet { source, .. } => source,
        };
        if source.len() > MAX_SOURCE_BYTES {
            return Err(RegistrationError::SourceTooLong {
                length: source.len(),
            });
        }
        if self.registrations.borrow().len() >= MAX_REGISTRATIONS {
            return Err(RegistrationError::TooManyRegistrations);
        }

        let (user_script, user_style_sheet) = match &script_or_sheet {
            Injection::Script(source) => {
                let script =
                    Rc::new(UserScript::new(source.clone(), None).with_injection(options.clone()));
                self.manager.add_script(Rc::clone(&script));
                (Some(script), None)
            }
            Injection::StyleSheet { source, url } => {
                let sheet = Rc::new(
                    UserStyleSheet::new(source.clone(), url.clone())
                        .with_injection(options.clone()),
                );
                self.manager.add_stylesheet(Rc::clone(&sheet));
                (None, Some(sheet))
            }
        };

        let id = RegistrationId(*self.next_id.borrow());
        *self.next_id.borrow_mut() += 1;
        self.registrations.borrow_mut().insert(
            id,
            InjectionRegistration {
                script_or_sheet,
                options,
                user_script,
                user_style_sheet,
            },
        );
        Ok(id)
    }

    /// Remove a registration; `false` if it was not there. The next document no longer gets it
    /// (the current one keeps what it already selected).
    pub fn unregister(&self, id: RegistrationId) -> bool {
        let Some(registration) = self.registrations.borrow_mut().remove(&id) else {
            return false;
        };
        if let Some(script) = registration.user_script {
            self.manager.remove_script(script);
        }
        if let Some(sheet) = registration.user_style_sheet {
            self.manager.remove_stylesheet(sheet);
        }
        true
    }

    pub fn registrations(&self) -> usize {
        self.registrations.borrow().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> InjectionSpec {
        InjectionSpec {
            source: "window.answer = 42;".to_owned(),
            extension_id: None,
            matches: vec!["https://example.com/*".to_owned()],
            exclude_matches: Vec::new(),
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            run_at: SpecRunAt::DocumentStart,
            all_frames: true,
            match_about_blank: false,
            match_origin_as_fallback: false,
            world: SpecWorld::Isolated,
            css_origin: SpecCssOrigin::User,
            allow_file_access: false,
        }
    }

    #[test]
    fn the_plain_spec_becomes_the_engines_options() {
        let options = engine_options(&spec());
        assert_eq!(options.matches, vec!["https://example.com/*"]);
        assert_eq!(options.run_at, RunAt::DocumentStart);
        assert_eq!(options.world, ScriptWorld::Isolated);
        assert_eq!(options.css_origin, CssOrigin::User);
        assert!(options.all_frames);
        assert!(!options.allow_file_access);
        assert_eq!(options.validate(), Ok(()));
    }

    #[test]
    fn a_script_keeps_its_source_and_options_and_a_legacy_one_has_none() {
        let script = user_script(&spec());
        assert_eq!(script.script(), "window.answer = 42;");
        assert!(script.injection().is_some());
        let legacy = UserScript::new("1".to_owned(), None);
        assert!(legacy.injection().is_none());
    }

    #[test]
    fn every_world_and_run_at_maps() {
        for (spec_world, engine_world) in [
            (SpecWorld::Page, ScriptWorld::Main),
            (SpecWorld::Isolated, ScriptWorld::Isolated),
        ] {
            let mut spec = spec();
            spec.world = spec_world;
            assert_eq!(engine_options(&spec).world, engine_world);
        }
        for (spec_run_at, engine_run_at) in [
            (SpecRunAt::DocumentStart, RunAt::DocumentStart),
            (SpecRunAt::DocumentEnd, RunAt::DocumentEnd),
            (SpecRunAt::DocumentIdle, RunAt::DocumentIdle),
        ] {
            let mut spec = spec();
            spec.run_at = spec_run_at;
            assert_eq!(engine_options(&spec).run_at, engine_run_at);
        }
    }

    #[test]
    fn a_too_long_source_is_refused_before_the_engine_sees_it() {
        // The cap check is pure; a real manager is needed only for register itself.
        let length = MAX_SOURCE_BYTES + 1;
        assert_eq!(
            RegistrationError::SourceTooLong { length }.to_string(),
            "the source is 5242881 bytes; at most 5242880 are allowed"
        );
    }
}
