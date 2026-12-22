use super::*;
fn commit(id: &str, parents: &[&str]) -> Commit {
    Commit {
        id: id.to_owned(),
        short_id: id.chars().take(7).collect(),
        summary: id.to_owned(),
        author_name: "Test".to_owned(),
        author_email: "test@example.com".to_owned(),
        authored_at: "2026-01-01T00:00:00+00:00".to_owned(),
        parents: parents.iter().map(|parent| (*parent).to_owned()).collect(),
        refs: Vec::new(),
    }
}

fn stash(selector: &str, base: &str, message: &str) -> StashEntry {
    StashEntry {
        selector: selector.to_owned(),
        id: format!("id-{selector}"),
        base: base.to_owned(),
        message: message.to_owned(),
    }
}

#[test]
fn lays_out_linear_history_in_one_lane() {
    let commits = vec![commit("c", &["b"]), commit("b", &["a"]), commit("a", &[])];
    let layout = GraphLayout::from_commits(&commits);

    assert_eq!(layout.lane_count, 1);
    assert_eq!(layout.rows.len(), 3);
    assert!(layout.rows.iter().all(|row| row.lane == 0));
    assert_eq!(layout.rows[0].parents, vec![0]);
    assert!(layout.rows[2].parents.is_empty());
    assert_eq!(layout.rows[0].commit_index, Some(0));
    assert_eq!(layout.rows[1].commit_index, Some(1));
    assert_eq!(layout.rows[2].commit_index, Some(2));
}

#[test]
fn splits_and_rejoins_on_a_merge() {
    let commits = vec![
        commit("merge", &["left", "right"]),
        commit("left", &["root"]),
        commit("right", &["root"]),
        commit("root", &[]),
    ];
    let layout = GraphLayout::from_commits(&commits);

    assert_eq!(layout.lane_count, 2);
    assert_eq!(layout.rows[0].lane, 0);
    assert_eq!(layout.rows[0].parents, vec![0, 1]);
    assert!(layout.rows[0].is_merge);
    assert_eq!(layout.rows[1].lane, 0);
    assert_eq!(layout.rows[2].lane, 1);
    assert_eq!(layout.rows[2].parents, vec![0]);
    assert_eq!(layout.rows[3].lane, 0);
    assert!(layout.rows[3].lanes_below.is_empty());
}

#[test]
fn gives_disconnected_roots_independent_rows() {
    let commits = vec![commit("a", &[]), commit("b", &[])];
    let layout = GraphLayout::from_commits(&commits);

    assert_eq!(layout.lane_count, 1);
    assert!(layout.rows.iter().all(|row| row.lane == 0));
    assert!(layout.rows[0].lanes_below.is_empty());
    assert!(layout.rows[1].lanes_below.is_empty());
}

#[test]
fn prefixes_the_operation_and_omits_stashes_without_a_loaded_base() {
    let commits = vec![commit("head", &[]), commit("root", &[])];
    let stashes = vec![stash("stash@{0}", "missing", "WIP fixture")];
    let layout =
        GraphLayout::from_view(&commits, Some(OperationKind::Rebase), &stashes, 0, None, 0);

    assert_eq!(layout.rows.len(), 3);
    assert_eq!(layout.rows[0].kind, GraphNodeKind::Operation);
    assert_eq!(layout.rows[0].label, "Rebase in progress");
    assert!(
        layout
            .rows
            .iter()
            .all(|row| row.kind != GraphNodeKind::Stash)
    );
    assert_eq!(layout.rows[1].kind, GraphNodeKind::Commit);
    assert_eq!(layout.rows[1].commit_id, "head");
    assert_eq!(layout.lane_count, 1);
}

#[test]
fn places_the_conflict_status_directly_above_its_head() {
    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_view(
        &commits,
        Some(OperationKind::Merge),
        &[],
        2,
        Some("head"),
        0,
    );

    assert_eq!(layout.rows.len(), 3);
    assert_eq!(layout.rows[0].kind, GraphNodeKind::Operation);
    assert_eq!(layout.rows[1].kind, GraphNodeKind::Conflict);
    assert_eq!(layout.rows[1].label, "2 merge conflicts");
    assert_eq!(layout.rows[1].lane, layout.rows[2].lane);
    assert_eq!(layout.rows[1].parents, vec![layout.rows[2].lane]);
    assert_eq!(layout.rows[2].kind, GraphNodeKind::Commit);
}

