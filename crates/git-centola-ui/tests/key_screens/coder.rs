use super::*;
use crate::common::{assert_role_focused, snapshot_tree};
use git_centola_types::{AgentTurn, AgentTurnRole, RepoId};
use git_centola_ui::agent::AgentWindowState;
use git_centola_ui::agent::coder::CoderPanel;
use git_centola_ui::widgets::diff::DiffViewer;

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
    assert!(
        harness.query_by_label("VNC").is_none(),
        "the VNC tab is opt-in"
    );
}

#[test]
fn coder_vnc_tab_appears_when_enabled_and_the_sandbox_has_a_port() {
    let mut job = agent_job("agent-vnc", AgentJobState::Running);
    job.vnc_port = Some(45901);
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-vnc".to_owned());
    state.vnc_enabled = true;

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CoderState| {
            let _ = state.show_in_session(ui, true);
        },
        state,
    );
    harness.run();
    assert!(harness.query_by_label("VNC").is_some());
    harness.get_by_label("VNC").click();
    harness.run();
    // The viewer connects lazily and shows a Connect/Reconnect action and its
    // connection state until a desktop arrives.
    assert!(
        harness.query_by_label("Connect").is_some()
            || harness.query_by_label("Reconnect").is_some(),
        "expected the VNC viewer controls"
    );
}

#[test]
fn coder_vnc_tab_is_hidden_when_the_setting_is_off() {
    let mut job = agent_job("agent-vnc-off", AgentJobState::Running);
    job.vnc_port = Some(45901);
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-vnc-off".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CoderState| {
            let _ = state.show_in_session(ui, true);
        },
        state,
    );
    harness.run();
    assert!(harness.query_by_label("VNC").is_none());
}

#[test]
fn coder_diff_is_available_while_running() {
    let mut state = CoderState::default();
    state.jobs = vec![agent_job("agent-1", AgentJobState::Running)];
    state.selected = Some("agent-1".to_owned());
    state.panel = CoderPanel::Diff;
    state.diff = Some(
        "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-old\n+added line\n"
            .to_owned(),
    );
    state.diff_for = Some("agent-1".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, state: &mut CoderState| {
            let _ = state.show_in_session(ui, true);
        },
        state,
    );
    harness.run();
    assert!(
        harness
            .query_all_by_label_contains("src/lib.rs")
            .next()
            .is_some()
    );
    assert!(harness.query_by_label_contains("added line").is_some());
    assert!(
        harness
            .query_by_label("The diff is available when the run pauses or finishes.")
            .is_none()
    );
}

#[test]
fn coder_subtabs_switch_between_conversation_and_diff() {
    let mut job = agent_job(
        "agent-3",
        AgentJobState::Done {
            commits: vec!["abc".to_owned()],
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
            images: Vec::new(),
        },
        AgentTurn {
            role: AgentTurnRole::Assistant,
            text: "I fixed it".to_owned(),
            step: 1,
            at: 0,
            images: Vec::new(),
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
    assert!(harness.query_by_label("TO-DO").is_some());
    // Each option is one button named by its label, with its description as the
    // accessible description, so the description belongs to that button alone.
    let safe = harness.get_by_label("safe");
    assert_eq!(
        safe.accesskit_node().description().as_deref(),
        Some("recommended")
    );
    assert_eq!(
        harness.query_all_by_label("recommended").count(),
        0,
        "a description must not stand alone as a label node the user could pair with the wrong button"
    );
    let fast = harness.get_by_label("fast");
    assert_eq!(fast.accesskit_node().description(), None);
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
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Send and continue").is_some());
    harness.get_by_label("Send and continue").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-4"
                && text == "add another test"
                && *mode == Some(AgentTaskMode::Build)
    )));
}

#[test]
fn coder_enter_starts_the_task_and_shift_enter_adds_a_line() {
    let state = CoderState::default();
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
                actions.extend(state.show_in_session(ui, true));
            },
            (state, Vec::new()),
        );
    harness.run_steps(2);

    harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .focus();
    harness.run();
    harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .type_text("/plan fix the test");
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.state().1.is_empty());
    assert_eq!(harness.state().0.task, "/plan fix the test\n");

    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::Start { mode, task, .. }
            if *mode == AgentTaskMode::Plan && task == "fix the test"
    )));
}

