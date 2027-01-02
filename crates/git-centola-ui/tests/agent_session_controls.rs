use egui_kittest::{Harness, kittest::Queryable};
use git_centola_types::{
    AgentJob, AgentJobState, AgentTaskMode, AuditConfidence, AuditFinding, AuditJob, AuditJobState,
    AuditScope, AuditSeverity, CommandResult, ContextUsage, DiffRefs, ForgeKind, RepoId,
    ReviewChanges, ReviewComment, ReviewCommentStage, ReviewCommentStatus, ReviewFile, ReviewJob,
    ReviewJobState, ReviewPromptStep, ReviewRequest, ReviewSession, ReviewSeverity, SessionKind,
    SessionState, SessionSummary,
};
use git_centola_ui::agent::coder::CoderAction;
use git_centola_ui::agent::{
    AgentKey, AgentSession, AgentWindowResponse, AgentWindowState, AuditorAction,
    ReviewStartTarget, ReviewerAction, ReviewerPanelTab,
};
use git_centola_ui::widgets::diff::DiffViewer;

fn changes() -> ReviewChanges {
    ReviewChanges {
        forge: ForgeKind::GitLab,
        mr: ReviewRequest {
            iid: 7,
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
        },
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

fn job(state: ReviewJobState) -> ReviewJob {
    ReviewJob {
        id: "session-1".to_owned(),
        instructions: String::new(),
        state,
        batch_index: 0,
        batch_total: 1,
        batch_step: 0,
        trace: Vec::new(),
        prompts: Vec::new(),
        llm_duration_ms: 0,
        comments: vec![],
        error: None,
        stalled_batch: None,
        context_usage: None,
    }
}

fn show_with_top_bar(
    ui: &mut egui::Ui,
    window: &mut AgentWindowState,
    diff: &mut DiffViewer,
    ai: &git_centola_types::PublicAiSettings,
) -> AgentWindowResponse {
    let kind = window.kind;
    let mut response = AgentWindowResponse::default();
    egui::Panel::top(("test-agent-top-bar", kind.id_prefix()))
        .frame(egui::Frame::NONE)
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                response = window.show_top_bar_actions(ui, false);
            });
        });
    let page = window.show_page(ui, diff, Some(RepoId(1)), ai);
    response.coding_actions.extend(page.coding_actions);
    response.auditor_actions.extend(page.auditor_actions);
    response.session_actions.extend(page.session_actions);
    response.close_sessions.extend(page.close_sessions);
    if response.open_saved_session.is_none() {
        response.open_saved_session = page.open_saved_session;
    }
    if response.delete_saved_session.is_none() {
        response.delete_saved_session = page.delete_saved_session;
    }
    response.refresh_sessions |= page.refresh_sessions;
    if response.sessions_repo.is_none() {
        response.sessions_repo = page.sessions_repo;
    }
    if response.load_coder_jobs.is_none() {
        response.load_coder_jobs = page.load_coder_jobs;
    }
    response.changed |= page.changed;
    response
}

fn controls(state: ReviewJobState) -> (bool, bool, bool) {
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(RepoId(1), changes(), job(state)));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    (
        harness.query_by_label("Pause").is_some(),
        harness.query_by_label("Resume").is_some(),
        harness
            .query_by_label_contains(&format!("Review {state:?}"))
            .is_some(),
    )
}

#[test]
fn session_controls_follow_the_review_state() {
    for state in [
        ReviewJobState::Running,
        ReviewJobState::Paused,
        ReviewJobState::Error,
        ReviewJobState::Done,
        ReviewJobState::Cancelled,
    ] {
        let running = state == ReviewJobState::Running;
        let can_resume = matches!(
            state,
            ReviewJobState::Paused | ReviewJobState::Error | ReviewJobState::Cancelled
        );
        let (pause, resume, model_log) = controls(state);
        assert_eq!(pause, running, "{state:?}");
        assert_eq!(resume, can_resume, "{state:?}");
        assert!(model_log, "{state:?}");
    }
}

#[test]
fn status_button_opens_the_model_log() {
    let mut window = AgentWindowState::default();
    let mut job = job(ReviewJobState::Done);
    job.context_usage = Some(ContextUsage {
        tokens: Some(12_345),
        window: 128_000,
        estimated: false,
        input_tokens: None,
        output_tokens: None,
    });
    window.add_session(AgentSession::with_job(RepoId(1), changes(), job));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, AgentWindowResponse)| {
                let response = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.session_actions.extend(response.session_actions);
            },
            (
                window,
                DiffViewer::default(),
                AgentWindowResponse::default(),
            ),
        );
    harness.run_steps(2);

    let status = harness.get_by_label_contains("Review Done");
    assert!(
        harness
            .query_by_label_contains("Review Done · batch 1 / 1 · step 1 · 12.3k/128k")
            .is_some(),
        "review status should include current/total context"
    );
    let status_rect = status.rect();
    let content = harness.ctx.content_rect();
    assert!(
        status_rect.bottom() <= content.bottom() && status_rect.bottom() > content.bottom() - 48.0,
        "status should sit in the bottom status bar: status={status_rect:?} content={content:?}"
    );

    status.click();
    harness.run_steps(2);
    assert!(matches!(
        harness.state().2.session_actions.as_slice(),
        [(0, ReviewerAction::OpenLog(job))] if job.id == "session-1"
    ));
}

#[test]
fn top_bar_actions_follow_the_requested_order() {
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(
        RepoId(1),
        changes(),
        job(ReviewJobState::Running),
    ));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    let order = ["Checkout", "Open in browser", "Pause", "Approve"];
    let rects: Vec<egui::Rect> = order
        .iter()
        .map(|label| harness.get_by_label(label).rect())
        .collect();
    assert!(
        rects.iter().all(|rect| rect.top() < 60.0),
        "actions should sit in the top bar: actions={rects:?}"
    );
    let lefts: Vec<f32> = rects.iter().map(|rect| rect.left()).collect();
    assert!(
        lefts.windows(2).all(|pair| pair[0] < pair[1]),
        "unexpected top bar order: {lefts:?}"
    );
}

fn saved_session(id: &str) -> SessionSummary {
    SessionSummary {
        id: id.to_owned(),
        kind: SessionKind::Reviewer,
        title: "Fix the thing".to_owned(),
        state: SessionState::Done,
        updated_at: 1_700_000_000,
        review: Some(ReviewSession {
            id: id.to_owned(),
            iid: 7,
            title: "Fix the thing".to_owned(),
            state: ReviewJobState::Done,
            updated_at: 1_700_000_000,
            provider_id: None,
            comment_count: 3,
            batch_index: 1,
            batch_total: 1,
            llm_duration_ms: 65_000,
            forge: ForgeKind::GitLab,
            commit: None,
            compare: None,
        }),
        coder: None,
        auditor: None,
    }
}

fn agent_summary(job: AgentJob) -> SessionSummary {
    SessionSummary {
        id: job.id.clone(),
        kind: SessionKind::Coder,
        title: if job.title.is_empty() {
            job.id.clone()
        } else {
            job.title.clone()
        },
        state: SessionState::Running,
        updated_at: 1_700_000_000,
        review: None,
        coder: Some(job),
        auditor: None,
    }
}

fn saved_sessions_harness(
    saved_open: bool,
) -> Harness<'static, (AgentWindowState, DiffViewer, AgentWindowResponse)> {
    let mut window = AgentWindowState::default();
    window.open = true;
    window.saved_open = saved_open;
    window.saved_repo = Some(RepoId(1));
    window.saved_sessions = vec![saved_session("session-1")];
    Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, AgentWindowResponse)| {
                let response = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
                if response.open_saved_session.is_some() {
                    state.2.open_saved_session = response.open_saved_session;
                }
                if response.delete_saved_session.is_some() {
                    state.2.delete_saved_session = response.delete_saved_session;
                }
                state.2.refresh_sessions |= response.refresh_sessions;
                state.2.session_actions.extend(response.session_actions);
                state.2.close_sessions.extend(response.close_sessions);
            },
            (
                window,
                DiffViewer::default(),
                AgentWindowResponse::default(),
            ),
        )
}

#[test]
fn active_session_status_appears_in_the_status_bar() {
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(
        RepoId(1),
        changes(),
        job(ReviewJobState::Running),
    ));
    window.sessions[0].status = git_centola_ui::status::StatusMessage::info("posted 2 comment(s)");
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    assert!(harness.query_by_label("posted 2 comment(s)").is_some());
}

#[test]
fn failed_review_shows_its_error_in_the_status_bar() {
    let error = "HTTP request failed: error sending request for url \
        (http://localhost:11434/v1/chat/completions)";
    let mut job = job(ReviewJobState::Error);
    job.error = Some(error.to_owned());
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(RepoId(1), changes(), job));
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    assert_eq!(harness.query_all_by_label(error).count(), 1);
}

#[test]
fn review_status_appears_in_the_header() {
    let mut job = job(ReviewJobState::Done);
    job.llm_duration_ms = 65_000;
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(RepoId(1), changes(), job));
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    let status = harness.get_by_label_contains("Review Done · 1m05s");
    let status_rect = status.rect();
    let content = harness.ctx.content_rect();
    assert!(
        status_rect.bottom() <= content.bottom() && status_rect.bottom() > content.bottom() - 48.0,
        "status should sit in the bottom status bar: status={status_rect:?} content={content:?}"
    );
    assert!(
        harness.query_by_label("Model log").is_none(),
        "the status bar should have no model log button"
    );
}

