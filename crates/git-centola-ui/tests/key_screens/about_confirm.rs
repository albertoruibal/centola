use super::*;
use crate::common::snapshot_tree;

fn redact_platform_values(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(text)) = map.get_mut("value")
                && let Some((prefix, date)) = text.rsplit_once("Build date ")
                && is_date(date)
            {
                *text = format!("{prefix}Build date <DATE>");
            }
            if let Some(Value::String(text)) = map.get_mut("value") {
                *text = text.replace('⌘', "Ctrl");
            }
            for child in map.values_mut() {
                redact_platform_values(child);
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_platform_values(item);
            }
        }
        _ => {}
    }
}

fn is_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
}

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

    let mut tree = super::common::accessibility_tree(&harness.root());
    redact_platform_values(&mut tree);
    insta::assert_json_snapshot!("about_dialog", tree);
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
fn about_page_renders_inline_without_a_close_dialog_button() {
    let dialog = AboutDialog::default();
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut AboutDialog| {
                dialog.show_page(ui);
            },
            dialog,
        );
    harness.run();

    assert!(harness.query_by_label("Features").is_some());
    assert!(harness.query_by_label("Agents").is_some());
    assert!(harness.query_by_label("Keyboard shortcuts").is_some());
    assert!(harness.query_by_label("Close").is_none());
}

/// The workspace uses tabs again, so the About page must describe the tabbed
/// layout and keep review suggestions in the Reviewer card instead of the
/// feature grid.
#[test]
fn about_page_describes_the_tabbed_workspace() {
    let dialog = AboutDialog::default();
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut AboutDialog| {
                dialog.show_page(ui);
            },
            dialog,
        );
    harness.run();

    for stale in [
        "Sidebar workspace",
        "File editor",
        "Repositories, panels, files, and agent sessions in one collapsible sidebar.",
        "Review suggestions",
    ] {
        assert!(
            harness.query_by_label(stale).is_none(),
            "About still lists {stale}"
        );
    }
    for current in [
        "Multi-repo tabs",
        "Tabbed file editor",
        "Keep multiple repositories open, each in its own tab.",
        "Open files in tabs with search, replace, and git blame.",
        "Suggest code changes as GitLab suggestions or GitHub suggested changes",
    ] {
        assert!(
            harness.query_by_label(current).is_some(),
            "About is missing {current}"
        );
    }
}

/// Features added since the last release must appear on the About page.
#[test]
fn about_page_lists_post_release_features() {
    let dialog = AboutDialog::default();
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut AboutDialog| {
                dialog.show_page(ui);
            },
            dialog,
        );
    harness.run();

    for current in [
        "Skills",
        "Search repository .agents/skills and global skill packs on demand.",
        "Coder web interface",
        "Optional browser UI for coder sessions with a saved access token.",
        "Browser & VNC",
        "Drive Chromium in the sandbox and open a VNC tab on its X11 desktop.",
        "Sandbox containers",
        "Per-session containers with GPU sharing and a Sandboxes page to manage them.",
        "Attach images and follow repository instruction files",
        "Follow up in the desktop app or optional web UI",
    ] {
        assert!(
            harness.query_by_label(current).is_some(),
            "About is missing {current}"
        );
    }
    assert!(
        harness
            .query_by_label(
                "A native Rust UI over your own git CLI — no webview, no JavaScript, no wrapper."
            )
            .is_none(),
        "About still claims there is no JavaScript"
    );
}

/// Agent bullets flow inside each card; they must not be shifted to line up
/// with bullets in the other agent cards.
#[test]
fn agent_bullets_are_not_aligned_across_cards() {
    let dialog = AboutDialog::default();
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut AboutDialog| {
                dialog.show_page(ui);
            },
            dialog,
        );
    harness.run();

    // Coder's item at this index wraps to two lines; Auditor's does not, so
    // Auditor's next bullet should follow at its own single-line spacing.
    let pause = harness
        .get_by_label("Pause, resume, or re-run from a step")
        .rect();
    let export = harness
        .get_by_label("Export JSON, Markdown, or SARIF")
        .rect();
    let gap = export.top() - pause.top();
    assert!(
        gap < 26.0,
        "Auditor bullets inherit Coder's row height: pause={pause:?} export={export:?}"
    );
}

/// Feature cards describe themselves in the card body; the description used to
/// be reachable only through a hover tooltip.
#[test]
fn feature_cards_show_their_description() {
    let dialog = AboutDialog::default();
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut AboutDialog| {
                dialog.show_page(ui);
            },
            dialog,
        );
    harness.run();

    for description in [
        "Commit, cherry-pick, revert, reset, and check out commits from the graph.",
        "Edit a rebase plan: pick, reword, squash, or drop commits.",
        "Run commands in a terminal docked under the graph, one per repository.",
        "Pick from 16 light and dark palettes, or follow the system setting.",
    ] {
        assert!(
            harness.query_by_label(description).is_some(),
            "feature card does not show: {description}"
        );
    }
}