#[test]
fn coder_enter_starts_an_ask_task() {
    let state = CoderState::default();
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
                actions.extend(state.show_in_session(ui, true));
            },
            (state, Vec::new()),
        );
    harness.run_steps(2);

    harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .focus();
    harness.run();
    harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .type_text("/ask where is the agent loop implemented?");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::Start { mode, task, .. }
            if *mode == AgentTaskMode::Ask
                && task == "where is the agent loop implemented?"
    )));
}

#[test]
fn coder_live_follow_up_can_switch_mode() {
    let mut state = CoderState::default();
    state.jobs = vec![agent_job("agent-live-ask", AgentJobState::Running)];
    state.selected = Some("agent-live-ask".to_owned());
    state.follow_up_text = "/ask why does this fail?".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    // The mode indicator previews the requested mode.
    assert!(harness.query_by_label("Mode: ask").is_some());
    harness.get_by_label("Queue prompt").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-live-ask"
                && text == "why does this fail?"
                && *mode == Some(AgentTaskMode::Ask)
    )));
}

#[test]
fn coder_ask_command_selects_ask_follow_up() {
    let mut job = agent_job(
        "agent-ask-command",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.mode = AgentTaskMode::Ask;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-ask-command".to_owned());
    state.follow_up_text = "/ask where is the loop?".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Mode: ask").is_some());
    harness.get_by_label("Send and continue").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-ask-command"
                && text == "where is the loop?"
                && *mode == Some(AgentTaskMode::Ask)
    )));
}

#[test]
fn coder_ask_follow_up_keeps_ask_mode_until_build_command() {
    let mut job = agent_job(
        "agent-ask",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.mode = AgentTaskMode::Ask;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-ask".to_owned());
    state.follow_up_text = "implement it".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    // No command: the sticky Ask mode stays active, even with build wording.
    assert!(harness.query_by_label("Mode: ask").is_some());
    harness.get_by_label("Send and continue").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-ask"
                && text == "implement it"
                && *mode == Some(AgentTaskMode::Ask)
    )));
}

#[test]
fn coder_enter_sends_a_follow_up() {
    let mut state = CoderState::default();
    state.jobs = vec![agent_job(
        "agent-enter",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    )];
    state.selected = Some("agent-enter".to_owned());
    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run_steps(2);

    harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .focus();
    harness.run();
    harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .type_text("/plan add coverage");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-enter"
                && text == "add coverage"
                && *mode == Some(AgentTaskMode::Plan)
    )));
}

#[test]
fn coder_window_request_focuses_the_prompt() {
    let mut window = AgentWindowState::coder();
    window.open = true;
    window.add_coder_session(RepoId(1), None);
    window.request_prompt_focus();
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
    assert_role_focused(&harness, egui::accesskit::Role::MultilineTextInput);
}

#[test]
fn coder_live_plan_follow_up_queues_without_command() {
    let mut job = agent_job("agent-live-plan", AgentJobState::Running);
    job.mode = AgentTaskMode::Plan;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-live-plan".to_owned());
    state.follow_up_text = "keep investigating".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Mode: plan").is_some());
    harness.get_by_label("Queue prompt").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-live-plan"
                && text == "keep investigating"
                && *mode == Some(AgentTaskMode::Plan)
    )));
}

#[test]
fn coder_live_build_follow_up_queues_plan_switch() {
    let mut state = CoderState::default();
    state.jobs = vec![agent_job("agent-live-build", AgentJobState::Running)];
    state.selected = Some("agent-live-build".to_owned());
    state.follow_up_text = "/plan investigate".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Mode: plan").is_some());
    harness.get_by_label("Queue prompt").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-live-build"
                && text == "investigate"
                && *mode == Some(AgentTaskMode::Plan)
    )));
}

#[test]
fn coder_plan_command_selects_plan_follow_up() {
    let mut job = agent_job(
        "agent-plan-command",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.mode = AgentTaskMode::Plan;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-plan-command".to_owned());
    state.follow_up_text = "/plan refine it".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Mode: plan").is_some());
    harness.get_by_label("Send and continue").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-plan-command"
                && text == "refine it"
                && *mode == Some(AgentTaskMode::Plan)
    )));
}

#[test]
fn coder_plan_follow_up_switches_to_build_with_command() {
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
    state.follow_up_text = "/build implement it".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Mode: build").is_some());
    harness.get_by_label("Switch and send").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-plan"
                && text == "implement it"
                && *mode == Some(AgentTaskMode::Build)
    )));
}

