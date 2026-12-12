use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use git_centola_backend::Theme;
use git_centola_types::{
    AgentJob, AgentJobState, AgentOption, AgentQuestion, AgentTaskMode, AgentTodo, AgentTodoStatus,
    CompareMode, ConflictSides, DiffRefs, ForgeKind, ReviewChanges, ReviewCompareInfo, ReviewFile,
    ReviewJob, ReviewJobState, ReviewOutputKind, ReviewOutputSegment, ReviewPromptStep,
    ReviewRequest, ReviewSession, ReviewTraceStep, StatusEntry, StatusFile,
};
use git_centola_ui::coding_agent::{CodingAgentAction, CodingAgentState};
use git_centola_ui::dialogs::review_step::{ReviewStepContent, ReviewStepDialog};
use git_centola_ui::dialogs::{
    AboutDialog, CommitDialog, CompareDialog, ConfirmDialog, ConfirmIntent, ConflictDialog,
    DialogAction, DiffDialog, NameDialog, NameMode, ReviewLogDialog, SettingsDialog,
};
use git_centola_ui::review::{MergeRequestAction, MergeRequestsState};
use git_centola_ui::toasts::{ToastKind, Toasts};
use serde_json::{Value, json};

fn accessibility_tree(node: &egui_kittest::Node<'_>) -> Value {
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

fn snapshot_tree<State>(harness: &Harness<'_, State>, name: &str) {
    let tree = accessibility_tree(&harness.root());
    insta::assert_json_snapshot!(name, tree);
}

#[test]
fn snapshots_the_about_screen() {
    let mut dialog = AboutDialog::default();
    dialog.start();
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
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

#[test]
fn conflict_resolver_dialog_keeps_a_stable_height() {
    let mut dialog = ConflictDialog::default();
    dialog.start("src/main.rs".to_owned());
    dialog.load(ConflictSides {
        path: "src/main.rs".to_owned(),
        base: Some("base\n".to_owned()),
        ours: Some("let value = ours;\n".to_owned()),
        theirs: Some("let value = theirs;\n".to_owned()),
        result: "<<<<<<< HEAD\nlet value = ours;\n=======\nlet value = theirs;\n>>>>>>> branch\n"
            .to_owned(),
        binary: false,
    });
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    let id = egui::Id::unique("conflict-dialog");
    let mut heights = Vec::new();
    for _ in 0..12 {
        harness.step();
        heights.push(
            harness
                .ctx
                .memory(|memory| memory.area_rect(id))
                .expect("conflict dialog area")
                .height(),
        );
    }

    let tail = &heights[4..];
    assert!(
        tail.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 0.5),
        "conflict dialog keeps growing: {heights:?}"
    );
}

#[test]
fn conflict_resolver_dialog_can_be_resized() {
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
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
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

    let after = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        after.width() > before.width(),
        "conflict dialog did not grow: {before:?} -> {after:?}"
    );
}

#[test]
fn conflict_resolver_offers_two_panes_and_cherry_picks_lines() {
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
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    assert!(harness.query_by_label("Current (ours)").is_some());
    assert!(harness.query_by_label("Incoming (theirs)").is_some());
    assert!(harness.query_by_label("Base").is_none());
    assert!(harness.query_by_label("Fix with AI").is_some());

    harness.get_by_label_contains("let value = theirs;").click();
    harness.run();
    assert_eq!(harness.state().resolver.result, "let value = theirs;\n");

    harness.get_by_label_contains("let value = ours;").click();
    harness.run();
    assert_eq!(
        harness.state().resolver.result,
        "let value = ours;\nlet value = theirs;\n"
    );
}

#[test]
fn conflict_resolver_aligns_rows_across_both_panes() {
    let mut dialog = ConflictDialog::default();
    dialog.start("src/main.rs".to_owned());
    dialog.load(ConflictSides {
        path: "src/main.rs".to_owned(),
        base: None,
        ours: Some("alpha\nbeta\ncommon\n".to_owned()),
        theirs: Some("gamma\ncommon\n".to_owned()),
        result: "<<<<<<< HEAD\nalpha\nbeta\n=======\ngamma\n>>>>>>> branch\ncommon\n".to_owned(),
        binary: false,
    });
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    let common: Vec<_> = harness.query_all_by_label_contains("common").collect();
    assert_eq!(
        common.len(),
        2,
        "expected the shared line once in each pane"
    );
    let tops: Vec<f32> = common.iter().map(|node| node.rect().top()).collect();
    assert!(
        (tops[0] - tops[1]).abs() < 0.5,
        "panes drift out of alignment: {tops:?}"
    );
}

