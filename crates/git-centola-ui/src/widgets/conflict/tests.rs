use super::*;

const MARKED: &str = "one\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\nthree\n";

fn selections_for(blocks: &[ConflictBlock]) -> Vec<BlockSelection> {
    blocks
        .iter()
        .map(|block| BlockSelection {
            ours: vec![false; block.ours.len()],
            theirs: vec![false; block.theirs.len()],
            chosen: None,
        })
        .collect()
}

fn numbers(len: usize) -> Vec<u32> {
    (1..=len as u32).collect()
}

fn rows_for(blocks: &[ConflictBlock]) -> Vec<Vec<BlockRow>> {
    blocks
        .iter()
        .map(|block| {
            pair_block_lines(
                &block.ours,
                &block.theirs,
                &numbers(block.ours.len()),
                &numbers(block.theirs.len()),
            )
        })
        .collect()
}

#[test]
fn parses_two_way_conflict_blocks() {
    let blocks = parse_conflict_blocks(MARKED);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].start_line, 1);
    assert_eq!(blocks[0].end_line, 6);
    assert_eq!(blocks[0].ours, vec!["ours"]);
    assert_eq!(blocks[0].theirs, vec!["theirs"]);
    assert_eq!(blocks[0].base, None);
}

#[test]
fn parses_diff3_base_section() {
    let text = "<<<<<<< HEAD\na\n||||||| base\nb\n=======\nc\n>>>>>>> other\n";
    let blocks = parse_conflict_blocks(text);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].base.as_deref(), Some(&["b".to_owned()][..]));
}

#[test]
fn ignores_unterminated_markers() {
    assert!(parse_conflict_blocks("<<<<<<< HEAD\nours\n").is_empty());
}

#[test]
fn splices_chosen_sides_and_keeps_markers_when_untouched() {
    let blocks = parse_conflict_blocks(MARKED);
    let untouched = splice_conflict(MARKED, &blocks, &[None]);
    assert_eq!(untouched, MARKED);
    let ours = splice_conflict(MARKED, &blocks, &[Some(ConflictSide::Ours)]);
    assert_eq!(ours, "one\nours\nthree\n");
    let theirs = splice_conflict(MARKED, &blocks, &[Some(ConflictSide::Theirs)]);
    assert_eq!(theirs, "one\ntheirs\nthree\n");
}

#[test]
fn handles_multiple_blocks() {
    let text = "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\nmid\n<<<<<<< a\n3\n=======\n4\n>>>>>>> b\n";
    let blocks = parse_conflict_blocks(text);
    assert_eq!(blocks.len(), 2);
    let result = splice_conflict(
        text,
        &blocks,
        &[Some(ConflictSide::Ours), Some(ConflictSide::Theirs)],
    );
    assert_eq!(result, "1\nmid\n4\n");
}

#[test]
fn pairs_context_and_changed_lines() {
    let rows = pair_block_lines(
        &["same".to_owned(), "old".to_owned()],
        &["same".to_owned(), "new".to_owned(), "extra".to_owned()],
        &numbers(2),
        &numbers(3),
    );
    assert_eq!(rows.len(), 3);
    assert!(is_context_row(&rows[0]));
    assert_eq!(rows[1].ours.as_ref().unwrap().line.kind, LineKind::Del);
    assert_eq!(rows[1].theirs.as_ref().unwrap().line.kind, LineKind::Add);
    assert!(rows[2].ours.is_none());
    assert_eq!(rows[2].theirs.as_ref().unwrap().line.kind, LineKind::Add);
}

#[test]
fn uses_side_file_line_numbers() {
    let text = "one\n<<<<<<< HEAD\na\nb\n=======\nx\n>>>>>>> branch\nthree\n";
    let mut resolver = ConflictResolver::default();
    resolver.load(
        "src/main.rs",
        None,
        Some("zero\none\na\nb\nthree\n".to_owned()),
        Some("zero\none\nx\nthree\n".to_owned()),
        text,
        false,
    );
    let row = &resolver.block_rows[0][0];
    assert_eq!(row.ours.as_ref().unwrap().line.old_no, Some(3));
    assert_eq!(row.theirs.as_ref().unwrap().line.new_no, Some(3));
    assert_eq!(
        resolver.display[0].row.ours.as_ref().unwrap().line.old_no,
        Some(1)
    );
    assert_eq!(
        resolver.display[0].row.theirs.as_ref().unwrap().line.new_no,
        Some(1)
    );
}

