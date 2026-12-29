use super::*;
use crate::review_step::review_prompt;

fn review_job(state: ReviewJobState) -> ReviewJob {
    ReviewJob {
        id: "job-1".to_owned(),
        instructions: String::new(),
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
        context_usage: None,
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
        "Context",
        "Start",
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
        started_at_ms: 0,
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
fn agent_model_log_opens_in_its_own_window_with_download() {
    let job = AgentJob {
        id: "agent-1".to_owned(),
        title: String::new(),
        mode: AgentTaskMode::Build,
        state: AgentJobState::Running,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 1,
        history_count: 0,
        llm_duration_ms: 0,
        trace: vec![ReviewTraceStep {
            batch_index: 0,
            step: 1,
            tool: "read_file".to_owned(),
            args: json!({ "path": "src/lib.rs" }),
            result_summary: "fn main() {}".to_owned(),
            result: "fn main() {}".to_owned(),
            duration_ms: 3,
            started_at_ms: 0,
        }],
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
    };
    let mut dialog = ReviewLogDialog::default();
    dialog.start_coder_for_repo(
        git_centola_types::RepoId(1),
        &job,
        vec![review_prompt("output".to_owned())],
    );
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (ReviewLogDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    assert!(harness.query_by_label("Model log").is_some());
    assert!(harness.query_by_label_contains("read_file").is_some());
    assert!(harness.query_all_by_label("Input").next().is_some());
    assert!(
        harness.query_by_label("Download").is_some(),
        "agent logs must offer a model log download"
    );
    assert!(
        harness
            .ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("model-log-window")))
            .is_some(),
        "the agent model log must be its own window"
    );

    harness.get_by_label("Download").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        DialogAction::ExportAgentLog { job_id, .. } if job_id == "agent-1"
    )));
}

#[test]
fn audit_model_log_opens_in_its_own_window_with_download() {
    let job = git_centola_types::AuditJob {
        id: "audit-1".to_owned(),
        instructions: String::new(),
        scope: git_centola_types::AuditScope::Repository {
            rev: "HEAD".to_owned(),
        },
        state: git_centola_types::AuditJobState::Done,
        batch_index: 1,
        batch_total: 1,
        batch_step: 1,
        trace: vec![ReviewTraceStep {
            batch_index: 1,
            step: 1,
            tool: "read_file".to_owned(),
            args: json!({ "path": "src/lib.rs" }),
            result_summary: "fn main() {}".to_owned(),
            result: "fn main() {}".to_owned(),
            duration_ms: 3,
            started_at_ms: 0,
        }],
        prompts: vec![review_prompt("output".to_owned())],
        findings: Vec::new(),
        llm_duration_ms: 0,
        error: None,
        stalled_batch: None,
        context_usage: None,
    };
    let mut dialog = ReviewLogDialog::default();
    dialog.start_audit_for_repo(git_centola_types::RepoId(1), &job);
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (ReviewLogDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    assert!(harness.query_by_label("Model log").is_some());
    assert!(harness.query_by_label_contains("read_file").is_some());
    assert!(
        harness.query_by_label("Download").is_some(),
        "audit logs must keep the model log download"
    );
    assert!(
        harness
            .ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("model-log-window")))
            .is_some(),
        "the audit model log must be its own window"
    );

    harness.get_by_label("Download").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        DialogAction::ExportAuditLog { job_id, .. } if job_id == "audit-1"
    )));

    harness
        .query_all_by_label("Input")
        .next()
        .expect("audit prompt input button")
        .click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        DialogAction::AuditLog { job_id, index } if job_id == "audit-1" && *index == 0
    )));
}

#[test]
fn audit_model_log_resumes_from_a_logged_step() {
    let job = git_centola_types::AuditJob {
        id: "audit-1".to_owned(),
        instructions: String::new(),
        scope: git_centola_types::AuditScope::Repository {
            rev: "HEAD".to_owned(),
        },
        state: git_centola_types::AuditJobState::Error,
        batch_index: 1,
        batch_total: 1,
        batch_step: 1,
        trace: Vec::new(),
        prompts: vec![review_prompt("output".to_owned())],
        findings: Vec::new(),
        llm_duration_ms: 0,
        error: Some("failed".to_owned()),
        stalled_batch: None,
        context_usage: None,
    };
    let mut dialog = ReviewLogDialog::default();
    dialog.start_audit_for_repo(git_centola_types::RepoId(1), &job);
    let mut harness = Harness::builder()
        .with_size([1000.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (ReviewLogDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    harness.get_by_label("Resume from here").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        DialogAction::ResumeAuditAtStep { job_id, index } if job_id == "audit-1" && *index == 0
    )));
}