#[test]
fn conflict_resolver_lines_do_not_overlap() {
    let mut dialog = ConflictDialog::default();
    dialog.start("src/main.rs".to_owned());
    dialog.load(ConflictSides {
        path: "src/main.rs".to_owned(),
        base: None,
        ours: Some("alpha\nbeta\ncommon\n".to_owned()),
        theirs: Some("gamma\ncommon\n".to_owned()),
        result: "<<<<<<< HEAD\nalpha\nbeta\n=======\ngamma\n>>>>>>> branch\ncommon\n".to_owned(),
        binary: false,
    });
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    let alpha = harness.get_by_label_contains("alpha").rect();
    let beta = harness.get_by_label_contains("beta").rect();
    assert!(
        beta.top() >= alpha.bottom() - 0.01,
        "line backgrounds overlap: alpha={alpha:?} beta={beta:?}"
    );
}

#[test]
fn conflict_resolver_navigation_controls_align_right() {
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
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    let window = harness.get_by_role(egui::accesskit::Role::Window).rect();
    let incoming = harness.get_by_label("All incoming blocks").rect();
    assert!(
        incoming.right() > window.right() - 48.0,
        "navigation controls are not right aligned: window={window:?} controls={incoming:?}"
    );

    let use_incoming = harness.get_by_label("Use incoming block").rect();
    assert!(
        use_incoming.right() > window.right() - 48.0,
        "block actions are not right aligned: window={window:?} controls={use_incoming:?}"
    );
}

#[test]
fn conflict_resolver_pane_headers_line_up_with_the_source_panels() {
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
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    let current = harness.get_by_label("Current (ours)").rect();
    let incoming = harness.get_by_label("Incoming (theirs)").rect();
    let ours = harness.get_by_label_contains("let value = ours;").rect();
    let theirs = harness.get_by_label_contains("let value = theirs;").rect();
    let gutter_width = ours.left() - current.left();
    let expected = incoming.left() + gutter_width;
    assert!(
        (theirs.left() - expected).abs() < 1.0,
        "incoming header does not line up with its pane: header={incoming:?} text={theirs:?}"
    );
}

#[test]
fn conflict_resolver_result_editor_shows_line_numbers() {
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
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    assert!(
        harness.query_by_label_contains("1 \n2 ").is_some(),
        "result editor does not show line numbers"
    );
}

#[test]
fn conflict_resolver_picks_a_line_that_exists_on_only_one_side() {
    let mut dialog = ConflictDialog::default();
    dialog.start("src/main.rs".to_owned());
    dialog.load(ConflictSides {
        path: "src/main.rs".to_owned(),
        base: None,
        ours: Some("alpha\nbeta\ncommon\n".to_owned()),
        theirs: Some("gamma\ncommon\n".to_owned()),
        result: "<<<<<<< HEAD\nalpha\nbeta\n=======\ngamma\n>>>>>>> branch\ncommon\n".to_owned(),
        binary: false,
    });
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    harness.get_by_label_contains("beta").click();
    harness.run();
    assert_eq!(harness.state().resolver.result, "beta\ncommon\n");
}

#[test]
fn conflict_resolver_keeps_earlier_picks_when_picking_another_block() {
    let mut dialog = ConflictDialog::default();
    dialog.start("src/main.rs".to_owned());
    dialog.load(ConflictSides {
        path: "src/main.rs".to_owned(),
        base: None,
        ours: Some("a\nmiddle\nb\n".to_owned()),
        theirs: Some("x\nmiddle\ny\n".to_owned()),
        result: "<<<<<<< HEAD\na\n=======\nx\n>>>>>>> branch\nmiddle\n<<<<<<< HEAD\nb\n=======\ny\n>>>>>>> branch\n"
            .to_owned(),
        binary: false,
    });
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), false);
            },
            dialog,
        );
    harness.run();

    harness.get_by_label("a").click();
    harness.run();
    assert_eq!(
        harness.state().resolver.result,
        "a\nmiddle\n<<<<<<< HEAD\nb\n=======\ny\n>>>>>>> branch\n"
    );

    harness.get_by_label("y").click();
    harness.run();
    assert_eq!(harness.state().resolver.result, "a\nmiddle\ny\n");
}

