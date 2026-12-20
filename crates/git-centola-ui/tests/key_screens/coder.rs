use super::*;
use crate::common::snapshot_tree;
use git_centola_types::{AgentTurn, AgentTurnRole};
use git_centola_ui::agent::coder::CoderPanel;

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
    }
}

#[test]
fn snapshots_the_coder_done_panel() {
    let mut state = CoderState::default();
    state.task = "fix the test".to_owned();
    state.jobs = vec![agent_job(
        "agent-1",
        AgentJobState::Done {
            commits: vec!["abc".to_owned()],
        },
    )];
    state.selected = Some("agent-1".to_owned());
    state.panel = CoderPanel::Diff;
    state.diff = Some("+added line\n".to_owned());
    state.diff_for = Some("agent-1".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CoderState| {
            let _ = state.show_in_session(ui, true);
        },
        state,
    );
    harness.run();
    snapshot_tree(&harness, "coder_done");
    assert!(harness.query_by_label("Conversation").is_some());
    assert!(harness.query_by_label("Diff").is_some());
    assert!(harness.query_by_label("Start").is_none());
}

#[test]
fn coder_subtabs_switch_between_conversation_and_diff() {
    let mut job = agent_job(
        "agent-3",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.history_count = 2;
    let mut state = CoderState::default();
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
        |ui, state: &mut CoderState| {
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
fn coder_question_card_and_todo_are_interactive() {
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
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-2".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_in_session(ui, true));
        },
        (state, Vec::new()),
    );
    harness.run();
    snapshot_tree(&harness, "coder_question");
    assert!(harness.query_by_label("which option?").is_some());
    assert!(harness.query_by_label("Todo").is_some());
    harness.get_by_label("fast").click();
    harness.run();
    let actions = &harness.state().1;
    assert!(actions.iter().any(|action| matches!(
        action,
        CoderAction::Answer { answer, .. }
            if answer.option.as_deref() == Some("fast")
    )));
}

#[test]
fn coder_follow_up_composer_emits_a_prompt() {
    let mut state = CoderState::default();
    state.jobs = vec![agent_job(
        "agent-4",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    )];
    state.selected = Some("agent-4".to_owned());
    state.follow_up_text = "add another test".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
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
        CoderAction::SendPrompt { job_id, text, mode }
            if job_id == "agent-4"
                && text == "add another test"
                && *mode == Some(AgentTaskMode::Build)
    )));
}

#[test]
fn coder_plan_follow_up_defaults_to_implement() {
    let mut job = agent_job(
        "agent-plan",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.mode = AgentTaskMode::Plan;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-plan".to_owned());
    state.follow_up_text = "implement it".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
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
        CoderAction::SendPrompt { job_id, text, mode }
            if job_id == "agent-plan"
                && text == "implement it"
                && *mode == Some(AgentTaskMode::Build)
    )));
}

#[test]
fn coder_requests_history_for_a_restored_session() {
    let mut job = agent_job(
        "agent-5",
        AgentJobState::Paused {
            reason: "paused".to_owned(),
            commits: Vec::new(),
        },
    );
    job.history_count = 2;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-5".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_in_session(ui, true));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::LoadHistory(job_id) if job_id == "agent-5"
    )));
}

#[test]
fn coder_history_shows_questions_and_answers() {
    let mut job = agent_job(
        "agent-6",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.history_count = 2;
    let mut state = CoderState::default();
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
        |ui, state: &mut CoderState| {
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
fn coder_tool_calls_are_interleaved_between_turns() {
    let mut job = agent_job(
        "agent-7",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.history_count = 3;
    job.trace = vec![
        git_centola_types::ReviewTraceStep {
            batch_index: 0,
            step: 1,
            tool: "read_file".to_owned(),
            args: serde_json::json!({ "path": "src/a.rs" }),
            result_summary: String::new(),
            result: String::new(),
            duration_ms: 1,
        },
        git_centola_types::ReviewTraceStep {
            batch_index: 0,
            step: 2,
            tool: "search_code".to_owned(),
            args: serde_json::json!({ "pattern": "fn x" }),
            result_summary: String::new(),
            result: String::new(),
            duration_ms: 1,
        },
    ];
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-7".to_owned());
    state.history = vec![
        AgentTurn {
            role: AgentTurnRole::User,
            text: "fix the test".to_owned(),
            step: 0,
            at: 0,
        },
        AgentTurn {
            role: AgentTurnRole::Assistant,
            text: "first reply".to_owned(),
            step: 1,
            at: 0,
        },
        AgentTurn {
            role: AgentTurnRole::Assistant,
            text: "last reply".to_owned(),
            step: 3,
            at: 0,
        },
    ];

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CoderState| {
            let _ = state.show_in_session(ui, true);
        },
        state,
    );
    harness.run();
    let user = harness.get_by_label("fix the test").rect();
    let first = harness.get_by_label("first reply").rect();
    let read = harness
        .query_all_by_label_contains("read_file")
        .next()
        .expect("read_file call")
        .rect();
    let search = harness
        .query_all_by_label_contains("search_code")
        .next()
        .expect("search_code call")
        .rect();
    let last = harness.get_by_label("last reply").rect();
    assert!(user.bottom() < first.top());
    assert!(
        first.bottom() < read.top(),
        "first tool call should follow its turn: first={first:?} read={read:?}"
    );
    assert!(
        read.bottom() < search.top(),
        "tool calls should keep their order: read={read:?} search={search:?}"
    );
    assert!(
        search.bottom() < last.top(),
        "the next turn should follow the previous step's tool calls: search={search:?} last={last:?}"
    );
}

#[test]
fn coder_follow_up_mode_sits_beside_the_send_button() {
    let mut state = CoderState::default();
    state.jobs = vec![agent_job(
        "agent-order",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    )];
    state.selected = Some("agent-order".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CoderState| {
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

#[test]
fn coder_conversation_offers_a_jump_to_bottom_when_scrolled_up() {
    let mut job = agent_job(
        "agent-jump",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.history_count = 30;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-jump".to_owned());
    state.history = (0..30)
        .map(|index| AgentTurn {
            role: AgentTurnRole::Assistant,
            text: format!("turn {index} with enough text to wrap across the conversation pane"),
            step: index,
            at: 0,
        })
        .collect();

    let mut harness = Harness::builder()
        .with_size([560.0, 380.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut CoderState| {
                let _ = state.show_in_session(ui, true);
            },
            state,
        );
    harness.run_steps(2);
    assert!(harness.query_by_label("Jump to bottom").is_none());

    let last = harness.get_by_label_contains("turn 29").rect();
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(last.center()));
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 2000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run_steps(3);
    let jump = harness
        .query_by_label("Jump to bottom")
        .expect("scrolling up should reveal the jump-to-bottom control");
    let jump_rect = jump.rect();
    let conversation = harness.get_by_label("Diff").rect();
    assert!(
        jump_rect.bottom() > conversation.bottom(),
        "the jump control should sit in the conversation area: control={jump_rect:?} tabs={conversation:?}"
    );

    harness.get_by_label("Jump to bottom").click();
    harness.run_steps(60);
    assert!(harness.query_by_label("Jump to bottom").is_none());
    assert!(harness.query_by_label_contains("turn 29").is_some());
}
