use super::parsing::is_git_header;
use super::*;

const PATCH: &str = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-    let x = 1;\n+    let x = 2;\n     println!(\"{x}\");\n";

#[test]
fn parses_sections_hunks_and_line_numbers() {
    let sections = parse_patch(PATCH);
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].hunks.len(), 1);
    let hunk = &sections[0].hunks[0];
    assert_eq!((hunk.old_start, hunk.new_start), (1, 1));
    assert_eq!(hunk.lines.len(), 4);
    assert_eq!(hunk.lines[0].kind, LineKind::Context);
    assert_eq!(hunk.lines[0].old_no, Some(1));
    assert_eq!(hunk.lines[1].kind, LineKind::Del);
    assert_eq!(hunk.lines[1].old_no, Some(2));
    assert_eq!(hunk.lines[2].kind, LineKind::Add);
    assert_eq!(hunk.lines[2].new_no, Some(2));
    assert_eq!(hunk.lines[3].new_no, Some(3));
}

#[test]
fn suggestion_targets_cover_the_inclusive_new_side_range() {
    assert_eq!(new_side_line_bounds(PATCH), Some((1, 3)));
    let lines = suggestion_target_lines(PATCH, 1, 3);
    let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        texts,
        ["fn main() {", "    let x = 2;", "    println!(\"{x}\");"]
    );
    assert!(lines.iter().all(|line| line.kind == LineKind::Del));
    assert_eq!(
        lines.iter().map(|line| line.new_no).collect::<Vec<_>>(),
        [Some(1), Some(2), Some(3)]
    );
    let lines = suggestion_target_lines(PATCH, 3, 2);
    assert_eq!(
        lines.iter().map(|line| line.new_no).collect::<Vec<_>>(),
        [Some(2), Some(3)]
    );
}

#[test]
fn excerpts_lines_around_a_new_side_anchor() {
    let lines = excerpt_lines(PATCH, None, Some(2), 1);
    let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        texts,
        ["    let x = 1;", "    let x = 2;", "    println!(\"{x}\");"]
    );
    assert_eq!(lines[1].kind, LineKind::Add);
}

#[test]
fn excerpts_lines_around_an_old_side_anchor() {
    let lines = excerpt_lines(PATCH, Some(2), None, 0);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].kind, LineKind::Del);
    assert_eq!(lines[0].text, "    let x = 1;");
}

#[test]
fn excerpt_context_is_clamped_to_the_hunk() {
    let lines = excerpt_lines(PATCH, None, Some(1), 8);
    assert_eq!(lines.len(), 4);
    assert_eq!(lines.first().unwrap().new_no, Some(1));
    assert_eq!(lines.last().unwrap().new_no, Some(3));
}

#[test]
fn excerpt_is_empty_without_a_matching_line() {
    assert!(excerpt_lines(PATCH, None, Some(99), 3).is_empty());
    assert!(excerpt_lines(PATCH, None, None, 3).is_empty());
}

#[test]
fn hides_git_header_lines() {
    let sections = parse_patch(PATCH);
    assert_eq!(sections.len(), 1);
    assert!(sections[0].meta.is_empty());
    assert!(
        sections[0]
            .meta
            .iter()
            .all(|line| !is_git_header(&line.text))
    );
}

#[test]
fn pairs_deleted_and_added_lines() {
    let sections = parse_patch(PATCH);
    let rows = pair_hunk(&sections[0].hunks[0]);
    assert_eq!(rows.len(), 3);
    assert!(rows[0].0.is_some() && rows[0].1.is_some());
    assert_eq!(rows[1].0.as_ref().unwrap().kind, LineKind::Del);
    assert_eq!(rows[1].1.as_ref().unwrap().kind, LineKind::Add);
}

#[test]
fn counts_hunks_for_navigation() {
    assert_eq!(hunk_count(&parse_patch(PATCH)), 1);
    assert_eq!(hunk_count(&parse_patch("")), 0);
}

#[test]
fn counts_added_and_deleted_lines() {
    assert_eq!(diff_line_counts(PATCH), (1, 1));
    assert_eq!(diff_line_counts(""), (0, 0));
}