#[test]
fn conflict_resolver_keeps_manual_edits_when_picking_another_block() {
    let mut dialog = ConflictDialog::default();
    dialog.start("src/main.rs".to_owned());
    dialog.load(ConflictSides {
        path: "src/main.rs".to_owned(),
        base: None,
        ours: Some("a\nmiddle\nb\n".to_owned()),
        theirs: Some("x\nmiddle\ny\n".to_owned()),
        result: "<<<<<<< HEAD\na\n=======\nx\n>>>>>>> branch\nmiddle\n<<<<<<< HEAD\nb\n=======\ny\n>>>>>>> branch\n"
            .to_owned(),
        binary: false,
    });
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), false);
            },
            dialog,
        );
    harness.run();

    harness
        .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
        .next()
        .expect("result editor")
        .focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
        .next()
        .expect("result editor")
        .type_text("fixed first section\nmiddle\n<<<<<<< HEAD\nb\n=======\ny\n>>>>>>> branch\n");
    harness.run();

    harness.get_by_label("y").click();
    harness.run();
    assert_eq!(
        harness.state().resolver.result,
        "fixed first section\nmiddle\ny\n"
    );
}

#[test]
fn conflict_resolver_keeps_source_panes_after_all_conflicts_are_gone() {
    let mut dialog = ConflictDialog::default();
    dialog.start("src/main.rs".to_owned());
    dialog.load(ConflictSides {
        path: "src/main.rs".to_owned(),
        base: None,
        ours: Some("a\nmiddle\nb\n".to_owned()),
        theirs: Some("x\nmiddle\ny\n".to_owned()),
        result: "<<<<<<< HEAD\na\n=======\nx\n>>>>>>> branch\nmiddle\n<<<<<<< HEAD\nb\n=======\ny\n>>>>>>> branch\n"
            .to_owned(),
        binary: false,
    });
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), false);
            },
            dialog,
        );
    harness.run();

    harness.get_by_label("a").click();
    harness.run();
    harness.get_by_label("y").click();
    harness.run();
    assert_eq!(harness.state().resolver.result, "a\nmiddle\ny\n");

    harness
        .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
        .next()
        .expect("result editor")
        .focus();
    harness.run();
    harness
        .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
        .next()
        .expect("result editor")
        .type_text("!");
    harness.run();

    assert!(harness.state().resolver.blocks.is_empty());
    assert!(harness.query_by_label("Current (ours)").is_some());
    assert!(harness.query_by_label("Incoming (theirs)").is_some());
    assert!(
        harness.query_by_label("x").is_some() && harness.query_by_label("b").is_some(),
        "the source panes should show the current and incoming files"
    );
    assert!(
        harness
            .query_by_label("No conflict markers found. Edit the result, or choose a side.")
            .is_none(),
        "the source panes should stay visible after resolving everything"
    );
}

#[test]
fn conflict_resolver_allows_selecting_source_text_without_toggling() {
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
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), false);
            },
            dialog,
        );
    harness.run();

    let rect = harness.get_by_label_contains("let value = theirs;").rect();
    let start = egui::pos2(rect.left() + 2.0, rect.center().y);
    let end = egui::pos2(rect.right() - 2.0, rect.center().y);
    harness.hover_at(start);
    harness.step();
    harness.drag_at(start);
    harness.step();
    harness.hover_at(end);
    harness.step();
    harness.drop_at(end);
    harness.run();

    assert!(
        harness.state().resolver.result.contains("<<<<<<<"),
        "dragging to select text should not pick the line: {}",
        harness.state().resolver.result
    );
}

