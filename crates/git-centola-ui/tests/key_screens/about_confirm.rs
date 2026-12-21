use super::*;
use crate::common::snapshot_tree;

fn redact_platform_values(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(text)) = map.get_mut("value")
                && let Some((prefix, date)) = text.rsplit_once("Build date ")
                && is_date(date)
            {
                *text = format!("{prefix}Build date <DATE>");
            }
            if let Some(Value::String(text)) = map.get_mut("value") {
                *text = text.replace('⌘', "Ctrl");
            }
            for child in map.values_mut() {
                redact_platform_values(child);
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_platform_values(item);
            }
        }
        _ => {}
    }
}

fn is_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
}

#[test]
fn snapshots_the_about_screen() {
    let mut dialog = AboutDialog::default();
    dialog.start();
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_fit_contents()
        .build_ui_state(
            |ui, dialog: &mut AboutDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let mut tree = super::common::accessibility_tree(&harness.root());
    redact_platform_values(&mut tree);
    insta::assert_json_snapshot!("about_dialog", tree);
    harness.get_by_label("Close").click();
    harness.run();
    assert!(!harness.state().open);
}

#[test]
fn snapshots_the_confirmation_screen_and_emits_the_action() {
    let mut dialog = ConfirmDialog::default();
    dialog.ask(
        "Delete branch?",
        "The branch and its unmerged commits will be removed.",
        "Delete",
        true,
        Some("This cannot be undone.".to_owned()),
        ConfirmIntent::DeleteBranch {
            name: "feature".to_owned(),
            force: true,
            remote: false,
        },
    );
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut (ConfirmDialog, Vec<DialogAction>)| {
            state.1.extend(state.0.show(ui.ctx()));
        },
        (dialog, Vec::new()),
    );
    harness.run();

    snapshot_tree(&harness, "confirm_dialog");
    harness.get_by_label("Delete").click();
    harness.run();
    assert!(!harness.state().0.open);
    assert!(matches!(
        harness.state().1.as_slice(),
        [DialogAction::Confirm(ConfirmIntent::DeleteBranch { name, force, .. })]
            if name == "feature" && *force
    ));
}

#[test]
fn about_page_renders_inline_without_a_close_dialog_button() {
    let dialog = AboutDialog::default();
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut AboutDialog| {
                dialog.show_page(ui);
            },
            dialog,
        );
    harness.run();

    assert!(harness.query_by_label("Features").is_some());
    assert!(harness.query_by_label("Agents").is_some());
    assert!(harness.query_by_label("Keyboard shortcuts").is_some());
    assert!(harness.query_by_label("Close").is_none());
}
