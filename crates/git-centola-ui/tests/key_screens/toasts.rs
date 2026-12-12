use super::*;
use crate::common::snapshot_tree;

#[test]
fn snapshots_toasts_in_every_severity() {
    let mut toasts = Toasts::default();
    toasts.push("Fetched 12 refs", ToastKind::Info, 0.0);
    toasts.push("Commit created", ToastKind::Success, 0.0);
    toasts.push("Push rejected by the remote", ToastKind::Error, 0.0);
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, toasts: &mut Toasts| {
            toasts.show(ui);
        },
        toasts,
    );
    harness.run();

    snapshot_tree(&harness, "toasts");
}