#[test]
fn conflict_resolver_hides_fix_with_ai_when_disabled() {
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
        .with_size([900.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut ConflictDialog| {
                dialog.show(ui.ctx(), false);
            },
            dialog,
        );
    harness.run();

    assert!(harness.query_by_label("Fix with AI").is_none());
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

#[test]
fn commit_dialog_stays_the_same_size_across_frames() {
    let mut dialog = CommitDialog::default();
    dialog.open(vec![StatusFile {
        path: "src/main.rs".to_owned(),
        old_path: None,
        status: StatusEntry {
            index: ' ',
            worktree: 'M',
        },
        additions: 0,
        deletions: 0,
        binary: false,
    }]);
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
    dialog.open(vec![StatusFile {
        path: "src/main.rs".to_owned(),
        old_path: None,
        status: StatusEntry {
            index: ' ',
            worktree: 'M',
        },
        additions: 0,
        deletions: 0,
        binary: false,
    }]);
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
    dialog.open(vec![StatusFile {
        path: "src/main.rs".to_owned(),
        old_path: None,
        status: StatusEntry {
            index: ' ',
            worktree: 'M',
        },
        additions: 0,
        deletions: 0,
        binary: false,
    }]);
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
    dialog.open(vec![StatusFile {
        path: "src/a/very/long/nested/directory/structure/main.rs".to_owned(),
        old_path: None,
        status: StatusEntry {
            index: ' ',
            worktree: 'M',
        },
        additions: 0,
        deletions: 0,
        binary: false,
    }]);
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
    dialog.open(vec![StatusFile {
        path: "src/main.rs".to_owned(),
        old_path: None,
        status: StatusEntry {
            index: ' ',
            worktree: 'M',
        },
        additions: 0,
        deletions: 0,
        binary: false,
    }]);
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

#[test]
fn settings_save_emits_a_patch_and_keeps_the_dialog_open() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    harness.get_by_label("Save").click();
    harness.run();

    assert!(harness.state().0.open);
    assert!(matches!(
        harness.state().1.as_slice(),
        [DialogAction::UpdateSettings { .. }]
    ));
}

#[test]
fn settings_toggle_hides_ai_tabs_and_disables_ai() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    assert!(harness.query_by_label("AI providers").is_some());
    harness.get_by_label("Enable AI features").click();
    harness.run();

    assert!(harness.query_by_label("AI providers").is_none());
    assert!(harness.query_by_label("AI review rules").is_none());
    assert!(harness.query_by_label("AI commit").is_none());

    harness.get_by_label("Save").click();
    harness.run();

    let [DialogAction::UpdateSettings { patch }] = harness.state().1.as_slice() else {
        panic!("expected one settings patch");
    };
    assert_eq!(patch.ai.as_ref().and_then(|ai| ai.enabled), Some(false));
}

#[test]
fn settings_dialog_keeps_its_footer_at_the_bottom_right_across_tabs() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let area = |harness: &Harness<'_, SettingsDialog>| {
        harness
            .ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("settings-dialog")))
            .expect("settings dialog area")
    };
    let first = area(&harness);
    for tab in [
        "General",
        "Theme",
        "Git hosting",
        "AI providers",
        "AI review rules",
        "AI commit",
    ] {
        harness.get_by_label(tab).click();
        harness.run();

        assert_eq!(area(&harness), first);
        let save = harness.get_by_label("Save").rect();
        let close = harness.get_by_label("Close").rect();
        assert!((first.right() - save.right()).abs() <= 24.0);
        assert!((first.bottom() - save.bottom()).abs() <= 24.0);
        assert!((first.bottom() - close.bottom()).abs() <= 24.0);
    }
}

#[test]
fn settings_status_sits_at_the_bottom_left_of_the_buttons() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.status = "Saved.".to_owned();
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let status = harness.get_by_label("Saved.").rect();
    let save = harness.get_by_label("Save").rect();
    let close = harness.get_by_label("Close").rect();
    assert!(
        status.right() < save.left(),
        "status is not left of the buttons: status={status:?} save={save:?}"
    );
    assert!(
        (status.center().y - save.center().y).abs() <= 8.0,
        "status is not on the button row: status={status:?} save={save:?}"
    );
    assert!(
        (status.center().y - close.center().y).abs() <= 8.0,
        "status is not on the button row: status={status:?} close={close:?}"
    );
}

#[test]
fn commit_status_sits_at_the_bottom_left_of_the_buttons() {
    let mut dialog = CommitDialog::default();
    dialog.open(Vec::new());
    dialog.message = "message".to_owned();
    dialog.status = "Generating…".to_owned();
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut CommitDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    let status = harness.get_by_label("Generating…").rect();
    let commit = harness.get_by_label("Commit").rect();
    let cancel = harness.get_by_label("Cancel").rect();
    assert!(
        status.right() < cancel.left(),
        "status is not left of the buttons: status={status:?} cancel={cancel:?}"
    );
    assert!(
        (status.center().y - commit.center().y).abs() <= 8.0,
        "status is not on the button row: status={status:?} commit={commit:?}"
    );
}

