// SPDX-License-Identifier: MPL-2.0
//! Shows the active tab's page requests (JavaScript dialogs, the leave prompt, HTTP sign-in and
//! permission prompts) and routes the user's answers back to the request that asked.
//!
//! What reaches this module, and what does not, in Servo 0.8.0:
//! - `alert()`, `confirm()`, `prompt()` from any frame of the page; Servo does not say which
//!   frame, so the tab's page is named as the asker.
//! - "Leave this page?" only where Servo runs `beforeunload` with a prompt: navigations started
//!   by the page (links, forms, `location`), reload, and `window.close()`. Servo does not run it
//!   for navigations from the address bar, back/forward, closing a tab or quitting, so those
//!   leave without asking. Servo also asks regardless of user activation; the session model
//!   applies that rule (see `talaria_core::page_request`).
//! - Sign-in requests (`401` and `407`), without the realm: Servo does not pass it on.
//! - Permission requests, see `talaria_core::PagePermission` and the lane report for which
//!   features can reach the browser with Mercury's preferences.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use mercury_ui::{MainWindow, PageRequestStyle, PageRequestView};
use slint::ComponentHandle;
use talaria_core::{
    BrowserController, HttpCredentials, PagePermission, PageRequestAnswer, PageRequestId,
    PageRequestKind, PageRequestReply, PendingPageRequest,
};
use talaria_servo::page_request_clock;

use crate::ui_sync::sync_ui;

/// Keys and clicks on a page-triggered sheet or prompt are ignored for this long after it
/// appears, so that a click or key press meant for the page cannot answer it (Chrome's
/// `InputEventActivationProtector` does the same).
pub(crate) const INPUT_PROTECTION: Duration = Duration::from_millis(500);

/// Remembers when the request on screen appeared. Time is passed in.
#[derive(Debug, Default)]
pub(crate) struct InputProtector {
    /// The request on screen, the permission shown together with it (media-capture: a camera
    /// and a microphone request are asked in one prompt), and when it appeared like that.
    shown: Option<(PageRequestId, Option<PagePermission>, Duration)>,
}

impl InputProtector {
    /// Called whenever the window shows a request and the permission paired with it, or
    /// nothing; a new request, or a change of what it asks for, restarts the time.
    pub(crate) fn show_request(
        &mut self,
        shown: Option<(PageRequestId, Option<PagePermission>)>,
        now: Duration,
    ) {
        match shown {
            None => self.shown = None,
            Some((id, paired))
                if self
                    .shown
                    .map(|(current, current_paired, _)| (current, current_paired))
                    != Some((id, paired)) =>
            {
                self.shown = Some((id, paired, now));
            }
            Some(_) => {}
        }
    }

    /// Whether an answer to `id` (answered together with `paired`) given at `now` comes from the
    /// user rather than from input that was meant for the page: only what has been on screen
    /// for long enough is answered.
    pub(crate) fn accepts_request(
        &self,
        id: PageRequestId,
        paired: Option<PagePermission>,
        now: Duration,
    ) -> bool {
        self.shown.is_some_and(|(shown, shown_paired, shown_at)| {
            shown == id
                && shown_paired == paired
                && now.saturating_sub(shown_at) >= INPUT_PROTECTION
        })
    }
}

thread_local! {
    /// The window's protector; the window lives on this thread.
    static PROTECTOR: RefCell<InputProtector> = RefCell::default();
    /// passwords-ui: the sign-in request whose saved password could not be read on Sign in.
    static UNREADABLE: Cell<Option<PageRequestId>> = const { Cell::new(None) };
}

/// The view of a page request. For a sign-in, the password manager's seam: the user name saved for a site's sign-in, used to fill the sheet
/// in, and the save choice. A page can raise the sheet without a gesture, so no password is read
/// here: it is read when the user signs in with the field empty (see the answer callback). A
/// proxy's challenge names the destination's URL, so nothing is filled or offered for a proxy.
pub(crate) fn sign_in_view(pending: &PendingPageRequest) -> PageRequestView {
    let PageRequestKind::Authentication { for_proxy } = pending.kind() else {
        return page_request_view(pending, None);
    };
    let origin = pending.origin().key();
    // passwords-ui
    let username =
        origin.and_then(|origin| crate::passwords::saved_sign_in_username(origin, *for_proxy));
    let saved = username
        .as_ref()
        .map(|username| HttpCredentials::new(username.clone(), String::new()));
    let view = page_request_view(pending, saved.as_ref());
    let choice = crate::passwords::save_sign_in_choice(origin, *for_proxy);
    let unreadable = UNREADABLE.with(|unreadable| unreadable.get() == Some(pending.id()));
    PageRequestView {
        warning: if unreadable && view.warning.is_empty() {
            SAVED_PASSWORD_UNREADABLE.into()
        } else if unreadable {
            format!("{}\n{SAVED_PASSWORD_UNREADABLE}", view.warning).into()
        } else {
            view.warning.clone()
        },
        detail: if saved.is_some() {
            SAVED_PASSWORD_DETAIL.into()
        } else {
            view.detail.clone()
        },
        choice_label: choice.unwrap_or_default().into(),
        ..view
    }
}

/// Under a sign-in sheet that starts with a saved user name.
const SAVED_PASSWORD_DETAIL: &str =
    "Leave the password empty to sign in with the saved password for this user name.";

/// On a sign-in sheet whose saved password could not be read when the user signed in (the
/// keychain was locked, access was denied, or the login is gone).
pub(crate) const SAVED_PASSWORD_UNREADABLE: &str =
    "The saved password could not be read; type it to sign in.";

