use super::agent_window::{AGENT_TAB_GUTTER, agent_dock_style};
use super::reviewer::review_state_label;
use super::*;
use git_centola_types::{
    CommandResult, DiffRefs, ForgeKind, ReviewChanges, ReviewCommentStage, ReviewCommitInfo,
    ReviewFile, ReviewRequest, ReviewSeverity,
};

fn request(iid: u64) -> ReviewRequest {
    ReviewRequest {
        iid,
        title: "Fix the thing".to_owned(),
        author: "Ada".to_owned(),
        source_branch: "feature".to_owned(),
        target_branch: "main".to_owned(),
        state: "opened".to_owned(),
        web_url: String::new(),
        updated_at: String::new(),
        draft: false,
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }
}

fn changes(iid: u64) -> ReviewChanges {
    ReviewChanges {
        forge: ForgeKind::GitLab,
        mr: request(iid),
        files: vec![ReviewFile {
            old_path: "src/lib.rs".to_owned(),
            new_path: "src/lib.rs".to_owned(),
            new_file: false,
            deleted_file: false,
            renamed_file: false,
            diff: "diff --git a/src/lib.rs b/src/lib.rs".to_owned(),
            binary: None,
            is_submodule: None,
        }],
        diff_refs: DiffRefs {
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            start_sha: "a".repeat(40),
        },
        commit: None,
        compare: None,
    }
}

fn job(id: &str) -> ReviewJob {
    ReviewJob {
        id: id.to_owned(),
        instructions: String::new(),
        state: ReviewJobState::Done,
        batch_index: 0,
        batch_total: 1,
        batch_step: 0,
        trace: Vec::new(),
        prompts: Vec::new(),
        llm_duration_ms: 0,
        comments: vec![],
        error: None,
        stalled_batch: None,
    }
}

fn agent_job(id: &str) -> AgentJob {
    AgentJob {
        id: id.to_owned(),
        title: String::new(),
        mode: git_centola_types::AgentTaskMode::Build,
        state: git_centola_types::AgentJobState::Running,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 0,
        history_count: 0,
        llm_duration_ms: 0,
        trace: Vec::new(),
        diff_bytes: 0,
        diff_preview: String::new(),
        error: None,
    }
}

fn session(id: &str, iid: u64, state: ReviewJobState, updated_at: u64) -> ReviewSession {
    ReviewSession {
        id: id.to_owned(),
        iid,
        title: "Fix the thing".to_owned(),
        state,
        updated_at,
        provider_id: None,
        comment_count: 0,
        batch_index: 0,
        batch_total: 1,
        llm_duration_ms: 0,
        forge: ForgeKind::GitLab,
        commit: None,
        compare: None,
    }
}

fn comment(status: ReviewCommentStatus) -> ReviewComment {
    ReviewComment {
        id: "c1".to_owned(),
        file_path: "src/lib.rs".to_owned(),
        old_line: None,
        new_line: Some(4),
        severity: ReviewSeverity::Warning,
        body: "Check this".to_owned(),
        suggestion: None,
        suggestion_start_line: None,
        status,
        stage: ReviewCommentStage::Parsed,
        hidden: false,
        discussion_id: None,
        error: None,
    }
}

#[test]
fn loads_merge_request_lists() {
    let mut state = MergeRequestsState::default();
    assert!(state.handle_result(&CommandResult::ReviewRequests {
        requests: vec![request(7)],
    }));
    assert_eq!(state.selected_iid, Some(7));
    assert_eq!(state.requests.len(), 1);
}

#[test]
fn tracks_the_last_ai_review_for_each_merge_request() {
    let mut state = MergeRequestsState::default();
    assert!(state.handle_result(&CommandResult::ReviewSessions {
        sessions: vec![
            session("older", 7, ReviewJobState::Error, 10),
            session("newer", 7, ReviewJobState::Done, 20),
            session("other", 8, ReviewJobState::Running, 30),
        ],
    }));
    assert!(state.sessions_loaded);
    assert_eq!(
        state.latest_review(7).map(|session| session.id.as_str()),
        Some("newer")
    );
    assert_eq!(
        state.latest_review(8).map(|session| session.id.as_str()),
        Some("other")
    );
    assert!(state.latest_review(9).is_none());
}