#[test]
fn settings_fields_stay_clear_of_the_scrollbar() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    harness.get_by_label("AI providers").click();
    harness.run();
    for _ in 0..3 {
        harness.get_by_label("Add provider").click();
        harness.run();
    }
    for _ in 0..3 {
        harness.run();
    }

    let scrollbar = harness
        .query_all_by_role(egui::accesskit::Role::ScrollBar)
        .map(|node| node.rect())
        .find(|rect| rect.height() > rect.width())
        .expect("settings body scrollbar");
    let fields: Vec<_> = harness
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .map(|node| node.rect())
        .collect();
    assert!(!fields.is_empty(), "expected provider text fields");
    for field in fields {
        assert!(
            !field.intersects(scrollbar),
            "field {field:?} overlaps scrollbar {scrollbar:?}"
        );
    }
}

#[test]
fn compare_dialog_emits_a_compare_review_action() {
    let mut dialog = CompareDialog::default();
    dialog.start("main".to_owned(), "feature".to_owned());
    dialog.load_changes(ReviewChanges {
        forge: ForgeKind::GitLab,
        mr: ReviewRequest {
            iid: 0,
            title: "main → feature".to_owned(),
            author: String::new(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        files: vec![ReviewFile {
            old_path: "src/lib.rs".to_owned(),
            new_path: "src/lib.rs".to_owned(),
            new_file: false,
            deleted_file: false,
            renamed_file: false,
            diff: "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-old\n+new\n"
                .to_owned(),
            binary: None,
            is_submodule: None,
        }],
        diff_refs: DiffRefs {
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            start_sha: "a".repeat(40),
        },
        commit: None,
        compare: Some(ReviewCompareInfo {
            base_ref: "main".to_owned(),
            head_ref: "feature".to_owned(),
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            merge_base_sha: None,
            mode: CompareMode::MergeBase,
            ahead: 3,
            behind: 0,
        }),
    });
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut (CompareDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx(), true));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    harness.get_by_label("Review with AI").click();
    harness.run();

    assert!(matches!(
        harness.state().1.as_slice(),
        [DialogAction::StartCompareReview { base, head }]
            if base == "main" && head == "feature"
    ));
}

#[test]
fn compare_dialog_hides_review_with_ai_when_disabled() {
    let mut dialog = CompareDialog::default();
    dialog.start("main".to_owned(), "feature".to_owned());
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut CompareDialog| {
                dialog.show(ui.ctx(), false);
            },
            dialog,
        );
    harness.run();

    assert!(harness.query_by_label("Review with AI").is_none());
}

#[test]
fn diff_dialog_opens_interactive_above_its_backdrop() {
    let mut dialog = DiffDialog::default();
    dialog.start_loading("src/main.rs".to_owned(), "Commit abcdef12".to_owned());
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut DiffDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    assert!(harness.state().open);
    harness.get_by_label("Close").click();
    harness.run();
    assert!(!harness.state().open);
}

#[test]
fn diff_dialog_can_be_resized() {
    let mut dialog = DiffDialog::default();
    dialog.start_loading("src/main.rs".to_owned(), "Working tree".to_owned());
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut DiffDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();
    harness.get_by_label("Split").click();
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

    let after = harness.get_by_role(egui::accesskit::Role::Window).rect();
    assert!(
        after.width() > before.width(),
        "window did not grow: {before:?} -> {after:?}"
    );
}

