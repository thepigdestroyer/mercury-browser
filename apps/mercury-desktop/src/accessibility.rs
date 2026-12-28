// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

// The shown tab's page, read by assistive technology (lane a11y-1, item 1).
//
// The window's accessibility tree (Slint's) has one node for the page: role `main`, label "Page
// content" (`web-view-focus` in `main-window.slint`). While assistive technology (VoiceOver) is
// attached to the window, the engine builds the shown tab's page tree and the vendored Slint
// backend hangs it from that node (`MercuryPageAccessibility`). This file is the shell around
// that:
//
// - `mercury_a11y::bridge::Bridge` decides, from three facts (technology attached, which tab is
//   shown, which tab was closed), which tab's tree the engine builds and which tree hangs from the
//   page node. It returns commands; this file executes them: the engine is told through
//   `ServoWebView::set_page_accessible`, the window through `set_page_tree`. A tab that is not
//   shown never builds a tree, and the tree of a tab that was switched away is dropped.
// - The tree updates of every tab's web view arrive in the sink installed here, in the order the
//   engine sent them, and only the shown tab's go on to the window
//   (`push_page_update`). The window holds each until its graft is in (`mercury_a11y::graft`).
// - What assistive technology does to the page (press, focus, set a value, scroll) comes back
//   through `on_foreign_action` and goes to the engine; an action that clicks counts as the
//   user's activation of that tab (OD-5), so that a page the user opened with VoiceOver may open
//   a window as it may after a click.
//
// Commands are executed from the engine's pump, where the web views are at hand, never from inside
// a window callback: a callback that arrives while the pump runs would otherwise find the engine
// borrowed. `talaria-core` never sees a tree; no tree or action data is logged (it is the page's).

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::Instant;

use accesskit::{ActionRequest, Role};
use i_slint_backend_winit::MercuryPageAccessibility;
use mercury_a11y::bridge::{Bridge, Command};
use mercury_a11y::graft::PendingUpdates;
use mercury_ui::MainWindow;
use slint::ComponentHandle;
use talaria_core::TabId;
use talaria_servo::{ServoRuntime, ServoWebView};

/// The page node's role and label: what `main-window.slint` gives `web-view-focus`, and what the
/// window looks for. `crates/mercury-ui/tests/a11y_page_node.rs` pins that exactly one such node
/// exists in every state of the window where the page is in the tree. While Orbit covers the page
/// (slice B) the node leaves the tree on purpose; [`page_covered`] stops the tab's tree then and
/// restarts it when the node returns, because the window forgets a graft whose node went away.
pub(crate) const PAGE_ROLE: Role = Role::Main;
pub(crate) const PAGE_LABEL: &str = "Page content";

/// The most actions kept while the engine is busy.
const MAX_QUEUED_ACTIONS: usize = 64;

/// The most nodes one merged page-tree update may hold before a new one starts (EE11): a burst of
/// updates becomes one `accesskit_consumer` pass on the main thread.
const MAX_MERGED_NODES: usize = 4096;

struct Shell {
    bridge: RefCell<Bridge>,
    /// Commands the bridge returned that the engine's pump has not executed yet.
    pending: RefCell<VecDeque<Command>>,
    /// Actions that arrived while the engine was busy (it is, during its own pump); sent by the
    /// next pump, in order. A press that does nothing is the worst failure for a screen reader user.
    actions: RefCell<VecDeque<ActionRequest>>,
    /// Page-tree updates waiting for the next pump, merged per tree (EE11).
    pending_updates: RefCell<PendingUpdates>,
    window: slint::Weak<MainWindow>,
}

thread_local! {
    /// Where the engine's pump finds the shell (like `ENGINE` in `engine.rs`).
    static SHELL: RefCell<Option<Rc<Shell>>> = const { RefCell::new(None) };
}

fn with_shell(work: impl FnOnce(&Rc<Shell>)) {
    let shell = SHELL.with(|slot| slot.borrow().clone());
    if let Some(shell) = shell {
        work(&shell);
    }
}