/// Shows the active tab's oldest unanswered request, or nothing.
pub(crate) fn sync_page_request(window: &MainWindow, controller: &BrowserController) {
    let pending = controller.pending_page_request(controller.active_tab_id());
    // The devtools connection prompt is a sheet too, and a page can open a loopback
    // connection to raise it: it gets the same input protection (m1).
    let devtools = crate::devtools::pending_id();
    PROTECTOR.with(|protector| {
        protector.borrow_mut().show_request(
            pending
                .as_ref()
                .map(|pending| (pending.id(), pending.paired_permission()))
                .or_else(|| devtools.map(|id| (id, None))),
            page_request_clock(),
        );
    });
    let view = pending
        .map(|pending| sign_in_view(&pending))
        // devtools: a client waiting to connect is asked when no page dialog is shown.
        .or_else(crate::devtools::connection_prompt)
        .unwrap_or_default();
    if window.get_page_request() != view {
        window.set_page_request(view);
    }
}

pub(crate) fn connect_page_request_callbacks(
    window: &MainWindow,
    controller: Rc<RefCell<BrowserController>>,
) {
    let weak_window = window.as_weak();
    window.on_page_request_answered(move |id, accepted, text, password, checked| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        let Ok(id) = u64::try_from(id) else {
            return;
        };
        let id = PageRequestId::new(id);
        let tab_id = controller.borrow().active_tab_id();
        let pending = controller.borrow().pending_page_request(tab_id);
        let now = page_request_clock();
        // A page can open a loopback connection and raise the devtools prompt, so it is
        // protected like a page request: a click meant for the page must not land on Allow (m1).
        let paired = pending
            .as_ref()
            .filter(|pending| pending.id() == id)
            .and_then(|pending| pending.paired_permission());
        if !PROTECTOR.with(|protector| protector.borrow().accepts_request(id, paired, now)) {
            log::debug!(
                "ignoring an answer to page request {} given too soon",
                id.value()
            );
            return;
        }
        // devtools: the connection prompt is the browser's, not a tab's; its answer goes to the
        // engine's devtools handle.
        if crate::devtools::answer(id, accepted) {
            if let Some(window) = weak_window.upgrade() {
                sync_ui(&window, &controller.borrow());
                window.window().request_redraw();
            }
            return;
        }
        let Some(pending) = pending.filter(|pending| pending.id() == id) else {
            return;
        };
        // openurl: a confirmation to open a link in another app is acted on here.
        crate::openurl::page_request_answered(&pending, accepted, checked);
        // passwords-ui: Sign in with the saved user name and an empty password uses the saved
        // password, read now (the user's gesture) on the store worker; the request is answered
        // when it arrives, if it is still waiting. If the saved logins could not be listed (a
        // locked keychain at launch), they are listed again first.
        if accepted
            && password.is_empty()
            && let PageRequestKind::Authentication { for_proxy: false } = pending.kind()
            && let Some(origin) = pending.origin().key()
            && (crate::passwords::saved_sign_ins_unknown()
                || crate::passwords::saved_sign_in_username(origin, false).as_deref()
                    == Some(text.as_str()))
        {
            sign_in_with_saved_password(&controller, &weak_window, tab_id, id, origin, &text);
            return;
        }
        // media-capture: camera and microphone prompts have their own replies.
        let capture = crate::media_capture::capture_reply(
            &pending,
            accepted,
            checked,
            crate::media_capture::system_access,
        );
        let reply = match capture {
            Some((reply, privacy_pane)) => {
                if let Some(permission) = privacy_pane {
                    crate::media_capture::open_privacy_settings(permission);
                }
                reply
            }
            None => reply_for(pending.kind(), accepted, &text, &password, checked),
        };
        // site-settings: a permission answer can be kept for a chosen lifetime. The first
        // choice (the visit) goes through the controller's decision store; the longer ones are
        // written here, as rules of the site - but only when the engine names the asking frame,
        // else the answer stays for the visit.
        let remember = checked
            && matches!(pending.kind(), PageRequestKind::Permission(_))
            && pending.origin().key().is_some();
        let lifetime = if remember {
            weak_window
                .upgrade()
                .map_or(0, |window| window.get_permission_remember_index())
        } else {
            0
        };
        let reply = if remember {
            remembered_reply(&pending, reply, accepted, lifetime)
        } else {
            reply
        };
        // passwords-ui: the save choice ticked (only shown where saving is offered); saved once
        // the sign-in has worked.
        if accepted
            && checked
            && !password.is_empty()
            && let PageRequestKind::Authentication { for_proxy } = pending.kind()
            && let Some(origin) = pending.origin().key()
            && crate::passwords::save_sign_in_choice(Some(origin), *for_proxy).is_some()
        {
            crate::passwords::sign_in_sent(tab_id, origin, &text, &password);
        }
        answer_and_show(&controller, &weak_window, tab_id, id, reply);
    });
}

/// passwords-ui: the user pressed Sign in on the sheet of request `id` with `username` and an
/// empty password. Once the saved logins are known, signs in with the saved password for that
/// user name (read on the store worker: macOS may ask). If none is saved, signs in with the
/// empty password typed. If the saved password cannot be read, the sheet stays and says so.
pub(crate) fn sign_in_with_saved_password(
    controller: &Rc<RefCell<BrowserController>>,
    window: &slint::Weak<MainWindow>,
    tab_id: talaria_core::TabId,
    id: PageRequestId,
    origin: &str,
    username: &str,
) {
    let controller = Rc::clone(controller);
    let window = window.clone();
    let origin = origin.to_owned();
    let username = username.to_owned();
    crate::passwords::with_saved_sign_ins_listed(move || {
        if !still_waiting(&controller, tab_id, id) {
            return;
        }
        if crate::passwords::saved_sign_ins_unknown() {
            show_unreadable(&controller, &window, id);
            return;
        }
        if crate::passwords::saved_sign_in_username(&origin, false).as_deref()
            != Some(username.as_str())
        {
            let reply = PageRequestReply::new(PageRequestAnswer::Credentials(
                HttpCredentials::new(username, String::new()),
            ));
            answer_and_show(&controller, &window, tab_id, id, reply);
            return;
        }
        let reading = username.clone();
        crate::passwords::read_saved_sign_in(&origin, &reading, move |password| {
            if !still_waiting(&controller, tab_id, id) {
                return;
            }
            let Some(password) = password else {
                show_unreadable(&controller, &window, id);
                return;
            };
            let reply = PageRequestReply::new(PageRequestAnswer::Credentials(
                HttpCredentials::new(username, password),
            ));
            answer_and_show(&controller, &window, tab_id, id, reply);
        });
    });
}

