use super::*;
use crate::common::{assert_role_focused, snapshot_tree};

#[test]
fn focuses_the_branch_name_when_opened() {
    let mut dialog = NameDialog::default();
    dialog.start(NameMode::Branch, "0123456789abcdef".to_owned());
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, dialog: &mut NameDialog| {
            dialog.show(ui.ctx());
        },
        dialog,
    );
    harness.run();

    assert_role_focused(&harness, egui::accesskit::Role::TextInput);
}

#[test]
fn does_not_keep_focusing_the_name_field() {
    let mut dialog = NameDialog::default();
    dialog.start(NameMode::Branch, "0123456789abcdef".to_owned());
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, dialog: &mut NameDialog| {
            dialog.show(ui.ctx());
        },
        dialog,
    );
    harness.run();

    harness.get_by_label("Cancel").focus();
    harness.run();

    assert!(
        !harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .is_focused(),
        "the name field should not keep stealing focus"
    );
}

#[test]
fn snapshots_the_name_screen() {
    let mut dialog = NameDialog::default();
    dialog.start(NameMode::Branch, "0123456789abcdef".to_owned());
    dialog.name = "feature/login".to_owned();
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, dialog: &mut NameDialog| {
            dialog.show(ui.ctx());
        },
        dialog,
    );
    harness.run();

    snapshot_tree(&harness, "name_dialog");
}
