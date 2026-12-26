use super::*;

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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    assert!(harness.query_by_label("Current (ours)").is_some());
    assert!(harness.query_by_label("Incoming (theirs)").is_some());
    assert!(harness.query_by_label("Base").is_none());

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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
                dialog.show(ui.ctx());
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
fn conflict_resolver_offers_the_coder_conflict_fix_only_when_ai_is_available() {
    let sides = || ConflictSides {
        path: "src/main.rs".to_owned(),
        base: None,
        ours: Some("let value = ours;\n".to_owned()),
        theirs: Some("let value = theirs;\n".to_owned()),
        result: "<<<<<<< HEAD\nlet value = ours;\n=======\nlet value = theirs;\n>>>>>>> branch\n"
            .to_owned(),
        binary: false,
    };
    let mut dialog = ConflictDialog::default();
    dialog.ai_available = false;
    dialog.start("src/main.rs".to_owned());
    dialog.load(sides());
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut (ConflictDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();
    assert!(
        harness
            .query_by_label("Fix all conflicts with AI")
            .is_none(),
        "the AI conflict fix must be hidden when AI features are off"
    );

    // Turning AI features on reveals the button, and it asks the app to start
    // the coder conflict-fix session.
    harness.state_mut().0.ai_available = true;
    harness.run();
    harness.get_by_label("Fix all conflicts with AI").click();
    harness.run();
    assert!(matches!(
        harness.state().1.as_slice(),
        [DialogAction::FixConflictsWithAi]
    ));
    assert!(!harness.state().0.open);
}