#[test]
fn ignores_commit_and_compare_reviews_when_matching_merge_requests() {
    let mut state = MergeRequestsState::default();
    let mut commit_review = session("commit", 7, ReviewJobState::Done, 20);
    commit_review.commit = Some("abc12345".to_owned());
    let mut compare_review = session("compare", 7, ReviewJobState::Done, 30);
    compare_review.compare = Some("main...feature".to_owned());
    state.sessions = vec![commit_review, compare_review];
    assert!(state.latest_review(7).is_none());
}

#[test]
fn labels_review_states_for_the_merge_request_table() {
    assert_eq!(review_state_label(ReviewJobState::Running), "Running");
    assert_eq!(review_state_label(ReviewJobState::Paused), "Paused");
    assert_eq!(review_state_label(ReviewJobState::Done), "Done");
    assert_eq!(review_state_label(ReviewJobState::Error), "Error");
    assert_eq!(review_state_label(ReviewJobState::Cancelled), "Cancelled");
}

#[test]
fn merge_request_tab_label_omits_the_id() {
    let session = AgentSession::with_job(RepoId(1), changes(1044), job("session-1"));
    assert_eq!(session.tab_label(), "Fix the thing");
}

#[test]
fn commit_tab_label_omits_the_hash() {
    let mut changes = changes(0);
    changes.commit = Some(ReviewCommitInfo {
        hash: "a".repeat(40),
        short_hash: "abcdef12".to_owned(),
        subject: "Fix the thing".to_owned(),
        author: "Ada".to_owned(),
        timestamp: 0,
        base_hash: None,
    });
    let session = AgentSession::with_job(RepoId(1), changes, job("session-1"));
    assert_eq!(session.tab_label(), "Fix the thing");
}

#[test]
fn reviewed_ref_uses_the_reviewed_head() {
    let mut request_changes = changes(7);
    request_changes.diff_refs.head_sha = "b".repeat(40);
    let request_session = AgentSession::with_job(RepoId(1), request_changes, job("session-1"));
    assert_eq!(request_session.reviewed_ref(), Some("b".repeat(40)));

    let mut commit_changes = changes(0);
    commit_changes.commit = Some(ReviewCommitInfo {
        hash: "c".repeat(40),
        short_hash: "cccccccc".to_owned(),
        subject: "Fix the thing".to_owned(),
        author: "Ada".to_owned(),
        timestamp: 0,
        base_hash: None,
    });
    let commit_session = AgentSession::with_job(RepoId(1), commit_changes, job("session-1"));
    assert_eq!(commit_session.reviewed_ref(), Some("c".repeat(40)));
}