#[test]
fn detects_binary_patches() {
    assert!(diff_is_binary("GIT binary patch\nliteral 12"));
    assert!(diff_is_binary(
        "Binary files a/logo.png and b/logo.png differ"
    ));
    assert!(!diff_is_binary(PATCH));
}

#[test]
fn aligns_change_count_columns() {
    let counts = [
        ChangeCounts {
            additions: 3,
            deletions: 1,
            binary: false,
        },
        ChangeCounts {
            additions: 12,
            deletions: 4,
            binary: false,
        },
        ChangeCounts {
            additions: 0,
            deletions: 0,
            binary: true,
        },
    ];
    let widths = change_count_widths(&counts);
    assert_eq!(widths.additions, 2);
    assert_eq!(widths.numbers, "binary".len());
}

#[test]
fn uses_the_layout_shared_by_every_viewer() {
    let mut split = DiffViewer::with_layout(DiffView::Split);
    let mut unified = DiffViewer::default();
    egui::__run_test_ui(|ui| {
        split.show(ui, PATCH, "src/main.rs");
        assert_eq!(shared_layout(ui.ctx()), Some(DiffView::Split));
        unified.show(ui, PATCH, "src/main.rs");
    });
    assert_eq!(split.layout, DiffView::Split);
    assert_eq!(unified.layout, DiffView::Split);
}

#[test]
fn split_view_fills_the_available_height() {
    let mut viewer = DiffViewer::with_layout(DiffView::Split);
    egui::__run_test_ui(|ui| {
        let available = ui.available_height();
        let response = viewer.show(ui, PATCH, "src/main.rs");
        assert!(
            response.rect.height() > available * 0.5,
            "split view used {} of {available} points",
            response.rect.height()
        );
    });
}

#[test]
fn handles_multiple_files_and_no_newline_markers() {
    let patch = format!(
        "{PATCH}diff --git a/b.rs b/b.rs\n@@ -1 +1 @@\n-old\n\\ No newline at end of file\n+new\n\\ No newline at end of file\n"
    );
    let sections = parse_patch(&patch);
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[1].hunks[0].lines.len(), 4);
    assert_eq!(sections[1].hunks[0].lines[1].kind, LineKind::NoNewline);
}

#[test]
fn diff_view_serializes_lowercase() {
    assert_eq!(
        serde_json::to_string(&DiffView::Split).unwrap(),
        "\"split\""
    );
}

#[test]
fn counts_change_blocks_for_navigation() {
    let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,7 +1,7 @@\n one\n-two\n+TWO\n three\n four\n-five\n+FIVE\n six\n";
    let sections = parse_patch(patch);
    assert_eq!(hunk_count(&sections), 1);
    assert_eq!(change_count(&sections), 2);
    assert_eq!(change_count(&parse_patch("")), 0);
}

#[test]
fn resets_to_the_first_diff_when_the_file_changes() {
    let mut viewer = DiffViewer::default();
    egui::__run_test_ui(|ui| {
        viewer.show(ui, PATCH, "src/main.rs");
        viewer.change_index = 1;
        viewer.show(ui, PATCH, "src/other.rs");
    });
    assert_eq!(viewer.change_index, 0);
}