/// passwords-ui: whether request `id` is still the one waiting in its tab.
fn still_waiting(
    controller: &RefCell<BrowserController>,
    tab_id: talaria_core::TabId,
    id: PageRequestId,
) -> bool {
    controller
        .borrow()
        .pending_page_request(tab_id)
        .is_some_and(|pending| pending.id() == id)
}

/// passwords-ui: the sheet of request `id` says that the saved password could not be read.
fn show_unreadable(
    controller: &RefCell<BrowserController>,
    window: &slint::Weak<MainWindow>,
    id: PageRequestId,
) {
    UNREADABLE.with(|unreadable| unreadable.set(Some(id)));
    if let Some(window) = window.upgrade() {
        sync_ui(&window, &controller.borrow());
        window.window().request_redraw();
    }
}

/// The reply for a permission answer with the remember box ticked and `lifetime` chosen
/// (0: the visit, 1: an hour, 2: a day, 3: always). A lasting answer is stored as a rule only
/// when the engine names the asking frame; otherwise the controller keeps it for the visit.
pub(crate) fn remembered_reply(
    pending: &PendingPageRequest,
    reply: PageRequestReply,
    accepted: bool,
    lifetime: i32,
) -> PageRequestReply {
    let stored =
        lifetime > 0 && crate::site_settings::remember_permission(pending, accepted, lifetime);
    if stored {
        // The stored rule has the chosen lifetime: no visit rule may shadow it.
        reply.without_remembering()
    } else {
        reply.remembering_for_site()
    }
}

fn answer_and_show(
    controller: &RefCell<BrowserController>,
    window: &slint::Weak<MainWindow>,
    tab_id: talaria_core::TabId,
    id: PageRequestId,
    reply: PageRequestReply,
) {
    controller
        .borrow_mut()
        .answer_page_request(tab_id, id, reply, page_request_clock());
    if let Some(window) = window.upgrade() {
        sync_ui(&window, &controller.borrow());
        window.window().request_redraw();
    }
}

/// Whether the active tab shows a sheet over its page (anything but a permission prompt): its
/// page then gets no keyboard or IME input.
pub(crate) fn sheet_shown(controller: &BrowserController) -> bool {
    controller
        .pending_page_request(controller.active_tab_id())
        .is_some_and(|pending| !matches!(pending.kind(), PageRequestKind::Permission(_)))
}

/// The user's answer to a request of this kind. `accepted` is OK, Leave, Sign in or Allow;
/// `checked` is the sheet's checkbox.
pub(crate) fn reply_for(
    kind: &PageRequestKind,
    accepted: bool,
    text: &str,
    password: &str,
    checked: bool,
) -> PageRequestReply {
    let answer = match (kind, accepted) {
        (PageRequestKind::Alert { .. }, _) => PageRequestAnswer::Accept,
        // Unedited: the page gets its own default value back, not the shortened, cleaned copy
        // that was shown.
        (PageRequestKind::Prompt { default_value, .. }, true) if text == default_value => {
            PageRequestAnswer::Accept
        }
        (PageRequestKind::Prompt { .. }, true) => {
            PageRequestAnswer::PromptText(text.replace(['\r', '\n'], ""))
        }
        (PageRequestKind::Authentication { .. }, true) => PageRequestAnswer::Credentials(
            HttpCredentials::new(text.to_owned(), password.to_owned()),
        ),
        (_, true) => PageRequestAnswer::Accept,
        (_, false) => PageRequestAnswer::Decline,
    };
    let reply = PageRequestReply::new(answer);
    match kind {
        // Servo 0.8 does not say which frame asked for a permission, so a decision cannot be
        // remembered for the right site; none is offered.
        PageRequestKind::Permission(_) => reply,
        // openurl: the checkbox is "Always allow", kept by the openurl module.
        PageRequestKind::OpenExternally { .. } => reply,
        // passwords-ui: a sign-in's choice is "save the password", not a block.
        PageRequestKind::Authentication { .. } => reply,
        _ if checked => reply.blocking_further_dialogs(),
        _ => reply,
    }
}

// site-settings
const REMEMBER_FOR_SITE: &str = "Remember for this site";
// The engine does not name the asking frame for this permission: the answer can only last
// for the visit.
const REMEMBER_FOR_VISIT: &str = "Remember for this visit";

/// The remember checkbox's label for `permission`: none when the model has no axis for it
/// (ticking it could not do anything), else what the answer would apply to.
fn remember_label(permission: PagePermission) -> &'static str {
    if crate::site_settings::axis_for(permission).is_none() {
        return "";
    }
    if permission.names_its_asker() {
        REMEMBER_FOR_SITE
    } else {
        REMEMBER_FOR_VISIT
    }
}