#[test]
fn fix_task_includes_the_comment_and_its_hunk() {
    let mut changes = changes(7);
    changes.files[0].diff = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,4 @@\n fn main() {\n+    let answer = 42;\n     println!(\"{answer}\");\n }\n"
        .to_owned();
    let session = AgentSession::with_job(RepoId(1), changes, job("session-1"));
    let mut target = comment(ReviewCommentStatus::Pending);
    target.new_line = Some(2);

    let task = session.fix_task(&target);

    assert!(task.contains("src/lib.rs"));
    assert!(task.contains("Check this"));
    assert!(task.contains("Warning"));
    assert!(task.contains("let answer = 42"));
}

#[test]
fn saves_edited_comments_automatically() {
    let mut session = AgentSession::with_job(RepoId(1), changes(7), job("session-1"));
    session.job.as_mut().expect("job").comments = vec![comment(ReviewCommentStatus::Pending)];
    session.pending_save = true;
    let mut diff = DiffViewer::default();
    let mut actions = Vec::new();
    egui::__run_test_ui(|ui| {
        actions = session.show(ui, &mut diff, &PublicAiSettings::default());
    });
    assert!(matches!(
        actions.as_slice(),
        [ReviewerAction::SaveComments { session_id, comments }]
            if session_id == "session-1" && comments.len() == 1
    ));
    assert!(!session.pending_save);
}

#[test]
fn updates_comment_status_after_posting() {
    let mut session = AgentSession::with_job(RepoId(1), changes(7), job("session-1"));
    session.job.as_mut().expect("job").comments = vec![comment(ReviewCommentStatus::Approved)];
    assert!(session.handle_result(&CommandResult::ReviewPosted {
        results: vec![git_centola_types::ReviewPostResult {
            id: "c1".to_owned(),
            ok: true,
            discussion_id: Some("d1".to_owned()),
            error: None,
        }],
    }));
    let stored = &session.job.as_ref().expect("job").comments[0];
    assert_eq!(stored.status, ReviewCommentStatus::Posted);
    assert_eq!(stored.discussion_id.as_deref(), Some("d1"));
}

#[test]
fn agent_window_tracks_sessions_by_job_id() {
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(
        RepoId(1),
        changes(7),
        job("session-1"),
    ));
    assert!(window.open);
    assert_eq!(window.session_index("session-1"), Some(0));
    window.remove_session(0);
    assert!(window.sessions.is_empty());
    assert_eq!(window.active, None);
}

#[test]
fn syncing_agent_jobs_creates_one_tab_per_job() {
    let mut window = AgentWindowState::coder();
    let jobs = vec![
        agent_job("agent-1"),
        agent_job("agent-2"),
        agent_job("agent-3"),
    ];
    assert!(window.sync_coder_jobs(RepoId(1), &jobs, None));
    assert_eq!(window.sessions.len(), 3);
    assert_eq!(window.session_order().len(), 3);
    for (session, job) in window.sessions.iter().zip(&jobs) {
        assert!(session.is_implementation());
        let agent = session.coder.as_ref().expect("agent state");
        assert_eq!(agent.jobs, vec![job.clone()]);
        assert_eq!(agent.selected.as_deref(), Some(job.id.as_str()));
    }
}

#[test]
fn syncing_agent_jobs_is_idempotent_and_reuses_the_draft_sponsor() {
    let mut window = AgentWindowState::coder();
    let draft = window.add_coder_session(RepoId(1), None);
    let jobs = vec![agent_job("agent-1"), agent_job("agent-2")];
    assert!(window.sync_coder_jobs(RepoId(1), &jobs, Some(draft)));
    assert_eq!(window.sessions.len(), 2);
    assert_eq!(window.index_of_key(draft), Some(0));
    assert_eq!(
        window.sessions[0].coder.as_ref().expect("agent").jobs[0].id,
        "agent-1"
    );

    assert!(!window.sync_coder_jobs(RepoId(1), &jobs, Some(draft)));
    assert_eq!(window.sessions.len(), 2);
}

#[test]
fn closing_the_agent_window_keeps_running_reviews() {
    let mut window = AgentWindowState::default();
    let mut running = job("session-1");
    running.state = ReviewJobState::Running;
    window.add_session(AgentSession::with_job(RepoId(1), changes(7), running));
    assert!(window.has_running_reviewer());
    window.open = false;
    assert!(!window.open);
    assert_eq!(window.sessions.len(), 1);
    assert!(window.has_running_reviewer());
}

#[test]
fn coder_and_reviewer_windows_have_distinct_identities() {
    let coder = AgentWindowState::coder();
    let reviewer = AgentWindowState::reviewer();
    assert_eq!(coder.kind, AgentWindowKind::Coder);
    assert_eq!(reviewer.kind, AgentWindowKind::Reviewer);
    assert_eq!(coder.kind.title(), "Coder");
    assert_eq!(reviewer.kind.title(), "Reviewer");
    assert_eq!(coder.kind.saved_sessions_title(), "Coder saved sessions");
    assert_eq!(
        reviewer.kind.saved_sessions_title(),
        "Reviewer saved sessions"
    );
    assert_ne!(
        coder.kind.id_prefix(),
        reviewer.kind.id_prefix(),
        "ids must not collide when both windows are open"
    );
}

#[test]
fn coder_tracks_running_agent_work_and_reviewer_tracks_running_reviews() {
    let mut coder = AgentWindowState::coder();
    coder.add_coder_session(RepoId(1), Some(agent_job("agent-1")));
    assert!(coder.has_running_coder());
    assert!(!coder.has_running_reviewer());

    let mut reviewer = AgentWindowState::default();
    let mut running = job("session-1");
    running.state = ReviewJobState::Running;
    reviewer.add_session(AgentSession::with_job(RepoId(1), changes(7), running));
    assert!(reviewer.has_running_reviewer());
    assert!(!reviewer.has_running_coder());
}

#[test]
fn agent_window_renders_the_active_session() {
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(
        RepoId(1),
        changes(7),
        job("session-1"),
    ));
    let mut diff = DiffViewer::default();
    egui::__run_test_ui(|ui| {
        let response = window.show(
            ui.ctx(),
            &mut diff,
            Some(RepoId(1)),
            &PublicAiSettings::default(),
        );
        assert!(response.session_actions.is_empty());
    });
    assert!(window.open);
    assert_eq!(window.sessions.len(), 1);
    assert_eq!(window.active, Some(0));
}