#[test]
fn switching_files_scrolls_to_the_first_change_of_the_new_file() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;
    use git_centola_types::ReviewFile;

    let make = |first_change: usize, lines: usize| {
        let mut patch = String::from(
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2000 +1,2000 @@\n",
        );
        for line in 0..lines {
            if line == first_change {
                patch.push_str("-old\n+new\n");
            } else {
                patch.push_str(&format!(" line {line}\n"));
            }
        }
        patch
    };
    let file = |path: &str, diff: String| ReviewFile {
        old_path: path.to_owned(),
        new_path: path.to_owned(),
        new_file: false,
        deleted_file: false,
        renamed_file: false,
        diff,
        binary: None,
        is_submodule: None,
    };
    // The first file is short; the second one is long and its first change is
    // far down the file, so the target offset exceeds the previous content height.
    let files = [
        file("src/a.rs", make(0, 10)),
        file("src/b.rs", make(180, 400)),
    ];
    for layout in [DiffView::Unified, DiffView::Split] {
        let files = files.clone();
        let mut harness = Harness::builder()
            .with_size([900.0, 320.0])
            .with_max_steps(64)
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (DiffViewer, usize)| {
                    let (viewer, selected) = state;
                    let height = ui.available_height();
                    crate::agent::show_file_changes(
                        ui,
                        &files,
                        selected,
                        viewer,
                        height,
                        "test-files",
                    );
                },
                (DiffViewer::with_layout(layout), 0usize),
            );
        let scroll = |harness: &Harness<'_, _>| match layout {
            DiffView::Unified => harness
                .ctx
                .data(|data| data.get_temp::<f32>(egui::Id::unique(UNIFIED_SCROLL_TEST_KEY)))
                .expect("unified scroll offset was recorded"),
            DiffView::Split => {
                harness
                    .ctx
                    .data(|data| {
                        data.get_temp::<(f32, f32)>(egui::Id::unique(SPLIT_SCROLL_TEST_KEY))
                    })
                    .expect("split scroll offset was recorded")
                    .0
            }
        };
        harness.run();
        harness.get_by_label_contains("src/b.rs").click();
        for _ in 0..8 {
            harness.run();
        }
        let offset_b = scroll(&harness);
        assert!(
            offset_b > 1500.0,
            "{layout:?}: switching files should scroll to the first change of the new file, got {offset_b}"
        );
    }
}

#[test]
fn reused_patch_buffer_is_treated_as_a_new_file() {
    let mut viewer = DiffViewer::default();
    let mut buffer = String::with_capacity(256);
    let first = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-one\n+two\n three\n-four\n+five\n";
    let second = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-one\n+two\n three\n-six\n+seven\n";
    assert_eq!(first.len(), second.len());
    buffer.push_str(first);
    let address = buffer.as_ptr();
    egui::__run_test_ui(|ui| {
        viewer.show(ui, &buffer, "src/a.rs");
        viewer.change_index = 1;
        buffer.clear();
        buffer.push_str(second);
        assert_eq!(
            buffer.as_ptr(),
            address,
            "the buffer should reuse its allocation"
        );
        viewer.show(ui, &buffer, "src/a.rs");
    });
    assert_eq!(
        viewer.change_index, 0,
        "different patch content at the same address must reset navigation"
    );
}

#[test]
fn changed_lines_use_a_background_fill() {
    let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
    let font = FontId::monospace(12.0);
    let base = Color32::from_rgb(232, 236, 242);
    let line = |kind, text: &str| DiffLine {
        kind,
        old_no: None,
        new_no: None,
        text: text.to_owned(),
    };

    for kind in [LineKind::Add, LineKind::Del] {
        let job = line_job(
            &line(kind, "let answer = 42;"),
            Gutter::Both,
            Language::Rust,
            &palette,
            base,
            &font,
        );
        let background = line_background(&palette, kind);
        assert_ne!(background, Color32::TRANSPARENT);
        assert!(
            job.sections
                .iter()
                .all(|section| section.format.background == background)
        );
    }

    let context = line_job(
        &line(LineKind::Context, "let answer = 42;"),
        Gutter::Both,
        Language::Rust,
        &palette,
        base,
        &font,
    );
    assert!(
        context
            .sections
            .iter()
            .all(|section| section.format.background == Color32::TRANSPARENT)
    );
}

#[test]
fn added_and_removed_lines_keep_syntax_highlight() {
    let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
    let font = FontId::monospace(12.0);
    let base = Color32::from_rgb(232, 236, 242);
    let line = |kind, text: &str| DiffLine {
        kind,
        old_no: None,
        new_no: None,
        text: text.to_owned(),
    };

    for kind in [LineKind::Add, LineKind::Del] {
        let job = line_job(
            &line(kind, "let answer = 42; // note"),
            Gutter::Both,
            Language::Rust,
            &palette,
            base,
            &font,
        );
        let background = line_background(&palette, kind);
        assert_ne!(background, Color32::TRANSPARENT);
        assert!(
            job.sections
                .iter()
                .all(|section| section.format.background == background),
            "every part of an added or removed line should carry the tinted background"
        );
        let colors: Vec<_> = job
            .sections
            .iter()
            .map(|section| section.format.color)
            .collect();
        assert!(
            colors.contains(&palette.keyword),
            "keywords should keep their syntax color"
        );
        assert!(
            colors.contains(&palette.number),
            "numbers should keep their syntax color"
        );
        assert!(
            colors.contains(&palette.comment),
            "comments should keep their syntax color"
        );
    }
}

