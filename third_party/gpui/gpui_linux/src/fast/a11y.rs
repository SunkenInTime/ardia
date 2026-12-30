use accesskit::{Role, TreeUpdate};

pub(crate) fn for_at_spi(mut update: TreeUpdate) -> TreeUpdate {
    for (_, node) in &mut update.nodes {
        if node.role() == Role::Button
            && node.description().is_none()
            && node.numeric_value().is_none()
            && let Some(value) = node.value()
            && !value.is_empty()
            && node.label() != Some(value)
        {
            node.set_description(value.to_owned());
        }
    }
    update
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::{Action, ActionHandler, ActionRequest, Node, NodeId, TreeId, TreeInfo};
    use accesskit_atspi_common::{
        Adapter, AdapterCallback, AppContext, Event, FullNodeId, InterfaceSet, WindowBounds,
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

    fn button(label: &str, value: &str) -> Node {
        let mut node = Node::new(Role::Button);
        node.set_label(label);
        node.set_value(value);
        node.add_action(Action::Click);
        node
    }

    fn tree(control: Node) -> TreeUpdate {
        let mut root = Node::new(Role::Window);
        root.set_children(vec![NodeId(2)]);
        TreeUpdate {
            nodes: vec![(NodeId(1), root), (NodeId(2), control)],
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(2),
        }
    }

    #[test]
    fn at_spi_reports_closed_popup_choices_as_they_change() {
        for (label, choices) in [
            (
                "Memory Saver",
                &[
                    "Moderate",
                    "Balanced (recommended)",
                    "Maximum",
                    "Custom",
                    "Off",
                ][..],
            ),
            (
                "Sleep tabs unused for",
                &["1 hour", "Never", "4 hours", "12 hours", "1 day"],
            ),
            ("Language", &["English", "简体中文", ""]),
        ] {
            let mut adapter = Adapter::new(
                &AppContext::new(None),
                Silent,
                for_at_spi(tree(button(label, choices[0]))),
                true,
                WindowBounds::default(),
                Silent,
            );
            let root = adapter.platform_node(adapter.root_id());
            let id = root.child_at_index(0).unwrap().unwrap();
            let popup = adapter.platform_node(id);
            for (index, choice) in choices.iter().enumerate() {
                if index > 0 {
                    adapter.update(for_at_spi(TreeUpdate {
                        nodes: vec![(NodeId(2), button(label, choice))],
                        tree: None,
                        tree_id: TreeId::ROOT,
                        focus: NodeId(2),
                    }));
                }
                assert_eq!(popup.role().unwrap(), accesskit_atspi_common::Role::Button);
                assert_eq!(popup.name().unwrap(), label);
                assert_eq!(popup.description().unwrap(), *choice, "{label}");
                assert_eq!(popup.n_actions().unwrap(), 1);
                assert_eq!(popup.action_name(0).unwrap(), "click");
            }
        }
    }

    #[test]
    fn button_values_do_not_replace_help_or_repeat_names_or_describe_other_roles() {
        let mut described = button("Profile", "Work");
        described.set_description("Manage profiles");
        let mut input = Node::new(Role::TextInput);
        input.set_value("typed text");
        let mut numeric = button("Zoom", "100%");
        numeric.set_numeric_value(100.);
        for node in [
            described,
            input,
            numeric,
            button("Menu", "Menu"),
            button("Edit Address", ""),
        ] {
            let original = tree(node);
            assert_eq!(for_at_spi(original.clone()).nodes, original.nodes);
        }
    }
}