#[test]
fn auditor_window_uses_the_shared_session_shell() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut window = AgentWindowState::auditor();
    window.open = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("Auditor").is_none());
    assert!(harness.query_by_label("centola auditor window").is_none());
    assert!(
        harness
            .ctx
            .memory(|memory| {
                memory.area_rect(egui::Id::unique(("centola-session-window", "auditor")))
            })
            .is_none(),
        "the auditor is a full page, not a floating window"
    );

    harness.get_by_label("New session").click();
    harness.run_steps(2);
    let window = &harness.state().0;
    assert_eq!(window.sessions.len(), 1);
    assert!(window.sessions[0].is_auditor());
    assert_eq!(window.sessions[0].tab_label(), "New audit");
}

#[test]
fn agent_window_keeps_its_height_when_switching_panel_tabs() {
    use egui_kittest::Harness;

    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(
        RepoId(1),
        changes(7),
        job("session-1"),
    ));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    let height = |harness: &Harness<'_, (AgentWindowState, DiffViewer)>| {
        harness
            .ctx
            .memory(|memory| memory.area_rect(egui::Id::unique(("centola-agent-page", "reviewer"))))
            .expect("agent page")
            .height()
    };
    harness.run_steps(2);
    let diff_height = height(&harness);
    harness.state_mut().0.sessions[0].panel = ReviewerPanelTab::Comments;
    harness.run_steps(2);
    assert_eq!(height(&harness), diff_height);
}

#[test]
fn inserts_restored_sessions_in_order_without_opening_the_window() {
    let mut window = AgentWindowState::default();
    for (id, position) in [("b", 1), ("a", 0), ("c", 2)] {
        let mut session = AgentSession::with_job(RepoId(1), changes(7), job(id));
        session.repo_path = PathBuf::from("/tmp/repo");
        window.insert_session_at(position, session);
    }
    assert!(!window.open);
    let ids = |window: &AgentWindowState| {
        window
            .session_order()
            .iter()
            .filter_map(|key| window.index_of_key(*key))
            .map(|index| window.sessions[index].job_id().expect("job id").to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&window), ["a", "b", "c"]);

    window.set_active_index(1);
    let persisted = window.persisted();
    let stored: Vec<_> = persisted
        .sessions
        .iter()
        .map(|session| session.session_id.as_str())
        .collect();
    assert_eq!(stored, ["a", "b", "c"]);
    assert_eq!(persisted.active, Some(1));
    assert_eq!(persisted.sessions[0].repo_path, PathBuf::from("/tmp/repo"));
}

#[test]
fn removing_a_session_also_removes_its_dock_tab() {
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(
        RepoId(1),
        changes(7),
        job("session-1"),
    ));
    window.add_session(AgentSession::with_job(
        RepoId(1),
        changes(8),
        job("session-2"),
    ));
    let removed = window.sessions[0].id;
    window.remove_session(0);
    assert_eq!(window.sessions.len(), 1);
    assert!(!window.session_order().contains(&removed));
    assert_eq!(window.session_order().len(), 1);
}

#[test]
fn the_agent_dock_uses_the_main_window_background() {
    egui::__run_test_ui(|ui| {
        let palette = crate::theme::active_palette(ui);
        let style = agent_dock_style(ui, false, AgentWindowKind::Reviewer);
        assert_eq!(style.tab_bar.bg_fill, palette.canvas);
        assert_eq!(style.tab.tab_body.bg_fill, palette.canvas);
        assert_eq!(style.tab.inactive.bg_fill, palette.canvas);
        assert_eq!(style.tab_bar.inner_margin.left, 8);
        assert_eq!(
            style.tab_bar.inner_margin.right,
            8 + agent_action_bar_width(AgentWindowKind::Reviewer) as i8
        );
        let coder = agent_dock_style(ui, false, AgentWindowKind::Coder);
        assert_eq!(
            coder.tab_bar.inner_margin.right,
            8 + agent_action_bar_width(AgentWindowKind::Coder) as i8
        );
        let reserved = agent_dock_style(ui, true, AgentWindowKind::Reviewer);
        assert_eq!(reserved.tab_bar.inner_margin.left, AGENT_TAB_GUTTER as i8);
        assert_eq!(
            reserved.tab_bar.inner_margin.right,
            AGENT_TAB_GUTTER as i8 + agent_action_bar_width(AgentWindowKind::Reviewer) as i8
        );
    });
}