#[test]
fn coder_bare_mode_command_switches_without_sending() {
    let mut job = agent_job(
        "agent-mode",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.mode = AgentTaskMode::Plan;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-mode".to_owned());
    state.follow_up_text = "/ask".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Mode: ask").is_some());
    harness.get_by_label("Switch mode").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SetMode { job_id, mode }
            if job_id == "agent-mode" && *mode == AgentTaskMode::Ask
    )));
    assert!(harness.state().0.follow_up_text.is_empty());
}

#[test]
fn coder_bare_build_after_a_finished_plan_starts_the_implementation() {
    let mut job = agent_job(
        "agent-plan-done",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.mode = AgentTaskMode::Plan;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-plan-done".to_owned());
    state.follow_up_text = "/build".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Mode: build").is_some());
    harness.get_by_label("Implement plan").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt {
            job_id,
            text,
            mode,
            ..
        }
        if job_id == "agent-plan-done"
            && text == "Implement the plan above."
            && *mode == Some(AgentTaskMode::Build)
    )));
    assert!(harness.state().0.follow_up_text.is_empty());
}

#[test]
fn coder_draft_composer_shows_the_sticky_mode() {
    let state = CoderState::default();
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
                actions.extend(state.show_composer(
                    ui,
                    true,
                    &git_centola_types::PublicAiSettings::default(),
                    &mut RepoId(1),
                    &[(RepoId(1), "repo".to_owned())],
                ));
            },
            (state, Vec::new()),
        );
    harness.run_steps(2);
    assert!(harness.query_by_label("Mode: build").is_some());

    // A bare /plan switches the draft mode without starting a job.
    harness.state_mut().0.task = "/plan".to_owned();
    harness.run_steps(2);
    assert!(harness.query_by_label("Mode: plan").is_some());
    harness.get_by_label("Switch mode").click();
    harness.run_steps(2);
    assert!(harness.state().1.is_empty());
    assert_eq!(harness.state().0.mode, AgentTaskMode::Plan);
    assert!(harness.state().0.task.is_empty());

    // A following prompt without a command starts in the sticky Plan mode.
    harness.state_mut().0.task = "investigate the bug".to_owned();
    harness.run_steps(2);
    assert!(harness.query_by_label("Mode: plan").is_some());
    harness.get_by_label("Start").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::Start { mode, task, .. }
            if *mode == AgentTaskMode::Plan && task == "investigate the bug"
    )));
}

#[test]
fn coder_draft_mode_combo_switches_the_sticky_mode() {
    let state = CoderState::default();
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
                actions.extend(state.show_composer(
                    ui,
                    true,
                    &git_centola_types::PublicAiSettings::default(),
                    &mut RepoId(1),
                    &[(RepoId(1), "repo".to_owned())],
                ));
            },
            (state, Vec::new()),
        );
    harness.run_steps(2);

    harness.get_by_label("Mode: build").click();
    harness.run_steps(2);
    harness.get_by_label("Ask").click();
    harness.run_steps(2);
    assert_eq!(harness.state().0.mode, AgentTaskMode::Ask);
    assert!(harness.query_by_label("Mode: ask").is_some());

    // Picking a mode also rewrites a leading mode command in the task text.
    harness.state_mut().0.task = "/plan investigate".to_owned();
    harness.run_steps(2);
    harness.get_by_label("Mode: plan").click();
    harness.run_steps(2);
    harness.get_by_label("Build").click();
    harness.run_steps(2);
    assert_eq!(harness.state().0.mode, AgentTaskMode::Build);
    assert_eq!(harness.state().0.task, "/build investigate");
    assert!(harness.query_by_label("Mode: build").is_some());
}

#[test]
fn coder_follow_up_mode_combo_switches_mode_for_the_next_prompt() {
    let mut state = CoderState::default();
    state.jobs = vec![agent_job(
        "agent-combo",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    )];
    state.selected = Some("agent-combo".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    harness.get_by_label("Mode: build").click();
    harness.run_steps(2);
    harness.get_by_label("Plan").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SetMode { job_id, mode }
            if job_id == "agent-combo" && *mode == AgentTaskMode::Plan
    )));
    assert_eq!(harness.state().0.jobs[0].mode, AgentTaskMode::Plan);
    assert!(harness.query_by_label("Mode: plan").is_some());

    // The next prompt is sent with the mode picked from the combo.
    harness.state_mut().1.clear();
    harness.state_mut().0.follow_up_text = "keep going".to_owned();
    harness.run_steps(2);
    harness.get_by_label("Send and continue").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt { job_id, text, mode, .. }
            if job_id == "agent-combo"
                && text == "keep going"
                && *mode == Some(AgentTaskMode::Plan)
    )));
}