#[test]
fn diff_dialog_survives_the_click_that_opens_it() {
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut DiffDialog| {
                if !dialog.open && ui.input(|input| input.pointer.any_click()) {
                    dialog.start_loading("src/main.rs".to_owned(), "Working tree".to_owned());
                }
                dialog.show(ui.ctx());
            },
            DiffDialog::default(),
        );
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(egui::pos2(5.0, 5.0)));
    for pressed in [true, false] {
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos: egui::pos2(5.0, 5.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.step();

    assert!(harness.state().open);
}

fn review_prompt(text: String) -> ReviewPromptStep {
    ReviewPromptStep {
        batch_index: 1,
        step: 1,
        text: "{}".to_owned(),
        chars: text.chars().count() as u32,
        truncated: false,
        duration_ms: 10,
        prompt_tokens: None,
        completion_tokens: Some(10),
        usage_estimated: false,
        nudges: 0,
        segments: vec![ReviewOutputSegment {
            kind: ReviewOutputKind::Content,
            text,
        }],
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

fn review_job(state: ReviewJobState) -> ReviewJob {
    ReviewJob {
        id: "job-1".to_owned(),
        state,
        batch_index: 1,
        batch_total: 1,
        batch_step: 1,
        trace: Vec::new(),
        prompts: vec![review_prompt("output".to_owned())],
        llm_duration_ms: 0,
        comments: Vec::new(),
        error: None,
        stalled_batch: None,
    }
}

fn review_log_harness_for_job(job: ReviewJob) -> Harness<'static, ReviewLogDialog> {
    let mut dialog = ReviewLogDialog::default();
    dialog.start(Some(job));
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut ReviewLogDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();
    harness
}

fn review_log_harness(state: ReviewJobState) -> Harness<'static, ReviewLogDialog> {
    review_log_harness_for_job(review_job(state))
}

#[test]
fn review_log_offers_resume_from_here_for_stopped_reviews() {
    for state in [
        ReviewJobState::Paused,
        ReviewJobState::Error,
        ReviewJobState::Cancelled,
    ] {
        let harness = review_log_harness(state);
        assert!(
            harness.query_by_label("Resume from here").is_some(),
            "missing resume button for {state:?}"
        );
    }
}

#[test]
fn review_log_hides_resume_from_here_while_running() {
    let harness = review_log_harness(ReviewJobState::Running);
    assert!(
        harness.query_by_label("Resume from here").is_none(),
        "resume button should be hidden while the review is running"
    );
}

#[test]
fn review_log_offers_a_download_button() {
    let harness = review_log_harness(ReviewJobState::Done);
    assert!(
        harness.query_by_label("Download").is_some(),
        "the model log must offer a download"
    );
}

#[test]
fn review_log_renders_a_table() {
    let harness = review_log_harness(ReviewJobState::Done);
    for header in [
        "Step",
        "Kind",
        "Input tok",
        "Output tok",
        "Time",
        "Actions",
        "Resume",
    ] {
        assert!(
            harness.query_by_label(header).is_some(),
            "missing model-log column {header}"
        );
    }
}

#[test]
fn review_log_hides_output_for_steps_without_output() {
    let mut job = review_job(ReviewJobState::Done);
    job.prompts[0].segments.clear();
    job.trace.push(ReviewTraceStep {
        batch_index: 1,
        step: 1,
        tool: "read_file".to_owned(),
        args: json!({ "path": "a.txt" }),
        result_summary: String::new(),
        result: String::new(),
        duration_ms: 0,
    });
    let harness = review_log_harness_for_job(job);
    assert!(
        harness.query_by_label("Output").is_none(),
        "steps without output must not offer an Output button"
    );
}

#[test]
fn review_log_offers_output_when_a_step_has_output() {
    let harness = review_log_harness(ReviewJobState::Done);
    assert!(
        harness.query_by_label("Output").is_some(),
        "steps with output must keep the Output button"
    );
}

#[test]
fn merge_requests_panel_renders_table_headers() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.requests = vec![ReviewRequest {
        iid: 7,
        title: "A title that is long enough to be ellipsized in the sidebar".to_owned(),
        author: "Ada".to_owned(),
        source_branch: "feature".to_owned(),
        target_branch: "main".to_owned(),
        state: "opened".to_owned(),
        web_url: "https://example.com/merge_requests/7".to_owned(),
        updated_at: "2026-01-01".to_owned(),
        draft: false,
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, true);
            },
            state,
        );
    harness.run();

    for header in ["MR", "Title", "Author", "State", "AI review"] {
        assert!(
            harness.query_by_label(header).is_some(),
            "missing header {header}"
        );
    }
    assert!(
        harness.query_by_label("Approvals").is_none(),
        "the approvals column should not have a header label"
    );

    let title = harness
        .query_by_label("A title that is long enough to be ellipsized in the sidebar")
        .expect("title cell")
        .rect();
    let author = harness
        .query_by_label("Author")
        .expect("author header")
        .rect();
    assert!(
        author.right() <= title.left(),
        "author overlaps the title column: title={title:?} author={author:?}"
    );
    assert!(
        title.width() < 200.0,
        "long title was not ellipsized: {title:?}"
    );
}

