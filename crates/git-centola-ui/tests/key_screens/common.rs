use super::*;

pub(crate) fn accessibility_tree(node: &egui_kittest::Node<'_>) -> Value {
    let accesskit = node.accesskit_node();
    let mut tree = serde_json::Map::new();
    tree.insert("role".to_owned(), json!(format!("{:?}", accesskit.role())));
    if let Some(label) = accesskit.label() {
        tree.insert("label".to_owned(), json!(label));
    }
    if let Some(value) = accesskit.value() {
        tree.insert("value".to_owned(), json!(value));
    }
    let children: Vec<Value> = node
        .children()
        .map(|child| accessibility_tree(&child))
        .collect();
    if !children.is_empty() {
        tree.insert("children".to_owned(), Value::Array(children));
    }
    Value::Object(tree)
}

pub(crate) fn snapshot_tree<State>(harness: &Harness<'_, State>, name: &str) {
    let tree = accessibility_tree(&harness.root());
    insta::assert_json_snapshot!(name, tree);
}

pub(crate) fn assert_role_focused<State>(
    harness: &Harness<'_, State>,
    role: egui::accesskit::Role,
) {
    let node = harness.get_by_role(role);
    assert!(
        node.is_focused(),
        "expected a {role:?} widget to have keyboard focus"
    );
}