#[test]
fn places_pending_changes_directly_above_their_head() {
    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_view(&commits, None, &[], 0, Some("head"), 2);

    assert_eq!(layout.rows.len(), 2);
    assert_eq!(layout.rows[0].kind, GraphNodeKind::PendingChanges);
    assert_eq!(layout.rows[0].label, "2 pending changes");
    assert_eq!(layout.rows[0].lane, layout.rows[1].lane);
    assert_eq!(layout.rows[0].parents, vec![layout.rows[1].lane]);
    assert_eq!(layout.rows[1].kind, GraphNodeKind::Commit);
}

#[test]
fn omits_pending_changes_when_the_worktree_is_clean() {
    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_view(&commits, None, &[], 0, Some("head"), 0);

    assert_eq!(layout.rows.len(), 1);
    assert_eq!(layout.rows[0].kind, GraphNodeKind::Commit);
}

#[test]
fn places_pending_changes_above_conflicts() {
    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_view(
        &commits,
        Some(OperationKind::Merge),
        &[],
        1,
        Some("head"),
        1,
    );

    assert_eq!(layout.rows.len(), 4);
    assert_eq!(layout.rows[0].kind, GraphNodeKind::Operation);
    assert_eq!(layout.rows[1].kind, GraphNodeKind::PendingChanges);
    assert_eq!(layout.rows[1].label, "1 pending change");
    assert_eq!(layout.rows[2].kind, GraphNodeKind::Conflict);
    assert_eq!(layout.rows[3].kind, GraphNodeKind::Commit);
}

#[test]
fn clicking_the_pending_changes_row_opens_the_detail_panel() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_view(&commits, None, &[], 0, Some("head"), 1);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.1 = response.action;
                }
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    harness.get_by_label("1 pending change").click();
    harness.run();

    assert_eq!(harness.state().1, Some(GraphAction::OpenPendingChanges));
}

#[test]
fn clicking_the_conflict_row_opens_the_resolver() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_view(
        &commits,
        Some(OperationKind::Merge),
        &[],
        1,
        Some("head"),
        0,
    );
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.1 = response.action;
                }
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    harness.get_by_label("1 merge conflict").click();
    harness.run();

    assert_eq!(harness.state().1, Some(GraphAction::OpenConflicts));
}

#[test]
fn joins_a_stash_to_its_originating_commit() {
    let commits = vec![
        commit("head", &["base"]),
        commit("base", &["root"]),
        commit("root", &[]),
    ];
    let stashes = vec![stash("stash@{0}", "base", "WIP fixture")];
    let layout = GraphLayout::from_view(&commits, None, &stashes, 0, None, 0);

    assert_eq!(layout.rows.len(), 4);
    assert_eq!(layout.rows[0].kind, GraphNodeKind::Commit);
    assert_eq!(layout.rows[1].kind, GraphNodeKind::Stash);
    assert_eq!(layout.rows[1].commit_id, "stash:stash@{0}");
    assert_eq!(layout.rows[1].parents, vec![0]);
    assert_eq!(layout.rows[2].kind, GraphNodeKind::Commit);
    assert_eq!(layout.rows[2].commit_id, "base");
    assert_eq!(layout.lane_count, 2);
}

#[test]
fn places_a_stash_directly_above_its_base_when_nothing_else_uses_the_lane() {
    let commits = vec![commit("head", &[])];
    let stashes = vec![stash("stash@{0}", "head", "WIP fixture")];
    let layout = GraphLayout::from_view(&commits, None, &stashes, 0, None, 0);

    assert_eq!(layout.rows.len(), 2);
    assert_eq!(layout.rows[0].kind, GraphNodeKind::Stash);
    assert_eq!(layout.rows[0].lane, 0);
    assert_eq!(layout.rows[0].parents, vec![0]);
    assert_eq!(layout.rows[1].kind, GraphNodeKind::Commit);
    assert_eq!(layout.rows[1].lane, 0);
    assert_eq!(layout.lane_count, 1);
}