#[test]
fn coder_draft_main_worktree_hides_merge_on_finish() {
    let state = CoderState::default();
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
                actions.extend(state.show_composer(
                    ui,
                    true,
                    &git_centola_types::PublicAiSettings::default(),
                    &mut RepoId(1),
                    &[(RepoId(1), "repo".to_owned())],
                ));
            },
            (state, Vec::new()),
        );
    harness.run_steps(2);
    assert!(harness.query_by_label("Merge on finish").is_some());
    assert!(harness.query_by_label("Run in main worktree").is_some());
    let merge = harness.get_by_label("Merge on finish").rect();
    let text = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    let mode = harness.get_by_label("Mode: build").rect();
    let repo = harness.get_by_label("Repo:").rect();
    let main_worktree = harness.get_by_label("Run in main worktree").rect();
    assert!(
        merge.top() >= text.bottom(),
        "options belong under the text box"
    );
    assert!(
        merge.top() < mode.bottom() && merge.bottom() > mode.top(),
        "Merge on finish should share the mode line: merge={merge:?} mode={mode:?}"
    );
    assert!(
        merge.right() <= main_worktree.left(),
        "Merge on finish should come before Run in main worktree: merge={merge:?} main_worktree={main_worktree:?}"
    );
    // Repo, mode and both checkboxes share one font, so equal font metrics and
    // a shared row axis put their labels on the same baseline.
    for (name, rect) in [
        ("Mode", mode),
        ("Repo", repo),
        ("Run in main worktree", main_worktree),
    ] {
        let delta = (rect.center().y - merge.center().y).abs();
        assert!(
            delta <= 0.5,
            "{name} label is off the Merge on finish baseline by {delta}: {rect:?} vs {merge:?}"
        );
    }

    harness.state_mut().0.task = "build it".to_owned();
    harness.run_steps(2);
    harness.get_by_label("Run in main worktree").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Merge on finish").is_none());
    harness.get_by_label("Start").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::Start {
            main_worktree: true,
            merge_on_finish: false,
            ..
        }
    )));
}

#[test]
fn coder_follow_up_merge_on_finish_is_toggled_in_the_composer() {
    let mut state = CoderState::default();
    state.jobs = vec![agent_job(
        "agent-merge-toggle",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    )];
    state.selected = Some("agent-merge-toggle".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    let merge = harness.get_by_label("Merge on finish").rect();
    assert!(merge.top() > 0.0);
    let mode = harness.get_by_label("Mode: build").rect();
    assert!(
        merge.top() < mode.bottom() && merge.bottom() > mode.top(),
        "Merge on finish should share the mode line: merge={merge:?} mode={mode:?}"
    );
    let delta = (mode.center().y - merge.center().y).abs();
    assert!(
        delta <= 0.5,
        "Mode label is off the Merge on finish baseline by {delta}: mode={mode:?} merge={merge:?}"
    );
    harness.get_by_label("Merge on finish").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SetMergeOnFinish { job_id, enabled: true }
            if job_id == "agent-merge-toggle"
    )));
}

#[test]
fn coder_bare_merge_command_rebases_and_merges() {
    let mut state = CoderState::default();
    state.jobs = vec![agent_job(
        "agent-bare-merge",
        AgentJobState::Done {
            commits: vec!["abc".to_owned()],
        },
    )];
    state.selected = Some("agent-bare-merge".to_owned());
    state.follow_up_text = "/merge".to_owned();

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Mode: build").is_some());
    harness.get_by_label("Rebase & merge").click();
    harness.run_steps(2);
    assert!(harness.state().1.iter().any(|action| matches!(
        action,
        CoderAction::SendPrompt {
            job_id,
            text,
            merge_on_finish,
            ..
        }
        if job_id == "agent-bare-merge"
            && text.is_empty()
            && *merge_on_finish == Some(true)
    )));
    assert!(harness.state().0.follow_up_text.is_empty());
}