#[test]
fn agent_session_tabs_scroll_with_arrows_instead_of_a_scroll_bar() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut window = AgentWindowState::default();
    for index in 0..12 {
        window.add_session(AgentSession::with_job(
            RepoId(1),
            changes(7 + index),
            job(&format!("session-{index}")),
        ));
    }
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    harness.get_by_label("Scroll agent tabs right").click();
    harness.run_steps(2);

    let scroll = harness
        .state()
        .0
        .dock
        .main_surface()
        .iter()
        .find_map(|node| match node {
            egui_dock::Node::Leaf(leaf) => Some(leaf.scroll),
            _ => None,
        });
    assert!(
        scroll.is_some_and(|scroll| scroll < 0.0),
        "the agent right arrow did not scroll the session tabs"
    );
}

#[test]
fn formats_session_timestamps_as_utc_dates() {
    assert_eq!(format_timestamp(0), "—");
    assert_eq!(format_timestamp(1_704_067_200_000), "2024-01-01 00:00 UTC");
    assert_eq!(format_timestamp(1_735_689_600_000), "2025-01-01 00:00 UTC");
    assert_eq!(format_timestamp(1_735_689_661_000), "2025-01-01 00:01 UTC");
}

#[test]
fn merge_request_description_tooltip_follows_the_pointer() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut request_changes = changes(7);
    request_changes.mr.source_branch =
        "feature/a-very-long-branch-name-that-does-not-fit".to_owned();
    request_changes.mr.target_branch = "release/a-long-target-branch-name".to_owned();
    let description = format!(
        "Merge request: {} → {} · {:?}",
        request_changes.mr.source_branch, request_changes.mr.target_branch, request_changes.forge
    );
    let session = AgentSession::with_job(RepoId(1), request_changes, job("session-1"));
    let mut harness = Harness::builder()
        .with_size([320.0, 420.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentSession, DiffViewer)| {
                ui.style_mut().interaction.tooltip_delay = 0.0;
                let _ = state.0.show(ui, &mut state.1, &PublicAiSettings::default());
            },
            (session, DiffViewer::default()),
        );
    harness.run();

    let label = harness.get_by_label(&description).rect();
    let pointer = egui::pos2(label.right() - 4.0, label.center().y);
    harness.hover_at(pointer);
    harness.run();

    let tooltips: Vec<_> = harness
        .query_all_by_label(&description)
        .map(|node| node.rect())
        .filter(|rect| *rect != label)
        .collect();
    assert_eq!(tooltips.len(), 1, "expected the elided description tooltip");
    let tooltip = tooltips[0];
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

#[test]
fn merge_request_title_tooltip_follows_the_pointer() {
    use egui_kittest::{Harness, kittest::Queryable};

    let state = MergeRequestsState {
        loaded: true,
        requests: vec![ReviewRequest {
            iid: 7,
            title: "A merge request title that is much too long for the table cell".to_owned(),
            ..request(7)
        }],
        ..MergeRequestsState::default()
    };
    let title = state.requests[0].title.clone();
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                ui.style_mut().interaction.tooltip_delay = 0.0;
                let _ = state.show(ui, false);
            },
            state,
        );
    harness.run();

    let cell = harness.get_by_label(&title).rect();
    let pointer = egui::pos2(cell.right() - 4.0, cell.center().y);
    harness.hover_at(pointer);
    harness.run();

    let tooltips: Vec<_> = harness
        .query_all_by_label(&title)
        .map(|node| node.rect())
        .filter(|rect| *rect != cell)
        .collect();
    assert_eq!(tooltips.len(), 1, "expected the title tooltip");
    let tooltip = tooltips[0];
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