#[test]
fn branch_chip_opens_a_context_menu_on_right_click() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut head = commit("head", &[]);
    head.refs = vec!["HEAD -> main".to_owned()];
    let commits = vec![head];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>)| {
                state.1 = Some(ui.cursor().min);
                let _ = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(12.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    assert!(harness.query_by_label("Copy branch name").is_some());
    assert!(harness.query_by_label("Rebase onto this branch").is_some());
    assert!(harness.query_by_label("Interactive rebase…").is_some());
}

#[test]
fn slash_named_local_branch_chip_offers_local_deletion() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut head = commit("head", &[]);
    head.refs = vec!["refs/heads/centola/coder-run1".to_owned()];
    let commits = vec![head];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>)| {
                state.1 = Some(ui.cursor().min);
                let _ = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(12.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    assert!(harness.query_by_label("Delete branch").is_some());
    assert!(harness.query_by_label("Delete remote branch").is_none());
}

#[test]
fn stash_row_opens_a_context_menu_on_right_click() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let stashes = vec![stash("stash@{0}", "head", "WIP fixture")];
    let layout = GraphLayout::from_view(&commits, None, &stashes, 0, None, 0);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>)| {
                state.1 = Some(ui.cursor().min);
                let _ = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(12.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    assert!(harness.query_by_label("Apply").is_some());
    assert!(harness.query_by_label("Pop").is_some());
    assert!(harness.query_by_label("Delete stash…").is_some());
}

#[test]
fn stash_context_menu_applies_the_stash() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let stashes = vec![stash("stash@{0}", "head", "WIP fixture")];
    let layout = GraphLayout::from_view(&commits, None, &stashes, 0, None, 0);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>, Option<GraphAction>)| {
                state.1 = Some(ui.cursor().min);
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.2 = response.action;
                }
            },
            (GraphInteraction::default(), None, None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(12.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    harness.get_by_label("Apply").click();
    harness.run();

    assert_eq!(
        harness.state().2,
        Some(GraphAction::StashApply("stash@{0}".to_owned()))
    );
}

#[test]
fn double_clicking_a_local_branch_chip_checks_it_out() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut head = commit("head", &[]);
    head.refs = vec!["HEAD -> main".to_owned()];
    let commits = vec![head];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.1 = response.action;
                }
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    let chip = harness.get_by_label("main");
    chip.click();
    chip.click();
    harness.run();

    assert_eq!(
        harness.state().1,
        Some(GraphAction::Checkout("main".to_owned()))
    );
}

#[test]
fn double_clicking_a_remote_branch_chip_checks_out_and_updates_it() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut head = commit("head", &[]);
    head.refs = vec!["origin/main".to_owned()];
    let commits = vec![head];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.1 = response.action;
                }
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    let chip = harness.get_by_label("main");
    chip.click();
    chip.click();
    harness.run();

    assert_eq!(
        harness.state().1,
        Some(GraphAction::CheckoutRemoteBranch {
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
        })
    );
}

#[test]
fn clicking_a_remote_branch_chip_syncs_its_local_branch() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut head = commit("head", &[]);
    head.refs = vec!["origin/main".to_owned()];
    let commits = vec![head];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.1 = response.action;
                }
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    harness.get_by_label("main").click();
    harness.run();

    assert_eq!(
        harness.state().1,
        Some(GraphAction::SyncRemoteBranch {
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
        })
    );
}

#[test]
fn double_clicking_a_tag_chip_does_not_check_it_out() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut head = commit("head", &[]);
    head.refs = vec!["tag: v1.0.0".to_owned()];
    let commits = vec![head];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.1 = response.action;
                }
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    let chip = harness.get_by_label("v1.0.0");
    chip.click();
    chip.click();
    harness.run();

    assert_eq!(harness.state().1, None);
}

