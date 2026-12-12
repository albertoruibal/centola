use super::*;
use crate::common::snapshot_tree;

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