#[test]
fn auditor_status_button_opens_the_model_log_from_the_header() {
    let mut window = AgentWindowState::auditor();
    window.open = true;
    let mut job = audit_job("audit-1", AuditJobState::Done);
    job.prompts.push(ReviewPromptStep {
        batch_index: 1,
        step: 1,
        text: "audit input".to_owned(),
        chars: 11,
        truncated: false,
        duration_ms: 12,
        started_at_ms: 0,
        prompt_tokens: Some(1),
        completion_tokens: Some(2),
        usage_estimated: false,
        nudges: 0,
        segments: Vec::new(),
        error: None,
    });
    job.context_usage = Some(ContextUsage {
        tokens: Some(2_500),
        window: 8_192,
        estimated: false,
        input_tokens: None,
        output_tokens: None,
    });
    window.add_auditor_session(RepoId(1), Some(job));

    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(AgentKey, AuditorAction)>)| {
                let response = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.auditor_actions);
            },
            (window, DiffViewer::default(), Vec::new()),
        );
    harness.run_steps(2);

    let status = harness.get_by_label_contains("Audit Done · 1 prompts");
    assert!(
        harness
            .query_by_label_contains("Audit Done · 1 prompts · 2.5k/8.2k")
            .is_some(),
        "audit status should include current/total context"
    );
    let status_rect = status.rect();
    let content = harness.ctx.content_rect();
    assert!(
        status_rect.bottom() <= content.bottom() && status_rect.bottom() > content.bottom() - 48.0,
        "status should sit in the bottom status bar: status={status_rect:?} content={content:?}"
    );

    status.click();
    harness.run_steps(2);
    assert!(harness.state().2.iter().any(|(_, action)| matches!(
        action,
        AuditorAction::OpenLog(job) if job.id == "audit-1"
    )));
}

#[test]
fn agent_status_appears_in_the_header() {
    let mut window = AgentWindowState::default();
    window.open = true;
    let mut job = agent_job("agent-1", AgentJobState::Running);
    job.prompt_count = 2;
    job.llm_duration_ms = 65_000;
    job.context_usage = Some(ContextUsage {
        tokens: Some(12_345),
        window: 128_000,
        estimated: true,
        input_tokens: Some(1_235_000),
        output_tokens: Some(60_600),
    });
    window.add_coder_session(RepoId(1), Some(job));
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    let status = harness.get_by_label_contains("Agent Running · 2 prompts · 1m05s");
    assert!(
        harness
            .query_by_label_contains(
                "Agent Running · 2 prompts · 1m05s · input 1.235M · output 0.061M · ~12.3k/128k",
            )
            .is_some(),
        "agent status should include total tokens and estimated current/total context"
    );
    let status_rect = status.rect();
    let content = harness.ctx.content_rect();
    assert!(
        status_rect.bottom() <= content.bottom() && status_rect.bottom() > content.bottom() - 48.0,
        "status should sit in the bottom status bar: status={status_rect:?} content={content:?}"
    );
}

#[test]
fn running_agent_status_is_not_duplicated_in_the_status_bar() {
    let running = agent_job("agent-1", AgentJobState::Running);
    let mut window = AgentWindowState::default();
    window.open = true;
    window.add_coder_session(RepoId(1), Some(running.clone()));
    let session = &mut window.sessions[0];
    let agent = session.coder.as_mut().expect("coder state");
    agent.status.set_info("Starting…");
    assert!(agent.apply_result(&CommandResult::AgentStarted { job: running }));
    session.status = agent.status.clone();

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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    assert_eq!(
        harness.query_all_by_label_contains("Agent Running").count(),
        1,
        "job state should appear only on the model-log button"
    );
    assert_eq!(harness.query_all_by_label("Starting…").count(), 0);
}

#[test]
fn running_coder_session_keeps_showing_the_repo_name_below_the_composer() {
    let mut window = AgentWindowState::default();
    window.open = true;
    window.open_repos = vec![repo_info(1, "alpha-repo")];
    window.add_coder_session(
        RepoId(1),
        Some(agent_job("agent-1", AgentJobState::Running)),
    );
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    let mode = harness
        .query_by_label("Mode: build")
        .expect("the current mode is shown under the composer input");
    let repo = harness
        .query_by_label("Repo: alpha-repo")
        .expect("the selected repo name stays visible under the composer");
    let mode_rect = mode.rect();
    let repo_rect = repo.rect();
    let input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    assert!(
        repo_rect.top() >= input.bottom() - 0.5 && repo_rect.left() <= input.left() + 0.5,
        "the repo name should sit at the bottom left under the input: repo={repo_rect:?} input={input:?}"
    );
    assert!(
        mode_rect.top() >= input.bottom() - 0.5 && mode_rect.left() >= repo_rect.right(),
        "the mode should sit next to the repo under the input: mode={mode_rect:?} repo={repo_rect:?}"
    );
}

#[test]
fn saved_sessions_dialog_lists_sessions_in_a_table() {
    let mut harness = saved_sessions_harness(true);
    harness.run_steps(2);
    assert!(harness.query_by_label("Fix the thing").is_some());
    assert!(harness.query_by_label("Reviewer saved sessions").is_some());
    assert!(harness.query_by_label("1 saved session(s)").is_some());
    assert!(harness.query_by_label("Type").is_some());
    assert!(harness.query_by_label("● Reviewer").is_some());
    assert!(harness.query_by_label("Time").is_some());
    assert!(harness.query_by_label("1m05s").is_some());
}

#[test]
fn saved_sessions_dialog_opens_and_deletes_rows() {
    let mut harness = saved_sessions_harness(true);
    harness.run_steps(2);

    harness.get_by_label("Open").click();
    harness.run_steps(2);
    assert_eq!(
        harness
            .state()
            .2
            .open_saved_session
            .as_ref()
            .map(|session| session.id.as_str()),
        Some("session-1")
    );
    assert!(!harness.state().0.saved_open);

    harness.state_mut().0.saved_open = true;
    harness.run_steps(2);
    harness.get_by_label("Delete").click();
    harness.run_steps(2);
    assert_eq!(
        harness
            .state()
            .2
            .delete_saved_session
            .as_ref()
            .map(|session| session.id.as_str()),
        Some("session-1")
    );
    assert_eq!(
        harness.state().0.pending_delete.as_deref(),
        Some("session-1")
    );
}

#[test]
fn history_icon_opens_the_saved_sessions_dialog() {
    let mut harness = saved_sessions_harness(false);
    harness.run_steps(2);
    assert!(!harness.state().0.saved_open);
    assert!(harness.query_by_label("New session").is_none());
    assert!(harness.query_by_label("Restore previous session").is_none());

    harness.state_mut().0.saved_open = true;
    harness.run_steps(2);
    assert!(harness.query_by_label("session-1").is_some());
}

#[test]
fn dock_history_icon_opens_the_saved_sessions_dialog() {
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(
        RepoId(1),
        changes(),
        job(ReviewJobState::Done),
    ));
    window.saved_repo = Some(RepoId(1));
    window.saved_sessions = vec![saved_session("session-1")];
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    assert!(!harness.state().0.saved_open);
    assert!(harness.query_by_label("Restore previous session").is_none());
    assert!(harness.query_by_label("New session").is_none());

    harness.state_mut().0.saved_open = true;
    harness.run_steps(2);
    assert!(harness.query_by_label("session-1").is_some());
}

fn audit_job(id: &str, state: AuditJobState) -> AuditJob {
    AuditJob {
        id: id.to_owned(),
        instructions: String::new(),
        scope: AuditScope::Repository {
            rev: "HEAD".to_owned(),
        },
        state,
        batch_index: 1,
        batch_total: 1,
        batch_step: 0,
        trace: Vec::new(),
        prompts: Vec::new(),
        findings: Vec::new(),
        llm_duration_ms: 0,
        error: None,
        stalled_batch: None,
        context_usage: None,
    }
}

fn audit_finding() -> AuditFinding {
    AuditFinding {
        id: "f1".to_owned(),
        title: "SQL injection".to_owned(),
        severity: AuditSeverity::High,
        category: "injection".to_owned(),
        cwe: Some("CWE-89".to_owned()),
        file_path: "src/db.rs".to_owned(),
        line_start: Some(10),
        line_end: Some(12),
        evidence: "string query interpolation".to_owned(),
        impact: "attacker can read data".to_owned(),
        remediation: "use bound parameters".to_owned(),
        confidence: AuditConfidence::High,
        fingerprint: "fp".to_owned(),
        in_diff: true,
    }
}

fn agent_job(id: &str, state: AgentJobState) -> AgentJob {
    AgentJob {
        id: id.to_owned(),
        title: String::new(),
        mode: AgentTaskMode::Build,
        state,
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
        context_usage: None,
        merged: false,
        live: false,
        main_worktree: false,
        merge_on_finish: false,
        merge_in_progress: false,
        vnc_port: None,
    }
}