#[test]
fn next_diff_button_scrolls_to_the_next_change() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    let mut patch =
        String::from("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,200 +1,200 @@\n");
    for line in 0..200 {
        match line {
            0 => patch.push_str("-old first\n+new first\n"),
            150 => patch.push_str("-old second\n+new second\n"),
            _ => patch.push_str(&format!(" line {line}\n")),
        }
    }

    let mut harness = Harness::builder()
        .with_size([600.0, 300.0])
        .with_max_steps(64)
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, viewer: &mut DiffViewer| {
                viewer.show(ui, &patch, "src/main.rs");
            },
            DiffViewer::with_layout(DiffView::Split),
        );
    harness.run();

    let before = harness
        .ctx
        .data(|data| data.get_temp::<(f32, f32)>(egui::Id::unique(SPLIT_SCROLL_TEST_KEY)))
        .expect("split scroll offsets were recorded");
    harness.get_by_label("↓").click();
    harness.run();
    let after = harness
        .ctx
        .data(|data| data.get_temp::<(f32, f32)>(egui::Id::unique(SPLIT_SCROLL_TEST_KEY)))
        .expect("split scroll offsets were recorded");

    assert!(
        after.0 > before.0 + 1.0,
        "next diff did not scroll: {before:?} -> {after:?}"
    );
    assert!(
        (after.0 - after.1).abs() < 0.5,
        "panes are not aligned after navigating: {after:?}"
    );
}

#[test]
fn split_view_scrolls_both_sides_together() {
    use egui_kittest::Harness;

    let mut patch =
        String::from("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,200 +1,200 @@\n");
    for line in 0..200 {
        patch.push_str(&format!(" line {line}\n"));
    }

    let mut harness = Harness::builder()
        .with_size([600.0, 300.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, viewer: &mut DiffViewer| {
                viewer.show(ui, &patch, "src/main.rs");
            },
            DiffViewer::with_layout(DiffView::Split),
        );
    harness.run();

    harness.hover_at(egui::pos2(450.0, 180.0));
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -300.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::default(),
    });
    harness.run();

    let (old, new) = harness
        .ctx
        .data(|data| data.get_temp::<(f32, f32)>(egui::Id::unique(SPLIT_SCROLL_TEST_KEY)))
        .expect("split scroll offsets were recorded");
    assert!(new > 0.0, "the right side did not scroll");
    assert!(
        (old - new).abs() < 0.5,
        "left side scrolled to {old}, right side to {new}"
    );
}

#[test]
fn split_view_only_highlights_changed_rows() {
    let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
    let font = FontId::monospace(12.0);
    let base = Color32::from_rgb(232, 236, 242);
    let line = |kind, text: &str| DiffLine {
        kind,
        old_no: Some(1),
        new_no: Some(1),
        text: text.to_owned(),
    };

    let context = (
        Some(line(LineKind::Context, "let answer = 42;")),
        Some(line(LineKind::Context, "let answer = 42;")),
    );
    for side in [Side::Old, Side::New] {
        let job = split_row_job(&context, side, Language::Rust, &palette, base, &font);
        assert!(
            job.sections
                .iter()
                .all(|section| section.format.background == Color32::TRANSPARENT),
            "unchanged code should not be tinted"
        );
        assert!(
            job.sections
                .iter()
                .any(|section| section.format.color == palette.keyword),
            "unchanged code should still be syntax highlighted"
        );
    }

    let changed = (
        Some(line(LineKind::Del, "let answer = 41;")),
        Some(line(LineKind::Add, "let answer = 42;")),
    );
    for side in [Side::Old, Side::New] {
        let job = split_row_job(&changed, side, Language::Rust, &palette, base, &font);
        assert!(
            job.sections
                .iter()
                .any(|section| section.format.background != Color32::TRANSPARENT),
            "changed rows should be highlighted"
        );
    }
}