#[test]
fn keeps_markers_until_a_line_is_picked() {
    let blocks = parse_conflict_blocks(MARKED);
    let rows = rows_for(&blocks);
    let selections = selections_for(&blocks);
    assert_eq!(splice_selected(MARKED, &blocks, &rows, &selections), MARKED);
}

#[test]
fn picks_individual_lines_from_either_side() {
    let text = "one\n<<<<<<< HEAD\na\nb\n=======\nx\n>>>>>>> branch\nthree\n";
    let blocks = parse_conflict_blocks(text);
    let rows = rows_for(&blocks);
    let mut selections = selections_for(&blocks);

    selections[0].ours[1] = true;
    assert_eq!(
        splice_selected(text, &blocks, &rows, &selections),
        "one\nb\nthree\n"
    );

    selections[0].theirs[0] = true;
    assert_eq!(
        splice_selected(text, &blocks, &rows, &selections),
        "one\nx\nb\nthree\n"
    );
}

#[test]
fn picks_both_sides_of_the_same_row_in_order() {
    let text = "<<<<<<< HEAD\na\n=======\nx\n>>>>>>> branch\n";
    let blocks = parse_conflict_blocks(text);
    let rows = rows_for(&blocks);
    let mut selections = selections_for(&blocks);
    selections[0].ours[0] = true;
    selections[0].theirs[0] = true;
    assert_eq!(splice_selected(text, &blocks, &rows, &selections), "a\nx\n");
}

#[test]
fn includes_shared_lines_once_when_a_block_is_activated() {
    let text = "<<<<<<< HEAD\nsame\nours\n=======\nsame\ntheirs\n>>>>>>> branch\n";
    let blocks = parse_conflict_blocks(text);
    let rows = rows_for(&blocks);
    let mut selections = selections_for(&blocks);
    selections[0].theirs[1] = true;
    assert_eq!(
        splice_selected(text, &blocks, &rows, &selections),
        "same\ntheirs\n"
    );
}

#[test]
fn choosing_a_side_selects_all_of_its_lines() {
    let text = "one\n<<<<<<< HEAD\na\nb\n=======\nx\n>>>>>>> branch\nthree\n";
    let mut resolver = ConflictResolver::default();
    resolver.load(
        "src/main.rs",
        None,
        Some("one\na\nb\nthree\n".to_owned()),
        Some("one\nx\nthree\n".to_owned()),
        text,
        false,
    );
    resolver.choose(0, ConflictSide::Ours);
    assert_eq!(resolver.result, "one\na\nb\nthree\n");
    resolver.choose(0, ConflictSide::Theirs);
    assert_eq!(resolver.result, "one\nx\nthree\n");
}

#[test]
fn toggling_a_line_mixes_sides() {
    let text = "one\n<<<<<<< HEAD\na\nb\n=======\nx\n>>>>>>> branch\nthree\n";
    let mut resolver = ConflictResolver::default();
    resolver.load(
        "src/main.rs",
        None,
        Some("one\na\nb\nthree\n".to_owned()),
        Some("one\nx\nthree\n".to_owned()),
        text,
        false,
    );
    resolver.toggle_line(0, ConflictSide::Ours, 0);
    resolver.toggle_line(0, ConflictSide::Theirs, 0);
    assert_eq!(resolver.result, "one\na\nx\nthree\n");
}

