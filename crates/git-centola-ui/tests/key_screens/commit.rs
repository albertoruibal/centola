use super::*;

#[test]
fn commit_dialog_stays_the_same_size_across_frames() {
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
    dialog.load_diff(
        "src/main.rs".to_owned(),
        "diff --git a/src/main.rs b/src/main.rs\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1 @@\n-old\n+new\n"
            .to_owned(),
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

    let area = |harness: &Harness<'_, CommitDialog>| {
        harness
            .ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("commit-dialog")))
            .expect("commit dialog area")
    };
    let first = area(&harness);
    for _ in 0..5 {
        harness.run();
    }
    assert_eq!(area(&harness), first);
}

#[test]
fn commit_dialog_hides_generate_with_ai_when_disabled() {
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
                dialog.show(ui.ctx(), false);
            },
            dialog,
        );
    harness.run();

    assert!(harness.query_by_label("Generate with AI").is_none());
}

#[test]
fn commit_dialog_generate_button_aligns_to_right_edge() {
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

    let window = harness
        .ctx
        .memory(|memory| memory.area_rect(egui::Id::unique("commit-dialog")))
        .expect("commit dialog area");
    let generate = harness.get_by_label("Generate with AI").rect();
    let select_all = harness.get_by_label("Select all").rect();
    assert!(
        generate.right() > window.right() - 40.0,
        "generate button is not aligned to the right edge: window={window:?} generate={generate:?}"
    );
    assert!(
        generate.left() > select_all.right(),
        "generate button overlaps the left controls: select_all={select_all:?} generate={generate:?}"
    );
}

#[test]
fn commit_dialog_ellipsizes_long_paths_on_the_left() {
    let mut dialog = CommitDialog::default();
    dialog.open(
        None,
        vec![StatusFile {
            path: "src/a/very/long/nested/directory/structure/main.rs".to_owned(),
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
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut CommitDialog| {
                dialog.show(ui.ctx(), false);
            },
            dialog,
        );
    harness.run();

    let labels: Vec<String> = harness
        .query_all_by_label_contains("…")
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    assert!(
        labels.iter().any(|label| {
            label.contains('…') && label.ends_with("main.rs") && !label.contains("src/a/very")
        }),
        "expected a left-ellipsized path, got {labels:?}"
    );
}

#[test]
fn commit_dialog_can_be_resized_and_moved() {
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
    dialog.load_diff(
        "src/main.rs".to_owned(),
        "diff --git a/src/main.rs b/src/main.rs\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1 @@\n-old\n+new\n"
            .to_owned(),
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
    let start = egui::pos2(before.right() - 2.0, before.center().y);
    let end = egui::pos2(before.right() + 40.0, before.center().y);
    harness.hover_at(start);
    harness.step();
    harness.drag_at(start);
    harness.step();
    harness.hover_at(start + egui::vec2(20.0, 0.0));
    harness.step();
    harness.hover_at(end);
    harness.step();
    harness.drop_at(end);
    harness.run();

    let resized = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        resized.width() > before.width(),
        "commit dialog did not grow: {before:?} -> {resized:?}"
    );

    let grab = egui::pos2(resized.left() + 120.0, resized.top() + 24.0);
    let drop = grab + egui::vec2(-40.0, -40.0);
    harness.hover_at(grab);
    harness.step();
    harness.drag_at(grab);
    harness.step();
    harness.hover_at(grab + egui::vec2(-20.0, -20.0));
    harness.step();
    harness.hover_at(drop);
    harness.step();
    harness.drop_at(drop);
    harness.run();

    let moved = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        moved.left() < resized.left() - 10.0 && moved.top() < resized.top() - 10.0,
        "commit dialog did not move: {resized:?} -> {moved:?}"
    );
}

#[test]
fn commit_dialog_revert_selected_emits_revert_action() {
    let mut dialog = CommitDialog::default();
    dialog.open(
        None,
        vec![
            StatusFile {
                path: "src/a.rs".to_owned(),
                old_path: None,
                status: StatusEntry {
                    index: ' ',
                    worktree: 'M',
                },
                additions: 0,
                deletions: 0,
                binary: false,
            },
            StatusFile {
                path: "src/b.rs".to_owned(),
                old_path: None,
                status: StatusEntry {
                    index: 'M',
                    worktree: ' ',
                },
                additions: 0,
                deletions: 0,
                binary: false,
            },
        ],
    );
    dialog.selected = vec![false, true];
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (CommitDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx(), false));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    let window = harness
        .ctx
        .memory(|memory| memory.area_rect(egui::Id::unique("commit-dialog")))
        .expect("commit dialog area");
    let revert = harness.get_by_label("Revert selected").rect();
    let cancel = harness.get_by_label("Cancel").rect();
    let commit = harness.get_by_label("Commit").rect();
    assert!(
        revert.right() <= cancel.left() + 1.0,
        "revert should sit left of cancel: revert={revert:?} cancel={cancel:?}"
    );
    assert!(
        (revert.center().y - commit.center().y).abs() < 2.0,
        "revert should share the footer row: revert={revert:?} commit={commit:?}"
    );
    assert!(
        revert.bottom() > window.bottom() - 80.0,
        "revert should sit at the bottom of the dialog: window={window:?} revert={revert:?}"
    );

    harness.get_by_label("Revert selected").click();
    harness.run();
    assert!(matches!(
        harness.state().1.as_slice(),
        [DialogAction::RevertPaths { paths }] if paths == &vec!["src/b.rs".to_owned()]
    ));
}