#[test]
fn unified_view_shows_one_line_number_column() {
    let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
    let font = FontId::monospace(12.0);
    let base = Color32::from_rgb(232, 236, 242);
    let line = |kind, old_no, new_no, text: &str| DiffLine {
        kind,
        old_no,
        new_no,
        text: text.to_owned(),
    };

    let context = line(LineKind::Context, Some(7), Some(7), "same");
    let job = line_job(
        &context,
        Gutter::Unified,
        Language::Plain,
        &palette,
        base,
        &font,
    );
    assert_eq!(job.text.matches("    7").count(), 1);

    let removed = line(LineKind::Del, Some(8), None, "old");
    let job = line_job(
        &removed,
        Gutter::Unified,
        Language::Plain,
        &palette,
        base,
        &font,
    );
    assert_eq!(job.text.matches("    8").count(), 1);

    let added = line(LineKind::Add, None, Some(9), "new");
    let job = line_job(
        &added,
        Gutter::Unified,
        Language::Plain,
        &palette,
        base,
        &font,
    );
    assert_eq!(job.text.matches("    9").count(), 1);
}

#[test]
fn header_path_does_not_overlap_the_change_arrows() {
    use egui_kittest::{Harness, kittest::Queryable as _};

    let path = "src/a/very/long/path/that/keeps/going/until/it/cannot/fit/in/the/header/file.rs";
    let mut harness = Harness::builder()
        .with_size([360.0, 240.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, viewer: &mut DiffViewer| {
                viewer.show(ui, PATCH, path);
            },
            DiffViewer::default(),
        );
    harness.run();

    let path_rect = harness
        .query_by_label(path)
        .expect("file name label")
        .rect();
    let next = harness
        .query_by_label("↓")
        .expect("next diff button")
        .rect();
    assert!(
        path_rect.right() <= next.left(),
        "file name overlaps the change arrows: name={path_rect:?} next={next:?}"
    );
}

#[test]
fn ellipsizes_long_paths_on_the_left() {
    assert_eq!(ellipsize_left("src/lib.rs", 20), "src/lib.rs");
    assert_eq!(
        ellipsize_left("src/deeply/nested/file.rs", 12),
        "…ted/file.rs"
    );
    assert_eq!(ellipsize_left("src/lib.rs", 1), "…");
    assert_eq!(ellipsize_left("src/lib.rs", 0), "");
}

#[test]
fn split_view_shows_one_line_number_column_per_side() {
    let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
    let font = FontId::monospace(12.0);
    let base = Color32::from_rgb(232, 236, 242);
    let row = (
        Some(DiffLine {
            kind: LineKind::Del,
            old_no: Some(7),
            new_no: None,
            text: "old".to_owned(),
        }),
        Some(DiffLine {
            kind: LineKind::Add,
            old_no: None,
            new_no: Some(9),
            text: "new".to_owned(),
        }),
    );

    let old = split_row_job(&row, Side::Old, Language::Plain, &palette, base, &font);
    assert_eq!(old.text.matches("    7").count(), 1);
    assert!(!old.text.contains("    9"));

    let new = split_row_job(&row, Side::New, Language::Plain, &palette, base, &font);
    assert_eq!(new.text.matches("    9").count(), 1);
    assert!(!new.text.contains("    7"));
}

fn line(kind: LineKind, old_no: Option<u32>, new_no: Option<u32>, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old_no,
        new_no,
        text: text.to_owned(),
    }
}