/// Connects the window to the engine. Call once, after `connect_servo_runtime`.
pub(crate) fn install(window: &MainWindow) {
    let shell = Rc::new(Shell {
        bridge: RefCell::new(Bridge::new()),
        pending: RefCell::new(VecDeque::new()),
        actions: RefCell::new(VecDeque::new()),
        pending_updates: RefCell::new(PendingUpdates::new(MAX_MERGED_NODES)),
        window: window.as_weak(),
    });
    SHELL.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&shell)));

    let slint_window = window.window();
    slint_window.set_page_graft(PAGE_ROLE, PAGE_LABEL);

    let attached = Rc::downgrade(&shell);
    slint_window.on_activation_changed(move |active| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(shell) = attached.upgrade() {
            shell.activation_changed(active);
        }
    });

    let acted = Rc::downgrade(&shell);
    slint_window.on_foreign_action(move |request| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(shell) = acted.upgrade() {
            shell.forward_action(request);
        }
    });

    window.on_orbit_open_changed(move |open| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        page_covered(open);
    });

    let delivered = Rc::downgrade(&shell);
    let installed = crate::engine::with_runtime(|runtime| {
        runtime.set_accessibility_sink(Rc::new(move |tab, update| {
            if let Some(shell) = delivered.upgrade() {
                shell.deliver(tab, update);
            }
        }));
    });
    if !installed {
        log::warn!("page accessibility is off: the engine was not ready to take its sink");
    }
}

/// The engine shows `tab`'s web view now. Call right after `show()`.
pub(crate) fn tab_shown(web_views: &HashMap<TabId, ServoWebView>, tab: TabId) {
    with_shell(|shell| {
        let commands = shell.bridge.borrow_mut().tab_shown(tab.value());
        shell.queue(commands);
        shell.run_pending(web_views, None);
    });
}

/// The engine hides `tab`'s web view. Call right after `hide()`.
pub(crate) fn tab_hidden(web_views: &HashMap<TabId, ServoWebView>, tab: TabId) {
    with_shell(|shell| {
        let commands = shell.bridge.borrow_mut().tab_hidden(tab.value());
        shell.queue(commands);
        shell.run_pending(web_views, None);
    });
}

/// `tab`'s web view is closed or about to be replaced.
pub(crate) fn tab_closed(web_views: &HashMap<TabId, ServoWebView>, tab: TabId) {
    with_shell(|shell| {
        let commands = shell.bridge.borrow_mut().tab_closed(tab.value());
        shell.queue(commands);
        shell.run_pending(web_views, None);
    });
}

/// Orbit covers the page or stops covering it (`main-window.slint`'s `orbit-open-changed`).
/// While it is open the page node is out of the window's tree, so the window forgets the grafted
/// page tree and every later update would be dropped as malformed. The shown tab is deactivated
/// while it is covered and activated again when the node returns: the engine answers with a new
/// full tree, which the window grafts.
pub(crate) fn page_covered(covered: bool) {
    with_shell(|shell| shell.page_covered(covered));
}

/// Executes what the window asked for since the last pump (assistive technology attached or
/// detached). Cheap when there is nothing.
pub(crate) fn run_pending(
    web_views: &HashMap<TabId, ServoWebView>,
    runtime: Option<&ServoRuntime>,
) {
    with_shell(|shell| shell.run_pending(web_views, runtime));
}

impl Shell {
    fn queue(&self, commands: Vec<Command>) {
        self.pending.borrow_mut().extend(commands);
    }

    /// The window's callback: assistive technology attached (`true`) or detached (`false`).
    fn activation_changed(&self, attached: bool) {
        let commands = {
            let mut bridge = self.bridge.borrow_mut();
            if attached {
                bridge.attach()
            } else {
                bridge.detach()
            }
        };
        self.queue(commands);
        // The pump executes them; ask for one, as the window may be covered.
        crate::engine::request_pump();
    }

    /// The page node left (`covered`) or came back: the tab's tree is stopped while it is gone
    /// and restarted (a new full tree) when it returns. The commands run in the next pump.
    fn page_covered(&self, covered: bool) {
        let commands = {
            let mut bridge = self.bridge.borrow_mut();
            if covered {
                bridge.suspend()
            } else {
                bridge.resume()
            }
        };
        if commands.is_empty() {
            return;
        }
        self.queue(commands);
        crate::engine::request_pump();
    }

    /// One update of a tab's page tree, from the engine's delegate. It is merged with the updates
    /// of the same tree that the window has not received yet (a burst is one pass for the
    /// assistive technology), and the pump delivers the result.
    fn deliver(&self, tab: TabId, update: accesskit::TreeUpdate) {
        let Some(update) = self.bridge.borrow_mut().update_from(tab.value(), update) else {
            return;
        };
        self.pending_updates.borrow_mut().push(update);
        crate::engine::request_pump();
    }

