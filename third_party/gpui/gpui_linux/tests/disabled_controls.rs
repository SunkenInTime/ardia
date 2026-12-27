#![cfg(any(target_os = "linux", target_os = "freebsd"))]

use accesskit::{
    Action, ActionHandler, ActionRequest, Node, NodeId, Role, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use accesskit_atspi_common::{
    Adapter, AdapterCallback, AppContext, Event, FullNodeId, InterfaceSet, State, StateSet,
    WindowBounds,
};

struct Silent;

impl AdapterCallback for Silent {
    fn register_interfaces(&self, _: &Adapter, _: FullNodeId, _: InterfaceSet) {}
    fn unregister_interfaces(&self, _: &Adapter, _: FullNodeId, _: InterfaceSet) {}
    fn emit_event(&self, _: &Adapter, _: Event) {}
}

impl ActionHandler for Silent {
    fn do_action(&mut self, _: ActionRequest) {}
}

fn states(role: Role, disabled: bool) -> StateSet {
    let (window, control) = (NodeId(1), NodeId(2));
    let mut root = Node::new(Role::Window);
    root.set_children(vec![control]);
    let mut node = Node::new(role);
    node.set_label("Reset all…");
    node.add_action(Action::Focus);
    if matches!(role, Role::CheckBox | Role::RadioButton | Role::Switch) {
        node.set_toggled(Toggled::False);
    }
    if disabled {
        node.set_disabled();
    }
    let adapter = Adapter::new(
        &AppContext::new(None),
        Silent,
        TreeUpdate {
            nodes: vec![(window, root), (control, node)],
            tree: Some(TreeInfo::new(window)),
            tree_id: TreeId::ROOT,
            focus: window,
        },
        true,
        WindowBounds::default(),
        Silent,
    );
    let root = adapter.platform_node(adapter.root_id());
    let child = root
        .child_at_index(0)
        .expect("the window answers")
        .expect("the window holds the control");
    adapter.platform_node(child).state()
}

#[test]
fn at_spi_reads_a_disabled_control_as_neither_enabled_nor_sensitive() {
    for role in [
        Role::Button,
        Role::CheckBox,
        Role::Link,
        Role::MenuItem,
        Role::RadioButton,
        Role::Slider,
        Role::Switch,
        Role::Tab,
        Role::TextInput,
    ] {
        let enabled = states(role, false);
        assert!(
            enabled.contains(State::Enabled) && enabled.contains(State::Sensitive),
            "{role:?} works: {enabled:?}"
        );
        let disabled = states(role, true);
        assert!(
            !disabled.contains(State::Enabled) && !disabled.contains(State::Sensitive),
            "{role:?} is disabled: {disabled:?}"
        );
        assert!(disabled.contains(State::Showing), "{role:?}: {disabled:?}");
    }
}
