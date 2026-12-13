use super::*;
use crate::common::snapshot_tree;
use git_centola_types::{AgentTurn, AgentTurnRole};
use git_centola_ui::coding_agent::CodingAgentPanel;

fn agent_job(id: &str, state: AgentJobState) -> AgentJob {
    AgentJob {
        id: id.to_owned(),
        title: String::new(),
        mode: AgentTaskMode::Fix,
        state,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 0,
        history_count: 0,
        llm_duration_ms: 0,
        trace: Vec::new(),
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
    state.panel = CodingAgentPanel::Diff;
    state.diff = Some("+added line\n".to_owned());
    state.diff_for = Some("agent-1".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CodingAgentState| {
            let _ = state.show_in_session(ui, true);
        },
        state,
    );
    harness.run();
    snapshot_tree(&harness, "coding_agent_done");
    assert!(harness.query_by_label("Conversation").is_some());
    assert!(harness.query_by_label("Diff").is_some());
    assert!(harness.query_by_label("Start").is_none());
}

#[test]
fn coding_agent_subtabs_switch_between_conversation_and_diff() {
    let mut job = agent_job(
        "agent-3",
        AgentJobState::Done {
            summary: "implemented".to_owned(),
            commits: Vec::new(),
        },
    );
    job.history_count = 2;
    let mut state = CodingAgentState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-3".to_owned());
    state.history = vec![
        AgentTurn {
            role: AgentTurnRole::User,
            text: "fix the test".to_owned(),
            step: 0,
            at: 0,
        },
        AgentTurn {
            role: AgentTurnRole::Assistant,
            text: "I fixed it".to_owned(),
            step: 1,
            at: 0,
        },
    ];
    state.diff = Some(
        "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-old\n+added line\n"
            .to_owned(),
    );
    state.diff_for = Some("agent-3".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CodingAgentState| {
            let _ = state.show_in_session(ui, true);
        },
        state,
    );
    harness.run();
    assert!(harness.query_by_label("fix the test").is_some());
    assert!(harness.query_by_label("I fixed it").is_some());

    harness.get_by_label("Diff").click();
    harness.run();
    assert!(
        harness
            .query_all_by_label_contains("src/lib.rs")
            .next()
            .is_some()
    );
    assert!(harness.query_by_label_contains("added line").is_some());
    assert!(harness.query_by_label("I fixed it").is_none());

    harness.get_by_label("Conversation").click();
    harness.run();
    assert!(harness.query_by_label("I fixed it").is_some());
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
            actions.extend(state.show_in_session(ui, true));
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

#[test]
fn coding_agent_follow_up_composer_emits_a_prompt() {
    let mut state = CodingAgentState::default();
    state.jobs = vec![agent_job(
        "agent-4",
        AgentJobState::Done {
            summary: "implemented".to_owned(),
            commits: Vec::new(),
        },
    )];
    state.selected = Some("agent-4".to_owned());
    state.follow_up_text = "add another test".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CodingAgentState, Vec<CodingAgentAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Send and continue").is_some());
    harness.get_by_label("Send and continue").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CodingAgentAction::SendPrompt { job_id, text, mode }
            if job_id == "agent-4"
                && text == "add another test"
                && *mode == Some(AgentTaskMode::Fix)
    )));
}

#[test]
fn coding_agent_plan_follow_up_defaults_to_implement() {
    let mut job = agent_job(
        "agent-plan",
        AgentJobState::Done {
            summary: "plan".to_owned(),
            commits: Vec::new(),
        },
    );
    job.mode = AgentTaskMode::Plan;
    let mut state = CodingAgentState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-plan".to_owned());
    state.follow_up_text = "implement it".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CodingAgentState, Vec<CodingAgentAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Implement plan").is_some());
    harness.get_by_label("Implement plan").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CodingAgentAction::SendPrompt { job_id, text, mode }
            if job_id == "agent-plan"
                && text == "implement it"
                && *mode == Some(AgentTaskMode::Feature)
    )));
}

#[test]
fn coding_agent_requests_history_for_a_restored_session() {
    let mut job = agent_job(
        "agent-5",
        AgentJobState::Paused {
            reason: "paused".to_owned(),
            commits: Vec::new(),
        },
    );
    job.history_count = 2;
    let mut state = CodingAgentState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-5".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CodingAgentState, Vec<CodingAgentAction>)| {
            actions.extend(state.show_in_session(ui, true));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CodingAgentAction::LoadHistory(job_id) if job_id == "agent-5"
    )));
}

#[test]
fn coding_agent_history_shows_questions_and_answers() {
    let mut job = agent_job(
        "agent-6",
        AgentJobState::Done {
            summary: "implemented".to_owned(),
            commits: Vec::new(),
        },
    );
    job.history_count = 2;
    let mut state = CodingAgentState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-6".to_owned());
    state.history = vec![
        AgentTurn {
            role: AgentTurnRole::Question,
            text: "which option?".to_owned(),
            step: 1,
            at: 0,
        },
        AgentTurn {
            role: AgentTurnRole::Answer,
            text: "selected: safe".to_owned(),
            step: 1,
            at: 0,
        },
    ];

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CodingAgentState| {
            let _ = state.show_in_session(ui, true);
        },
        state,
    );
    harness.run();
    assert!(harness.query_by_label("Agent question").is_some());
    assert!(harness.query_by_label("You answered").is_some());
    assert!(harness.query_by_label("which option?").is_some());
    assert!(harness.query_by_label("selected: safe").is_some());
}

#[test]
fn coding_agent_follow_up_mode_sits_beside_the_send_button() {
    let mut state = CodingAgentState::default();
    state.jobs = vec![agent_job(
        "agent-order",
        AgentJobState::Done {
            summary: "implemented".to_owned(),
            commits: Vec::new(),
        },
    )];
    state.selected = Some("agent-order".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CodingAgentState| {
            let _ = state.show_follow_up_composer(ui, true);
        },
        state,
    );
    harness.run();

    let input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    let mode = harness.get_by_label("Follow-up mode").rect();
    let send = harness.get_by_label("Send and continue").rect();
    assert!(
        input.bottom() <= mode.top(),
        "follow-up mode should sit under the input: input={input:?} mode={mode:?}"
    );
    assert!(
        (mode.top() - send.top()).abs() <= 1.0 && mode.right() <= send.left(),
        "follow-up mode should share a row with send and sit to its left: mode={mode:?} send={send:?}"
    );
    assert!(
        (send.right() - input.right()).abs() <= 1.0,
        "send should be aligned to the right edge of the input: input={input:?} send={send:?}"
    );
}