#[test]
fn agent_model_log_hides_resume_from_here() {
    let job = AgentJob {
        id: "agent-1".to_owned(),
        title: String::new(),
        mode: AgentTaskMode::Build,
        state: AgentJobState::Failed {
            error: "failed".to_owned(),
        },
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 1,
        history_count: 0,
        llm_duration_ms: 0,
        trace: Vec::new(),
        diff_bytes: 0,
        diff_preview: String::new(),
        error: Some("failed".to_owned()),
        context_usage: None,
        merged: false,
        live: false,
        main_worktree: false,
        merge_on_finish: false,
        merge_in_progress: false,
        vnc_port: None,
    };
    let mut dialog = ReviewLogDialog::default();
    dialog.start_coder_for_repo(
        git_centola_types::RepoId(1),
        &job,
        vec![review_prompt("output".to_owned())],
    );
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
    assert!(harness.query_by_label("Resume from here").is_none());
}

#[test]
fn review_log_shows_context_ratio_column_per_prompt() {
    let mut job = review_job(ReviewJobState::Done);
    job.prompts[0].prompt_tokens = Some(12_335);
    job.prompts[0].completion_tokens = Some(10);
    job.context_usage = Some(git_centola_types::ContextUsage {
        tokens: Some(12_345),
        window: 128_000,
        estimated: false,
        input_tokens: Some(1_235_000),
        output_tokens: Some(60_600),
    });
    job.trace.push(ReviewTraceStep {
        batch_index: 1,
        step: 1,
        tool: "read_file".to_owned(),
        args: json!({ "path": "a.txt" }),
        result_summary: String::new(),
        result: String::new(),
        duration_ms: 0,
        started_at_ms: 0,
    });
    let harness = review_log_harness_for_job(job);
    assert_eq!(
        harness.query_all_by_label("12.3k/128k").count(),
        1,
        "the prompt row should show context and tool rows should stay blank"
    );
    assert!(
        harness
            .query_by_label_contains("input 0.012M · output 0.000M")
            .is_some(),
        "the model log subtitle should show total input and output in millions"
    );
}

#[test]
fn review_log_shows_step_start_time_and_duration() {
    let mut job = review_job(ReviewJobState::Done);
    job.prompts[0].started_at_ms = 1_704_067_200_000; // 2024-01-01 00:00:00 UTC
    job.prompts[0].duration_ms = 1_500;
    job.trace.push(ReviewTraceStep {
        batch_index: 1,
        step: 1,
        tool: "read_file".to_owned(),
        args: json!({ "path": "a.txt" }),
        result_summary: String::new(),
        result: String::new(),
        duration_ms: 20,
        started_at_ms: 1_704_067_203_000, // 00:00:03 UTC
    });
    let harness = review_log_harness_for_job(job);
    assert_eq!(
        harness.query_all_by_label("00:00:00").count(),
        1,
        "the prompt row should show its start time"
    );
    assert_eq!(
        harness.query_all_by_label("00:00:03").count(),
        1,
        "the tool call row should show its start time"
    );
    assert!(
        harness.query_by_label("1.5s").is_some(),
        "the prompt duration should stay in the Time column"
    );
}

#[test]
fn review_log_marks_estimated_context_ratio() {
    let mut job = review_job(ReviewJobState::Done);
    job.prompts[0].prompt_tokens = Some(12_335);
    job.prompts[0].completion_tokens = Some(10);
    job.prompts[0].usage_estimated = true;
    job.context_usage = Some(git_centola_types::ContextUsage {
        tokens: Some(12_345),
        window: 128_000,
        estimated: true,
        input_tokens: None,
        output_tokens: None,
    });
    let harness = review_log_harness_for_job(job);
    assert!(
        harness.query_by_label("~12.3k/128k").is_some(),
        "estimated usage should be marked with ~"
    );
}
