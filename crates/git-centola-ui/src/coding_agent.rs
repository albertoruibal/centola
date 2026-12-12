use std::time::{Duration, Instant};

use eframe::egui;
use git_centola_types::{
    AgentAnswer, AgentJob, AgentJobState, AgentPromptStep, AgentTaskMode, AgentTodoStatus,
    AgentTurn, AgentTurnRole, CommandResult,
};

const POLL_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CodingAgentPanel {
    #[default]
    Conversation,
    Diff,
}

#[derive(Debug)]
pub struct CodingAgentState {
    pub task: String,
    pub mode: AgentTaskMode,
    pub jobs: Vec<AgentJob>,
    pub selected: Option<String>,
    pub prompts: Vec<AgentPromptStep>,
    pub history: Vec<AgentTurn>,
    pub panel: CodingAgentPanel,
    pub follow_up_text: String,
    pub follow_up_mode: Option<AgentTaskMode>,
    pub diff: Option<String>,
    pub diff_for: Option<String>,
    pub status: String,
    pub starting: bool,
    pub loaded: bool,
    pub answer_text: String,
    last_poll: Instant,
    refresh_requested: bool,
    log_loading: bool,
    diff_loading: bool,
    history_loading: bool,
    pending_log_job: Option<String>,
    pending_diff_job: Option<String>,
    pending_history_job: Option<String>,
}