#[test]
fn coder_follow_up_hides_merge_in_main_worktree() {
    let mut job = agent_job(
        "agent-main",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.main_worktree = true;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-main".to_owned());

    let mut harness = Harness::builder().allow_missing_glyphs().build_ui_state(
        |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
            actions.extend(state.show_follow_up_composer(ui, true, None));
        },
        (state, Vec::new()),
    );
    harness.run();
    assert!(harness.query_by_label("Main worktree").is_some());
    assert!(harness.query_by_label("Merge on finish").is_none());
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
            images: Vec::new(),
        },
        AgentTurn {
            role: AgentTurnRole::Answer,
            text: "selected: safe".to_owned(),
            step: 1,
            at: 0,
            images: Vec::new(),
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
            started_at_ms: 0,
        },
        git_centola_types::ReviewTraceStep {
            batch_index: 0,
            step: 2,
            tool: "search_code".to_owned(),
            args: serde_json::json!({ "pattern": "fn x" }),
            result_summary: String::new(),
            result: String::new(),
            duration_ms: 1,
            started_at_ms: 0,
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
            images: Vec::new(),
        },
        AgentTurn {
            role: AgentTurnRole::Assistant,
            text: "first reply".to_owned(),
            step: 1,
            at: 0,
            images: Vec::new(),
        },
        AgentTurn {
            role: AgentTurnRole::Assistant,
            text: "last reply".to_owned(),
            step: 3,
            at: 0,
            images: Vec::new(),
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
fn coder_user_turns_are_left_aligned() {
    let mut job = agent_job(
        "agent-align",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.history_count = 2;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-align".to_owned());
    state.history = vec![
        AgentTurn {
            role: AgentTurnRole::User,
            text: "fix the test".to_owned(),
            step: 0,
            at: 0,
            images: Vec::new(),
        },
        AgentTurn {
            role: AgentTurnRole::Assistant,
            text: "short reply that is still long enough to reach across most of the transcript column so its text rect spans the reading width".to_owned(),
            step: 1,
            at: 0,
            images: Vec::new(),
        },
    ];

    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut CoderState| {
                let _ = state.show_in_session(ui, true);
            },
            state,
        );
    harness.run();
    let user = harness.get_by_label("fix the test").rect();
    let label = harness.get_by_label("You").rect();
    let reply = harness
        .get_by_label_contains("short reply that is still long enough")
        .rect();
    assert!(
        (user.left() - reply.left()).abs() <= 16.0,
        "user turn should sit at the left of the agent reply: user={user:?} reply={reply:?}"
    );
    assert!(
        user.right() < reply.right() - 100.0,
        "user bubble should stay compact at the left edge: user={user:?} reply={reply:?}"
    );
    // The label is pushed to the column's left edge; the bubble's frame sits
    // just inside it (its text rect is inset by the frame's margin and stroke).
    assert!(
        label.left() <= user.left() && user.left() - label.left() <= 16.0,
        "the user role label should sit over the left-aligned turn: label={label:?} user={user:?}"
    );
}

#[test]
fn coder_follow_up_send_sits_under_the_input() {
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
            let _ = state.show_follow_up_composer(ui, true, None);
        },
        state,
    );
    harness.run();

    let input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    let send = harness.get_by_label("Send and continue").rect();
    assert!(harness.query_by_label("Follow-up mode").is_none());
    assert!(
        input.bottom() <= send.top(),
        "send should sit under the input: input={input:?} send={send:?}"
    );
    assert!(
        (send.right() - input.right()).abs() <= 1.0,
        "send should be aligned to the right edge of the input: input={input:?} send={send:?}"
    );
    let attach = harness.get_by_label("Attach image").rect();
    assert!(
        attach.right() <= send.left(),
        "attach should sit to the left of send: attach={attach:?} send={send:?}"
    );
    assert!(
        input.bottom() <= attach.top(),
        "attach should sit under the input: input={input:?} attach={attach:?}"
    );
    assert!(
        (attach.center().y - send.center().y).abs() <= 2.0,
        "attach should share the send row: attach={attach:?} send={send:?}"
    );
}

#[test]
fn coder_draft_attach_sits_before_start() {
    let mut state = CoderState::default();
    state.task = "do something".to_owned();
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
                actions.extend(state.show_composer(
                    ui,
                    true,
                    &git_centola_types::PublicAiSettings::default(),
                    &mut RepoId(1),
                    &[(RepoId(1), "repo".to_owned())],
                ));
            },
            (state, Vec::new()),
        );
    harness.run_steps(2);
    let input = harness
        .get_by_role(egui::accesskit::Role::MultilineTextInput)
        .rect();
    let attach = harness.get_by_label("Attach image").rect();
    let start = harness.get_by_label("Start").rect();
    assert!(
        attach.right() <= start.left(),
        "attach should sit to the left of start: attach={attach:?} start={start:?}"
    );
    assert!(
        input.bottom() <= attach.top(),
        "attach should sit under the input: input={input:?} attach={attach:?}"
    );
    assert!(
        (attach.center().y - start.center().y).abs() <= 2.0,
        "attach should share the start row: attach={attach:?} start={start:?}"
    );
}

