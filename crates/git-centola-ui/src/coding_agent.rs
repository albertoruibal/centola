use std::time::{Duration, Instant};

use eframe::egui;
use git_centola_types::{
    AgentAnswer, AgentJob, AgentJobState, AgentPromptStep, AgentTaskMode, AgentTodoStatus,
    CommandResult,
};

const POLL_INTERVAL: Duration = Duration::from_millis(500);
const PREVIEW_CHARS: usize = 4000;

#[derive(Debug)]
pub struct CodingAgentState {
    pub task: String,
    pub mode: AgentTaskMode,
    pub jobs: Vec<AgentJob>,
    pub selected: Option<String>,
    pub prompts: Vec<AgentPromptStep>,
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
    pending_log_job: Option<String>,
    pending_diff_job: Option<String>,
}

impl Default for CodingAgentState {
    fn default() -> Self {
        Self {
            task: String::new(),
            mode: AgentTaskMode::Fix,
            jobs: Vec::new(),
            selected: None,
            prompts: Vec::new(),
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
            pending_log_job: None,
            pending_diff_job: None,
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
    OpenLog {
        job: AgentJob,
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

    /// Short caption for an agent session tab.
    pub fn tab_label(&self) -> String {
        if let Some(job) = self
            .selected
            .as_deref()
            .and_then(|selected| self.jobs.iter().find(|job| job.id == selected))
        {
            return format!("{} · {}", short_id(&job.id), state_label(&job.state));
        }
        let task = self.task.trim().lines().next().unwrap_or("").trim();
        if task.is_empty() {
            "New session".to_owned()
        } else {
            task.chars().take(40).collect()
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, ai_available: bool) -> Vec<CodingAgentAction> {
        ui.heading("Agent");
        self.show_with(ui, ai_available, true)
    }

    /// Render the panel inside an Axente session tab, where pause/resume live in
    /// the session footer instead of the job action row.
    pub fn show_in_session(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
    ) -> Vec<CodingAgentAction> {
        self.show_with(ui, ai_available, false)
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

        ui.horizontal(|ui| {
            let label = ui.label("Mode");
            egui::ComboBox::from_id_salt("coding-agent-mode")
                .selected_text(mode_label(self.mode))
                .show_ui(ui, |ui| {
                    for mode in [
                        AgentTaskMode::Fix,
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
        ui.add(
            egui::TextEdit::multiline(&mut self.task)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Describe the task (fix a bug, add a feature, write tests…)"),
        );
        if !self.status.is_empty() {
            ui.weak(&self.status);
        }
        ui.separator();

        if self.jobs.is_empty() {
            ui.weak("No agent jobs yet.");
            return actions;
        }

        ui.horizontal_wrapped(|ui| {
            for job in &self.jobs {
                let selected = self.selected.as_deref() == Some(job.id.as_str());
                if ui
                    .selectable_label(
                        selected,
                        format!("{} · {}", short_id(&job.id), state_label(&job.state)),
                    )
                    .clicked()
                {
                    self.selected = Some(job.id.clone());
                    self.prompts.clear();
                    self.diff = None;
                    self.diff_for = None;
                    self.refresh_requested = true;
                }
            }
        });
        ui.separator();

        let Some(job) = self.selected_job().cloned() else {
            ui.weak("Select an agent job.");
            return actions;
        };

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

        if matches!(
            job.state,
            AgentJobState::Done { .. }
                | AgentJobState::Paused { .. }
                | AgentJobState::Cancelled { .. }
        ) {
            ui.separator();
            ui.label("Diff");
            if self.diff_for.as_deref() != Some(job.id.as_str()) && !self.diff_loading {
                self.diff_loading = true;
                self.pending_diff_job = Some(job.id.clone());
                actions.push(CodingAgentAction::LoadDiff(job.id.clone()));
            }
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| match &self.diff {
                    Some(diff) if !diff.is_empty() => {
                        ui.add(egui::Label::new(egui::RichText::new(diff).monospace()).wrap());
                    }
                    Some(_) => {
                        ui.weak("No changes.");
                    }
                    None => {
                        ui.weak("Loading diff…");
                    }
                });
        }

        ui.separator();
        if ui
            .button(format!("Model log ({} prompts)", job.prompt_count))
            .on_hover_text("Open model log")
            .clicked()
        {
            actions.push(CodingAgentAction::OpenLog {
                job: job.clone(),
                prompts: self.prompts.clone(),
            });
        }
        if (job.prompt_count as usize) > self.prompts.len() && !self.log_loading {
            let index = self.prompts.len() as u32;
            self.log_loading = true;
            self.pending_log_job = Some(job.id.clone());
            actions.push(CodingAgentAction::LoadLog {
                job_id: job.id.clone(),
                index,
            });
        }
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .show(ui, |ui| {
                for prompt in &self.prompts {
                    egui::CollapsingHeader::new(format!(
                        "Step {} · {} ms",
                        prompt.step, prompt.duration_ms
                    ))
                    .show(ui, |ui| {
                        ui.weak(format!(
                            "{} chars · input {} tok · output {} tok",
                            prompt.chars,
                            prompt.prompt_tokens.unwrap_or(0),
                            prompt.completion_tokens.unwrap_or(0)
                        ));
                        let text: String = prompt.text.chars().take(PREVIEW_CHARS).collect();
                        ui.add(egui::Label::new(egui::RichText::new(text).monospace()).wrap());
                    });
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
            | CommandResult::AgentResumed { job } => {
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

fn mode_label(mode: AgentTaskMode) -> &'static str {
    match mode {
        AgentTaskMode::Fix => "Fix",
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

fn short_id(id: &str) -> &str {
    let keep = id.len().saturating_sub(10);
    &id[keep..]
}