#[test]
fn merge_requests_panel_shows_approval_state() {
    let request =
        |iid: u64, approved: bool, approvals: u32, approvals_required: u32| ReviewRequest {
            iid,
            title: "Fix the thing".to_owned(),
            author: "Ada".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved,
            approvals,
            approvals_required,
        };
    let state = MergeRequestsState {
        loaded: true,
        requests: vec![
            request(7, true, 2, 2),
            request(8, false, 1, 2),
            request(9, false, 0, 0),
        ],
        ..Default::default()
    };
    let mut harness = Harness::builder()
        .with_size([520.0, 400.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, false);
            },
            state,
        );
    harness.run();

    assert!(
        harness.query_by_label("✓ 2/2").is_some(),
        "approved request should show a check and approval count"
    );
    assert!(
        harness.query_by_label("1/2").is_some(),
        "pending request should show its approval count"
    );
    assert!(
        harness.query_by_label("—").is_some(),
        "request without approvals should show a dash"
    );
}

#[test]
fn merge_requests_panel_shows_the_last_ai_review_state() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.sessions_loaded = true;
    state.requests = vec![
        ReviewRequest {
            iid: 7,
            title: "Reviewed request".to_owned(),
            author: "Ada".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: "https://example.com/merge_requests/7".to_owned(),
            updated_at: "2026-01-01".to_owned(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        ReviewRequest {
            iid: 8,
            title: "Unreviewed request".to_owned(),
            author: "Grace".to_owned(),
            source_branch: "fix".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: "https://example.com/merge_requests/8".to_owned(),
            updated_at: "2026-01-01".to_owned(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
    ];
    state.sessions = vec![ReviewSession {
        id: "session-7".to_owned(),
        iid: 7,
        title: "Reviewed request".to_owned(),
        state: ReviewJobState::Done,
        updated_at: 1_700_000_000_000,
        provider_id: None,
        comment_count: 2,
        batch_index: 0,
        batch_total: 1,
        llm_duration_ms: 0,
        forge: ForgeKind::GitLab,
        commit: None,
        compare: None,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, true);
            },
            state,
        );
    harness.run();

    assert!(
        harness.query_by_label("Done").is_some(),
        "the reviewed merge request should show its last AI review state"
    );
    assert!(
        harness.query_by_label("Running").is_none(),
        "only the stored review state should be shown"
    );
}

#[test]
fn merge_request_rows_keep_click_and_context_menu_actions() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.requests = vec![ReviewRequest {
        iid: 7,
        title: "Fix the thing".to_owned(),
        author: "Ada".to_owned(),
        source_branch: "feature".to_owned(),
        target_branch: "main".to_owned(),
        state: "opened".to_owned(),
        web_url: "https://example.com/merge_requests/7".to_owned(),
        updated_at: "2026-01-01".to_owned(),
        draft: false,
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (MergeRequestsState, Vec<MergeRequestAction>)| {
                state.1.extend(state.0.show(ui, true));
            },
            (state, Vec::new()),
        );
    harness.run();

    harness.get_by_label("Fix the thing").click();
    harness.run();
    assert_eq!(harness.state().0.selected_iid, Some(7));

    harness.get_by_label("#7").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Review with AI").is_some());
    harness.get_by_label("Review with AI").click();
    harness.run();
    assert!(matches!(
        harness.state().1.as_slice(),
        [MergeRequestAction::Review(7)]
    ));
}

#[test]
fn merge_request_menu_follows_the_requested_order() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.requests = vec![ReviewRequest {
        iid: 7,
        title: "Fix the thing".to_owned(),
        author: "Ada".to_owned(),
        source_branch: "feature".to_owned(),
        target_branch: "main".to_owned(),
        state: "opened".to_owned(),
        web_url: "https://example.com/merge_requests/7".to_owned(),
        updated_at: "2026-01-01".to_owned(),
        draft: false,
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, true);
            },
            state,
        );
    harness.run();

    harness.get_by_label("#7").click_secondary();
    harness.run();

    let order = [
        "Review with AI",
        "Checkout branch",
        "Open in browser",
        "Approve",
    ];
    let tops: Vec<f32> = order
        .iter()
        .map(|label| harness.get_by_label(label).rect().top())
        .collect();
    assert!(
        tops.windows(2).all(|pair| pair[0] < pair[1]),
        "unexpected merge request menu order: {tops:?}"
    );
}