    /// Deliver every merged page-tree update, in order.
    fn flush_updates(&self) {
        let window = self.window.upgrade();
        loop {
            // The borrow ends before the update is delivered (a delivery may pump).
            let next = { self.pending_updates.borrow_mut().take() };
            let Some(update) = next else {
                break;
            };
            if let Some(window) = &window {
                window.window().push_page_update(update);
            }
        }
    }

    /// What assistive technology did to a node of the page. Not logged: it may carry text.
    fn forward_action(&self, request: ActionRequest) {
        // OD-5, D6: pressing with VoiceOver is the user's gesture on that page, for a click on a
        // target that is there and enabled (the bridge knows; the engine ignores any other).
        let granted = {
            let bridge = self.bridge.borrow();
            bridge
                .grants_activation(&request)
                .then(|| bridge.active_tab())
                .flatten()
        };
        if let Some(tab) = granted {
            crate::activation::note_user_activation(TabId::new(tab), Instant::now());
        }
        let mut request = Some(request);
        let sent = crate::engine::with_runtime(|runtime| {
            if let Some(request) = request.take() {
                runtime.forward_accessibility_action(request);
            }
        });
        if let (false, Some(request)) = (sent, request) {
            // Kept for the next pump. The queue is bounded: a stuck engine must not grow it.
            let mut actions = self.actions.borrow_mut();
            if actions.len() >= MAX_QUEUED_ACTIONS {
                actions.pop_front();
                log::debug!("accessibility actions are piling up: the oldest was dropped");
            }
            actions.push_back(request);
            drop(actions);
            crate::engine::request_pump();
        }
    }

