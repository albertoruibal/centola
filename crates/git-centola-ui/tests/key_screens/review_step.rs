use super::*;

pub(crate) fn review_prompt(text: String) -> ReviewPromptStep {
    ReviewPromptStep {
        batch_index: 1,
        step: 1,
        text: "{}".to_owned(),
        chars: text.chars().count() as u32,
        truncated: false,
        duration_ms: 10,
        started_at_ms: 0,
        prompt_tokens: None,
        completion_tokens: Some(10),
        usage_estimated: false,
        nudges: 0,
        segments: vec![ReviewOutputSegment {
            kind: ReviewOutputKind::Content,
            text,
        }],
        error: None,
    }
}

#[test]
fn review_step_dialog_keeps_its_footer_at_the_bottom_right_while_loading() {
    let mut dialog = ReviewStepDialog::default();
    let loaded = review_prompt(
        (0..40)
            .map(|index| format!("line {index} of model output"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    dialog.open("job-1", &loaded, ReviewStepContent::Output);
    dialog.load("job-1", loaded);
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut ReviewStepDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    harness.state_mut().open(
        "job-2",
        &review_prompt("x".to_owned()),
        ReviewStepContent::Output,
    );
    harness.run();

    let area = |harness: &Harness<'_, ReviewStepDialog>| {
        harness
            .ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("review-step-dialog")))
            .expect("review step dialog area")
    };
    let area = area(&harness);
    let close = harness.get_by_label("Close").rect();
    assert!((area.right() - close.right()).abs() <= 24.0);
    assert!((area.bottom() - close.bottom()).abs() <= 24.0);
}

#[test]
fn review_step_dialog_wraps_long_model_output() {
    let loaded = review_prompt("wrapmarker".repeat(300));
    let mut dialog = ReviewStepDialog::default();
    dialog.open("job-1", &loaded, ReviewStepContent::Output);
    dialog.load("job-1", loaded);
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut ReviewStepDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let output = harness.get_by_label_contains("wrapmarker").rect();
    assert!(
        output.width() <= 960.0,
        "model output should wrap inside the viewer, got width {}",
        output.width()
    );
    assert!(
        output.height() > 30.0,
        "a wrapped long line should span several text rows, got height {}",
        output.height()
    );
}