#[test]
fn new_session_icon_adds_an_implementation_session() {
    let mut window = AgentWindowState::coder();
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    assert!(harness.query_by_label("New session").is_none());
    harness.state_mut().0.add_coder_session(RepoId(1), None);
    harness.run_steps(2);

    let window = &harness.state().0;
    assert_eq!(window.sessions.len(), 1);
    assert!(window.sessions[0].is_implementation());
    assert_eq!(window.sessions[0].tab_label(), "New session");
    assert!(harness.query_by_label("No agent jobs yet.").is_some());
    assert!(harness.query_by_label("Start").is_some());
    assert!(
        harness.query_by_label("Agent").is_none(),
        "the session tab already names the agent, so it has no heading"
    );
    let start = harness.get_by_label("Start").rect();
    let repo = harness.get_by_label("Repo:").rect();
    assert!(harness.query_by_label("Refresh").is_none());
    assert!(start.top() < repo.bottom() && repo.top() < start.bottom());

    let empty = harness.get_by_label("No agent jobs yet.").rect();
    let task_input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    assert!(
        task_input.top() > empty.bottom() && start.top() > task_input.bottom(),
        "the repo and start controls should sit below the task input: input={task_input:?} empty={empty:?} start={start:?}"
    );
    assert!(
        (start.right() - task_input.right()).abs() <= 1.0,
        "start should be aligned to the right edge of the input: input={task_input:?} start={start:?}"
    );
}

#[test]
fn a_long_pasted_task_scrolls_instead_of_hiding_the_composer_buttons() {
    let mut window = AgentWindowState::coder();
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    harness.state_mut().0.add_coder_session(RepoId(1), None);
    harness.run_steps(2);
    let session = &mut harness.state_mut().0.sessions[0];
    session.coder.as_mut().expect("coder state").task = "short task".to_owned();
    harness.run_steps(2);
    let short_input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();

    let plan = "1. step\n".repeat(200);
    let session = &mut harness.state_mut().0.sessions[0];
    session.coder.as_mut().expect("coder state").task = plan;
    harness.run_steps(2);

    let input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    assert!(
        input.height() > short_input.height(),
        "a pasted plan should still grow the composer a little: short={short_input:?} long={input:?}"
    );
    let start = harness.get_by_label("Start").rect();
    let window_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0));
    assert!(
        start.top() > input.top() && start.bottom() <= window_rect.bottom(),
        "the Start button should stay visible under the capped input: input={input:?} start={start:?}"
    );
}

#[test]
fn implementation_session_start_emits_a_coder_action() {
    let mut window = AgentWindowState::coder();
    window.open = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(AgentKey, CoderAction)>)| {
                let response = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.coding_actions);
            },
            (window, DiffViewer::default(), Vec::new()),
        );
    harness.run_steps(2);

    harness.state_mut().0.add_coder_session(RepoId(1), None);
    harness.run_steps(2);

    harness.state_mut().0.sessions[0]
        .coder
        .as_mut()
        .expect("implementation session")
        .task = "implement the thing".to_owned();
    harness.run_steps(2);
    harness.get_by_label("Start").click();
    harness.run_steps(2);

    assert!(harness.state().2.iter().any(|(_, action)| matches!(
        action,
        CoderAction::Start { task, .. } if task == "implement the thing"
    )));
    assert_eq!(harness.query_all_by_label("Starting…").count(), 1);
}

#[test]
fn pending_review_prompt_lives_in_the_conversation_tab() {
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::new_pending_review(
        RepoId(1),
        ReviewStartTarget::Commit {
            hash: "abc123456789".to_owned(),
        },
        "focus on security".to_owned(),
    ));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(usize, ReviewerAction)>)| {
                let response = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.session_actions);
            },
            (window, DiffViewer::default(), Vec::new()),
        );
    harness.run_steps(3);

    let session = &harness.state().0.sessions[0];
    assert_eq!(session.panel, ReviewerPanelTab::Conversation);
    assert_eq!(session.review_prompt, "focus on security");
    assert!(harness.query_by_label("Conversation").is_some());
    assert!(harness.query_by_label("Diff").is_some());
    assert!(harness.query_by_label("Comments").is_some());

    let tab = harness.get_by_label("Conversation").rect();
    let task_input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    let start = harness.get_by_label("Start review").rect();
    let model = harness.get_by_role(egui::accesskit::Role::ComboBox).rect();
    assert!(
        start.top() >= tab.bottom(),
        "Start review should sit in the conversation tab, not the top bar: tab={tab:?} start={start:?}"
    );
    assert!(
        start.top() >= task_input.bottom() && model.top() >= task_input.bottom(),
        "the model chooser and start button should sit below the review prompt: input={task_input:?} start={start:?} model={model:?}"
    );
    assert!(
        (start.right() - task_input.right()).abs() <= 1.0,
        "start should be aligned to the right edge of the input: input={task_input:?} start={start:?}"
    );

    harness.get_by_label("Start review").click();
    harness.run_steps(2);
    assert!(matches!(
        harness.state().2.as_slice(),
        [(0, ReviewerAction::Start { prompt, .. })] if prompt == "focus on security"
    ));
}

#[test]
fn pending_review_start_shows_starting_once_in_status_bar() {
    let mut session = AgentSession::new_pending_review(
        RepoId(1),
        ReviewStartTarget::Commit {
            hash: "abc123456789".to_owned(),
        },
        "focus on security".to_owned(),
    );
    session.review_starting = true;
    session.status = git_centola_ui::status::StatusMessage::info("Starting…");
    let mut window = AgentWindowState::default();
    window.add_session(session);
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("Start review").is_some());
    assert_eq!(harness.query_all_by_label("Starting…").count(), 1);
}

#[test]
fn auditor_start_controls_sit_below_the_instructions_input() {
    let mut window = AgentWindowState::auditor();
    window.open_repos = vec![repo_info(1, "one"), repo_info(2, "two")];
    window.add_auditor_session(RepoId(1), None);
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    let instructions = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    let revision = harness.get_by_role(egui::accesskit::Role::TextInput).rect();
    let start = harness.get_by_label("Start audit").rect();
    let model = harness
        .query_all_by_role(egui::accesskit::Role::ComboBox)
        .last()
        .expect("auditor model chooser")
        .rect();
    assert!(
        revision.top() >= instructions.bottom() && start.top() >= instructions.bottom(),
        "the scope fields and start controls should sit below the instructions input: input={instructions:?} revision={revision:?} start={start:?}"
    );
    assert!(
        revision.right() < model.left(),
        "scope and revision should be on the left and the model/start controls on the right: revision={revision:?} model={model:?}"
    );
    assert!(
        (start.right() - instructions.right()).abs() <= 1.0,
        "start should be aligned to the right edge of the instructions input: input={instructions:?} start={start:?}"
    );
}

#[test]
fn auditor_draft_lets_you_choose_the_repository_and_starts_with_it() {
    let mut window = AgentWindowState::auditor();
    window.open_repos = vec![repo_info(1, "one"), repo_info(2, "two")];
    window.add_auditor_session(RepoId(1), None);
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(AgentKey, AuditorAction)>)| {
                let response = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.auditor_actions);
            },
            (window, DiffViewer::default(), Vec::new()),
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("Whole repository at HEAD").is_some());
    assert_eq!(harness.state().0.sessions[0].repo, RepoId(1));
    harness.get_by_label("Repo").click();
    harness.run_steps(2);
    harness.get_by_label("two").click();
    harness.run_steps(2);
    assert_eq!(harness.state().0.sessions[0].repo, RepoId(2));

    harness.get_by_label("Start audit").click();
    harness.run_steps(2);
    assert!(matches!(
        harness.state().2.as_slice(),
        [(_, AuditorAction::Start { repo, instructions, .. })]
            if *repo == RepoId(2) && !instructions.is_empty()
    ));
}

#[test]
fn auditor_commit_scope_hides_repository_and_hash_controls() {
    let mut window = AgentWindowState::auditor();
    window.open_repos = vec![repo_info(1, "one"), repo_info(2, "two")];
    window.add_session(AgentSession::new_pending_audit(
        RepoId(1),
        AuditScope::Commit {
            hash: "abcdef1234567890".to_owned(),
        },
        "focus on secrets".to_owned(),
    ));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(AgentKey, AuditorAction)>)| {
                let response = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.auditor_actions);
            },
            (window, DiffViewer::default(), Vec::new()),
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("Commit abcdef12").is_some());
    assert!(harness.query_by_label("Repo").is_none());
    assert_eq!(
        harness
            .query_all_by_role(egui::accesskit::Role::TextInput)
            .count(),
        0
    );

    harness.get_by_label("Start audit").click();
    harness.run_steps(2);
    assert!(matches!(
        harness.state().2.as_slice(),
        [(_, AuditorAction::Start { repo, scope: AuditScope::Commit { hash }, .. })]
            if *repo == RepoId(1) && hash == "abcdef1234567890"
    ));
}