impl Default for CodingAgentState {
    fn default() -> Self {
        Self {
            task: String::new(),
            mode: AgentTaskMode::Fix,
            jobs: Vec::new(),
            selected: None,
            prompts: Vec::new(),
            history: Vec::new(),
            panel: CodingAgentPanel::Conversation,
            follow_up_text: String::new(),
            follow_up_mode: None,
            diff: None,
            diff_for: None,
            status: String::new(),
            starting: false,
            loaded: false,
            answer_text: String::new(),
            last_poll: Instant::now(),
            refresh_requested: false,
            log_loading: false,
            diff_loading: false,
            history_loading: false,
            pending_log_job: None,
            pending_diff_job: None,
            pending_history_job: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum CodingAgentAction {
    Start {
        mode: AgentTaskMode,
        task: String,
    },
    Load,
    Poll(String),
    LoadLog {
        job_id: String,
        index: u32,
    },
    LoadDiff(String),
    LoadHistory(String),
    SendPrompt {
        job_id: String,
        text: String,
        mode: Option<AgentTaskMode>,
    },
    OpenLog {
        job: Box<AgentJob>,
        prompts: Vec<AgentPromptStep>,
    },
    Pause(String),
    Resume(String),
    Cancel(String),
    Discard(String),
    Merge(String),
    Answer {
        job_id: String,
        question_id: String,
        answer: AgentAnswer,
    },
}

impl CodingAgentState {
    /// Whether a job is currently running or waiting for an answer.
    pub fn is_busy(&self) -> bool {
        self.starting || self.running_job_id().is_some()
    }

    /// The id of the first live job, for pause-on-close handling.
    pub fn running_job_id(&self) -> Option<&str> {
        self.jobs
            .iter()
            .find(|job| {
                matches!(
                    job.state,
                    AgentJobState::Running | AgentJobState::AwaitingInput { .. }
                )
            })
            .map(|job| job.id.as_str())
    }

    /// Short caption for an agent session tab: the task title. The job status
    /// lives in the session header and footer, not the tab.
    pub fn tab_label(&self) -> String {
        if let Some(job) = self.selected_job().or_else(|| self.jobs.last()) {
            let title = tab_title(&job.title);
            if !title.is_empty() {
                return title;
            }
            if let Some(summary) = job
                .summary
                .as_deref()
                .map(str::trim)
                .filter(|summary| !summary.is_empty())
            {
                return tab_title(summary);
            }
        }
        let task = self
            .task
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("");
        if task.is_empty() {
            "New session".to_owned()
        } else {
            tab_title(task)
        }
    }

    /// Render an Axente session tab. Each tab owns a single agent job, or is a
    /// draft waiting for a task; pause/resume live in the session footer.
    pub fn show_in_session(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
    ) -> Vec<CodingAgentAction> {
        self.show_with(ui, ai_available, false)
    }

    /// Render the task composer for a draft agent session. The caller pins this
    /// to the bottom of the session body so the text input sits at the bottom
    /// of the pane, above the window status bar.
    pub fn show_composer(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
        repo: &mut git_centola_types::RepoId,
        repos: &[(git_centola_types::RepoId, String)],
    ) -> Vec<CodingAgentAction> {
        let mut actions = Vec::new();
        if !ai_available || !self.jobs.is_empty() {
            return actions;
        }
        ui.add(
            egui::TextEdit::multiline(&mut self.task)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Describe the task (fix a bug, add a feature, write tests…)"),
        );
        ui.horizontal(|ui| {
            let label = ui.label("Repo");
            egui::ComboBox::from_id_salt("coding-agent-repo")
                .selected_text(repo_label(*repo, repos))
                .show_ui(ui, |ui| {
                    for (id, name) in repos {
                        ui.selectable_value(repo, *id, name);
                    }
                })
                .response
                .labelled_by(label.id);
        });
        ui.horizontal(|ui| {
            let label = ui.label("Mode");
            egui::ComboBox::from_id_salt("coding-agent-mode")
                .selected_text(mode_label(self.mode))
                .show_ui(ui, |ui| {
                    for mode in [
                        AgentTaskMode::Fix,
                        AgentTaskMode::Plan,
                        AgentTaskMode::Feature,
                        AgentTaskMode::Tests,
                        AgentTaskMode::Refactor,
                    ] {
                        ui.selectable_value(&mut self.mode, mode, mode_label(mode));
                    }
                })
                .response
                .labelled_by(label.id);
            if ui
                .add_enabled(
                    !self.starting && !self.task.trim().is_empty(),
                    egui::Button::new("Start").min_size(egui::vec2(0.0, 30.0)),
                )
                .clicked()
            {
                self.starting = true;
                self.status = "Starting…".to_owned();
                self.selected = None;
                self.prompts.clear();
                self.history.clear();
                self.panel = CodingAgentPanel::Conversation;
                self.follow_up_mode = None;
                self.diff = None;
                self.diff_for = None;
                actions.push(CodingAgentAction::Start {
                    mode: self.mode,
                    task: self.task.trim().to_owned(),
                });
            }
            if crate::widgets::controls::toolbar_button(
                ui,
                crate::icons::Icon::Refresh,
                "Refresh",
                "Refresh",
                true,
            )
            .clicked()
            {
                actions.push(CodingAgentAction::Load);
            }
        });
        actions
    }

    fn show_with(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
        show_pause_resume: bool,
    ) -> Vec<CodingAgentAction> {
        let mut actions = Vec::new();
        ui.add(
            egui::Label::new(
                egui::RichText::new(
                    "Give the coding agent a task. It edits a scratch worktree and runs shell \
                     commands in a container; nothing touches your checkout until you merge.",
                )
                .small()
                .weak(),
            )
            .wrap(),
        );
        if !ai_available {
            ui.weak("Configure an AI provider in Settings to use the coding agent.");
            return actions;
        }

        if self.jobs.is_empty() {
            if !self.status.is_empty() {
                ui.weak(&self.status);
            }
            ui.separator();
            ui.weak("No agent jobs yet.");
            return actions;
        }

        // One tab owns one job. Pin the selection to it so the footer and the
        // prompt/diff loaders always target the same job.
        let job = self.jobs[0].clone();
        if self.selected.as_deref() != Some(job.id.as_str()) {
            self.selected = Some(job.id.clone());
            self.prompts.clear();
            self.history.clear();
            self.follow_up_mode = None;
            self.diff = None;
            self.diff_for = None;
            self.refresh_requested = true;
            self.history_loading = true;
            self.pending_history_job = Some(job.id.clone());
            actions.push(CodingAgentAction::LoadHistory(job.id.clone()));
        }

        let live = matches!(
            job.state,
            AgentJobState::Running | AgentJobState::AwaitingInput { .. }
        );
        if live {
            ui.ctx().request_repaint_after(POLL_INTERVAL);
        }
        if (live && self.last_poll.elapsed() >= POLL_INTERVAL) || self.refresh_requested {
            self.last_poll = Instant::now();
            self.refresh_requested = false;
            actions.push(CodingAgentAction::Poll(job.id.clone()));
        }

        ui.horizontal(|ui| {
            ui.strong(format!("{} · {}", job.id, state_label(&job.state)));
            match &job.state {
                AgentJobState::Paused { reason, .. } => ui.weak(reason),
                AgentJobState::Failed { error } => {
                    ui.colored_label(ui.visuals().error_fg_color, error)
                }
                AgentJobState::Done { summary, .. } => ui.weak(summary),
                AgentJobState::AwaitingInput { .. } => ui.weak("waiting for your answer"),
                _ => ui.weak(""),
            };
        });

        ui.horizontal(|ui| match &job.state {
            AgentJobState::Running => {
                if show_pause_resume && ui.button("Pause").clicked() {
                    actions.push(CodingAgentAction::Pause(job.id.clone()));
                }
                if ui.button("Cancel").clicked() {
                    actions.push(CodingAgentAction::Cancel(job.id.clone()));
                }
            }
            AgentJobState::AwaitingInput { .. } => {
                if ui.button("Cancel").clicked() {
                    actions.push(CodingAgentAction::Cancel(job.id.clone()));
                }
            }
            AgentJobState::Paused { .. } => {
                if show_pause_resume && ui.button("Resume").clicked() {
                    actions.push(CodingAgentAction::Resume(job.id.clone()));
                }
                if ui.button("Discard").clicked() {
                    actions.push(CodingAgentAction::Discard(job.id.clone()));
                }
            }
            AgentJobState::Done { .. } => {
                if ui.button("Merge…").clicked() {
                    actions.push(CodingAgentAction::Merge(job.id.clone()));
                }
                if ui.button("Discard").clicked() {
                    actions.push(CodingAgentAction::Discard(job.id.clone()));
                }
            }
            AgentJobState::Cancelled { .. } | AgentJobState::Failed { .. } => {
                if ui.button("Discard").clicked() {
                    actions.push(CodingAgentAction::Discard(job.id.clone()));
                }
            }
        });

        // The question is actionable, so it stays visible regardless of which
        // subtab the operator is reading.
        if let AgentJobState::AwaitingInput { question } = &job.state {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(&question.prompt);
                for option in &question.options {
                    if ui.button(&option.label).clicked() {
                        self.answer_text.clear();
                        actions.push(CodingAgentAction::Answer {
                            job_id: job.id.clone(),
                            question_id: question.id.clone(),
                            answer: AgentAnswer {
                                option: Some(option.label.clone()),
                                free_text: None,
                            },
                        });
                    }
                    if let Some(description) = &option.description {
                        ui.weak(description);
                    }
                }
                if question.allow_free_text {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.answer_text)
                                .hint_text("Type your own answer")
                                .desired_width(320.0),
                        );
                        if ui.button("Submit").clicked() && !self.answer_text.trim().is_empty() {
                            actions.push(CodingAgentAction::Answer {
                                job_id: job.id.clone(),
                                question_id: question.id.clone(),
                                answer: AgentAnswer {
                                    option: None,
                                    free_text: Some(self.answer_text.trim().to_owned()),
                                },
                            });
                            self.answer_text.clear();
                        }
                    });
                }
            });
        }

        ui.horizontal(|ui| {
            ui.selectable_value(
                &mut self.panel,
                CodingAgentPanel::Conversation,
                "Conversation",
            );
            ui.selectable_value(&mut self.panel, CodingAgentPanel::Diff, "Diff");
        });
        ui.separator();

        match self.panel {
            CodingAgentPanel::Conversation => {
                if (job.history_count as usize) > self.history.len() && !self.history_loading {
                    self.history_loading = true;
                    self.pending_history_job = Some(job.id.clone());
                    actions.push(CodingAgentAction::LoadHistory(job.id.clone()));
                }
                if self.history.is_empty() {
                    if self.history_loading {
                        ui.weak("Loading conversation…");
                    } else {
                        ui.weak("No prompts yet.");
                    }
                }
                for turn in &self.history {
                    ui.add_space(4.0);
                    let (label, color) = match turn.role {
                        AgentTurnRole::User => ("You", ui.visuals().strong_text_color()),
                        AgentTurnRole::Answer => ("You answered", ui.visuals().strong_text_color()),
                        AgentTurnRole::Assistant => ("Agent", ui.visuals().weak_text_color()),
                        AgentTurnRole::Question => {
                            ("Agent question", ui.visuals().weak_text_color())
                        }
                    };
                    ui.label(egui::RichText::new(label).strong().color(color));
                    ui.add(egui::Label::new(&turn.text).wrap());
                    if turn.role == AgentTurnRole::Assistant {
                        for trace in job.trace.iter().filter(|trace| trace.step == turn.step) {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!(
                                        "· {} {}",
                                        trace.tool, trace.result_summary
                                    ))
                                    .small()
                                    .weak(),
                                )
                                .truncate(),
                            );
                        }
                    }
                }
                if !job.todos.is_empty() {
                    ui.separator();
                    ui.label("Todo");
                    for todo in &job.todos {
                        let mark = match todo.status {
                            AgentTodoStatus::Pending => "○",
                            AgentTodoStatus::InProgress => "◐",
                            AgentTodoStatus::Done => "✓",
                        };
                        ui.label(format!("{mark} {}", todo.text));
                    }
                }
            }
            CodingAgentPanel::Diff => {
                if matches!(
                    job.state,
                    AgentJobState::Done { .. }
                        | AgentJobState::Paused { .. }
                        | AgentJobState::Cancelled { .. }
                ) {
                    if self.diff_for.as_deref() != Some(job.id.as_str()) && !self.diff_loading {
                        self.diff_loading = true;
                        self.pending_diff_job = Some(job.id.clone());
                        actions.push(CodingAgentAction::LoadDiff(job.id.clone()));
                    }
                    match &self.diff {
                        Some(diff) if !diff.is_empty() => {
                            ui.add(egui::Label::new(egui::RichText::new(diff).monospace()).wrap());
                        }
                        Some(_) => {
                            ui.weak("No changes.");
                        }
                        None => {
                            ui.weak("Loading diff…");
                        }
                    }
                } else {
                    ui.weak("The diff is available when the run pauses or finishes.");
                }
            }
        }

        // The log itself is shown in its own window; the session only keeps the
        // prompts loaded so opening it from the footer is instant.
        if (job.prompt_count as usize) > self.prompts.len() && !self.log_loading {
            let index = self.prompts.len() as u32;
            self.log_loading = true;
            self.pending_log_job = Some(job.id.clone());
            actions.push(CodingAgentAction::LoadLog {
                job_id: job.id.clone(),
                index,
            });
        }

        actions
    }

    /// Composer for adding a prompt to an existing session. Pinned below the
    /// subtabs so it is available from either the conversation or the diff.
    pub fn show_follow_up_composer(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
    ) -> Vec<CodingAgentAction> {
        let mut actions = Vec::new();
        if !ai_available || self.jobs.is_empty() {
            return actions;
        }
        let job = self.jobs[0].clone();
        let allowed = matches!(
            job.state,
            AgentJobState::Running
                | AgentJobState::AwaitingInput { .. }
                | AgentJobState::Paused { .. }
                | AgentJobState::Done { .. }
        );
        if !allowed {
            ui.weak("Start a new run to continue this session.");
            return actions;
        }
        let can_change_mode = matches!(
            job.state,
            AgentJobState::Paused { .. } | AgentJobState::Done { .. }
        );
        let mut mode = self.follow_up_mode.unwrap_or_else(|| {
            if job.mode == AgentTaskMode::Plan && can_change_mode {
                AgentTaskMode::Feature
            } else {
                job.mode
            }
        });
        if can_change_mode {
            ui.horizontal(|ui| {
                let label = ui.label("Follow-up mode");
                egui::ComboBox::from_id_salt(("coding-agent-follow-up-mode", job.id.as_str()))
                    .selected_text(mode_label(mode))
                    .show_ui(ui, |ui| {
                        for option in [
                            AgentTaskMode::Plan,
                            AgentTaskMode::Fix,
                            AgentTaskMode::Feature,
                            AgentTaskMode::Tests,
                            AgentTaskMode::Refactor,
                        ] {
                            ui.selectable_value(&mut mode, option, mode_label(option));
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
            self.follow_up_mode = Some(mode);
        } else {
            mode = job.mode;
        }
        ui.add(
            egui::TextEdit::multiline(&mut self.follow_up_text)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text("Add another prompt to this session…"),
        );
        ui.horizontal(|ui| {
            let label = if can_change_mode {
                if job.mode == AgentTaskMode::Plan && mode != AgentTaskMode::Plan {
                    "Implement plan"
                } else {
                    "Send and continue"
                }
            } else {
                "Queue prompt"
            };
            if ui
                .add_enabled(
                    !self.starting && !self.follow_up_text.trim().is_empty(),
                    egui::Button::new(label).min_size(egui::vec2(0.0, 30.0)),
                )
                .clicked()
            {
                self.starting = true;
                self.status = "Sending prompt…".to_owned();
                actions.push(CodingAgentAction::SendPrompt {
                    job_id: job.id.clone(),
                    text: self.follow_up_text.trim().to_owned(),
                    mode: can_change_mode.then_some(mode),
                });
                self.follow_up_text.clear();
            }
        });
        actions
    }

    /// Apply a backend result. Returns true when the result belonged to the
    /// coding agent.
    pub fn apply_result(&mut self, result: &CommandResult) -> bool {
        match result {
            CommandResult::AgentStarted { job }
            | CommandResult::AgentStatus { job }
            | CommandResult::AgentResumed { job }
            | CommandResult::AgentPromptQueued { job } => {
                self.upsert(job.clone());
                self.selected = Some(job.id.clone());
                self.starting = false;
                self.refresh_requested = false;
                if matches!(
                    job.state,
                    AgentJobState::Done { .. }
                        | AgentJobState::Paused { .. }
                        | AgentJobState::Cancelled { .. }
                ) {
                    self.diff = None;
                    self.diff_for = None;
                }
                true
            }
            CommandResult::AgentLog { prompt } => {
                self.log_loading = false;
                if let Some(job_id) = self.pending_log_job.take()
                    && self.selected.as_deref() == Some(job_id.as_str())
                    && !self
                        .prompts
                        .iter()
                        .any(|existing| existing.step == prompt.step)
                {
                    self.prompts.push(prompt.clone());
                }
                true
            }
            CommandResult::AgentDiff { patch } => {
                self.diff_loading = false;
                self.diff_for = self.pending_diff_job.take();
                self.diff = Some(patch.clone());
                true
            }
            CommandResult::AgentHistory { job_id, turns } => {
                self.history_loading = false;
                if self
                    .pending_history_job
                    .take()
                    .is_none_or(|pending| pending == *job_id)
                    && self.selected.as_deref() == Some(job_id.as_str())
                {
                    self.history = turns.clone();
                }
                true
            }
            CommandResult::AgentPaused { .. }
            | CommandResult::AgentAnswered { .. }
            | CommandResult::AgentCancelled { .. } => {
                self.starting = false;
                self.refresh_requested = true;
                true
            }
            CommandResult::AgentDiscarded { .. } | CommandResult::AgentMerged { .. } => {
                if let Some(id) = self.selected.take() {
                    self.jobs.retain(|job| job.id != id);
                }
                self.prompts.clear();
                self.history.clear();
                self.diff = None;
                self.diff_for = None;
                true
            }
            CommandResult::AgentSessions { sessions } => {
                self.jobs = sessions.clone();
                self.loaded = true;
                if let Some(selected) = &self.selected
                    && !self.jobs.iter().any(|job| &job.id == selected)
                {
                    self.selected = None;
                }
                true
            }
            _ => false,
        }
    }

    pub fn selected_job(&self) -> Option<&AgentJob> {
        let selected = self.selected.as_deref()?;
        self.jobs.iter().find(|job| job.id == selected)
    }

    fn upsert(&mut self, job: AgentJob) {
        if let Some(existing) = self.jobs.iter_mut().find(|existing| existing.id == job.id) {
            *existing = job;
        } else {
            self.jobs.push(job);
        }
    }
}

fn repo_label(
    repo: git_centola_types::RepoId,
    repos: &[(git_centola_types::RepoId, String)],
) -> String {
    repos
        .iter()
        .find(|(id, _)| *id == repo)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| format!("Repository {}", repo.0))
}

fn mode_label(mode: AgentTaskMode) -> &'static str {
    match mode {
        AgentTaskMode::Fix => "Fix",
        AgentTaskMode::Plan => "Plan",
        AgentTaskMode::Feature => "Feature",
        AgentTaskMode::Tests => "Tests",
        AgentTaskMode::Refactor => "Refactor",
    }
}

fn state_label(state: &AgentJobState) -> &'static str {
    match state {
        AgentJobState::Running => "running",
        AgentJobState::AwaitingInput { .. } => "needs answer",
        AgentJobState::Done { .. } => "done",
        AgentJobState::Paused { .. } => "paused",
        AgentJobState::Cancelled { .. } => "cancelled",
        AgentJobState::Failed { .. } => "failed",
    }
}

fn tab_title(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= 48 {
        return text.to_owned();
    }
    let mut title: String = text.chars().take(47).collect();
    title.push('…');
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: &str, title: &str, state: AgentJobState) -> AgentJob {
        AgentJob {
            id: id.to_owned(),
            title: title.to_owned(),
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
    fn plan_mode_is_labelled() {
        assert_eq!(mode_label(AgentTaskMode::Plan), "Plan");
    }

    #[test]
    fn tab_label_uses_the_task_title_without_the_status() {
        let state = CodingAgentState {
            jobs: vec![job("agent-1", "Fix the flaky test", AgentJobState::Running)],
            selected: Some("agent-1".to_owned()),
            ..CodingAgentState::default()
        };
        assert_eq!(state.tab_label(), "Fix the flaky test");
    }

    #[test]
    fn tab_label_falls_back_to_the_task_for_a_draft() {
        let state = CodingAgentState {
            task: "\n  Add a settings page\nwith details".to_owned(),
            ..CodingAgentState::default()
        };
        assert_eq!(state.tab_label(), "Add a settings page");
    }
}
