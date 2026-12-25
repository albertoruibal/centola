use super::*;
use crate::common::assert_role_focused;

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

#[test]
fn prompt_dialog_focuses_its_value() {
    let mut dialog = PromptDialog::default();
    dialog.start(
        "Rename branch",
        "New name",
        "main",
        PromptIntent::RenameBranch {
            name: "main".to_owned(),
        },
    );
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut PromptDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    assert_role_focused(&harness, egui::accesskit::Role::TextInput);
}

#[test]
fn worktree_input_dialog_focuses_its_value() {
    let mut dialog = PromptDialog::default();
    dialog.start(
        "Lock worktree",
        "Reason",
        "",
        PromptIntent::LockWorktree {
            path: std::path::PathBuf::from("/tmp/worktree"),
        },
    );
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut PromptDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    assert_role_focused(&harness, egui::accesskit::Role::TextInput);
}

#[test]
fn stash_dialog_focuses_its_message() {
    let mut dialog = StashDialog::default();
    dialog.start();
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, dialog: &mut StashDialog| {
            dialog.show(ui.ctx());
        },
        dialog,
    );
    harness.run();

    assert_role_focused(&harness, egui::accesskit::Role::TextInput);
}

#[test]
fn reset_dialog_focuses_its_target() {
    let mut dialog = ResetDialog::default();
    dialog.start("0123456789abcdef".to_owned());
    let mut harness = Harness::builder()
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, dialog: &mut ResetDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    assert_role_focused(&harness, egui::accesskit::Role::TextInput);
}

#[test]
fn commit_message_dialog_focuses_its_message() {
    let mut dialog = CommitMessageDialog::default();
    dialog.start("abc".to_owned(), "abc1234".to_owned());
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, dialog: &mut CommitMessageDialog| {
            dialog.show(ui.ctx());
        },
        dialog,
    );
    harness.run();

    assert_role_focused(&harness, egui::accesskit::Role::MultilineTextInput);
}

#[test]
fn dialog_header_close_button_is_inside_the_dialog_and_clickable() {
    let mut dialog = ConfirmDialog::default();
    dialog.ask(
        "Delete branch?",
        "The branch will be removed.",
        "Delete",
        true,
        None,
        ConfirmIntent::Generic,
    );
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut ConfirmDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let content = harness.ctx.content_rect();
    let title = harness.get_by_label("Delete branch?").rect();
    let close = harness.get_by_label("Close dialog").rect();
    assert!(
        content.contains(close.center()),
        "close button is outside the window: content={content:?} close={close:?}"
    );
    assert!(
        close.left() > title.right() && (close.center().y - title.center().y).abs() <= 12.0,
        "close button is not on the header row: title={title:?} close={close:?}"
    );
    harness.get_by_label("Close dialog").click();
    harness.run();
    assert!(!harness.state().open);
}

#[test]
fn skill_download_dialog_picks_known_or_custom_repository() {
    let mut dialog = git_centola_ui::dialogs::SkillDownloadDialog::default();
    dialog.start();
    dialog.set_repositories(vec![git_centola_types::SkillRepositoryInfo {
        id: "anthropic-skills".to_owned(),
        name: "Anthropic Skills".to_owned(),
        url: "https://github.com/anthropics/skills".to_owned(),
        branch: "main".to_owned(),
        description: "Official collection.".to_owned(),
    }]);
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui,
             state: &mut (
                git_centola_ui::dialogs::SkillDownloadDialog,
                Vec<DialogAction>,
            )| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    let combo = harness.get_by_role(egui::accesskit::Role::ComboBox);
    assert!(combo.rect().width() > 0.0);
    assert!(harness.query_by_label("Official collection.").is_some());
    assert!(
        harness
            .query_by_label("https://github.com/anthropics/skills (main branch)")
            .is_some()
    );
    harness.get_by_role(egui::accesskit::Role::ComboBox).click();
    harness.run();
    assert!(harness.query_by_label("Anthropic Skills").is_some());

    harness.get_by_label("Custom").click();
    harness.run();
    assert!(harness.query_by_label("GitHub URL").is_some());
    assert!(
        harness
            .query_by_label("Installs from https://github.com/owner/repo")
            .is_none(),
        "no URL preview for an empty custom repository"
    );
}

#[test]
fn skill_editor_popup_scrolls_and_keeps_its_actions_visible() {
    let mut dialog = git_centola_ui::dialogs::SkillEditorDialog::default();
    dialog.start(None);
    dialog.name = "Long skill".to_owned();
    dialog.description = "A skill with a long body".to_owned();
    dialog.body = (0..80)
        .map(|index| format!("instruction line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut harness = Harness::builder()
        .with_size([720.0, 420.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui,
             state: &mut (
                git_centola_ui::dialogs::SkillEditorDialog,
                Vec<DialogAction>,
            )| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    let content = harness.ctx.content_rect();
    let close = harness.get_by_label("Close dialog").rect();
    assert!(
        content.contains(close.center()),
        "close button is outside the window: content={content:?} close={close:?}"
    );
    for label in ["Save", "Cancel"] {
        let button = harness.get_by_label(label).rect();
        assert!(
            content.contains(button.center()),
            "{label} is outside the window: content={content:?} button={button:?}"
        );
    }
    assert!(
        harness
            .query_all_by_role(egui::accesskit::Role::ScrollBar)
            .map(|node| node.rect())
            .any(|rect| rect.height() > rect.width()),
        "an overflowing skill body must scroll inside the popup"
    );
}
