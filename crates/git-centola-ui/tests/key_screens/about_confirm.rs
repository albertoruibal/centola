use super::*;
use crate::common::snapshot_tree;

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

    snapshot_tree(&harness, "about_dialog");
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
