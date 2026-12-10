/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the ext lane (EE20, user scripts and styles). It is the engine
// half of R14e section 2.20: the manager's registrations are filtered per document by the pure
// `servo-embedder-traits` model, and the selected scripts run at document start, end and idle.

use std::cell::RefCell;
use std::collections::HashMap;

use embedder_traits::user_contents::{UserContentManagerId, UserScript};
use embedder_traits::{DocumentFacts, InjectionOptions, RunAt, ScriptWorld, select_injections};
use js::context::JSContext;
use log::warn;
use malloc_size_of_derive::MallocSizeOf;
use servo_base::id::WebViewId;
use servo_url::MutableOrigin;
use style::stylesheets::DocumentStyleSheet;
use url::Url;

use crate::dom::window::Window;
use crate::realms::enter_auto_realm;

/// The new-style scripts that apply to one document, kept on its [`Window`] and run at their
/// injection points. Legacy scripts (`injection()` is `None`) are not here: they keep running at
/// `<head>` insertion, from `Window::userscripts()`.
#[derive(Debug, Default, MallocSizeOf)]
pub(crate) struct ExtUserContent {
    scripts: Vec<UserScript>,
}

impl ExtUserContent {
    pub(crate) fn new(scripts: Vec<UserScript>) -> Self {
        Self { scripts }
    }

    /// The scripts for one injection point, in registration order.
    fn at(&self, run_at: RunAt) -> Vec<UserScript> {
        self.scripts
            .iter()
            .filter(|script| {
                script
                    .injection()
                    .is_some_and(|options| options.run_at == run_at)
            })
            .cloned()
            .collect()
    }
}

/// Split a manager's scripts into the legacy ones (the `<head>` path) and the new-style ones
/// (the three injection points), keeping registration order in both.
pub(crate) fn select_user_scripts(
    scripts: &[UserScript],
    facts: &DocumentFacts<'_>,
) -> (Vec<UserScript>, Vec<UserScript>) {
    let options: Vec<Option<&InjectionOptions>> =
        scripts.iter().map(|script| script.injection()).collect();
    let mut legacy = Vec::new();
    let mut ext = Vec::new();
    for index in select_injections(&options, facts) {
        let script = scripts[index].clone();
        if script.injection().is_none() {
            legacy.push(script);
        } else {
            ext.push(script);
        }
    }
    (legacy, ext)
}

/// The style sheets that apply to one document, in registration order.
pub(crate) fn select_user_stylesheets(
    stylesheets: &[(DocumentStyleSheet, Option<InjectionOptions>)],
    facts: &DocumentFacts<'_>,
) -> Vec<DocumentStyleSheet> {
    let options: Vec<Option<&InjectionOptions>> = stylesheets
        .iter()
        .map(|(_, options)| options.as_ref())
        .collect();
    select_injections(&options, facts)
        .into_iter()
        .map(|index| stylesheets[index].0.clone())
        .collect()
}

/// The document's origin as a URL (`scheme://host:port/`), for the documents whose URL is not
/// their origin (`about:blank`, `data:`, `srcdoc`); `None` for an opaque origin.
pub(crate) fn origin_url(origin: &MutableOrigin) -> Option<Url> {
    let scheme = origin.scheme()?;
    let host = origin.host()?;
    let mut text = format!("{scheme}://{host}");
    if let Some(port) = origin.port() {
        text.push_str(&format!(":{port}"));
    }
    text.push('/');
    Url::parse(&text).ok()
}

thread_local! {
    /// The [`UserContentManagerId`] of each web view, so that a child frame's initial
    /// `about:blank` (which is created without one) inherits it.
    static MANAGER_FOR_WEBVIEW: RefCell<HashMap<WebViewId, UserContentManagerId>> =
        RefCell::new(HashMap::new());
}

/// Remember which manager a web view's documents come from.
pub(crate) fn record_user_content_manager(
    webview_id: WebViewId,
    manager_id: Option<UserContentManagerId>,
) {
    let Some(manager_id) = manager_id else {
        return;
    };
    MANAGER_FOR_WEBVIEW.with(|managers| {
        managers.borrow_mut().insert(webview_id, manager_id);
    });
}

/// The manager of a web view's documents, for the initial `about:blank` of a child frame.
pub(crate) fn user_content_manager_for(webview_id: WebViewId) -> Option<UserContentManagerId> {
    MANAGER_FOR_WEBVIEW.with(|managers| managers.borrow().get(&webview_id).copied())
}

/// Run the new-style scripts of one injection point, in registration order, each in its world.
/// A script that throws is reported and does not stop the others.
pub(crate) fn run(cx: &mut JSContext, window: &Window, run_at: RunAt) {
    let scripts = window.ext_user_content().borrow().at(run_at);
    for script in scripts {
        let Some(options) = script.injection() else {
            continue;
        };
        let filename = script
            .source_file()
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_default();
        match options.world {
            ScriptWorld::Main => run_in_page(cx, window, &script, &filename),
            ScriptWorld::Isolated => {
                // One world per extension; plain user scripts share one of their own.
                let extension_id = options
                    .extension_id
                    .clone()
                    .unwrap_or_else(|| "mercury-user-scripts".to_owned());
                crate::mercury::ext::world::run_in_world(
                    cx,
                    window,
                    &extension_id,
                    script.script(),
                    &filename,
                );
            }
            ScriptWorld::UserScript => {
                // EE36's world; never a fallback to the page (spec D6).
                warn!("ext: a USER_SCRIPT-world user script was skipped; that world is EE36");
            }
        }
    }
}

/// Run one script in the page's own world.
fn run_in_page(cx: &mut JSContext, window: &Window, script: &UserScript, filename: &str) {
    let global_scope = window.as_global_scope();
    let mut realm = enter_auto_realm(cx, global_scope);
    let cx = &mut realm.current_realm();
    if global_scope
        .evaluate_js_on_global(cx, script.script().as_str().into(), filename, None, None)
        .is_err()
    {
        // Never the error's text: it can quote the page.
        warn!("ext: a user script from {filename} threw");
    }
}