#[test]
fn auditor_compare_scope_hides_repository_and_ref_controls() {
    let mut window = AgentWindowState::auditor();
    window.open_repos = vec![repo_info(1, "one"), repo_info(2, "two")];
    window.add_session(AgentSession::new_pending_audit(
        RepoId(1),
        AuditScope::Compare {
            base: "main".to_owned(),
            head: "feature".to_owned(),
        },
        "focus on secrets".to_owned(),
    ));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(AgentKey, AuditorAction)>)| {
                let response = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.auditor_actions);
            },
            (window, DiffViewer::default(), Vec::new()),
        );
    harness.run_steps(2);

    assert!(
        harness
            .query_by_label("Branch compare: main → feature")
            .is_some()
    );
    assert!(harness.query_by_label("Repo").is_none());
    assert_eq!(
        harness
            .query_all_by_role(egui::accesskit::Role::TextInput)
            .count(),
        0
    );

    harness.get_by_label("Start audit").click();
    harness.run_steps(2);
    assert!(matches!(
        harness.state().2.as_slice(),
        [(_, AuditorAction::Start { repo, scope: AuditScope::Compare { base, head }, .. })]
            if *repo == RepoId(1) && base == "main" && head == "feature"
    ));
}

#[test]
fn restored_auditor_job_shows_its_commit_scope_message() {
    let mut window = AgentWindowState::auditor();
    let mut job = audit_job("audit-1", AuditJobState::Done);
    job.scope = AuditScope::Commit {
        hash: "abcdef1234567890".to_owned(),
    };
    window.add_auditor_session(RepoId(1), Some(job));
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    assert_eq!(
        harness.query_all_by_label("Commit abcdef12").count(),
        1,
        "the scope message should show the commit"
    );
    assert!(harness.query_by_label("Repo").is_none());
    assert_eq!(
        harness
            .query_all_by_role(egui::accesskit::Role::TextInput)
            .count(),
        1,
        "only the export path input should remain"
    );
}

#[test]
fn auditor_issues_tab_lists_the_findings() {
    let mut window = AgentWindowState::auditor();
    let mut job = audit_job("audit-1", AuditJobState::Done);
    job.findings.push(audit_finding());
    window.add_auditor_session(RepoId(1), Some(job));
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("Start audit").is_some());
    harness.get_by_label("Issues (1)").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("SQL injection").is_some());
    assert!(
        harness
            .query_by_label("Evidence: string query interpolation")
            .is_some()
    );
    assert!(harness.query_by_label("Copy fix task").is_some());
    assert!(harness.query_by_label("Start audit").is_none());

    harness.get_by_label("Audit").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Start audit").is_some());
    assert!(harness.query_by_label("SQL injection").is_none());
}

#[test]
fn auditor_issues_tab_shows_empty_state_without_findings() {
    let mut window = AgentWindowState::auditor();
    let job = audit_job("audit-1", AuditJobState::Done);
    window.add_auditor_session(RepoId(1), Some(job));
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    harness.get_by_label("Issues").click();
    harness.run_steps(2);
    assert!(
        harness
            .query_by_label("No findings reported yet.")
            .is_some()
    );
}

#[test]
fn draft_composer_lets_you_choose_the_repository() {
    let mut window = AgentWindowState::coder();
    window.open_repos = vec![repo_info(1, "one"), repo_info(2, "two")];
    window.add_coder_session(RepoId(1), None);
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    assert_eq!(harness.state().0.sessions[0].repo, RepoId(1));
    harness.get_by_label("Repo:").click();
    harness.run_steps(2);
    harness.get_by_label("two").click();
    harness.run_steps(2);
    assert_eq!(harness.state().0.sessions[0].repo, RepoId(2));
}

#[test]
fn saved_agent_sessions_can_be_restored() {
    let mut window = AgentWindowState::coder();
    window.open = true;
    window.saved_open = true;
    window.saved_repo = Some(RepoId(1));
    window.saved_sessions = vec![agent_summary(agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: vec!["abc".to_owned()],
        },
    ))];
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    assert!(harness.query_all_by_label("agent-1").count() >= 1);
    assert!(harness.query_by_label("◆ Coder").is_some());
    harness.get_by_label("Open").click();
    harness.run_steps(2);

    let window = &harness.state().0;
    assert!(!window.saved_open);
    let session = window
        .sessions
        .iter()
        .find(|session| session.is_implementation())
        .expect("restored implementation session");
    assert!(
        session
            .coder
            .as_ref()
            .expect("agent state")
            .jobs
            .iter()
            .any(|job| job.id == "agent-1")
    );
}

#[test]
fn saved_agent_sessions_show_their_time() {
    let mut job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: vec!["abc".to_owned()],
        },
    );
    job.llm_duration_ms = 65_000;
    let mut window = AgentWindowState::coder();
    window.open = true;
    window.saved_open = true;
    window.saved_repo = Some(RepoId(1));
    window.saved_sessions = vec![agent_summary(job)];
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("◆ Coder").is_some());
    assert!(harness.query_by_label("1m05s").is_some());
}