#[test]
fn commit_context_menu_starts_an_ai_review() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>, Option<GraphAction>)| {
                state.1 = Some(ui.cursor().min);
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.2 = response.action;
                }
            },
            (GraphInteraction::default(), None, None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(700.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    harness.get_by_label("Review with AI").click();
    harness.run();

    assert_eq!(
        harness.state().2,
        Some(GraphAction::ReviewWithAi("head".to_owned()))
    );
}

#[test]
fn commit_context_menu_offers_both_rebase_modes() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>, Option<GraphAction>)| {
                state.1 = Some(ui.cursor().min);
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.2 = response.action;
                }
            },
            (GraphInteraction::default(), None, None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(700.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    assert!(harness.query_by_label("Rebase onto this commit").is_some());
    assert!(harness.query_by_label("Interactive rebase…").is_some());
    harness.get_by_label("Rebase onto this commit").click();
    harness.run();

    assert_eq!(
        harness.state().2,
        Some(GraphAction::RebaseNonInteractive("head".to_owned()))
    );
}

#[test]
fn commit_context_menu_edits_a_commit_message() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>, Option<GraphAction>)| {
                state.1 = Some(ui.cursor().min);
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.2 = response.action;
                }
            },
            (GraphInteraction::default(), None, None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(700.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    assert!(harness.query_by_label("Edit commit message…").is_some());
    harness.get_by_label("Edit commit message…").click();
    harness.run();

    assert_eq!(
        harness.state().2,
        Some(GraphAction::EditCommitMessage("head".to_owned()))
    );
}

#[test]
fn commit_context_menu_copies_the_comment() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 900.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>, Option<GraphAction>)| {
                state.1 = Some(ui.cursor().min);
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.2 = response.action;
                }
            },
            (GraphInteraction::default(), None, None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(700.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    assert!(harness.query_by_label("Copy comment").is_some());
    harness.get_by_label("Copy comment").click();
    harness.run();

    assert_eq!(
        harness.state().2,
        Some(GraphAction::CopyComment("head".to_owned()))
    );
}

#[test]
fn commit_context_menu_ellipsizes_long_reference_checkouts() {
    use egui_kittest::{Harness, kittest::Queryable};

    let reference = "feature/a-very-long-branch-name-that-must-not-widen-the-context-menu";
    let mut head = commit("head", &[]);
    head.refs = vec![reference.to_owned()];
    let commits = vec![head];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>)| {
                state.1 = Some(ui.cursor().min);
                let _ = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(700.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    let checkout_label = format!("Checkout {reference}");
    let checkout = harness.get_by_label(&checkout_label);
    let rect = checkout.rect();
    assert!(
        rect.width() <= theme::MENU_WIDTH + 1.0,
        "checkout item widened the menu to {}px",
        rect.width()
    );
    assert!(
        rect.height() <= 24.0,
        "checkout item wrapped to {}px",
        rect.height()
    );
}

#[test]
fn commit_context_menu_hides_the_ai_review_when_disabled() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>, Option<GraphAction>)| {
                state.1 = Some(ui.cursor().min);
                let response = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
                if response.action.is_some() {
                    state.2 = response.action;
                }
            },
            (
                GraphInteraction {
                    ai_available: false,
                    ..GraphInteraction::default()
                },
                None,
                None,
            ),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pos = start + vec2(700.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    assert!(harness.query_by_label("Checkout").is_some());
    assert!(harness.query_by_label("Review with AI").is_none());
}

#[test]
fn plan_chips_ellipsizes_the_last_partial_chip_and_counts_the_rest() {
    let widths = [50.0, 120.0, 200.0, 80.0];
    let plan = plan_chips(&widths, 240.0, 22.0);

    assert_eq!(plan.full, 2);
    assert_eq!(plan.hidden, 1);
    let ellipsized = plan.ellipsized_width.expect("ellipsized chip");
    assert!(ellipsized >= REF_CHIP_MIN_WIDTH);
    assert!(ellipsized < widths[2]);
}

#[test]
fn plan_chips_ellipsizes_a_single_overlong_reference() {
    let plan = plan_chips(&[500.0], 224.0, 22.0);

    assert_eq!(
        plan,
        ChipPlan {
            full: 0,
            ellipsized_width: Some(224.0),
            hidden: 0,
        }
    );
}

#[test]
fn plan_chips_collapses_into_an_overflow_indicator_when_nothing_fits() {
    let plan = plan_chips(&[30.0, 30.0], 30.0, 22.0);

    assert_eq!(
        plan,
        ChipPlan {
            full: 0,
            ellipsized_width: None,
            hidden: 2,
        }
    );
}

#[test]
fn overflow_hover_lists_hidden_refs_and_opens_their_context_menu() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut head = commit("head", &[]);
    head.refs = vec![
        "feature/a-very-long-branch-name-that-does-not-fit-in-the-column".to_owned(),
        "feature".to_owned(),
        "tag: v1.0.0".to_owned(),
    ];
    let commits = vec![head];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .build_ui_state(
            move |ui, state: &mut GraphInteraction| {
                ui.style_mut().interaction.tooltip_delay = 0.0;
                let _ = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    state,
                );
            },
            GraphInteraction::default(),
        );
    harness.run();

    let overflow = harness.get_by_label("+2");
    harness.hover_at(overflow.rect().center());
    harness.run();

    let pill = harness.get_by_label("feature");
    assert!(
        harness.query_by_label("v1.0.0").is_some(),
        "hidden tags should be shown as pills too"
    );

    let pos = pill.rect().center();
    harness.hover_at(pos);
    harness.run();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    let item = harness.get_by_label("Copy branch name");
    harness.hover_at(item.rect().center());
    harness.run();
    assert!(
        harness.query_by_label("Copy branch name").is_some(),
        "the context menu should stay open while the pointer is over it"
    );
}

