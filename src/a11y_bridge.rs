//! Platform-independent half of the AccessKit wiring.
//!
//! GPUI hands each window its `A11yCallbacks` once (`a11y_init`) and then
//! pushes tree updates (`a11y_tree_update`). The platform adapter is created
//! from the callbacks and pulls the initial tree itself when a client
//! activates it, so updates that arrive before the adapter exists, or while it
//! is inactive, are dropped rather than buffered: the activation callback
//! always returns GPUI's current tree.

use std::cell::RefCell;

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};

/// The AccessKit adapter a platform window owns.
pub(crate) trait A11yAdapter {
    /// Applies `update` if a client has activated the adapter, raising any
    /// platform notifications it produces.
    fn update_if_active(&mut self, update: TreeUpdate);
}

/// Forwards `request_initial_tree` to GPUI's activation callback.
pub(crate) struct Activation(pub(crate) Box<dyn Fn() -> Option<TreeUpdate> + Send>);

impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        (self.0)()
    }
}

/// Forwards action requests to GPUI's action callback.
pub(crate) struct Action(pub(crate) Box<dyn Fn(ActionRequest) + Send>);

impl ActionHandler for Action {
    fn do_action(&mut self, request: ActionRequest) {
        (self.0)(request);
    }
}

/// Forwards deactivation to GPUI's deactivation callback.
pub(crate) struct Deactivation(pub(crate) Box<dyn Fn() + Send>);

impl DeactivationHandler for Deactivation {
    fn deactivate_accessibility(&mut self) {
        (self.0)();
    }
}

/// GPUI's callbacks, wrapped as AccessKit handlers for an adapter to own.
pub(crate) struct Handlers {
    pub(crate) activation: Activation,
    pub(crate) action: Action,
    pub(crate) deactivation: Deactivation,
}

impl From<gpui::A11yCallbacks> for Handlers {
    fn from(callbacks: gpui::A11yCallbacks) -> Self {
        Self {
            activation: Activation(callbacks.activation),
            action: Action(callbacks.action),
            deactivation: Deactivation(callbacks.deactivation),
        }
    }
}

/// Holds a window's adapter once `a11y_init` has created it.
pub(crate) struct A11yBridge<A> {
    adapter: RefCell<Option<A>>,
}

impl<A: A11yAdapter> A11yBridge<A> {
    pub(crate) fn new() -> Self {
        Self {
            adapter: RefCell::new(None),
        }
    }

    /// Creates the adapter from GPUI's callbacks. A failed creation leaves
    /// the window without accessibility and logs why.
    pub(crate) fn init(
        &self,
        callbacks: gpui::A11yCallbacks,
        create: impl FnOnce(Handlers) -> Result<A, String>,
    ) {
        match create(callbacks.into()) {
            Ok(adapter) => *self.adapter.borrow_mut() = Some(adapter),
            Err(error) => log::error!("accessibility adapter unavailable: {error}"),
        }
    }