#[test]
fn saved_sessions_dialog_fits_small_windows_and_exposes_close_button() {
    let sessions = (0..20)
        .map(|index| {
            let mut session = saved_session("session");
            session.id = format!("review-session-{index}-{}", "x".repeat(80));
            session.title =
                "A long merge request title that must not stretch the dialog past the window"
                    .to_owned();
            session
        })
        .collect();
    let mut window = AgentWindowState::default();
    window.open = true;
    window.saved_open = true;
    window.saved_repo = Some(RepoId(1));
    window.saved_sessions = sessions;
    let mut harness = Harness::builder()
        .with_size([960.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(3);

    let modal = harness
        .ctx
        .memory(|memory| memory.area_rect(egui::Id::unique(("centola-saved-sessions", "reviewer"))))
        .expect("saved sessions modal");
    assert!(
        modal.left() >= 0.0 && modal.right() <= 960.0,
        "dialog overflows horizontally: {modal:?}"
    );
    assert!(
        modal.top() >= 0.0 && modal.bottom() <= 600.0,
        "dialog overflows vertically: {modal:?}"
    );

    let close = harness.get_by_label("Close dialog");
    let close_rect = close.rect();
    assert!(
        close_rect.top() >= 0.0 && close_rect.right() <= 960.0,
        "close button is off screen: {close_rect:?}"
    );
    assert!(
        (close_rect.right() - modal.right()).abs() < 40.0,
        "close button is not at the top right: modal={modal:?} close={close_rect:?}"
    );

    let bottom_close = harness.get_by_label("Close");
    let bottom_rect = bottom_close.rect();
    assert!(
        (bottom_rect.right() - modal.right()).abs() < 40.0,
        "close button is not at the right edge: modal={modal:?} close={bottom_rect:?}"
    );
    assert!(
        (bottom_rect.bottom() - modal.bottom()).abs() < 40.0,
        "close button is not at the bottom: modal={modal:?} close={bottom_rect:?}"
    );

    bottom_close.click();
    harness.run_steps(2);
    assert!(!harness.state().0.saved_open);
}

#[test]
fn saved_sessions_table_fills_the_dialog_and_clips_long_titles() {
    let title = "A very long merge request title that cannot possibly fit in a single table column";
    let mut window = AgentWindowState::default();
    window.open = true;
    window.saved_open = true;
    window.saved_repo = Some(RepoId(1));
    let mut session = saved_session("session-1");
    session.title = title.to_owned();
    window.saved_sessions = vec![session];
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(3);

    let modal = harness
        .ctx
        .memory(|memory| memory.area_rect(egui::Id::unique(("centola-saved-sessions", "reviewer"))))
        .expect("saved sessions modal");
    let delete = harness.get_by_label("Delete").rect();
    let title = harness.query_by_label(title).expect("title cell").rect();
    assert!(
        delete.right() > modal.right() - 40.0,
        "table does not reach the dialog edge: modal={modal:?} delete={delete:?}"
    );
    assert!(
        title.right() < delete.left(),
        "title overlaps the actions: title={title:?} delete={delete:?}"
    );
    assert!(
        title.width() < modal.width() * 0.5,
        "long title was not clipped: title={title:?} modal={modal:?}"
    );
}

#[test]
fn agent_comments_show_the_code_they_target() {
    let mut changes = changes();
    changes.files[0].diff = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,4 @@\n fn main() {\n+    let answer = 42;\n     println!(\"{answer}\");\n }\n"
        .to_owned();
    let mut job = job(ReviewJobState::Done);
    job.comments = vec![ReviewComment {
        id: "c1".to_owned(),
        file_path: "src/lib.rs".to_owned(),
        old_line: None,
        new_line: Some(2),
        severity: ReviewSeverity::Warning,
        body: "Check this".to_owned(),
        suggestion: None,
        suggestion_start_line: None,
        status: ReviewCommentStatus::Pending,
        stage: ReviewCommentStage::Parsed,
        hidden: false,
        discussion_id: None,
        error: None,
    }];
    let mut session = AgentSession::with_job(RepoId(1), changes, job);
    session.panel = ReviewerPanelTab::Comments;
    let mut window = AgentWindowState::default();
    window.add_session(session);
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(3);
    assert!(
        harness.query_by_label_contains("let answer = 42").is_some(),
        "comment should show the code it targets"
    );
}

#[test]
fn agent_comments_show_suggestion_line_numbers_in_the_editor() {
    let mut changes = changes();
    changes.files[0].diff = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,4 @@\n fn main() {\n+    let answer = 42;\n     println!(\"{answer}\");\n }\n"
        .to_owned();
    let mut job = job(ReviewJobState::Done);
    job.comments = vec![ReviewComment {
        id: "c1".to_owned(),
        file_path: "src/lib.rs".to_owned(),
        old_line: None,
        new_line: Some(2),
        severity: ReviewSeverity::Warning,
        body: "Check this".to_owned(),
        suggestion: Some("    let answer = 7;\n    let answer2 = 8;".to_owned()),
        suggestion_start_line: None,
        status: ReviewCommentStatus::Pending,
        stage: ReviewCommentStage::Parsed,
        hidden: false,
        discussion_id: None,
        error: None,
    }];
    let mut session = AgentSession::with_job(RepoId(1), changes, job);
    session.panel = ReviewerPanelTab::Comments;
    let mut window = AgentWindowState::default();
    window.add_session(session);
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(3);
    assert!(
        harness.query_by_label_contains("2 \n3 ").is_some(),
        "suggestion editor should show line numbers starting at the target line"
    );
}

#[test]
fn agent_comments_edit_suggestion_range_beside_the_checkbox() {
    let mut changes = changes();
    changes.files[0].diff = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,4 @@\n fn main() {\n+    let answer = 42;\n     println!(\"{answer}\");\n }\n"
        .to_owned();
    let mut job = job(ReviewJobState::Done);
    job.comments = vec![ReviewComment {
        id: "c1".to_owned(),
        file_path: "src/lib.rs".to_owned(),
        old_line: None,
        new_line: Some(3),
        severity: ReviewSeverity::Warning,
        body: "Check this".to_owned(),
        suggestion: Some("    let answer = 7;\n    let answer2 = 8;".to_owned()),
        suggestion_start_line: Some(2),
        status: ReviewCommentStatus::Pending,
        stage: ReviewCommentStage::Parsed,
        hidden: false,
        discussion_id: None,
        error: None,
    }];
    let mut session = AgentSession::with_job(RepoId(1), changes, job);
    session.panel = ReviewerPanelTab::Comments;
    let mut window = AgentWindowState::default();
    window.add_session(session);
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(3);

    let checkbox = harness.get_by_label("Suggest change").rect();
    let from = harness.get_by_label("From line").rect();
    let to = harness.get_by_label("To line").rect();
    assert!(
        (from.top()..from.bottom()).contains(&(checkbox.top() + checkbox.height() / 2.0)),
        "line range should sit beside the Suggest change checkbox"
    );
    assert!(
        (from.top()..from.bottom()).contains(&(to.top() + to.height() / 2.0)),
        "range end should share the row with the range start"
    );
    assert!(
        harness.query_by_label_contains("2 \n3 ").is_some(),
        "multi-line replacement should be numbered from suggestionStartLine"
    );
    assert!(
        harness
            .query_all_by_label_contains("let answer = 42")
            .count()
            >= 2,
        "replaced target lines should be shown alongside the excerpt"
    );
}

#[test]
fn agent_comments_keep_suggestion_draft_when_toggling_off_and_on() {
    let mut changes = changes();
    changes.files[0].diff = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,4 @@\n fn main() {\n+    let answer = 42;\n     println!(\"{answer}\");\n }\n"
        .to_owned();
    let mut job = job(ReviewJobState::Done);
    let suggestion = "    let answer = 7;\n    let answer2 = 8;";
    job.comments = vec![ReviewComment {
        id: "c1".to_owned(),
        file_path: "src/lib.rs".to_owned(),
        old_line: None,
        new_line: Some(3),
        severity: ReviewSeverity::Warning,
        body: "Check this".to_owned(),
        suggestion: Some(suggestion.to_owned()),
        suggestion_start_line: Some(2),
        status: ReviewCommentStatus::Pending,
        stage: ReviewCommentStage::Parsed,
        hidden: false,
        discussion_id: None,
        error: None,
    }];
    let mut session = AgentSession::with_job(RepoId(1), changes, job);
    session.panel = ReviewerPanelTab::Comments;
    let mut window = AgentWindowState::default();
    window.add_session(session);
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(3);

    harness.get_by_label("Suggest change").click();
    harness.run_steps(2);
    let comment = &harness.state().0.sessions[0]
        .job
        .as_ref()
        .expect("job")
        .comments[0];
    assert!(comment.suggestion.is_none());

    harness.get_by_label("Suggest change").click();
    harness.run_steps(2);
    let comment = &harness.state().0.sessions[0]
        .job
        .as_ref()
        .expect("job")
        .comments[0];
    assert_eq!(comment.suggestion.as_deref(), Some(suggestion));
    assert_eq!(comment.suggestion_start_line, Some(2));
    assert_eq!(comment.new_line, Some(3));
}

#[test]
fn review_comments_offer_fix_with_ai() {
    let mut changes = changes();
    changes.files[0].diff = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,4 @@\n fn main() {\n+    let answer = 42;\n     println!(\"{answer}\");\n }\n"
        .to_owned();
    let mut job = job(ReviewJobState::Done);
    job.comments = vec![ReviewComment {
        id: "c1".to_owned(),
        file_path: "src/lib.rs".to_owned(),
        old_line: None,
        new_line: Some(2),
        severity: ReviewSeverity::Warning,
        body: "Check this".to_owned(),
        suggestion: None,
        suggestion_start_line: None,
        status: ReviewCommentStatus::Pending,
        stage: ReviewCommentStage::Parsed,
        hidden: false,
        discussion_id: None,
        error: None,
    }];
    let mut session = AgentSession::with_job(RepoId(1), changes, job);
    session.panel = ReviewerPanelTab::Comments;
    let mut window = AgentWindowState::default();
    window.add_session(session);
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(usize, ReviewerAction)>)| {
                let response = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.session_actions);
            },
            (window, DiffViewer::default(), Vec::new()),
        );
    harness.run_steps(3);

    harness.get_by_label("Fix with AI").click();
    harness.run_steps(2);

    assert!(harness.state().2.iter().any(|(_, action)| matches!(
        action,
        ReviewerAction::FixWithAi { comment } if comment.id == "c1"
    )));
}

fn agent_window_rect(harness: &Harness<'_, (AgentWindowState, DiffViewer)>) -> egui::Rect {
    harness
        .ctx
        .memory(|memory| memory.area_rect(egui::Id::unique(("centola-agent-page", "reviewer"))))
        .expect("agent page")
}

fn agent_window_harness() -> Harness<'static, (AgentWindowState, DiffViewer)> {
    let mut window = AgentWindowState::default();
    window.add_session(AgentSession::with_job(
        RepoId(1),
        changes(),
        job(ReviewJobState::Done),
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    harness
}

#[test]
fn dragging_a_file_name_does_not_move_the_agent_page() {
    let mut harness = agent_window_harness();
    let before = agent_window_rect(&harness);
    let start = harness
        .query_all_by_label_contains("src/lib.rs")
        .next()
        .expect("file name")
        .rect()
        .center();
    let end = start + egui::vec2(60.0, 40.0);
    harness.hover_at(start);
    harness.step();
    harness.drag_at(start);
    harness.step();
    harness.hover_at(start + egui::vec2(20.0, 15.0));
    harness.step();
    harness.hover_at(end);
    harness.step();
    harness.drop_at(end);
    harness.run();
    assert_eq!(agent_window_rect(&harness).min, before.min);
}

#[test]
fn dragging_the_agent_header_does_not_move_the_agent_page() {
    let mut harness = agent_window_harness();
    let before = agent_window_rect(&harness);
    let start = egui::pos2(before.center().x, before.top() + 10.0);
    let end = start + egui::vec2(60.0, 40.0);
    harness.hover_at(start);
    harness.step();
    harness.drag_at(start);
    harness.step();
    harness.hover_at(start + egui::vec2(20.0, 15.0));
    harness.step();
    harness.hover_at(end);
    harness.step();
    harness.drop_at(end);
    harness.run();
    assert_eq!(agent_window_rect(&harness), before);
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
fn agent_page_fills_the_content_area_and_ignores_title_double_click() {
    let mut harness = agent_window_harness();
    let content = harness.ctx.content_rect();
    let before = agent_window_rect(&harness);
    assert!(
        (before.left() - content.left()).abs() < 1.0
            && (before.top() - content.top()).abs() < 1.0
            && (before.right() - content.right()).abs() < 1.0
            && (before.bottom() - content.bottom()).abs() < 1.0,
        "agent page should fill the content area: content={content:?} page={before:?}"
    );
    let title = egui::pos2(before.center().x, before.top() + 10.0);
    regression_double_click_at(&mut harness, title);
    assert_eq!(agent_window_rect(&harness), before);
    assert!(
        harness
            .query_by_role(egui::accesskit::Role::Window)
            .is_none()
    );
}

fn repo_info(id: u64, name: &str) -> git_centola_types::RepoInfo {
    git_centola_types::RepoInfo {
        id: RepoId(id),
        path: std::path::PathBuf::from(format!("/tmp/{name}")),
        git_dir: std::path::PathBuf::from(format!("/tmp/{name}/.git")),
        name: name.to_owned(),
    }
}

#[test]
fn saved_sessions_dialog_switching_repo_requests_that_repo() {
    let mut window = AgentWindowState::default();
    window.open = true;
    window.saved_open = true;
    window.saved_repo = Some(RepoId(1));
    window.saved_sessions = vec![saved_session("session-1")];
    window.open_repos = vec![repo_info(1, "one"), repo_info(2, "two")];
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Option<(bool, Option<RepoId>)>)| {
                let response = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
                if response.refresh_sessions {
                    state.2 = Some((true, response.sessions_repo));
                }
            },
            (window, DiffViewer::default(), None),
        );
    harness.run_steps(2);

    harness.get_by_label("one").click();
    harness.run_steps(2);
    harness.get_by_label("two").click();
    harness.run_steps(2);

    assert_eq!(harness.state().2, Some((true, Some(RepoId(2)))));
    assert_eq!(harness.state().0.saved_repo, Some(RepoId(2)));
}

#[test]
fn implementation_session_model_log_opens_with_loaded_prompts() {
    let mut window = AgentWindowState::default();
    window.open = true;
    let mut job = agent_job("agent-1", AgentJobState::Running);
    job.prompt_count = 1;
    window.add_coder_session(RepoId(1), Some(job));
    window.sessions[0]
        .coder
        .as_mut()
        .expect("implementation session")
        .prompts = vec![ReviewPromptStep {
        batch_index: 0,
        step: 1,
        text: "hello model".to_owned(),
        chars: 11,
        truncated: false,
        duration_ms: 10,
        started_at_ms: 0,
        prompt_tokens: Some(1),
        completion_tokens: Some(2),
        usage_estimated: false,
        nudges: 0,
        segments: Vec::new(),
        error: None,
    }];

    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(AgentKey, CoderAction)>)| {
                let response = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.coding_actions);
            },
            (window, DiffViewer::default(), Vec::new()),
        );
    harness.run_steps(2);

    harness.get_by_label_contains("Agent Running").click();
    harness.run_steps(2);

    assert!(harness.state().2.iter().any(|(_, action)| matches!(
        action,
        CoderAction::OpenLog { prompts, .. } if prompts.len() == 1
    )));
}

#[test]
fn implementation_session_model_log_carries_function_calls() {
    let mut window = AgentWindowState::default();
    window.open = true;
    let mut job = agent_job("agent-1", AgentJobState::Running);
    job.trace.push(git_centola_types::LeanTraceStep {
        index: 0,
        batch_index: 0,
        step: 1,
        tool: "read_file".to_owned(),
        arg: Some("src/lib.rs".to_owned()),
        duration_ms: 3,
        started_at_ms: 0,
        has_output: true,
    });
    window.add_coder_session(RepoId(1), Some(job));

    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(AgentKey, CoderAction)>)| {
                let response = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.coding_actions);
            },
            (window, DiffViewer::default(), Vec::new()),
        );
    harness.run_steps(2);

    harness.get_by_label_contains("Agent Running").click();
    harness.run_steps(2);

    assert!(harness.state().2.iter().any(|(_, action)| matches!(
        action,
        CoderAction::OpenLog { job, .. }
            if job.trace.iter().any(|trace| trace.tool == "read_file")
    )));
}

#[test]
fn implementation_session_body_scrolls_when_it_does_not_fit() {
    let mut window = AgentWindowState::default();
    window.open = true;
    let mut job = agent_job("agent-1", AgentJobState::Running);
    job.todos = (0..40)
        .map(|index| git_centola_types::AgentTodo {
            text: format!("todo {index}"),
            status: git_centola_types::AgentTodoStatus::Pending,
        })
        .collect();
    window.add_coder_session(RepoId(1), Some(job));
    let mut harness = Harness::builder()
        .with_size([520.0, 380.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    assert!(
        harness
            .query_all_by_role(egui::accesskit::Role::ScrollBar)
            .map(|node| node.rect())
            .any(|rect| rect.height() > rect.width()),
        "overflowing implementation session content must scroll"
    );
}

#[test]
fn implementation_session_top_bar_pauses_and_resumes_its_job() {
    for (state, pause, resume) in [
        (AgentJobState::Running, true, false),
        (
            AgentJobState::Paused {
                reason: "stopped".to_owned(),
                commits: Vec::new(),
            },
            false,
            true,
        ),
    ] {
        let mut window = AgentWindowState::default();
        window.open = true;
        window.add_coder_session(RepoId(1), Some(agent_job("agent-1", state)));
        let mut harness = Harness::builder()
            .with_size([1000.0, 700.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, state: &mut (AgentWindowState, DiffViewer, Vec<(AgentKey, CoderAction)>)| {
                    let response = show_with_top_bar(
                        ui,
                        &mut state.0,
                        &mut state.1,
                        &git_centola_types::PublicAiSettings::default(),
                    );
                    state.2.extend(response.coding_actions);
                },
                (window, DiffViewer::default(), Vec::new()),
            );
        harness.run_steps(2);

        assert_eq!(harness.query_by_label("Pause").is_some(), pause);
        assert_eq!(harness.query_by_label("Resume").is_some(), resume);
        let label = if pause { "Pause" } else { "Resume" };
        harness.get_by_label(label).click();
        harness.run_steps(2);
        assert!(harness.state().2.iter().any(|(_, action)| {
            if pause {
                matches!(action, CoderAction::Pause(id) if id == "agent-1")
            } else {
                matches!(action, CoderAction::Resume(id) if id == "agent-1")
            }
        }));
    }
}

#[test]
fn every_job_gets_its_own_tab_without_a_job_selector() {
    let mut window = AgentWindowState::default();
    window.open = true;
    let jobs = vec![
        agent_job("agent-1", AgentJobState::Running),
        agent_job(
            "agent-2",
            AgentJobState::Done {
                commits: Vec::new(),
            },
        ),
    ];
    window.sync_coder_jobs(RepoId(1), &jobs, None);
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    let window = &harness.state().0;
    assert_eq!(window.sessions.len(), 2);
    assert_eq!(window.session_order().len(), 2);
    assert_eq!(
        window.sessions[0]
            .coder
            .as_ref()
            .expect("agent")
            .jobs
            .first()
            .map(|job| job.id.as_str()),
        Some("agent-1")
    );
    assert!(
        harness.query_by_label("Start").is_none(),
        "a job tab must not render the task form or a job selector"
    );
}

fn implementation_harness(job: AgentJob) -> Harness<'static, (AgentWindowState, DiffViewer)> {
    let mut window = AgentWindowState::default();
    window.open = true;
    window.add_coder_session(RepoId(1), Some(job));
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    harness
}

#[test]
fn implementation_composer_lives_in_the_conversation_tab() {
    let job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: vec!["abc".to_owned()],
        },
    );
    let mut harness = implementation_harness(job);
    let conversation = harness.get_by_label("Conversation").rect();
    let composer = harness.get_by_label("Send and continue").rect();
    assert!(
        composer.top() > conversation.bottom(),
        "the follow-up composer should sit inside the conversation tab: conversation={conversation:?} composer={composer:?}"
    );

    harness.get_by_label("Diff").click();
    harness.run_steps(2);
    assert!(
        harness.query_by_label("Send and continue").is_none(),
        "the diff tab must not render the conversation composer"
    );

    harness.get_by_label("Conversation").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Send and continue").is_some());
}

#[test]
fn implementation_diff_tab_is_hidden_without_changes() {
    let job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    let harness = implementation_harness(job);
    assert!(harness.query_by_label("Conversation").is_some());
    assert!(
        harness.query_by_label("Diff").is_none(),
        "a finished run with no commits or diff should not offer a diff tab"
    );

    let mut with_diff = agent_job(
        "agent-2",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    with_diff.diff_bytes = 12;
    let harness = implementation_harness(with_diff);
    assert!(
        harness.query_by_label("Diff").is_some(),
        "a finished run with a recorded diff should keep the diff tab"
    );

    let harness = implementation_harness(agent_job("agent-3", AgentJobState::Running));
    assert!(
        harness.query_by_label("Diff").is_some(),
        "a running run may still produce changes, so the diff tab stays visible"
    );
}

#[test]
fn implementation_follow_up_send_is_aligned_to_the_right_of_the_input() {
    let job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    let harness = implementation_harness(job);
    let input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    let send = harness.get_by_label("Send and continue").rect();
    assert!(
        (send.right() - input.right()).abs() <= 1.0,
        "send should be aligned to the right edge of the input: input={input:?} send={send:?}"
    );
}

#[test]
fn pending_question_card_sits_between_the_conversation_and_the_composer() {
    let question = git_centola_types::AgentQuestion {
        id: "q1".to_owned(),
        tool_call_id: "call_0".to_owned(),
        prompt: "which option?".to_owned(),
        options: vec![
            git_centola_types::AgentOption {
                label: "keep".to_owned(),
                description: Some("keep the current behaviour".to_owned()),
            },
            git_centola_types::AgentOption {
                label: "drop".to_owned(),
                description: None,
            },
        ],
        allow_free_text: true,
    };
    let mut job = agent_job(
        "agent-1",
        AgentJobState::AwaitingInput {
            question: question.clone(),
        },
    );
    job.history_count = 40;
    let mut harness = implementation_harness(job);
    let history: Vec<git_centola_types::AgentTurn> = (0..40)
        .map(|index| git_centola_types::AgentTurn {
            role: git_centola_types::AgentTurnRole::Assistant,
            text: format!("turn {index}"),
            step: index,
            at: 0,
            images: Vec::new(),
        })
        .collect();
    harness.state_mut().0.sessions[0]
        .coder
        .as_mut()
        .expect("agent state")
        .history = history;
    harness.run_steps(2);

    let prompt = harness
        .query_by_label("which option?")
        .expect("the pending question must be visible even after a long conversation");
    let option = harness
        .query_by_label("keep")
        .map(|node| node.rect())
        .expect("keep option");
    let header = harness.get_by_label("Needs your answer").rect();
    let composer = harness
        .query_by_label("Queue prompt")
        .map(|node| node.rect())
        .expect("follow-up composer");
    let conversation = harness.get_by_label("Conversation").rect();
    assert!(
        prompt.rect().bottom() <= option.top() + 0.5,
        "the prompt should sit above its options: prompt={:?} option={option:?}",
        prompt.rect()
    );
    assert!(
        header.bottom() <= prompt.rect().top() + 0.5,
        "the question caption should sit above the card: header={header:?}"
    );
    assert!(
        option.bottom() <= composer.top() + 0.5,
        "the question card should sit above the follow-up input: option={option:?} composer={composer:?}"
    );
    assert!(
        header.top() > conversation.bottom(),
        "the question card should sit at the bottom of the session, below the tabs: header={header:?} conversation={conversation:?}"
    );
}

#[test]
fn implementation_finish_status_lives_in_the_conversation() {
    let job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    let mut harness = implementation_harness(job);
    harness.state_mut().0.sessions[0]
        .coder
        .as_mut()
        .expect("agent state")
        .history = vec![git_centola_types::AgentTurn {
        role: git_centola_types::AgentTurnRole::Assistant,
        text: "implemented".to_owned(),
        step: 1,
        at: 0,
        images: Vec::new(),
    }];
    harness.run_steps(2);
    let conversation = harness.get_by_label("Conversation").rect();
    let finished = harness.get_by_label("Finished").rect();
    let summary = harness.get_by_label("implemented").rect();
    assert!(
        finished.top() > conversation.bottom(),
        "the finish status should be inside the conversation: conversation={conversation:?} status={finished:?}"
    );
    assert!(
        summary.top() > conversation.bottom(),
        "the finish summary should be inside the conversation: conversation={conversation:?} summary={summary:?}"
    );
}

#[test]
fn implementation_renders_assistant_markdown_and_keeps_finish_summary_out_of_tool_calls() {
    let plan = "# Plan\n\n- update coder\n\n```rust\nfn main() {}\n```";
    let mut job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.mode = AgentTaskMode::Plan;
    job.trace = vec![git_centola_types::LeanTraceStep {
        index: 0,
        batch_index: 0,
        step: 2,
        tool: "finish".to_owned(),
        arg: None,
        duration_ms: 1,
        started_at_ms: 0,
        has_output: true,
    }];
    let mut harness = implementation_harness(job);
    harness.state_mut().0.sessions[0]
        .coder
        .as_mut()
        .expect("agent state")
        .history = vec![git_centola_types::AgentTurn {
        role: git_centola_types::AgentTurnRole::Assistant,
        text: plan.to_owned(),
        step: 2,
        at: 0,
        images: Vec::new(),
    }];
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Plan").is_some());
    assert!(harness.query_by_label_contains("update coder").is_some());
    assert!(harness.query_by_label_contains("fn main() {}").is_some());
    assert_eq!(
        harness.query_all_by_label_contains("update coder").count(),
        1,
        "the finish summary should render once as conversation markdown, not as a tool argument"
    );
}

#[test]
fn implementation_renders_markdown_tables_as_cells() {
    let table = "| Name | Value |\n| --- | ---: |\n| alpha | **bold** |\n| beta | `code` |";
    let mut job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.mode = AgentTaskMode::Plan;
    let mut harness = implementation_harness(job);
    harness.state_mut().0.sessions[0]
        .coder
        .as_mut()
        .expect("agent state")
        .history = vec![git_centola_types::AgentTurn {
        role: git_centola_types::AgentTurnRole::Assistant,
        text: table.to_owned(),
        step: 2,
        at: 0,
        images: Vec::new(),
    }];
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Name").is_some());
    assert!(harness.query_by_label_contains("Value").is_some());
    assert_eq!(
        harness.query_all_by_label_contains("alpha").count(),
        1,
        "table cells should each render once"
    );
    assert!(harness.query_by_label_contains("bold").is_some());
    assert!(harness.query_by_label_contains("code").is_some());
    assert!(
        harness.query_by_label_contains("| ---").is_none(),
        "the delimiter row must not be rendered as text"
    );
    assert!(
        harness.query_by_label_contains("Name | Value").is_none(),
        "table rows must not collapse into a single pipe-delimited paragraph"
    );
}

#[test]
fn implementation_session_metadata_stays_outside_the_conversation_tab() {
    let job = agent_job(
        "agent-1",
        AgentJobState::Paused {
            reason: "paused by user".to_owned(),
            commits: Vec::new(),
        },
    );
    let mut window = AgentWindowState::default();
    window.open = true;
    window.add_coder_session(RepoId(1), Some(job));
    window.sessions[0].coder.as_mut().expect("agent state").task =
        "Session metadata text".to_owned();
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
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    let conversation = harness.get_by_label("Conversation").rect();
    let log = harness.get_by_label_contains("Agent Paused").rect();
    assert!(
        log.top() > conversation.bottom(),
        "the model log should sit in the bottom status bar: conversation={conversation:?} log={log:?}"
    );
    assert!(
        log.right() > harness.ctx.content_rect().center().x,
        "the model log should sit on the right side of the status bar: log={log:?}"
    );
    assert!(
        harness
            .query_all_by_label_contains("Session metadata text")
            .all(|node| node.rect().top() < conversation.top()),
        "the session text should stay outside the conversation tab"
    );
    assert!(
        harness
            .query_by_label_contains("agent-1 · paused")
            .is_none(),
        "the second metadata row should be gone"
    );
    assert!(
        harness.query_by_label("paused by user").is_none(),
        "the pause reason should not get its own metadata row"
    );
}

#[test]
fn implementation_diff_tab_uses_the_file_list_and_diff_layout() {
    let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old a\n+new a\ndiff --git a/b.txt b/b.txt\n--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n-old b\n+new b\n";
    let mut job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.diff_bytes = patch.len() as u64;
    let mut harness = implementation_harness(job);
    {
        let agent = harness.state_mut().0.sessions[0]
            .coder
            .as_mut()
            .expect("agent state");
        agent.diff = Some(patch.to_owned());
        agent.diff_for = Some("agent-1".to_owned());
    }
    harness.get_by_label("Diff").click();
    harness.run_steps(2);

    assert!(
        harness
            .query_all_by_label_contains("a.txt")
            .next()
            .is_some()
    );
    assert!(
        harness
            .query_all_by_label_contains("b.txt")
            .next()
            .is_some()
    );
    assert!(harness.query_by_label_contains("new a").is_some());
    assert!(harness.query_by_label_contains("new b").is_none());

    harness
        .query_all_by_label_contains("b.txt")
        .next()
        .expect("b.txt file row")
        .click();
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("new b").is_some());
}

#[test]
fn implementation_top_bar_holds_the_job_actions() {
    let job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: vec!["abc".to_owned()],
        },
    );
    let mut window = AgentWindowState::default();
    window.open = true;
    window.add_coder_session(RepoId(1), Some(job));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    let content = harness.ctx.content_rect();
    for label in ["Rebase & merge", "Rebase"] {
        let rect = harness.get_by_label(label).rect();
        assert!(
            rect.top() < 60.0 && rect.right() > content.center().x,
            "{label} should be in the top bar: content={content:?} button={rect:?}"
        );
    }
    // The bar is laid out right-to-left, so the visual order matches the web
    // actions menu: Rebase & merge, Rebase. Deleting a saved session is only
    // available from the restore session dialog.
    let merge = harness.get_by_label("Rebase & merge").rect();
    let rebase = harness.get_by_label("Rebase").rect();
    assert!(
        merge.right() <= rebase.left(),
        "Rebase & merge must sit left of Rebase: merge={merge:?} rebase={rebase:?}"
    );
    assert!(
        harness.query_by_label("Discard").is_none(),
        "Discard must not be offered from the session actions"
    );
    assert!(
        harness.query_by_label("Merge…").is_none(),
        "there must be only one rebase/merge button"
    );
    let merge = harness.get_by_label("Merge on finish").rect();
    assert!(
        merge.top() > 60.0,
        "Merge on finish belongs in the composer, not the title bar: {merge:?}"
    );
}

#[test]
fn implementation_top_bar_hides_merge_without_commits() {
    let job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    let mut window = AgentWindowState::default();
    window.open = true;
    window.add_coder_session(RepoId(1), Some(job));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    assert!(
        harness.query_by_label("Rebase & merge").is_none(),
        "merge must not be offered when the branch has no commits"
    );
    let merge = harness.get_by_label("Merge on finish").rect();
    assert!(
        merge.top() > 60.0,
        "Merge on finish belongs in the composer, not the title bar: {merge:?}"
    );
}

#[test]
fn implementation_top_bar_hides_merge_for_unchanged_paused_session() {
    // A paused session with neither commits nor a diff has nothing to merge,
    // so the top bar must not offer the merge action (only the standalone
    // rebase, which still applies to an unchanged worktree).
    let job = agent_job(
        "agent-1",
        AgentJobState::Paused {
            reason: String::new(),
            commits: Vec::new(),
        },
    );
    let mut window = AgentWindowState::default();
    window.open = true;
    window.add_coder_session(RepoId(1), Some(job));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = show_with_top_bar(
                    ui,
                    &mut state.0,
                    &mut state.1,
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);
    assert!(
        harness.query_by_label("Rebase & merge").is_none(),
        "merge must not be offered for a paused session without changes"
    );
    assert!(
        harness.query_by_label("Rebase").is_some(),
        "the standalone rebase still applies to an unchanged worktree"
    );
}

#[test]
fn implementation_conversation_lists_tool_calls_without_results() {
    let mut job = agent_job("agent-1", AgentJobState::Running);
    job.trace = vec![
        git_centola_types::LeanTraceStep {
            index: 0,
            batch_index: 0,
            step: 1,
            tool: "read_file".to_owned(),
            arg: Some("src/lib.rs".to_owned()),
            duration_ms: 3,
            started_at_ms: 0,
            has_output: true,
        },
        git_centola_types::LeanTraceStep {
            index: 1,
            batch_index: 0,
            step: 2,
            tool: "search_code".to_owned(),
            arg: Some("fn main".to_owned()),
            duration_ms: 4,
            started_at_ms: 0,
            has_output: true,
        },
        git_centola_types::LeanTraceStep {
            index: 2,
            batch_index: 0,
            step: 3,
            tool: "firecrawl_search".to_owned(),
            arg: Some("rust egui docs".to_owned()),
            duration_ms: 10,
            started_at_ms: 0,
            has_output: true,
        },
        git_centola_types::LeanTraceStep {
            index: 3,
            batch_index: 0,
            step: 4,
            tool: "firecrawl_scrape".to_owned(),
            arg: Some("https://example.com/guide".to_owned()),
            duration_ms: 12,
            started_at_ms: 0,
            has_output: true,
        },
        git_centola_types::LeanTraceStep {
            index: 4,
            batch_index: 0,
            step: 5,
            tool: "firecrawl_extract".to_owned(),
            arg: Some("https://example.com/pricing".to_owned()),
            duration_ms: 8,
            started_at_ms: 0,
            has_output: true,
        },
        git_centola_types::LeanTraceStep {
            index: 5,
            batch_index: 0,
            step: 6,
            tool: "finish".to_owned(),
            arg: None,
            duration_ms: 1,
            started_at_ms: 0,
            has_output: true,
        },
    ];
    let harness = implementation_harness(job);
    assert!(harness.query_by_label("Tool calls").is_some());
    assert!(
        harness
            .query_all_by_label_contains("read_file")
            .next()
            .is_some()
    );
    assert!(
        harness
            .query_all_by_label_contains("src/lib.rs")
            .next()
            .is_some()
    );
    assert!(
        harness
            .query_all_by_label_contains("search_code")
            .next()
            .is_some()
    );
    assert!(
        harness
            .query_all_by_label_contains("fn main")
            .next()
            .is_some()
    );
    assert!(
        harness
            .query_all_by_label_contains("firecrawl_search")
            .next()
            .is_some()
    );
    assert!(
        harness
            .query_all_by_label_contains("rust egui docs")
            .next()
            .is_some(),
        "firecrawl_search should show the query it searched"
    );
    assert!(
        harness
            .query_all_by_label_contains("firecrawl_scrape")
            .next()
            .is_some()
    );
    assert!(
        harness
            .query_all_by_label_contains("https://example.com/guide")
            .next()
            .is_some(),
        "firecrawl_scrape should show the URL it scraped"
    );
    assert!(
        harness
            .query_all_by_label_contains("[\"markdown\"]")
            .next()
            .is_none(),
        "firecrawl_scrape should not show its formats instead of the URL"
    );
    assert!(
        harness
            .query_all_by_label_contains("firecrawl_extract")
            .next()
            .is_some()
    );
    assert!(
        harness
            .query_all_by_label_contains("https://example.com/pricing")
            .next()
            .is_some(),
        "firecrawl_extract should show the URL it extracts from"
    );
    assert!(
        harness
            .query_all_by_label_contains("extract pricing table")
            .next()
            .is_none(),
        "firecrawl_extract should prefer the URL over its prompt"
    );
    assert!(
        harness
            .query_all_by_label_contains("{\"path\"")
            .next()
            .is_none(),
        "tool calls should show only the identifying argument, not the raw JSON"
    );
    assert!(
        harness
            .query_all_by_label_contains("truncated finish plan text")
            .next()
            .is_none(),
        "the finish summary must not be rendered as a tool-call argument"
    );
    assert!(harness.query_by_label("fn main() {}").is_none());
    assert!(harness.query_by_label("1 match").is_none());
}

#[test]
fn empty_state_messages_are_centered_together() {
    for window in [
        AgentWindowState::coder(),
        AgentWindowState::reviewer(),
        AgentWindowState::auditor(),
    ] {
        let title = window.kind.empty_title();
        let body = window.kind.empty_body();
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
                        &git_centola_types::PublicAiSettings::default(),
                    );
                },
                (window, DiffViewer::default()),
            );
        harness.run_steps(2);

        let title_rect = harness.get_by_label(title).rect();
        let body_rect = harness.get_by_label(body).rect();
        assert!(harness.query_by_label("New session").is_none());
        assert!(harness.query_by_label("Restore previous session").is_none());
        assert!(
            body_rect.top() >= title_rect.bottom(),
            "{:?} empty body should sit below the title: title={title_rect:?} body={body_rect:?}",
            harness.state().0.kind
        );
    }
}