const BLOCK_DIALOGS_CHOICE: &str = "Don't allow this page to show more dialogs";
const BLOCK_LEAVE_PROMPTS_CHOICE: &str = "Don't allow this page to ask again";
const CREDENTIALS_REJECTED: &str = "The user name or password was not accepted.";
const NOT_HTTPS: &str = "This connection is not secure (not HTTPS): your user name and password will be sent \
     unencrypted.";

pub(crate) fn page_request_view(
    pending: &PendingPageRequest,
    saved_credentials: Option<&HttpCredentials>,
) -> PageRequestView {
    let site = pending.origin().label();
    let block_choice = if pending.offers_to_block_dialogs() {
        BLOCK_DIALOGS_CHOICE
    } else {
        ""
    };
    let dialog = |style, message: &str, value: &str, decline: &str| PageRequestView {
        style,
        heading: format!("{site} says").into(),
        message: message.into(),
        value: value.into(),
        accept_label: "OK".into(),
        decline_label: decline.into(),
        choice_label: block_choice.into(),
        ..PageRequestView::default()
    };

    let view = match pending.kind() {
        PageRequestKind::Alert { message } => dialog(PageRequestStyle::Alert, message, "", ""),
        PageRequestKind::Confirm { message } => {
            dialog(PageRequestStyle::Confirm, message, "", "Cancel")
        }
        PageRequestKind::Prompt {
            message,
            default_value,
        } => dialog(PageRequestStyle::Prompt, message, default_value, "Cancel"),
        PageRequestKind::LeavePage => {
            let (heading, accept) = if pending.is_reload_prompt() {
                ("Reload this page?", "Reload")
            } else {
                ("Leave this page?", "Leave")
            };
            PageRequestView {
                style: PageRequestStyle::LeavePage,
                heading: heading.into(),
                message: "Changes you made may not be saved.".into(),
                detail: format!("Asked by {site}").into(),
                accept_label: accept.into(),
                decline_label: "Stay".into(),
                choice_label: if pending.offers_to_block_dialogs() {
                    BLOCK_LEAVE_PROMPTS_CHOICE
                } else {
                    ""
                }
                .into(),
                ..PageRequestView::default()
            }
        }
        PageRequestKind::Authentication { for_proxy } => {
            let (heading, message) = if *for_proxy {
                (
                    "Sign in to the proxy server".to_owned(),
                    format!("A proxy server needs a user name and password to load {site}."),
                )
            } else {
                (
                    format!("Sign in to {site}"),
                    format!("{site} needs a user name and password."),
                )
            };
            let warning = [
                pending
                    .credentials_were_rejected()
                    .then_some(CREDENTIALS_REJECTED),
                (!pending.origin().is_secure()).then_some(NOT_HTTPS),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
            PageRequestView {
                style: PageRequestStyle::SignIn,
                heading: heading.into(),
                message: message.into(),
                warning: warning.into(),
                value: saved_credentials
                    .map(HttpCredentials::username)
                    .unwrap_or_default()
                    .into(),
                secret: saved_credentials
                    .map(HttpCredentials::password)
                    .unwrap_or_default()
                    .into(),
                accept_label: "Sign in".into(),
                decline_label: "Cancel".into(),
                ..PageRequestView::default()
            }
        }
        // media-capture: camera and microphone prompts.
        PageRequestKind::Permission(_)
            if let Some(view) = crate::media_capture::permission_view(
                pending,
                crate::media_capture::system_access,
            ) =>
        {
            view
        }
        PageRequestKind::Permission(permission) => PageRequestView {
            style: PageRequestStyle::Permission,
            heading: format!("{site} wants to {}", permission.description()).into(),
            accept_label: "Allow".into(),
            decline_label: "Block".into(),
            // site-settings: a page with an origin can have its answer kept. A longer lifetime
            // is offered only for a permission the engine gates to the page's own origin; for
            // any other, a frame could have asked and the answer lasts for the visit.
            choice_label: if pending.origin().key().is_some() {
                remember_label(*permission)
            } else {
                ""
            }
            .into(),
            remember_lifetime: permission.names_its_asker(),
            ..PageRequestView::default()
        },
        // openurl
        PageRequestKind::OpenExternally {
            url,
            scheme,
            app,
            always_label,
        } => {
            let (heading, accept) = match app {
                Some(app) => (format!("{site} wants to open {app}"), format!("Open {app}")),
                None => (
                    format!("{site} wants to open a {scheme} link in another app"),
                    "Open".to_owned(),
                ),
            };
            PageRequestView {
                style: PageRequestStyle::Confirm,
                heading: heading.into(),
                message: url.as_str().into(),
                accept_label: accept.into(),
                decline_label: "Cancel".into(),
                choice_label: always_label.as_deref().unwrap_or_default().into(),
                ..PageRequestView::default()
            }
        }
        // site-settings: answered as soon as it arrives (`site_settings::protocol_handlers`),
        // so this is only reached if that did not run.
        PageRequestKind::ProtocolHandler {
            scheme,
            url,
            register,
        } => PageRequestView {
            style: PageRequestStyle::Confirm,
            heading: if *register {
                format!("{site} wants to open {scheme}: links")
            } else {
                format!("{site} wants to stop opening {scheme}: links")
            }
            .into(),
            message: url.as_str().into(),
            accept_label: "Allow".into(),
            decline_label: "Block".into(),
            ..PageRequestView::default()
        },
    };
    PageRequestView {
        // Ids outside `int` cannot be answered; they would need 2^31 requests in one run.
        id: i32::try_from(pending.id().value()).unwrap_or(-1),
        ..view
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use talaria_core::BrowserCommand;
    use talaria_core::{BrowserEvent, PagePermission, PageRequest, PageRequestId, TabCommand};

    use super::*;

    fn pending(url: &str, kind: PageRequestKind) -> PendingPageRequest {
        let mut controller = BrowserController::default();
        let tab_id = controller.active_tab_id();
        controller.handle_event(
            tab_id,
            BrowserEvent::AddressChanged {
                url: url.to_owned(),
            },
        );
        // A leave prompt is only shown after the user interacted with the page.
        controller.queue_command(BrowserCommand::PointerButton {
            action: talaria_core::PointerButtonAction::Down,
            button: talaria_core::PointerButton::Left,
            x: 0.0,
            y: 0.0,
        });
        controller.handle_event(
            tab_id,
            BrowserEvent::PageRequested(PageRequest {
                id: PageRequestId::new(42),
                url: url.to_owned(),
                kind,
                received_at: Duration::ZERO,
            }),
        );
        controller
            .pending_page_request(tab_id)
            .expect("the request is pending")
    }

    #[test]
    fn an_alert_names_its_site_and_has_one_button() {
        let view = page_request_view(
            &pending(
                "https://example.com/a",
                PageRequestKind::Alert {
                    message: "Hello".to_owned(),
                },
            ),
            None,
        );

        assert_eq!(view.id, 42);
        assert_eq!(view.style, PageRequestStyle::Alert);
        assert_eq!(view.heading, "example.com says");
        assert_eq!(view.message, "Hello");
        assert_eq!(view.accept_label, "OK");
        assert_eq!(view.decline_label, "");
        assert_eq!(view.choice_label, "");
    }

    #[test]
    fn a_prompt_starts_with_its_default_value() {
        let view = page_request_view(
            &pending(
                "https://example.com/a",
                PageRequestKind::Prompt {
                    message: "Name?".to_owned(),
                    default_value: "Ada".to_owned(),
                },
            ),
            None,
        );

        assert_eq!(view.style, PageRequestStyle::Prompt);
        assert_eq!(view.value, "Ada");
        assert_eq!(view.decline_label, "Cancel");
    }

    #[test]
    fn the_leave_prompt_says_who_asks() {
        let view = page_request_view(
            &pending("https://example.com/a", PageRequestKind::LeavePage),
            None,
        );

        assert_eq!(view.heading, "Leave this page?");
        assert_eq!(view.message, "Changes you made may not be saved.");
        assert_eq!(view.detail, "Asked by example.com");
        assert_eq!(view.accept_label, "Leave");
        assert_eq!(view.decline_label, "Stay");
    }

    #[test]
    fn a_permission_prompt_offers_to_remember_only_for_a_page_with_an_origin() {
        let keyed = page_request_view(
            &pending(
                "https://example.com/a",
                PageRequestKind::Permission(PagePermission::PersistentStorage),
            ),
            None,
        );
        assert_eq!(keyed.choice_label, "Remember for this visit");
        assert!(!keyed.remember_lifetime);

        let opaque = page_request_view(
            &pending(
                "file:///tmp/a.html",
                PageRequestKind::Permission(PagePermission::PersistentStorage),
            ),
            None,
        );
        assert_eq!(opaque.choice_label, "");
    }

    #[test]
    fn a_protocol_handler_request_names_the_page_and_the_scheme() {
        let view = page_request_view(
            &pending(
                "https://mail.example.com/inbox",
                PageRequestKind::ProtocolHandler {
                    scheme: "mailto".to_owned(),
                    url: "https://mail.example.com/go?to=%s".to_owned(),
                    register: true,
                },
            ),
            None,
        );

        assert_eq!(view.style, PageRequestStyle::Confirm);
        assert_eq!(view.heading, "mail.example.com wants to open mailto: links");
        assert_eq!(view.accept_label, "Allow");
        assert_eq!(view.decline_label, "Block");
    }

    #[test]
    fn a_sign_in_without_https_says_so_plainly() {
        let view = page_request_view(
            &pending(
                "http://127.0.0.1:8123/private",
                PageRequestKind::Authentication { for_proxy: false },
            ),
            None,
        );

        assert_eq!(view.style, PageRequestStyle::SignIn);
        assert_eq!(view.heading, "Sign in to 127.0.0.1:8123");
        assert!(view.warning.contains("not HTTPS"));
        assert_eq!(view.accept_label, "Sign in");
    }

    #[test]
    fn a_sign_in_over_https_has_no_warning_and_a_proxy_is_named_as_such() {
        let view = page_request_view(
            &pending(
                "https://example.com/",
                PageRequestKind::Authentication { for_proxy: true },
            ),
            None,
        );

        assert_eq!(view.heading, "Sign in to the proxy server");
        assert!(view.message.contains("proxy server"));
        assert_eq!(view.warning, "");
    }

    #[test]
    fn saved_credentials_fill_the_sign_in_sheet() {
        let credentials = HttpCredentials::new("alice".to_owned(), "pw".to_owned());
        let view = page_request_view(
            &pending(
                "https://example.com/",
                PageRequestKind::Authentication { for_proxy: false },
            ),
            Some(&credentials),
        );

        assert_eq!(view.value, "alice");
        assert_eq!(view.secret, "pw");
    }

    #[test]
    fn nothing_is_filled_into_a_sign_in_without_a_saved_login() {
        crate::passwords::tests::install_fakes();
        let view = sign_in_view(&pending(
            "https://example.com/",
            PageRequestKind::Authentication { for_proxy: false },
        ));

        assert_eq!(view.value, "");
        assert_eq!(view.secret, "");
    }

    // passwords-ui
    #[test]
    fn a_sign_ins_choice_saves_rather_than_blocks() {
        assert_eq!(
            reply_for(
                &PageRequestKind::Authentication { for_proxy: false },
                true,
                "alice",
                "pw",
                true
            ),
            PageRequestReply::new(PageRequestAnswer::Credentials(HttpCredentials::new(
                "alice".to_owned(),
                "pw".to_owned()
            )))
        );
    }

    #[test]
    fn a_permission_prompt_reads_as_a_sentence_and_offers_to_remember_the_site() {
        let view = page_request_view(
            &pending(
                "http://127.0.0.1:8123/",
                PageRequestKind::Permission(PagePermission::PersistentStorage),
            ),
            None,
        );

        assert_eq!(view.style, PageRequestStyle::Permission);
        assert_eq!(
            view.heading,
            "127.0.0.1:8123 wants to store data permanently on this device"
        );
        assert_eq!(view.accept_label, "Allow");
        assert_eq!(view.decline_label, "Block");
        // A cross-origin frame can ask for this permission and Servo does not name the frame,
        // so the answer can only be kept for the visit.
        assert_eq!(view.choice_label, "Remember for this visit");
        assert!(!view.remember_lifetime);
    }

    #[test]
    fn a_permission_the_engine_gates_to_the_page_offers_a_lasting_choice() {
        // Only the top-level document (or one same origin with it) can ask: the engine refuses
        // capture to other frames. The view for camera/microphone is media-capture's, which
        // offers the lifetime combo.
        assert!(PagePermission::Camera.names_its_asker());
        assert!(PagePermission::Microphone.names_its_asker());
        assert!(!PagePermission::PersistentStorage.names_its_asker());
        assert!(!PagePermission::Push.names_its_asker());
    }

    #[test]
    fn a_permission_without_a_model_axis_offers_nothing_to_remember() {
        assert_eq!(remember_label(PagePermission::Push), "");
        assert_eq!(remember_label(PagePermission::Speaker), "");
        assert_eq!(remember_label(PagePermission::DeviceInfo), "");
        assert_eq!(
            remember_label(PagePermission::PersistentStorage),
            REMEMBER_FOR_VISIT
        );
    }

    #[test]
    fn a_timed_answer_that_cannot_be_stored_is_kept_for_the_visit() {
        let pending = pending(
            "https://example.com/",
            PageRequestKind::Permission(PagePermission::PersistentStorage),
        );
        let reply = PageRequestReply::new(PageRequestAnswer::Accept);

        assert_eq!(
            remembered_reply(&pending, reply.clone(), true, 3),
            reply.remembering_for_site()
        );
    }

    // openurl
    #[test]
    fn the_confirmation_to_open_another_app_names_the_site_the_app_and_the_choice() {
        let view = page_request_view(
            &pending(
                "https://example.com/contact",
                PageRequestKind::OpenExternally {
                    url: "mailto:a@example.com".to_owned(),
                    scheme: "mailto".to_owned(),
                    app: Some("Mail".to_owned()),
                    always_label: Some("Always allow example.com to open mailto links".to_owned()),
                },
            ),
            None,
        );

        assert_eq!(view.style, PageRequestStyle::Confirm);
        assert_eq!(view.heading, "example.com wants to open Mail");
        assert_eq!(view.message, "mailto:a@example.com");
        assert_eq!(view.accept_label, "Open Mail");
        assert_eq!(view.decline_label, "Cancel");
        assert_eq!(
            view.choice_label,
            "Always allow example.com to open mailto links"
        );
        // The checkbox does not block the page's dialogs.
        assert_eq!(
            reply_for(
                &PageRequestKind::OpenExternally {
                    url: String::new(),
                    scheme: "mailto".to_owned(),
                    app: None,
                    always_label: None,
                },
                true,
                "",
                "",
                true
            ),
            PageRequestReply::new(PageRequestAnswer::Accept)
        );
    }

    #[test]
    fn replies_carry_the_text_the_password_and_the_choice() {
        let prompt = PageRequestKind::Prompt {
            message: String::new(),
            default_value: String::new(),
        };
        assert_eq!(
            reply_for(&prompt, true, "typed", "", false),
            PageRequestReply::new(PageRequestAnswer::PromptText("typed".to_owned()))
        );
        assert_eq!(
            reply_for(&prompt, false, "typed", "", true),
            PageRequestReply::new(PageRequestAnswer::Decline).blocking_further_dialogs()
        );
        assert_eq!(
            reply_for(
                &PageRequestKind::Authentication { for_proxy: false },
                true,
                "alice",
                "pw",
                false
            ),
            PageRequestReply::new(PageRequestAnswer::Credentials(HttpCredentials::new(
                "alice".to_owned(),
                "pw".to_owned()
            )))
        );
        assert_eq!(
            reply_for(
                &PageRequestKind::Permission(PagePermission::Camera),
                false,
                "",
                "",
                true
            ),
            PageRequestReply::new(PageRequestAnswer::Decline)
        );
        assert_eq!(
            reply_for(
                &PageRequestKind::Alert {
                    message: String::new()
                },
                false,
                "",
                "",
                false
            ),
            PageRequestReply::new(PageRequestAnswer::Accept)
        );
        assert_eq!(
            reply_for(&PageRequestKind::LeavePage, false, "", "", false),
            PageRequestReply::new(PageRequestAnswer::Decline)
        );
    }

    #[test]
    fn an_answer_from_the_window_reaches_the_engine_as_one_command() {
        let mut controller = BrowserController::default();
        let tab_id = controller.active_tab_id();
        controller.handle_event(
            tab_id,
            BrowserEvent::AddressChanged {
                url: "https://example.com/".to_owned(),
            },
        );
        controller.handle_event(
            tab_id,
            BrowserEvent::PageRequested(PageRequest {
                id: PageRequestId::new(5),
                url: "https://example.com/".to_owned(),
                kind: PageRequestKind::Confirm {
                    message: "Sure?".to_owned(),
                },
                received_at: Duration::ZERO,
            }),
        );
        let kind = controller
            .pending_page_request(tab_id)
            .expect("pending")
            .kind()
            .clone();

        controller.answer_page_request(
            tab_id,
            PageRequestId::new(5),
            reply_for(&kind, true, "", "", false),
            Duration::ZERO,
        );

        assert_eq!(
            std::iter::from_fn(|| controller.next_command()).collect::<Vec<_>>(),
            vec![TabCommand::new(
                tab_id,
                BrowserCommand::AnswerPageRequest {
                    id: PageRequestId::new(5),
                    answer: PageRequestAnswer::Accept,
                }
            )]
        );
    }

    fn prompt(default_value: &str) -> PageRequestKind {
        PageRequestKind::Prompt {
            message: String::new(),
            default_value: default_value.to_owned(),
        }
    }

    #[test]
    fn an_unedited_prompt_returns_the_pages_own_default_value() {
        // The shown default is the cleaned copy; Accept makes the engine return the original.
        assert_eq!(
            reply_for(&prompt("Ada"), true, "Ada", "", false),
            PageRequestReply::new(PageRequestAnswer::Accept)
        );
    }

    #[test]
    fn line_breaks_never_reach_the_page_from_the_prompt_field() {
        assert_eq!(
            reply_for(&prompt("x"), true, "one\r\ntwo\nthree", "", false),
            PageRequestReply::new(PageRequestAnswer::PromptText("onetwothree".to_owned()))
        );
    }

    #[test]
    fn a_reload_asks_to_reload_and_a_second_leave_prompt_offers_to_stop_asking() {
        let mut controller = BrowserController::default();
        let tab_id = controller.active_tab_id();
        controller.handle_event(
            tab_id,
            BrowserEvent::AddressChanged {
                url: "https://example.com/".to_owned(),
            },
        );
        controller.queue_command(BrowserCommand::PointerButton {
            action: talaria_core::PointerButtonAction::Down,
            button: talaria_core::PointerButton::Left,
            x: 0.0,
            y: 0.0,
        });
        controller.queue_command(BrowserCommand::Reload);
        for id in [1, 2] {
            controller.handle_event(
                tab_id,
                BrowserEvent::PageRequested(PageRequest {
                    id: PageRequestId::new(id),
                    url: "https://example.com/".to_owned(),
                    kind: PageRequestKind::LeavePage,
                    received_at: Duration::ZERO,
                }),
            );
        }

        let view = page_request_view(
            &controller.pending_page_request(tab_id).expect("pending"),
            None,
        );
        assert_eq!(view.heading, "Reload this page?");
        assert_eq!(view.message, "Changes you made may not be saved.");
        assert_eq!(view.accept_label, "Reload");
        assert_eq!(view.decline_label, "Stay");
        assert_eq!(view.choice_label, BLOCK_LEAVE_PROMPTS_CHOICE);
    }

    #[test]
    fn a_rejected_sign_in_says_so_before_the_https_warning() {
        let mut controller = BrowserController::default();
        let tab_id = controller.active_tab_id();
        let sign_in = |id| {
            BrowserEvent::PageRequested(PageRequest {
                id: PageRequestId::new(id),
                url: "http://127.0.0.1:8123/private".to_owned(),
                kind: PageRequestKind::Authentication { for_proxy: false },
                received_at: Duration::from_secs(id),
            })
        };
        controller.handle_event(tab_id, sign_in(1));
        controller.answer_page_request(
            tab_id,
            PageRequestId::new(1),
            reply_for(
                &PageRequestKind::Authentication { for_proxy: false },
                true,
                "alice",
                "wrong",
                false,
            ),
            Duration::from_secs(1),
        );
        controller.handle_event(tab_id, sign_in(2));

        let view = page_request_view(
            &controller.pending_page_request(tab_id).expect("pending"),
            None,
        );
        assert_eq!(view.warning, format!("{CREDENTIALS_REJECTED}\n{NOT_HTTPS}"));
    }

    #[test]
    fn answers_are_ignored_for_half_a_second_after_a_request_appears() {
        let mut protector = InputProtector::default();
        let first = PageRequestId::new(1);
        let second = PageRequestId::new(2);
        let at = |ms| Duration::from_millis(ms);

        protector.show_request(Some((first, None)), at(1_000));
        assert!(!protector.accepts_request(first, None, at(1_000)));
        assert!(!protector.accepts_request(first, None, at(1_499)));
        assert!(protector.accepts_request(first, None, at(1_500)));
        // Showing the same request again does not restart the time.
        protector.show_request(Some((first, None)), at(1_600));
        assert!(protector.accepts_request(first, None, at(1_600)));
        // A request that is not the one on screen is never answered.
        assert!(!protector.accepts_request(second, None, at(5_000)));

        protector.show_request(Some((second, None)), at(2_000));
        assert!(!protector.accepts_request(second, None, at(2_100)));
        assert!(!protector.accepts_request(first, None, at(9_000)));
        protector.show_request(None, at(3_000));
        assert!(!protector.accepts_request(second, None, at(9_000)));
    }

    // m1: the devtools connection prompt is protected too, since a page can raise it.
    #[test]
    fn a_devtools_prompt_gets_the_same_input_protection() {
        let mut protector = InputProtector::default();
        let prompt = PageRequestId::new(7);
        let at = |ms| Duration::from_millis(ms);

        protector.show_request(Some((prompt, None)), at(1_000));
        assert!(!protector.accepts_request(prompt, None, at(1_000)));
        assert!(!protector.accepts_request(prompt, None, at(1_499)));
        assert!(protector.accepts_request(prompt, None, at(1_500)));
    }

    // media-capture: a camera prompt that a microphone request joins has changed: the time
    // restarts, and an answer is taken only for the pair that was shown.
    #[test]
    fn a_request_joining_the_prompt_on_screen_restarts_the_protection() {
        let mut protector = InputProtector::default();
        let camera = PageRequestId::new(1);
        let at = |ms| Duration::from_millis(ms);

        protector.show_request(Some((camera, None)), at(1_000));
        assert!(protector.accepts_request(camera, None, at(1_600)));
        // The microphone request joins it before the click is handled.
        assert!(!protector.accepts_request(camera, Some(PagePermission::Microphone), at(1_600)));
        protector.show_request(Some((camera, Some(PagePermission::Microphone))), at(1_700));
        assert!(!protector.accepts_request(camera, Some(PagePermission::Microphone), at(1_800)));
        assert!(protector.accepts_request(camera, Some(PagePermission::Microphone), at(2_200)));
        assert!(!protector.accepts_request(camera, None, at(2_200)));
    }
}

// passwords-ui (review): written before the fix.
#[cfg(test)]
mod password_tests {
    use std::time::Duration;

    use mercury_passwords::{LoginKey, Origin, Password};
    use talaria_core::{BrowserEvent, PageRequest, PageRequestId};

    use super::*;
    use crate::passwords::tests::{install_fakes, save_login};

    fn sign_in(for_proxy: bool) -> PendingPageRequest {
        let mut controller = BrowserController::default();
        let tab_id = controller.active_tab_id();
        controller.handle_event(
            tab_id,
            BrowserEvent::PageRequested(PageRequest {
                id: PageRequestId::new(3),
                url: "https://example.com/private".to_owned(),
                kind: PageRequestKind::Authentication { for_proxy },
                received_at: Duration::ZERO,
            }),
        );
        controller.pending_page_request(tab_id).expect("pending")
    }

    fn saved() {
        let (passwords, _, _) = install_fakes();
        save_login(
            &passwords,
            LoginKey::http_auth(
                Origin::parse("https://example.com").expect("valid"),
                "",
                "alice",
            ),
            Password::new("fake-pw".to_owned()),
        );
    }

    #[test]
    fn a_proxy_sign_in_gets_empty_fields_even_with_a_saved_login_for_the_url() {
        saved();

        let view = sign_in_view(&sign_in(true));

        assert_eq!(view.value, "");
        assert_eq!(view.secret, "");
        assert_eq!(
            view.choice_label, "",
            "nothing is offered to save for a proxy"
        );
    }

    #[test]
    fn a_site_sign_in_starts_with_the_saved_user_name_only() {
        saved();

        let view = sign_in_view(&sign_in(false));

        assert_eq!(view.value, "alice");
        assert_eq!(
            view.secret, "",
            "the password is read only when the user signs in"
        );
        assert!(view.detail.contains("saved password"));
    }

    #[test]
    fn a_memory_only_run_offers_to_remember_until_quit() {
        saved();

        let view = sign_in_view(&sign_in(false));

        assert_eq!(view.choice_label, crate::passwords::REMEMBER_SIGN_IN_CHOICE);
    }
}

// passwords-ui (review round 2): written before the fix.
#[cfg(test)]
mod saved_password_tests {
    use std::time::Duration;

    use mercury_password_manager::Interaction;
    use mercury_passwords::{LoginKey, Origin, Password};
    use talaria_core::{BrowserEvent, PageRequest, PageRequestId, TabId};

    use super::*;
    use crate::passwords::tests::{install_deferred, install_fakes, save_login};

    const ORIGIN: &str = "https://example.com";

    fn alice() -> LoginKey {
        LoginKey::http_auth(Origin::parse(ORIGIN).expect("valid"), "", "alice")
    }

    fn controller() -> (Rc<RefCell<BrowserController>>, TabId) {
        let mut controller = BrowserController::default();
        let tab_id = controller.active_tab_id();
        controller.handle_event(
            tab_id,
            BrowserEvent::PageRequested(PageRequest {
                id: PageRequestId::new(3),
                url: format!("{ORIGIN}/private"),
                kind: PageRequestKind::Authentication { for_proxy: false },
                received_at: Duration::ZERO,
            }),
        );
        (Rc::new(RefCell::new(controller)), tab_id)
    }

    #[test]
    fn the_sheet_says_when_the_saved_password_could_not_be_read() {
        let (passwords, _, _) = install_fakes();
        save_login(&passwords, alice(), Password::new("fake".to_owned()));
        // Removed by another program since it was listed.
        passwords
            .worker
            .run(Interaction::Allowed, |store| store.remove(&alice()), |_| {});
        let (controller, tab_id) = controller();

        sign_in_with_saved_password(
            &controller,
            &slint::Weak::default(),
            tab_id,
            PageRequestId::new(3),
            ORIGIN,
            "alice",
        );

        let pending = controller
            .borrow()
            .pending_page_request(tab_id)
            .expect("still waiting");
        assert!(
            sign_in_view(&pending)
                .warning
                .contains(SAVED_PASSWORD_UNREADABLE)
        );
    }

    #[test]
    fn a_list_that_could_not_be_read_is_read_again_on_sign_in() {
        let (passwords, _, _) = install_deferred();
        save_login(&passwords, alice(), Password::new("fake".to_owned()));
        passwords.logins.borrow_mut().clear();
        passwords.list_unavailable.set(true);
        let (controller, tab_id) = controller();

        sign_in_with_saved_password(
            &controller,
            &slint::Weak::default(),
            tab_id,
            PageRequestId::new(3),
            ORIGIN,
            "alice",
        );
        assert_eq!(
            passwords.worker.last_interaction(),
            Some(Interaction::Allowed)
        );
        passwords.worker.run_queued();

        assert!(
            controller.borrow().pending_page_request(tab_id).is_none(),
            "answered with the saved password"
        );
    }
}