    /// Executes the queued commands in order. The engine's answer to an activation (the tab's
    /// tree id) goes back to the bridge, and the commands it returns run before the rest.
    /// With `runtime` (the pump has it at hand), the actions kept while the engine was busy are sent
    /// after the commands.
    fn run_pending(
        &self,
        web_views: &HashMap<TabId, ServoWebView>,
        runtime: Option<&ServoRuntime>,
    ) {
        loop {
            let Some(command) = self.pending.borrow_mut().pop_front() else {
                break;
            };
            match command {
                Command::Activate(tab) => {
                    let tree = web_views
                        .get(&TabId::new(tab))
                        .and_then(|web_view| web_view.set_page_accessible(true));
                    let follow_up = self.bridge.borrow_mut().activated(tab, tree);
                    let mut pending = self.pending.borrow_mut();
                    for command in follow_up.into_iter().rev() {
                        pending.push_front(command);
                    }
                }
                Command::Deactivate(tab) => {
                    if let Some(web_view) = web_views.get(&TabId::new(tab)) {
                        // The answer (none) is the tree that is gone.
                        let _gone = web_view.set_page_accessible(false);
                    }
                }
                Command::Graft(tree) => {
                    if let Some(window) = self.window.upgrade() {
                        window.window().set_page_tree(tree);
                    }
                }
            }
        }
        self.flush_updates();
        if let Some(runtime) = runtime {
            let queued: Vec<ActionRequest> = self.actions.borrow_mut().drain(..).collect();
            for request in queued {
                runtime.forward_accessibility_action(request);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use accesskit::{Action, Node, NodeId, Tree, TreeId, TreeUpdate, Uuid};

    use super::*;

    fn test_shell() -> Shell {
        Shell {
            bridge: RefCell::new(Bridge::new()),
            pending: RefCell::new(VecDeque::new()),
            actions: RefCell::new(VecDeque::new()),
            pending_updates: RefCell::new(PendingUpdates::new(MAX_MERGED_NODES)),
            window: slint::Weak::default(),
        }
    }

    fn tree_id(id: u128) -> TreeId {
        TreeId(Uuid::from_u128(id))
    }

    fn action_request(action: Action, target_tree: TreeId, node: u64) -> ActionRequest {
        ActionRequest {
            action,
            target_tree,
            target_node: NodeId(node),
            data: None,
        }
    }

    fn page_update(target_tree: TreeId) -> TreeUpdate {
        let mut root = Node::new(Role::RootWebArea);
        root.set_children(vec![NodeId(1), NodeId(2)]);
        let mut disabled = Node::new(Role::Button);
        disabled.set_disabled();
        TreeUpdate {
            nodes: vec![
                (NodeId(0), root),
                (NodeId(1), Node::new(Role::Button)),
                (NodeId(2), disabled),
            ],
            tree: Some(Tree::new(NodeId(0))),
            tree_id: target_tree,
            focus: NodeId(0),
        }
    }

    #[test]
    fn queued_actions_are_bounded_to_max_queued_actions_dropping_oldest() {
        let shell = test_shell();
        let target_tree = tree_id(10);
        let extra = 12usize;

        for n in 0..(MAX_QUEUED_ACTIONS + extra) {
            shell.forward_action(action_request(Action::Focus, target_tree, n as u64));
        }

        let actions = shell.actions.borrow();
        assert_eq!(actions.len(), MAX_QUEUED_ACTIONS);
        let retained: Vec<NodeId> = actions.iter().map(|req| req.target_node).collect();
        let expected: Vec<NodeId> = (extra..(MAX_QUEUED_ACTIONS + extra))
            .map(|n| NodeId(n as u64))
            .collect();
        assert_eq!(retained, expected);
    }

    #[test]
    fn page_covered_queues_suspend_and_resume_commands_only_when_attached() {
        let shell = test_shell();
        let tab = 7u64;

        // While detached and without an active tab, covering or uncovering queues nothing.
        shell.page_covered(true);
        shell.page_covered(false);
        assert!(shell.pending.borrow().is_empty());

        // Attach assistive technology and activate tab 7.
        {
            let mut bridge = shell.bridge.borrow_mut();
            let _ = bridge.tab_shown(tab);
            let _ = bridge.attach();
            let _ = bridge.activated(tab, Some(tree_id(70)));
        }

        // Covering suspends the active tab and clears its graft; a second cover is a no-op.
        shell.page_covered(true);
        let queued: Vec<Command> = shell.pending.borrow_mut().drain(..).collect();
        assert_eq!(queued, [Command::Deactivate(tab), Command::Graft(None)]);
        assert_eq!(shell.bridge.borrow().active_tab(), None);
        assert_eq!(shell.bridge.borrow().shown_tab(), Some(tab));

        shell.page_covered(true);
        assert!(shell.pending.borrow().is_empty());

        // Uncovering resumes by re-activating the shown tab from scratch.
        shell.page_covered(false);
        let queued: Vec<Command> = shell.pending.borrow_mut().drain(..).collect();
        assert_eq!(queued, [Command::Activate(tab)]);
        assert_eq!(shell.bridge.borrow().active_tab(), Some(tab));

        // Once assistive technology detaches, uncovering does not restart the tab.
        let _ = shell.bridge.borrow_mut().detach();
        shell.page_covered(false);
        assert!(shell.pending.borrow().is_empty());
    }

    #[test]
    fn forward_action_notes_user_activation_only_when_bridge_grants_activation() {
        let shell = test_shell();
        let tab = TabId::new(91_001);
        let document_tree = tree_id(92);
        crate::activation::forget_tab(tab);

        {
            let mut bridge = shell.bridge.borrow_mut();
            let _ = bridge.attach();
            let _ = bridge.tab_shown(tab.value());
            let _ = bridge.activated(tab.value(), Some(tree_id(91)));
        }
        shell.deliver(tab, page_update(document_tree));
        assert!(shell.pending_updates.borrow_mut().take().is_some());

        // A non-activating action (Focus) on an enabled node is queued without granting activation.
        shell.forward_action(action_request(Action::Focus, document_tree, 1));
        assert!(!crate::activation::has_user_activation(tab, Instant::now()));
        assert_eq!(shell.actions.borrow().len(), 1);

        // A click on a disabled node is queued without granting activation.
        shell.forward_action(action_request(Action::Click, document_tree, 2));
        assert!(!crate::activation::has_user_activation(tab, Instant::now()));
        assert_eq!(shell.actions.borrow().len(), 2);

        // A click on an enabled node of the active page grants user activation and is queued.
        shell.forward_action(action_request(Action::Click, document_tree, 1));
        assert!(crate::activation::consume_user_activation(
            tab,
            Instant::now()
        ));
        assert_eq!(shell.actions.borrow().len(), 3);

        crate::activation::forget_tab(tab);
    }
}