#[test]
fn implementation_conversation_uses_a_centered_limited_column() {
    let job = agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    let mut window = AgentWindowState::default();
    window.open = true;
    window.add_coder_session(RepoId(1), Some(job));
    let mut harness = Harness::builder()
        .with_size([1600.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (AgentWindowState, DiffViewer)| {
                let _ = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
            },
            (window, DiffViewer::default()),
        );
    harness.run_steps(2);

    let input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    assert!(
        input.width() <= 1040.0,
        "conversation column should be limited: {input:?}"
    );
    // The conversation column should not hug the left edge of a wide dock.
    assert!(
        input.left() > 100.0,
        "conversation column should be centered in a wide dock: {input:?}"
    );
}

#[test]
fn saved_sessions_dialog_can_be_resized() {
    let mut harness = saved_sessions_harness(true);
    harness.run_steps(2);

    let before = harness
        .ctx
        .memory(|memory| memory.area_rect(egui::Id::unique(("centola-saved-sessions", "reviewer"))))
        .expect("saved sessions modal");
    let start = egui::pos2(before.right() - 2.0, before.center().y);
    let end = egui::pos2(before.right() + 60.0, before.center().y);
    harness.hover_at(start);
    harness.step();
    harness.drag_at(start);
    harness.step();
    harness.hover_at(start + egui::vec2(20.0, 0.0));
    harness.step();
    harness.hover_at(end);
    harness.step();
    harness.drop_at(end);
    harness.run_steps(2);

    let after = harness
        .ctx
        .memory(|memory| memory.area_rect(egui::Id::unique(("centola-saved-sessions", "reviewer"))))
        .expect("saved sessions modal");
    assert!(
        after.width() > before.width(),
        "dialog did not grow: {before:?} -> {after:?}"
    );
}

#[test]
fn tool_call_row_opens_the_full_call_dialog() {
    let mut job = agent_job("agent-1", AgentJobState::Running);
    job.trace = vec![git_centola_types::LeanTraceStep {
        index: 3,
        batch_index: 0,
        step: 2,
        tool: "read_file".to_owned(),
        arg: Some("src/lib.rs".to_owned()),
        duration_ms: 3,
        started_at_ms: 0,
        has_output: true,
    }];
    let mut window = AgentWindowState::default();
    window.open = true;
    window.add_coder_session(RepoId(1), Some(job));
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui,
             state: &mut (
                AgentWindowState,
                DiffViewer,
                Vec<(AgentKey, CoderAction)>,
                git_centola_ui::dialogs::ReviewLogDialog,
            )| {
                let response = state.0.show(
                    ui.ctx(),
                    &mut state.1,
                    Some(RepoId(1)),
                    &git_centola_types::PublicAiSettings::default(),
                );
                state.2.extend(response.coding_actions);
                state.3.show(ui.ctx());
            },
            (
                window,
                DiffViewer::default(),
                Vec::new(),
                git_centola_ui::dialogs::ReviewLogDialog::default(),
            ),
        );
    harness.run_steps(2);

    harness
        .get_by_label_contains("Show tool call input and output")
        .click();
    harness.run_steps(2);

    assert!(
        harness.state().2.iter().any(|(_, action)| matches!(
            action,
            CoderAction::OpenTrace { job_id, trace }
                if job_id == "agent-1" && trace.index == 3
        )),
        "the right-side button must open the tool call"
    );
}