#[test]
fn commit_dialog_file_context_menu_opens_the_file_in_the_editor() {
    let mut dialog = CommitDialog::default();
    dialog.open(
        None,
        vec![StatusFile {
            path: "src/a.rs".to_owned(),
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
            |ui, state: &mut (CommitDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx(), false));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    harness
        .query_all_by_label_contains("src/a.rs")
        .next()
        .expect("file row")
        .click_secondary();
    harness.run();

    assert!(harness.query_by_label("Open in editor").is_some());
    assert!(harness.query_by_label("Copy path").is_some());

    harness.get_by_label("Open in editor").click();
    harness.run();
    assert!(matches!(
        harness.state().1.as_slice(),
        [DialogAction::OpenWorktreeFile { path }] if path == "src/a.rs"
    ));
}

#[test]
fn commit_dialog_file_context_menu_reverts_the_file() {
    let mut dialog = CommitDialog::default();
    dialog.open(
        None,
        vec![StatusFile {
            path: "src/new.rs".to_owned(),
            old_path: Some("src/old.rs".to_owned()),
            status: StatusEntry {
                index: 'R',
                worktree: ' ',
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
            |ui, state: &mut (CommitDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx(), false));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    harness
        .query_all_by_label_contains("src/new.rs")
        .next()
        .expect("file row")
        .click_secondary();
    harness.run();

    harness.get_by_label("Revert").click();
    harness.run();
    assert!(matches!(
        harness.state().1.as_slice(),
        [DialogAction::RevertPaths { paths }]
            if paths == &vec!["src/old.rs".to_owned(), "src/new.rs".to_owned()]
    ));
}

#[test]
fn commit_dialog_file_context_menu_adds_the_file_to_gitignore() {
    let mut dialog = CommitDialog::default();
    dialog.open(
        None,
        vec![StatusFile {
            path: "src/new.rs".to_owned(),
            old_path: Some("src/old.rs".to_owned()),
            status: StatusEntry {
                index: 'R',
                worktree: ' ',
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
            |ui, state: &mut (CommitDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx(), false));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    harness
        .query_all_by_label_contains("src/new.rs")
        .next()
        .expect("file row")
        .click_secondary();
    harness.run();

    harness.get_by_label("Add to .gitignore").click();
    harness.run();
    assert!(matches!(
        harness.state().1.as_slice(),
        [DialogAction::AddToGitignore { paths }]
            if paths == &vec!["src/old.rs".to_owned(), "src/new.rs".to_owned()]
    ));
}