#[test]
fn selectable_content_excludes_line_numbers_and_markers() {
    let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
    let font = FontId::monospace(12.0);
    let base = Color32::from_rgb(232, 236, 242);

    let context = line(LineKind::Context, Some(7), Some(7), "same");
    let parts = line_parts(
        &context,
        Gutter::Both,
        Language::Plain,
        &palette,
        base,
        &font,
    );
    assert!(parts.gutter.text.contains('7'));
    assert_eq!(parts.content.text, "same");
    assert!(!parts.content.text.contains('7'));

    let removed = line(LineKind::Del, Some(8), None, "old");
    let parts = line_parts(
        &removed,
        Gutter::Unified,
        Language::Plain,
        &palette,
        base,
        &font,
    );
    assert!(parts.gutter.text.trim_end().ends_with('-'));
    assert_eq!(parts.content.text, "old");
    assert!(!parts.content.text.contains('8'));

    let added = line(LineKind::Add, None, Some(9), "new");
    let parts = line_parts(
        &added,
        Gutter::Unified,
        Language::Plain,
        &palette,
        base,
        &font,
    );
    assert!(parts.gutter.text.trim_end().ends_with('+'));
    assert_eq!(parts.content.text, "new");
    assert!(!parts.content.text.contains('9'));
}

#[test]
fn word_highlighting_keeps_syntax_colors_and_markers() {
    let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
    let font = FontId::monospace(12.0);
    let base = Color32::from_rgb(232, 236, 242);
    let removed = line(LineKind::Del, Some(4), None, "let x = 1;");

    let parts = word_parts(
        &removed,
        "let x = 1;",
        "let x = 2;",
        WordSide::Removed,
        Gutter::Unified,
        Language::Rust,
        &palette,
        base,
        &font,
    );
    assert!(parts.gutter.text.trim_end().ends_with('-'));
    assert_eq!(parts.content.text, "let x = 1;");
    assert!(!parts.content.text.contains('4'));
    assert!(
        parts
            .content
            .sections
            .iter()
            .any(|section| section.format.color == palette.keyword),
        "the removed line should still be syntax highlighted"
    );
    assert!(
        parts
            .content
            .sections
            .iter()
            .all(|section| section.format.background != Color32::TRANSPARENT),
        "the removed line should keep its tinted background"
    );
    assert!(
        parts
            .content
            .sections
            .iter()
            .any(|section| section.format.background == line_background(&palette, LineKind::Del)),
        "unchanged words should use the line background"
    );
    assert!(
        parts
            .content
            .sections
            .iter()
            .any(|section| section.format.background != line_background(&palette, LineKind::Del)),
        "changed words should keep the stronger word highlight"
    );
}

#[test]
fn split_row_parts_separate_numbers_from_code() {
    let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
    let font = FontId::monospace(12.0);
    let base = Color32::from_rgb(232, 236, 242);
    let row = (
        Some(line(LineKind::Del, Some(7), None, "old")),
        Some(line(LineKind::Add, None, Some(9), "new")),
    );

    let old = split_row_parts(&row, Side::Old, Language::Plain, &palette, base, &font);
    assert!(old.gutter.text.contains('7'));
    assert_eq!(old.content.text, "old");
    assert!(!old.content.text.contains('7'));

    let new = split_row_parts(&row, Side::New, Language::Plain, &palette, base, &font);
    assert!(new.gutter.text.contains('9'));
    assert_eq!(new.content.text, "new");
    assert!(!new.content.text.contains('9'));
}

#[test]
fn selecting_lines_copies_only_code() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;

    let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,3 @@\n alpha\n beta\n gamma\n";
    let mut harness = Harness::builder()
        .with_size([640.0, 240.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, viewer: &mut DiffViewer| {
                viewer.show(ui, patch, "src/main.rs");
            },
            DiffViewer::default(),
        );
    harness.run();

    let start = harness
        .query_by_label("alpha")
        .expect("first context line")
        .rect()
        .left_center();
    let end = harness
        .query_by_label("gamma")
        .expect("last context line")
        .rect()
        .right_center();

    harness.hover_at(start);
    harness.step();
    harness.drag_at(start);
    harness.step();
    harness.hover_at(end);
    harness.step();
    harness.event(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();

    let copied = harness
        .output()
        .platform_output
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            egui::OutputCommand::TextSelectionSettled(text) => Some(text.clone()),
            _ => None,
        });

    assert_eq!(
        copied.as_deref(),
        Some("alpha\nbeta\ngamma"),
        "selection should copy only the code, without line numbers or markers"
    );
}