#[test]
fn merge_request_menu_hides_review_with_ai_when_disabled() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.requests = vec![ReviewRequest {
        iid: 7,
        title: "Fix the thing".to_owned(),
        author: "Ada".to_owned(),
        source_branch: "feature".to_owned(),
        target_branch: "main".to_owned(),
        state: "opened".to_owned(),
        web_url: "https://example.com/merge_requests/7".to_owned(),
        updated_at: "2026-01-01".to_owned(),
        draft: false,
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, false);
            },
            state,
        );
    harness.run();

    assert!(
        harness.query_by_label("AI review").is_none(),
        "the AI review column must be hidden when AI features are disabled"
    );

    harness.get_by_label("#7").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Review with AI").is_none());
}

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
    dialog.open(vec![StatusFile {
        path: "src/main.rs".to_owned(),
        old_path: None,
        status: StatusEntry {
            index: ' ',
            worktree: 'M',
        },
        additions: 0,
        deletions: 0,
        binary: false,
    }]);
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
                dialog.show(ui.ctx(), true);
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

#[test]
fn settings_comment_prefix_field_updates_the_saved_patch() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.tab = Some(git_centola_ui::dialogs::settings::SettingsTab::Review);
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

fn agent_job(id: &str, state: AgentJobState) -> AgentJob {
    AgentJob {
        id: id.to_owned(),
        mode: AgentTaskMode::Fix,
        state,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 0,
        summary: None,
        diff_bytes: 0,
        diff_preview: String::new(),
        error: None,
    }
}

#[test]
fn snapshots_the_coding_agent_done_panel() {
    let mut state = CodingAgentState::default();
    state.task = "fix the test".to_owned();
    state.jobs = vec![agent_job(
        "agent-1",
        AgentJobState::Done {
            summary: "implemented".to_owned(),
            commits: vec!["abc".to_owned()],
        },
    )];
    state.selected = Some("agent-1".to_owned());
    state.diff = Some("+added line\n".to_owned());
    state.diff_for = Some("agent-1".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CodingAgentState| {
            let _ = state.show(ui, true);
        },
        state,
    );
    harness.run();
    snapshot_tree(&harness, "coding_agent_done");
    assert!(harness.query_by_label("Agent").is_some());
    assert!(harness.query_by_label("Diff").is_some());
}

#[test]
fn coding_agent_question_card_and_todo_are_interactive() {
    let mut job = agent_job(
        "agent-2",
        AgentJobState::AwaitingInput {
            question: AgentQuestion {
                id: "q1".to_owned(),
                tool_call_id: "call".to_owned(),
                prompt: "which option?".to_owned(),
                options: vec![
                    AgentOption {
                        label: "safe".to_owned(),
                        description: Some("recommended".to_owned()),
                    },
                    AgentOption {
                        label: "fast".to_owned(),
                        description: None,
                    },
                ],
                allow_free_text: true,
            },
        },
    );
    job.todos = vec![
        AgentTodo {
            text: "write code".to_owned(),
            status: AgentTodoStatus::Done,
        },
        AgentTodo {
            text: "run tests".to_owned(),
            status: AgentTodoStatus::InProgress,
        },
    ];
    let mut state = CodingAgentState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-2".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CodingAgentState, Vec<CodingAgentAction>)| {
            actions.extend(state.show(ui, true));
        },
        (state, Vec::new()),
    );
    harness.run();
    snapshot_tree(&harness, "coding_agent_question");
    assert!(harness.query_by_label("which option?").is_some());
    assert!(harness.query_by_label("Todo").is_some());
    harness.get_by_label("fast").click();
    harness.run();
    let actions = &harness.state().1;
    assert!(actions.iter().any(|action| matches!(
        action,
        CodingAgentAction::Answer { answer, .. }
            if answer.option.as_deref() == Some("fast")
    )));
}
