use super::*;

fn regression_double_click_at<State>(harness: &mut Harness<'_, State>, pos: egui::Pos2) {
    for _ in 0..2 {
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
    }
    harness.step();
    harness.run();
}

#[test]
fn regression_diff_dialog_maximizes_and_restores_on_title_bar_double_click() {
    let mut dialog = DiffDialog::default();
    dialog.start_loading("src/main.rs".to_owned(), "Working tree".to_owned());
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut DiffDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let before = harness.get_by_role(egui::accesskit::Role::Window).rect();
    let title = harness.get_by_label("Working tree").rect().center();
    regression_double_click_at(&mut harness, title);

    let content = harness.ctx.content_rect();
    let maximized = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        maximized.width() > before.width() && maximized.height() > before.height(),
        "diff dialog did not maximize: {before:?} -> {maximized:?}"
    );
    assert!(
        (maximized.left() - content.left()).abs() < 1.0
            && (maximized.top() - content.top()).abs() < 1.0
            && (maximized.right() - content.right()).abs() < 1.0
            && (maximized.bottom() - content.bottom()).abs() < 1.0,
        "diff dialog did not fill the content area: content={content:?} maximized={maximized:?}"
    );

    let title = harness.get_by_label("Working tree").rect().center();
    regression_double_click_at(&mut harness, title);
    let restored = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        (restored.left() - before.left()).abs() < 1.0
            && (restored.top() - before.top()).abs() < 1.0
            && (restored.right() - before.right()).abs() < 1.0
            && (restored.bottom() - before.bottom()).abs() < 1.0,
        "diff dialog did not restore: before={before:?} restored={restored:?}"
    );
}

#[test]
fn regression_commit_dialog_maximizes_on_title_bar_double_click() {
    let mut dialog = CommitDialog::default();
    dialog.open(
        None,
        vec![StatusFile {
            path: "src/main.rs".to_owned(),
            old_path: None,
            status: StatusEntry {
                index: ' ',
                worktree: 'M',
            },
            additions: 0,
            deletions: 0,
            binary: false,
        }],
    );
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut CommitDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    let before = harness.get_by_role(egui::accesskit::Role::Window).rect();
    let title = harness.get_by_label("Create commit").rect().center();
    regression_double_click_at(&mut harness, title);

    let content = harness.ctx.content_rect();
    let maximized = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        maximized.width() > before.width() && maximized.height() > before.height(),
        "commit dialog did not maximize: {before:?} -> {maximized:?}"
    );
    assert!(
        (maximized.left() - content.left()).abs() < 1.0
            && (maximized.top() - content.top()).abs() < 1.0
            && (maximized.right() - content.right()).abs() < 1.0
            && (maximized.bottom() - content.bottom()).abs() < 1.0,
        "commit dialog did not fill the content area: content={content:?} maximized={maximized:?}"
    );

    let title = harness.get_by_label("Create commit").rect().center();
    regression_double_click_at(&mut harness, title);
    let restored = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        (restored.left() - before.left()).abs() < 1.0
            && (restored.top() - before.top()).abs() < 1.0
            && (restored.right() - before.right()).abs() < 1.0
            && (restored.bottom() - before.bottom()).abs() < 1.0,
        "commit dialog did not restore: before={before:?} restored={restored:?}"
    );
}

#[test]
fn regression_conflict_dialog_maximizes_on_title_bar_double_click() {
    let mut dialog = ConflictDialog::default();
    dialog.start("src/main.rs".to_owned());
    dialog.load(ConflictSides {
        path: "src/main.rs".to_owned(),
        base: None,
        ours: Some("let value = ours;\n".to_owned()),
        theirs: Some("let value = theirs;\n".to_owned()),
        result: "<<<<<<< HEAD\nlet value = ours;\n=======\nlet value = theirs;\n>>>>>>> branch\n"
            .to_owned(),
        binary: false,
    });
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let before = harness.get_by_role(egui::accesskit::Role::Window).rect();
    let title = egui::pos2(before.left() + 120.0, before.top() + 24.0);
    regression_double_click_at(&mut harness, title);

    let content = harness.ctx.content_rect();
    let maximized = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        maximized.width() > before.width() && maximized.height() > before.height(),
        "conflict dialog did not maximize: {before:?} -> {maximized:?}"
    );
    assert!(
        (maximized.left() - content.left()).abs() < 1.0
            && (maximized.top() - content.top()).abs() < 1.0
            && (maximized.right() - content.right()).abs() < 1.0
            && (maximized.bottom() - content.bottom()).abs() < 1.0,
        "conflict dialog did not fill the content area: content={content:?} maximized={maximized:?}"
    );

    let title = egui::pos2(maximized.left() + 120.0, maximized.top() + 24.0);
    regression_double_click_at(&mut harness, title);
    let restored = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        (restored.left() - before.left()).abs() < 1.0
            && (restored.top() - before.top()).abs() < 1.0
            && (restored.right() - before.right()).abs() < 1.0
            && (restored.bottom() - before.bottom()).abs() < 1.0,
        "conflict dialog did not restore: before={before:?} restored={restored:?}"
    );
}

#[test]
fn regression_compare_dialog_maximizes_on_title_bar_double_click() {
    let mut dialog = CompareDialog::default();
    dialog.start("main".to_owned(), "feature".to_owned());
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut CompareDialog| {
                dialog.show(ui.ctx(), false);
            },
            dialog,
        );
    harness.run();

    let before = harness.get_by_role(egui::accesskit::Role::Window).rect();
    let title = egui::pos2(before.left() + 120.0, before.top() + 24.0);
    regression_double_click_at(&mut harness, title);

    let content = harness.ctx.content_rect();
    let maximized = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        maximized.width() > before.width() && maximized.height() > before.height(),
        "compare dialog did not maximize: {before:?} -> {maximized:?}"
    );
    assert!(
        (maximized.left() - content.left()).abs() < 1.0
            && (maximized.top() - content.top()).abs() < 1.0
            && (maximized.right() - content.right()).abs() < 1.0
            && (maximized.bottom() - content.bottom()).abs() < 1.0,
        "compare dialog did not fill the content area: content={content:?} maximized={maximized:?}"
    );

    let title = egui::pos2(maximized.left() + 120.0, maximized.top() + 24.0);
    regression_double_click_at(&mut harness, title);
    let restored = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        (restored.left() - before.left()).abs() < 1.0
            && (restored.top() - before.top()).abs() < 1.0
            && (restored.right() - before.right()).abs() < 1.0
            && (restored.bottom() - before.bottom()).abs() < 1.0,
        "compare dialog did not restore: before={before:?} restored={restored:?}"
    );
}
