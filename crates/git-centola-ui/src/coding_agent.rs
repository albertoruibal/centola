use std::time::{Duration, Instant};

use eframe::egui;
use git_centola_types::{
    AgentAnswer, AgentJob, AgentJobState, AgentPromptStep, AgentTaskMode, AgentTodoStatus,
    AgentTurn, AgentTurnRole, CommandResult, ReviewFile,
};

use crate::widgets::diff::DiffViewer;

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
    pub diff_selected: usize,
    pub diff_viewer: DiffViewer,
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
            diff_selected: 0,
            diff_viewer: DiffViewer::default(),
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

    /// Render an agent session tab. Each tab owns a single agent job, or is a
    /// draft waiting for a task; pause/resume and the other job actions live in
    /// the session footer.
    pub fn show_in_session(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
    ) -> Vec<CodingAgentAction> {
        let mut repo = git_centola_types::RepoId(0);
        self.show_session(ui, ai_available, &mut repo, &[])
    }

    /// Render an agent session, including its task/follow-up composer inside
    /// the conversation tab and the file/diff layout inside the diff tab.
    pub fn show_session(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
        repo: &mut git_centola_types::RepoId,
        repos: &[(git_centola_types::RepoId, String)],
    ) -> Vec<CodingAgentAction> {
        let mut actions = Vec::new();
        if !ai_available {
            ui.weak("Configure an AI provider in Settings to use the coding agent.");
            return actions;
        }

        if self.jobs.is_empty() {
            let overlay = crate::theme::active_palette(ui).overlay;
            let composer_actions = egui::Panel::bottom(ui.scope_id().with("agent-draft-composer"))
                .resizable(false)
                .frame(
                    egui::Frame::side_top_panel(ui.style())
                        .inner_margin(egui::Margin::symmetric(0, 2))
                        .fill(overlay),
                )
                .show(ui, |ui| self.show_composer(ui, ai_available, repo, repos))
                .inner;
            actions.extend(composer_actions);
            egui::ScrollArea::vertical()
                .id_salt(ui.scope_id().with("agent-draft-body"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if !self.status.is_empty() {
                        ui.weak(&self.status);
                    }
                    ui.separator();
                    ui.weak("No agent jobs yet.");
                });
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
            self.diff_selected = 0;
            self.diff_viewer.reset();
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

        self.show_job_status(ui, &job, &mut actions);
        ui.add_space(4.0);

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
                let overlay = crate::theme::active_palette(ui).overlay;
                let composer_actions =
                    egui::Panel::bottom(ui.scope_id().with("agent-follow-up-composer"))
                        .resizable(false)
                        .frame(
                            egui::Frame::side_top_panel(ui.style())
                                .inner_margin(egui::Margin::symmetric(0, 2))
                                .fill(overlay),
                        )
                        .show(ui, |ui| self.show_follow_up_composer(ui, ai_available))
                        .inner;
                actions.extend(composer_actions);
                egui::ScrollArea::vertical()
                    .id_salt(ui.scope_id().with("agent-conversation"))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.show_conversation(ui, &job, &mut actions);
                    });
            }
            CodingAgentPanel::Diff => {
                self.show_diff(ui, &job, &mut actions);
            }
        }

        // The log itself is shown in its own window; the session only keeps the
        // prompts loaded so opening it from the conversation is instant.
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

    fn show_conversation(
        &mut self,
        ui: &mut egui::Ui,
        job: &AgentJob,
        actions: &mut Vec<CodingAgentAction>,
    ) {
        self.show_finish_status(ui, job);

        // The question is actionable, so it stays at the top of the
        // conversation where it cannot be missed.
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
                AgentTurnRole::Question => ("Agent question", ui.visuals().weak_text_color()),
            };
            ui.label(egui::RichText::new(label).strong().color(color));
            ui.add(egui::Label::new(&turn.text).wrap());
        }
        self.show_tool_calls(ui, job);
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

    /// List every tool call the run made, including calls whose assistant
    /// turn had no text and therefore is not part of the transcript.
    fn show_tool_calls(&self, ui: &mut egui::Ui, job: &AgentJob) {
        if job.trace.is_empty() {
            return;
        }
        ui.separator();
        ui.label(egui::RichText::new("Tool calls").strong());
        for trace in &job.trace {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(&trace.tool).monospace().small()).wrap(),
                );
                if let Some(argument) =
                    crate::dialogs::review_log::trace_argument_value(&trace.tool, &trace.args)
                {
                    ui.add(egui::Label::new(egui::RichText::new(argument).small().weak()).wrap());
                }
            });
            if !trace.result_summary.trim().is_empty() {
                ui.add(
                    egui::Label::new(egui::RichText::new(&trace.result_summary).small().weak())
                        .wrap(),
                );
            }
        }
    }

    fn show_job_status(
        &self,
        ui: &mut egui::Ui,
        job: &AgentJob,
        actions: &mut Vec<CodingAgentAction>,
    ) {
        let task = self.task.trim();
        let title = if task.is_empty() {
            job.summary.as_deref().unwrap_or("Agent session")
        } else {
            task
        };
        let state = match &job.state {
            AgentJobState::Running => "Running",
            AgentJobState::AwaitingInput { .. } => "Needs answer",
            AgentJobState::Done { .. } => "Done",
            AgentJobState::Paused { .. } => "Paused",
            AgentJobState::Cancelled { .. } => "Cancelled",
            AgentJobState::Failed { .. } => "Failed",
        };
        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                ui.add(egui::Label::new(egui::RichText::new(title).weak()).truncate());
            },
            |ui| {
                let mut status = format!("Agent {state} · {} prompts", job.prompt_count);
                if job.llm_duration_ms > 0 {
                    status.push_str(" · ");
                    status.push_str(&crate::review::format_duration_ms(job.llm_duration_ms));
                }
                let response = crate::widgets::controls::secondary_icon_button(
                    ui,
                    crate::icons::Icon::Document,
                    &status,
                    "Open model log",
                    true,
                );
                if response.clicked() {
                    actions.push(CodingAgentAction::OpenLog {
                        job: Box::new(job.clone()),
                        prompts: self.prompts.clone(),
                    });
                }
            },
        );
        ui.horizontal(|ui| {
            ui.strong(format!("{} · {}", job.id, state_label(&job.state)));
            match &job.state {
                AgentJobState::Paused { reason, .. } => {
                    ui.weak(reason);
                }
                AgentJobState::Failed { error } => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                AgentJobState::AwaitingInput { .. } => {
                    ui.weak("waiting for your answer");
                }
                AgentJobState::Done { .. }
                | AgentJobState::Cancelled { .. }
                | AgentJobState::Running => {}
            }
        });
    }

    /// The conversation keeps the run's final result, while the session
    /// metadata (task title, model log, job state) stays above the tabs.
    fn show_finish_status(&self, ui: &mut egui::Ui, job: &AgentJob) {
        match &job.state {
            AgentJobState::Done { summary, commits } => {
                ui.label(egui::RichText::new("Finished").strong());
                if !summary.trim().is_empty() {
                    ui.add(egui::Label::new(summary).wrap());
                }
                if !commits.is_empty() {
                    ui.weak(format!("{} commit(s)", commits.len()));
                }
                ui.add_space(4.0);
            }
            AgentJobState::Cancelled { commits } => {
                ui.label(egui::RichText::new("Finished").strong());
                ui.weak("The run was cancelled.");
                if !commits.is_empty() {
                    ui.weak(format!("{} commit(s)", commits.len()));
                }
                ui.add_space(4.0);
            }
            AgentJobState::Failed { error } => {
                ui.label(egui::RichText::new("Finished").strong());
                ui.colored_label(ui.visuals().error_fg_color, error);
                ui.add_space(4.0);
            }
            AgentJobState::Running
            | AgentJobState::AwaitingInput { .. }
            | AgentJobState::Paused { .. } => {}
        }
    }

    fn show_diff(
        &mut self,
        ui: &mut egui::Ui,
        job: &AgentJob,
        actions: &mut Vec<CodingAgentAction>,
    ) {
        if !matches!(
            job.state,
            AgentJobState::Done { .. }
                | AgentJobState::Paused { .. }
                | AgentJobState::Cancelled { .. }
        ) {
            ui.weak("The diff is available when the run pauses or finishes.");
            return;
        }
        if self.diff_for.as_deref() != Some(job.id.as_str()) && !self.diff_loading {
            self.diff_loading = true;
            self.pending_diff_job = Some(job.id.clone());
            actions.push(CodingAgentAction::LoadDiff(job.id.clone()));
        }
        match &self.diff {
            Some(diff) if !diff.is_empty() => {
                let files = patch_files(diff);
                let height = ui.available_height().max(160.0);
                crate::review::show_file_changes(
                    ui,
                    &files,
                    &mut self.diff_selected,
                    &mut self.diff_viewer,
                    height,
                    "agent-diff-files",
                );
            }
            Some(_) => {
                ui.weak("No changes.");
            }
            None => {
                ui.weak("Loading diff…");
            }
        }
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
                .margin(egui::Margin::symmetric(0, 5))
                .hint_text("Describe the task (fix a bug, add a feature, write tests…)"),
        );
        ui.horizontal(|ui| {
            let repo_caption = ui.label("Repo");
            egui::ComboBox::from_id_salt("coding-agent-repo")
                .selected_text(repo_label(*repo, repos))
                .show_ui(ui, |ui| {
                    for (id, name) in repos {
                        ui.selectable_value(repo, *id, name);
                    }
                })
                .response
                .labelled_by(repo_caption.id);
            let mode_caption = ui.label("Mode");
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
                .labelled_by(mode_caption.id);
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
                self.diff_selected = 0;
                self.diff_viewer.reset();
                actions.push(CodingAgentAction::Start {
                    mode: self.mode,
                    task: self.task.trim().to_owned(),
                });
            }
        });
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
        if !can_change_mode {
            mode = job.mode;
        }
        ui.add(
            egui::TextEdit::multiline(&mut self.follow_up_text)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(0, 5))
                .hint_text("Add another prompt to this session…"),
        );
        ui.horizontal(|ui| {
            if can_change_mode {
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
                self.follow_up_mode = Some(mode);
            }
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
                self.diff_selected = 0;
                self.diff_viewer.reset();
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

/// Split a unified patch into one entry per file so the diff tab can show the
/// same file list and per-file viewer as a review session.
fn patch_files(patch: &str) -> Vec<ReviewFile> {
    let mut chunks: Vec<String> = Vec::new();
    for line in patch.lines() {
        if line.starts_with("diff --git ") || chunks.is_empty() {
            chunks.push(String::new());
        }
        if let Some(chunk) = chunks.last_mut() {
            chunk.push_str(line);
            chunk.push('\n');
        }
    }
    let files: Vec<ReviewFile> = chunks
        .iter()
        .filter(|chunk| !chunk.trim().is_empty())
        .map(|chunk| file_from_patch(chunk))
        .collect();
    files
}

fn file_from_patch(chunk: &str) -> ReviewFile {
    let mut old_path = String::new();
    let mut new_path = String::new();
    let mut new_file = false;
    let mut deleted_file = false;
    let mut renamed_file = false;
    let mut binary = false;

    for line in chunk.lines() {
        if let Some(path) = line.strip_prefix("--- ") {
            let path = unquote_path(path.trim());
            if path == "/dev/null" {
                new_file = true;
            } else {
                old_path = strip_prefix(&path, "a/");
            }
        } else if let Some(path) = line.strip_prefix("+++ ") {
            let path = unquote_path(path.trim());
            if path == "/dev/null" {
                deleted_file = true;
            } else {
                new_path = strip_prefix(&path, "b/");
            }
        } else if let Some(path) = line.strip_prefix("rename from ") {
            renamed_file = true;
            old_path = unquote_path(path.trim());
        } else if let Some(path) = line.strip_prefix("rename to ") {
            renamed_file = true;
            new_path = unquote_path(path.trim());
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            binary = true;
        }
    }

    if old_path.is_empty() && new_path.is_empty() {
        if let Some(header) = chunk
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("diff --git "))
        {
            let mut parts = header.split_whitespace();
            old_path = parts
                .next()
                .map(|path| strip_prefix(&unquote_path(path), "a/"))
                .unwrap_or_default();
            new_path = parts
                .next()
                .map(|path| strip_prefix(&unquote_path(path), "b/"))
                .unwrap_or_default();
        }
    }
    if new_path.is_empty() {
        new_path = old_path.clone();
    }
    ReviewFile {
        old_path,
        new_path,
        new_file,
        deleted_file,
        renamed_file,
        diff: chunk.to_owned(),
        binary: binary.then_some(true),
        is_submodule: None,
    }
}

fn strip_prefix(path: &str, prefix: &str) -> String {
    path.strip_prefix(prefix).unwrap_or(path).to_owned()
}

fn unquote_path(path: &str) -> String {
    path.strip_prefix('"')
        .and_then(|path| path.strip_suffix('"'))
        .unwrap_or(path)
        .to_owned()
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