#[test]
fn coder_conversation_offers_a_jump_to_bottom_when_scrolled_up() {
    let mut job = agent_job(
        "agent-jump",
        AgentJobState::Done {
            commits: vec!["abc".to_owned()],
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
            images: Vec::new(),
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

#[test]
fn sending_a_prompt_scrolls_the_conversation_to_the_bottom() {
    let mut job = agent_job(
        "agent-send-scroll",
        AgentJobState::Done {
            commits: vec!["abc".to_owned()],
        },
    );
    job.history_count = 30;
    let mut state = CoderState::default();
    state.jobs = vec![job];
    state.selected = Some("agent-send-scroll".to_owned());
    state.history = (0..30)
        .map(|index| AgentTurn {
            role: AgentTurnRole::Assistant,
            text: format!("turn {index} with enough text to wrap across the conversation pane"),
            step: index,
            at: 0,
            images: Vec::new(),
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

    // Scroll away from the newest turn first.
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
    assert!(
        harness.query_by_label("Jump to bottom").is_some(),
        "the test should start scrolled away from the bottom"
    );

    harness.state_mut().follow_up_text = "please continue".to_owned();
    harness.run_steps(2);
    harness.get_by_label("Send and continue").click();
    harness.run_steps(60);

    assert!(
        harness.query_by_label("Jump to bottom").is_none(),
        "sending a prompt should return to the bottom of the conversation"
    );
    assert!(harness.query_by_label_contains("turn 29").is_some());
}

#[test]
fn coder_attaches_pasted_and_previewed_images() {
    use git_centola_types::AgentImage;

    let state = CoderState::default();
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, (state, actions): &mut (CoderState, Vec<CoderAction>)| {
                actions.extend(state.show_in_session(ui, true));
            },
            (state, Vec::new()),
        );
    harness.run_steps(2);

    // Pasting a clipboard image queues it for the draft prompt.
    let clipboard = egui::ColorImage::from_rgba_unmultiplied(
        [2, 2],
        &[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
        ],
    );
    harness
        .input_mut()
        .events
        .push(egui::Event::PasteImage(std::sync::Arc::new(clipboard)));
    harness.run_steps(2);
    assert_eq!(
        harness.state().0.draft_images.len(),
        1,
        "the pasted image should be queued"
    );
    assert!(harness.query_by_label("Attached image 1").is_some());
    assert!(
        harness.query_by_label("Start").is_some(),
        "an attached image alone can be submitted"
    );

    harness.state_mut().0.task = "describe this".to_owned();
    harness.run_steps(2);
    harness.get_by_label("Start").click();
    harness.run_steps(2);
    let actions = &harness.state().1;
    let start = actions
        .iter()
        .find_map(|action| match action {
            CoderAction::Start { task, images, .. } => Some((task.clone(), images.clone())),
            _ => None,
        })
        .expect("start action");
    assert_eq!(start.0, "describe this");
    assert_eq!(start.1.len(), 1);
    assert_eq!(start.1[0].media_type, "image/png");
    assert!(harness.state().0.draft_images.is_empty());

    // A history turn with an image shows its preview; clicking it opens the viewer.
    let mut state = CoderState::default();
    let image = AgentImage {
        media_type: "image/png".to_owned(),
        data: "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP4z8AARAwQCgAf7gP9i18U1AAAAABJRU5ErkJggg==".to_owned(),
    };
    assert!(git_centola_ui::agent::image::decode_image(&image).is_ok());
    let mut job = agent_job(
        "agent-img",
        AgentJobState::Done {
            commits: Vec::new(),
        },
    );
    job.history_count = 1;
    state.jobs = vec![job];
    state.selected = Some("agent-img".to_owned());
    state.history = vec![AgentTurn {
        role: AgentTurnRole::User,
        text: "what is this?".to_owned(),
        step: 0,
        at: 0,
        images: vec![image.clone()],
    }];
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut CoderState| {
                let _ = state.show_in_session(ui, true);
            },
            state,
        );
    harness.run_steps(2);
    assert!(harness.query_by_label("what is this?").is_some());
    assert!(harness.query_by_label("Attached image 1").is_some());
    harness.get_by_label("Attached image 1").click();
    harness.run_steps(2);
    assert!(
        harness.state().image_viewer.is_some(),
        "clicking the preview opens the image dialog"
    );
    assert!(harness.query_by_label("image/png").is_some());
}