#[test]
fn lane_edges_use_a_spline_between_lanes() {
    let from = pos2(10.0, 48.0);
    let to = pos2(46.0, 64.0);
    let points = lane_edge_points(from, to).expect("cross-lane edge");
    assert_eq!(points[0], from);
    assert_eq!(points[3], to);
    assert_eq!(points[1], pos2(10.0, 56.0));
    assert_eq!(points[2], pos2(46.0, 56.0));
    assert!(lane_edge_points(from, pos2(10.0, 64.0)).is_none());
}

#[test]
fn marks_lanes_entered_by_a_cross_lane_parent() {
    let commits = vec![
        commit("merge", &["left", "right"]),
        commit("left", &["root"]),
        commit("right", &["root"]),
        commit("root", &[]),
    ];
    let layout = GraphLayout::from_commits(&commits);
    let lane_count = layout.rows[1].lanes_above.len();

    let entered = lanes_entered_from_above(Some(&layout.rows[0]), lane_count);
    assert!(!entered[0], "the first parent stays in the same lane");
    assert!(entered[1], "the second parent opens a new lane");

    let continuing = lanes_continuing_from_above(Some(&layout.rows[0]), lane_count);
    assert!(continuing[0], "the first parent continues straight down");
    assert!(!continuing[1], "the new lane only arrives as a spline");

    assert!(
        lanes_entered_from_above(None, lane_count)
            .iter()
            .all(|lane| !lane)
    );
    assert!(
        lanes_continuing_from_above(None, lane_count)
            .iter()
            .all(|lane| !lane)
    );
}

#[test]
fn paints_cross_lane_splines_inside_the_graph_column() {
    let mut head = commit("merge", &["left", "right"]);
    head.refs = vec!["HEAD -> main".to_owned()];
    let commits = vec![
        head,
        commit("left", &["root"]),
        commit("right", &["root"]),
        commit("root", &[]),
    ];
    let layout = GraphLayout::from_commits(&commits);
    let ctx = egui::Context::default();
    let mut interaction = GraphInteraction::default();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let _ = CommitGraph::show_rows(
            ui,
            &layout,
            &commits,
            None,
            None,
            0..layout.rows.len(),
            &mut interaction,
        );
    });
    output.textures_delta.clear();

    let mut splines = 0;
    for clipped in &output.shapes {
        if let Shape::CubicBezier(bezier) = &clipped.shape {
            splines += 1;
            for point in bezier.points {
                assert!(
                    point.x >= clipped.clip_rect.left() - 0.5,
                    "spline point {point:?} falls outside the graph clip {:?}",
                    clipped.clip_rect
                );
            }
        }
    }
    assert!(splines > 0, "expected at least one cross-lane spline");
}

#[test]
fn zoom_and_pan_are_clamped() {
    let mut interaction = GraphInteraction::default();
    for _ in 0..100 {
        interaction.zoom_by(2.0);
    }
    assert_eq!(interaction.zoom, MAX_ZOOM);
    for _ in 0..100 {
        interaction.zoom_by(0.5);
    }
    assert_eq!(interaction.zoom, MIN_ZOOM);
    interaction.pan_by(10_000.0);
    assert_eq!(interaction.pan_x, 400.0);
    interaction.reset();
    assert_eq!(interaction, GraphInteraction::default());
}

#[test]
fn commit_hover_tooltip_follows_the_pointer() {
    use egui_kittest::{Harness, kittest::Queryable};

    let commits = vec![commit("head", &[])];
    let layout = GraphLayout::from_commits(&commits);
    let mut harness = Harness::builder()
        .with_size([800.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>)| {
                ui.style_mut().interaction.tooltip_delay = 0.0;
                state.1 = Some(ui.cursor().min);
                let _ = CommitGraph::show_rows(
                    ui,
                    &layout,
                    &commits,
                    None,
                    None,
                    0..layout.rows.len(),
                    &mut state.0,
                );
            },
            (GraphInteraction::default(), None),
        );
    harness.run();

    let start = harness.state().1.expect("row start");
    let pointer = start + vec2(600.0, ROW_HEIGHT / 2.0);
    harness.hover_at(pointer);
    harness.run();

    let tooltip = harness.get_by_label("Test <test@example.com>\nhead").rect();
    let dx = (tooltip.left() - pointer.x)
        .max(pointer.x - tooltip.right())
        .max(0.0);
    let dy = (tooltip.top() - pointer.y)
        .max(pointer.y - tooltip.bottom())
        .max(0.0);
    assert!(
        dx < 60.0 && dy < 60.0,
        "tooltip should appear near the pointer {pointer:?}, got {tooltip:?}"
    );
}