    /// Hands `update` to the adapter; dropped if there is none yet.
    pub(crate) fn tree_update(&self, update: TreeUpdate) {
        if let Some(adapter) = self.adapter.borrow_mut().as_mut() {
            adapter.update_if_active(update);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::{Node, NodeId, Role, Tree, TreeId};
    use std::sync::{Arc, Mutex};

    /// Behaves like the AccessKit platform adapters: inactive until a client
    /// asks for the tree, which it then pulls from the activation handler.
    struct FakeAdapter {
        handlers: Handlers,
        active: bool,
        applied: Arc<Mutex<Vec<TreeUpdate>>>,
    }

    impl FakeAdapter {
        fn activate(&mut self) {
            if let Some(initial) = self.handlers.activation.request_initial_tree() {
                self.applied.lock().unwrap().push(initial);
                self.active = true;
            }
        }

        fn deactivate(&mut self) {
            self.active = false;
            self.handlers.deactivation.deactivate_accessibility();
        }

        fn client_action(&mut self, request: ActionRequest) {
            self.handlers.action.do_action(request);
        }
    }

    impl A11yAdapter for FakeAdapter {
        fn update_if_active(&mut self, update: TreeUpdate) {
            if self.active {
                self.applied.lock().unwrap().push(update);
            }
        }
    }

    /// What GPUI's callbacks observed, plus the tree GPUI would currently
    /// return on activation.
    #[derive(Default)]
    struct Gpui {
        current: Mutex<Option<TreeUpdate>>,
        actions: Mutex<Vec<ActionRequest>>,
        deactivations: Mutex<usize>,
    }

    fn callbacks(gpui: &Arc<Gpui>) -> gpui::A11yCallbacks {
        let (a, b, c) = (gpui.clone(), gpui.clone(), gpui.clone());
        gpui::A11yCallbacks {
            activation: Box::new(move || a.current.lock().unwrap().clone()),
            action: Box::new(move |request| b.actions.lock().unwrap().push(request)),
            deactivation: Box::new(move || *c.deactivations.lock().unwrap() += 1),
        }
    }

    fn tree(label: &str) -> TreeUpdate {
        let mut root = Node::new(Role::Window);
        root.set_children(vec![NodeId(7)]);
        let mut button = Node::new(Role::Button);
        button.set_label(label);
        button.set_author_id("submit-button");
        TreeUpdate {
            nodes: vec![(NodeId(1), root), (NodeId(7), button)],
            tree: Some(Tree::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        }
    }

    fn setup() -> (
        Arc<Gpui>,
        A11yBridge<FakeAdapter>,
        Arc<Mutex<Vec<TreeUpdate>>>,
    ) {
        let gpui = Arc::new(Gpui::default());
        let applied = Arc::new(Mutex::new(Vec::new()));
        let bridge = A11yBridge::new();
        let sink = applied.clone();
        bridge.init(callbacks(&gpui), |handlers| {
            Ok(FakeAdapter {
                handlers,
                active: false,
                applied: sink,
            })
        });
        (gpui, bridge, applied)
    }

    fn with_adapter(bridge: &A11yBridge<FakeAdapter>, f: impl FnOnce(&mut FakeAdapter)) {
        f(bridge
            .adapter
            .borrow_mut()
            .as_mut()
            .expect("adapter created"));
    }

    fn labels(applied: &Mutex<Vec<TreeUpdate>>) -> Vec<String> {
        applied
            .lock()
            .unwrap()
            .iter()
            .map(|u| u.nodes[1].1.label().unwrap_or_default().to_string())
            .collect()
    }

    #[test]
    fn updates_before_init_are_dropped_without_panicking() {
        let bridge: A11yBridge<FakeAdapter> = A11yBridge::new();
        bridge.tree_update(tree("ignored"));
        assert!(bridge.adapter.borrow().is_none());
    }

    #[test]
    fn failed_adapter_creation_leaves_updates_harmless() {
        let gpui = Arc::new(Gpui::default());
        let bridge: A11yBridge<FakeAdapter> = A11yBridge::new();
        bridge.init(callbacks(&gpui), |_| Err("no activity".into()));
        bridge.tree_update(tree("ignored"));
        assert!(bridge.adapter.borrow().is_none());
    }

    #[test]
    fn updates_before_activation_are_not_applied_and_activation_pulls_latest_tree() {
        let (gpui, bridge, applied) = setup();
        bridge.tree_update(tree("first"));
        *gpui.current.lock().unwrap() = Some(tree("latest"));
        bridge.tree_update(tree("latest"));
        assert!(applied.lock().unwrap().is_empty());

        with_adapter(&bridge, FakeAdapter::activate);
        assert_eq!(labels(&applied), ["latest"]);
    }

    #[test]
    fn activation_without_a_tree_keeps_adapter_inactive() {
        let (_gpui, bridge, applied) = setup();
        with_adapter(&bridge, FakeAdapter::activate);
        bridge.tree_update(tree("dropped"));
        assert!(applied.lock().unwrap().is_empty());
    }

    #[test]
    fn updates_after_activation_are_forwarded_in_order() {
        let (gpui, bridge, applied) = setup();
        *gpui.current.lock().unwrap() = Some(tree("initial"));
        with_adapter(&bridge, FakeAdapter::activate);
        bridge.tree_update(tree("second"));
        bridge.tree_update(tree("third"));
        assert_eq!(labels(&applied), ["initial", "second", "third"]);
    }

    #[test]
    fn author_ids_labels_and_node_ids_pass_through_unchanged() {
        let (gpui, bridge, applied) = setup();
        *gpui.current.lock().unwrap() = Some(tree("initial"));
        with_adapter(&bridge, FakeAdapter::activate);
        bridge.tree_update(tree("Submit"));
        let applied = applied.lock().unwrap();
        let (id, node) = &applied[1].nodes[1];
        assert_eq!(*id, NodeId(7));
        assert_eq!(node.role(), Role::Button);
        assert_eq!(node.label(), Some("Submit"));
        assert_eq!(node.author_id(), Some("submit-button"));
        assert_eq!(applied[1].tree.as_ref().map(|t| t.root), Some(NodeId(1)));
    }

    #[test]
    fn client_actions_reach_gpui_with_target_and_action() {
        let (gpui, bridge, _applied) = setup();
        with_adapter(&bridge, |adapter| {
            adapter.client_action(ActionRequest {
                action: accesskit::Action::Click,
                target_tree: TreeId::ROOT,
                target_node: NodeId(7),
                data: None,
            });
            adapter.client_action(ActionRequest {
                action: accesskit::Action::Focus,
                target_tree: TreeId::ROOT,
                target_node: NodeId(1),
                data: None,
            });
        });
        let actions = gpui.actions.lock().unwrap();
        let seen: Vec<_> = actions.iter().map(|r| (r.action, r.target_node)).collect();
        assert_eq!(
            seen,
            [
                (accesskit::Action::Click, NodeId(7)),
                (accesskit::Action::Focus, NodeId(1))
            ]
        );
    }

    #[test]
    fn deactivation_reaches_gpui_and_stops_forwarding() {
        let (gpui, bridge, applied) = setup();
        *gpui.current.lock().unwrap() = Some(tree("initial"));
        with_adapter(&bridge, FakeAdapter::activate);
        with_adapter(&bridge, FakeAdapter::deactivate);
        bridge.tree_update(tree("dropped"));
        assert_eq!(*gpui.deactivations.lock().unwrap(), 1);
        assert_eq!(labels(&applied), ["initial"]);
    }
}