#[test]
fn clips_megabyte_lines_and_skips_word_diffing() {
    let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
    let font = FontId::monospace(12.0);
    let base = Color32::from_rgb(232, 236, 242);
    let mut long = "x".repeat(500_000);
    long.push_str("old");
    let old_line = line(LineKind::Del, Some(1), None, &long);
    let replaced = long.replace("old", "new");
    let new_line = line(LineKind::Add, None, Some(1), &replaced);

    let parts = line_parts(
        &old_line,
        Gutter::Unified,
        Language::Json,
        &palette,
        base,
        &font,
    );
    assert!(parts.content.text.contains("line clipped"));
    assert!(parts.content.text.len() < 5000);

    let word = word_parts(
        &old_line,
        &old_line.text,
        &new_line.text,
        WordSide::Removed,
        Gutter::Unified,
        Language::Json,
        &palette,
        base,
        &font,
    );
    assert!(word.content.text.contains("line clipped"));
    assert!(
        word.content
            .sections
            .iter()
            .all(|section| section.format.background == line_background(&palette, LineKind::Del)),
        "long paired lines should skip the expensive word diff"
    );
}

#[test]
fn virtualizes_a_large_diff_without_laying_out_hidden_rows() {
    use egui_kittest::Harness;

    let mut patch = String::from(
        "diff --git a/big.json b/big.json\n--- a/big.json\n+++ b/big.json\n@@ -1,5000 +1,5000 @@\n",
    );
    let huge = "x".repeat(100_000);
    patch.push_str(&format!("-{huge}\n+{}\n", "y".repeat(100_000)));
    for index in 1..5000 {
        patch.push_str(&format!(" {index}\n"));
    }

    for layout in [DiffView::Unified, DiffView::Split] {
        let source = patch.clone();
        let mut harness = Harness::builder()
            .with_size([640.0, 320.0])
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, viewer: &mut DiffViewer| {
                    viewer.show(ui, &source, "big.json");
                },
                DiffViewer::with_layout(layout),
            );
        harness.run();
    }
}

#[test]
fn switching_to_a_deeper_change_does_not_fall_back_to_the_top() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;
    use git_centola_types::ReviewFile;

    let make = |first_change: usize, lines: usize| {
        let mut patch = String::from(
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,4000 +1,4000 @@\n",
        );
        for line in 0..lines {
            if line == first_change {
                patch.push_str("-oldmarker\n+newmarker\n");
            } else {
                patch.push_str(&format!(" line {line}\n"));
            }
        }
        patch
    };
    let file = |path: &str, diff: String| ReviewFile {
        old_path: path.to_owned(),
        new_path: path.to_owned(),
        new_file: false,
        deleted_file: false,
        renamed_file: false,
        diff,
        binary: None,
        is_submodule: None,
    };
    // File A is short enough that its max scroll offset is far above the
    // first change of file B. Jumping to B's change used to look like overscroll
    // against A's stale bounds, so the view coasted back to the top.
    let files = [
        file("src/a.rs", make(0, 1000)),
        file("src/b.rs", make(3000, 4000)),
    ];
    for layout in [DiffView::Unified, DiffView::Split] {
        let files = files.clone();
        let mut harness = Harness::builder()
            .with_size([900.0, 400.0])
            .with_max_steps(64)
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (DiffViewer, usize)| {
                    let (viewer, selected) = state;
                    let height = ui.available_height();
                    crate::agent::show_file_changes(
                        ui,
                        &files,
                        selected,
                        viewer,
                        height,
                        "test-files",
                    );
                },
                (DiffViewer::with_layout(layout), 0usize),
            );
        harness.run();
        harness.get_by_label_contains("src/b.rs").click();
        for _ in 0..8 {
            harness.step();
        }
        let marker = harness
            .query_by_label_contains("newmarker")
            .unwrap_or_else(|| panic!("{layout:?}: the first change of the new file scrolled away"))
            .rect();
        assert!(
            marker.top() >= 0.0 && marker.bottom() <= 400.0,
            "{layout:?}: the first change should stay in view, got {marker:?}"
        );
    }
}
