use super::*;

#[test]
fn settings_comment_prefix_field_updates_the_saved_patch() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.tab = Some(git_centola_ui::dialogs::settings::SettingsTab::Reviewer);
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    let inputs: Vec<_> = harness
        .get_all_by_role(egui::accesskit::Role::TextInput)
        .collect();
    assert!(!inputs.is_empty(), "expected review text fields");
    let prefix = inputs.last().expect("prefix field");
    prefix.focus();
    prefix.type_text("[AI] ");
    harness.run();

    harness.get_by_label("Save").click();
    harness.run();

    let [DialogAction::UpdateSettings { patch }] = harness.state().1.as_slice() else {
        panic!("expected one settings patch");
    };
    assert_eq!(
        patch
            .review
            .as_ref()
            .and_then(|review| review.comment_prefix.as_deref()),
        Some("[AI] ")
    );
}