#[test]
fn navigating_blocks_scrolls_the_source_panes() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    let mut result =
        String::from("<<<<<<< HEAD\nfirst ours\n=======\nfirst theirs\n>>>>>>> branch\n");
    let mut ours = String::from("first ours\n");
    let mut theirs = String::from("first theirs\n");
    for index in 0..80 {
        let line = format!("common {index}");
        result.push_str(&line);
        result.push('\n');
        ours.push_str(&line);
        ours.push('\n');
        theirs.push_str(&line);
        theirs.push('\n');
    }
    result.push_str("<<<<<<< HEAD\nsecond ours\n=======\nsecond theirs\n>>>>>>> branch\n");
    ours.push_str("second ours\n");
    theirs.push_str("second theirs\n");

    let mut resolver = ConflictResolver::default();
    resolver.load("src/main.rs", None, Some(ours), Some(theirs), result, false);

    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_max_steps(64)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, resolver: &mut ConflictResolver| {
                resolver.show_body(ui, None);
            },
            resolver,
        );
    harness.run();

    assert_eq!(harness.state().active, 0);
    let before = harness.state().scroll_fraction;
    harness.get_by_label("↓").click();
    harness.run();

    assert_eq!(harness.state().active, 1);
    assert!(
        harness.state().scroll_fraction > before,
        "panes did not scroll to the next block: {before} -> {}",
        harness.state().scroll_fraction
    );
}

#[test]
fn scrolling_the_incoming_pane_moves_the_current_pane() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    let mut result = String::from("<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\n");
    let mut ours = String::from("ours\n");
    let mut theirs = String::from("theirs\n");
    for index in 0..80 {
        let line = format!("common {index}");
        result.push_str(&line);
        result.push('\n');
        ours.push_str(&line);
        ours.push('\n');
        theirs.push_str(&line);
        theirs.push('\n');
    }
    let mut resolver = ConflictResolver::default();
    resolver.load("src/main.rs", None, Some(ours), Some(theirs), result, false);

    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_max_steps(64)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, resolver: &mut ConflictResolver| {
                resolver.show_body(ui, None);
            },
            resolver,
        );
    harness.run();

    let before = harness
        .query_all_by_label("common 10")
        .next()
        .expect("current line")
        .rect()
        .top();
    let incoming = harness
        .query_all_by_label("common 10")
        .nth(1)
        .expect("incoming line")
        .rect()
        .center();
    harness.hover_at(incoming);
    harness.run();
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -300.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run();

    let after = harness
        .query_all_by_label("common 10")
        .next()
        .expect("current line")
        .rect()
        .top();
    assert!(
        after < before - 1.0,
        "current pane did not follow the incoming pane: {before} -> {after}"
    );
}

#[test]
fn scrolling_a_source_pane_scrolls_the_result_editor() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    let mut result = String::from("<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\n");
    let mut ours = String::from("ours\n");
    let mut theirs = String::from("theirs\n");
    for index in 0..160 {
        let line = format!("common {index}");
        result.push_str(&line);
        result.push('\n');
        ours.push_str(&line);
        ours.push('\n');
        theirs.push_str(&line);
        theirs.push('\n');
    }
    let mut resolver = ConflictResolver::default();
    resolver.load("src/main.rs", None, Some(ours), Some(theirs), result, false);

    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .with_max_steps(16)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, resolver: &mut ConflictResolver| {
                resolver.show_body(ui, None);
            },
            resolver,
        );
    harness.run();

    let target = harness
        .query_all_by_label_contains("common 1")
        .next()
        .expect("common line in a source pane")
        .rect()
        .center();
    harness.hover_at(target);
    harness.run();
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -120.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run();

    let (top, editor, _) = editor_scroll(&harness);
    assert!(top > 0.0, "source pane did not scroll: {top}");
    assert!(editor > 0.0, "result editor did not follow: {editor}");

    // The editor keeps its own scroll position, so it must be able to reach
    // its own bottom even when it is taller than the source panes.
    let editor_pos = harness
        .get_by_label("Result — edit to resolve")
        .rect()
        .center()
        + egui::vec2(0.0, 30.0);
    harness.hover_at(editor_pos);
    harness.run();
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -100_000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run();

    let (top_after, editor_after, editor_max) = editor_scroll(&harness);
    assert!(
        editor_after >= editor_max - 0.5,
        "result editor did not reach the bottom: {editor_after} / {editor_max}"
    );
    assert!(
        top_after > top,
        "source panes did not follow the editor: {top} -> {top_after}"
    );
}

fn editor_scroll(harness: &egui_kittest::Harness<'_, ConflictResolver>) -> (f32, f32, f32) {
    harness
        .ctx
        .data(|data| data.get_temp::<(f32, f32, f32)>(egui::Id::unique(EDITOR_SCROLL_TEST_KEY)))
        .expect("scroll offsets recorded")
}
