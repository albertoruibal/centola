use eframe::egui;
use git_centola_types::{
    AgentAnswer, AgentImage, AgentJob, AgentJobState, AgentPromptStep, AgentTaskMode,
    AgentTodoStatus, AgentTurn, AgentTurnRole, CommandResult, LeanTraceStep, ModelRef,
    PublicAiSettings, ReviewFile,
};

use super::image::PendingImages;
use crate::status::StatusMessage;
use crate::widgets::diff::DiffViewer;

/// Images are shown from the conversation as small clickable thumbnails.
const CONVERSATION_THUMBNAIL_SIZE: f32 = 72.0;

fn attachment_label(index: usize) -> String {
    format!("Attached image {}", index + 1)
}

fn image_hash(image: &git_centola_types::AgentImage) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    image.media_type.hash(&mut hasher);
    image.data.hash(&mut hasher);
    hasher.finish()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CoderPanel {
    #[default]
    Conversation,
    Diff,
    Vnc,
}

pub struct CoderState {
    pub task: String,
    pub base_ref: Option<String>,
    pub model: Option<ModelRef>,
    pub jobs: Vec<AgentJob>,
    pub selected: Option<String>,
    pub prompts: Vec<AgentPromptStep>,
    pub history: Vec<AgentTurn>,
    pub panel: CoderPanel,
    pub follow_up_text: String,
    pub diff: Option<String>,
    pub diff_for: Option<String>,
    pub diff_selected: usize,
    pub diff_viewer: DiffViewer,
    pub status: StatusMessage,
    pub starting: bool,
    pub loaded: bool,
    pub answer_text: String,
    /// Sticky task mode of the draft composer. It only changes through a
    /// `/plan`, `/ask`, or `/build` command, so prompts without a command keep
    /// the current mode.
    pub mode: AgentTaskMode,
    /// "Merge on finish" for the draft composer; `/merge` anywhere in a prompt
    /// turns it on.
    pub merge_on_finish: bool,
    /// Run the session in the repository's main worktree with writable git
    /// access instead of a scratch worktree. Off by default.
    pub main_worktree: bool,
    /// Show the VNC viewer tab for this session (the sandbox VNC setting).
    pub vnc_enabled: bool,
    /// The VNC viewer for the selected job's sandbox, keyed by port so a new
    /// sandbox port reconnects.
    vnc: Option<(u16, crate::widgets::vnc::VncViewer)>,
    /// Attachments queued for the draft task prompt.
    pub draft_images: PendingImages,
    /// Attachments queued for the next follow-up prompt.
    pub follow_up_images: PendingImages,
    /// Preview textures for images already shown in the conversation.
    image_textures: std::collections::HashMap<u64, egui::TextureHandle>,
    /// The attached image open in the viewer dialog, with its caption.
    pub image_viewer: Option<(AgentImage, String)>,
    poll: super::controls::PollState,
    log_loading: bool,
    diff_loading: bool,
    history_loading: bool,
    scroll_to_bottom: bool,
    /// Job id whose pause request is in flight, so the top bar does not keep
    /// offering Pause while the backend still reports the job as running.
    pausing: Option<String>,
    pending_log_job: Option<String>,
    pending_diff_job: Option<String>,
    pending_history_job: Option<String>,
    focus_prompt: bool,
}

impl Default for CoderState {
    fn default() -> Self {
        Self {
            task: String::new(),
            base_ref: None,
            model: None,
            jobs: Vec::new(),
            selected: None,
            prompts: Vec::new(),
            history: Vec::new(),
            panel: CoderPanel::Conversation,
            follow_up_text: String::new(),
            diff: None,
            diff_for: None,
            diff_selected: 0,
            diff_viewer: DiffViewer::default(),
            status: StatusMessage::default(),
            starting: false,
            loaded: false,
            answer_text: String::new(),
            mode: AgentTaskMode::Build,
            merge_on_finish: false,
            main_worktree: false,
            vnc_enabled: false,
            vnc: None,
            draft_images: PendingImages::default(),
            follow_up_images: PendingImages::default(),
            image_textures: std::collections::HashMap::new(),
            image_viewer: None,
            poll: super::controls::PollState::default(),
            log_loading: false,
            diff_loading: false,
            history_loading: false,
            scroll_to_bottom: false,
            pausing: None,
            pending_log_job: None,
            pending_diff_job: None,
            pending_history_job: None,
            focus_prompt: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum CoderAction {
    Start {
        mode: AgentTaskMode,
        task: String,
        images: Vec<AgentImage>,
        model: Option<ModelRef>,
        merge_on_finish: bool,
        main_worktree: bool,
    },
    Poll(String),
    LoadLog {
        job_id: String,
        index: u32,
    },
    LoadDiff(String),
    LoadHistory(String),
    /// Open the full input and output of one tool call from the conversation.
    OpenTrace {
        job_id: String,
        trace: LeanTraceStep,
    },
    SendPrompt {
        job_id: String,
        text: String,
        images: Vec<AgentImage>,
        mode: Option<AgentTaskMode>,
        merge_on_finish: Option<bool>,
    },
    SetMode {
        job_id: String,
        mode: AgentTaskMode,
    },
    SetMergeOnFinish {
        job_id: String,
        enabled: bool,
    },
    OpenLog {
        job: Box<AgentJob>,
        prompts: Vec<AgentPromptStep>,
    },
    Pause(String),
    Resume(String),
    Cancel(String),
    RebaseMerge(String),
    RebaseWorktree(String),
    Answer {
        job_id: String,
        question_id: String,
        answer: AgentAnswer,
    },
}

fn agent_state_label(state: &AgentJobState) -> String {
    let label = match state {
        AgentJobState::Running => "Running",
        AgentJobState::AwaitingInput { .. } => "Needs answer",
        AgentJobState::Done { .. } => "Done",
        AgentJobState::Paused { .. } => "Paused",
        AgentJobState::Cancelled { .. } => "Cancelled",
        AgentJobState::Failed { .. } => "Failed",
    };
    format!("Agent {label}")
}

fn paused_reason_note(reason: &str) -> Option<&str> {
    let reason = reason.trim();
    (!reason.is_empty() && reason != "paused by user").then_some(reason)
}

pub(super) fn job_error_message(job: &AgentJob) -> StatusMessage {
    let error = match &job.state {
        AgentJobState::Failed { error } => error.trim(),
        _ => "",
    };
    StatusMessage::error(if error.is_empty() {
        "Agent failed"
    } else {
        error
    })
}

impl CoderState {
    pub fn request_prompt_focus(&mut self) {
        self.focus_prompt = true;
    }

    pub(crate) fn fail_pending(&mut self, message: &str) {
        self.status.set_error(message);
        self.starting = false;
        self.log_loading = false;
        self.diff_loading = false;
        self.history_loading = false;
        self.pending_log_job = None;
        self.pending_diff_job = None;
        self.pending_history_job = None;
    }

    /// Whether a pause request for `job_id` is waiting for backend confirmation.
    pub fn is_pausing(&self, job_id: &str) -> bool {
        self.pausing.as_deref() == Some(job_id)
    }

    /// Note that a pause was requested for `job_id`, so the top bar swaps the
    /// Pause button for a pending state until the job reports itself paused.
    pub fn begin_pause(&mut self, job_id: &str) {
        self.pausing = Some(job_id.to_owned());
    }

    /// Whether a job is currently running or waiting for an answer.
    pub fn is_busy(&self) -> bool {
        self.starting || self.running_job_id().is_some()
    }

    /// Whether the session is parked on a question for the user.
    pub fn is_awaiting_input(&self) -> bool {
        self.selected_job()
            .or_else(|| self.jobs.last())
            .is_some_and(|job| matches!(job.state, AgentJobState::AwaitingInput { .. }))
    }

    /// Whether the session must keep polling for `job`: a live run, a pause in
    /// flight, or a rebase/merge loop that is still resolving conflicts after a
    /// turn reported a terminal state.
    pub fn job_is_live(&self, job: &AgentJob) -> bool {
        matches!(
            job.state,
            AgentJobState::Running | AgentJobState::AwaitingInput { .. }
        ) || self.is_pausing(&job.id)
            || job.merge_in_progress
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
    /// lives in the session header and top bar, not the tab.
    pub fn tab_label(&self) -> String {
        if let Some(job) = self.selected_job().or_else(|| self.jobs.last()) {
            let title = tab_title(&job.title);
            if !title.is_empty() {
                return title;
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
    /// the session top bar.
    pub fn show_in_session(&mut self, ui: &mut egui::Ui, ai_available: bool) -> Vec<CoderAction> {
        let mut repo = git_centola_types::RepoId(0);
        let ai = PublicAiSettings::default();
        self.show_session(ui, ai_available, &ai, &mut repo, &[])
    }

    /// Render an agent session, including its task/follow-up composer inside
    /// the conversation tab and the file/diff layout inside the diff tab.
    pub fn show_session(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
        ai: &PublicAiSettings,
        repo: &mut git_centola_types::RepoId,
        repos: &[(git_centola_types::RepoId, String)],
    ) -> Vec<CoderAction> {
        let mut actions = Vec::new();
        if !ai_available {
            super::controls::session_content(ui, |ui| {
                ui.weak("Configure an AI provider in Settings to use the coding agent.");
            });
            return actions;
        }

        if self.jobs.is_empty() {
            // A new conversation starts on the Conversation tab.
            self.panel = CoderPanel::Conversation;
            super::controls::session_tab_bar(
                ui,
                &mut self.panel,
                &[(CoderPanel::Conversation, "Conversation".to_owned())],
            );
            ui.add_space(8.0);
            super::controls::session_content(ui, |ui| {
                let background = crate::theme::active_palette(ui).canvas;
                let composer_actions =
                    egui::Panel::bottom(ui.scope_id().with("agent-draft-composer"))
                        .resizable(false)
                        .frame(
                            egui::Frame::side_top_panel(ui.style())
                                .inner_margin(egui::Margin::symmetric(0, 2))
                                .fill(background),
                        )
                        .show(ui, |ui| {
                            let mut inner = Vec::new();
                            super::controls::conversation_column(ui, |ui| {
                                inner = self.show_composer(ui, ai_available, ai, repo, repos);
                            });
                            inner
                        })
                        .inner;
                actions.extend(composer_actions);
                egui::ScrollArea::vertical()
                    .id_salt(ui.scope_id().with("agent-draft-body"))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        super::controls::conversation_column(ui, |ui| {
                            ui.weak("No agent jobs yet.");
                        });
                    });
            });
            return actions;
        }

        // One tab owns one job. Pin the selection to it so the top bar and the
        // prompt/diff loaders always target the same job.
        let job = self.jobs[0].clone();
        if self.selected.as_deref() != Some(job.id.as_str()) {
            self.selected = Some(job.id.clone());
            self.prompts.clear();
            self.history.clear();
            self.scroll_to_bottom = false;
            self.diff = None;
            self.diff_for = None;
            self.diff_selected = 0;
            self.diff_viewer.reset();
            self.poll.request_refresh();
            self.history_loading = true;
            self.pending_history_job = Some(job.id.clone());
            actions.push(CoderAction::LoadHistory(job.id.clone()));
        }

        let live = self.job_is_live(&job);
        if self.poll.due(ui, live) {
            actions.push(CoderAction::Poll(job.id.clone()));
        }

        let show_diff = self.has_diff(&job);
        let vnc_port = self.vnc_enabled.then_some(job.vnc_port).flatten();
        let mut tabs = vec![(CoderPanel::Conversation, "Conversation".to_owned())];
        if show_diff {
            tabs.push((CoderPanel::Diff, "Diff".to_owned()));
        }
        if vnc_port.is_some() {
            tabs.push((CoderPanel::Vnc, "VNC".to_owned()));
        }
        super::controls::session_tab_bar(ui, &mut self.panel, &tabs);
        ui.add_space(8.0);

        if !show_diff && self.panel == CoderPanel::Diff {
            self.panel = CoderPanel::Conversation;
        }
        if vnc_port.is_none() && self.panel == CoderPanel::Vnc {
            self.panel = CoderPanel::Conversation;
        }
        if self.panel == CoderPanel::Diff || self.panel == CoderPanel::Vnc {
            self.focus_prompt = false;
        }
        super::controls::session_content(ui, |ui| match self.panel {
            CoderPanel::Conversation => {
                let repo_name = repo_name(*repo, repos);
                let repo_name = repo_name.as_deref();
                let background = crate::theme::active_palette(ui).canvas;
                let composer_actions =
                    egui::Panel::bottom(ui.scope_id().with("agent-follow-up-composer"))
                        .resizable(false)
                        .frame(
                            egui::Frame::side_top_panel(ui.style())
                                .inner_margin(egui::Margin::symmetric(0, 2))
                                .fill(background),
                        )
                        .show(ui, |ui| {
                            let mut inner = Vec::new();
                            super::controls::conversation_column(ui, |ui| {
                                self.show_pending_question(ui, &job, &mut actions);
                            });
                            super::controls::conversation_column(ui, |ui| {
                                inner = self.show_follow_up_composer(ui, ai_available, repo_name);
                            });
                            inner
                        })
                        .inner;
                actions.extend(composer_actions);
                let scroll_output = egui::ScrollArea::vertical()
                    .id_salt(ui.scope_id().with("agent-conversation"))
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        super::controls::conversation_column(ui, |ui| {
                            self.show_conversation(ui, &job, &mut actions);
                            if self.scroll_to_bottom {
                                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                            }
                        });
                    });
                let max_scroll =
                    (scroll_output.content_size.y - scroll_output.inner_rect.height()).max(0.0);
                let at_bottom =
                    max_scroll <= 8.0 || max_scroll - scroll_output.state.clamped_offset().y <= 8.0;
                if at_bottom {
                    self.scroll_to_bottom = false;
                }
                if !at_bottom && !self.scroll_to_bottom {
                    let context = ui.ctx().clone();
                    let (_, inset) = super::controls::conversation_column_width(
                        scroll_output.inner_rect.width(),
                    );
                    let clicked = egui::Area::new(ui.scope_id().with("agent-jump-to-bottom"))
                        .order(egui::Order::Foreground)
                        .pivot(egui::Align2::RIGHT_BOTTOM)
                        .fixed_pos(
                            scroll_output.inner_rect.right_bottom()
                                + egui::vec2(-(inset + 16.0), -12.0),
                        )
                        .show(&context, |ui| {
                            crate::widgets::controls::compact_secondary_icon_button(
                                ui,
                                crate::icons::Icon::ChevronDown,
                                "Jump to bottom",
                                "Jump to bottom",
                                true,
                            )
                            .clicked()
                        })
                        .inner;
                    if clicked {
                        self.scroll_to_bottom = true;
                    }
                }
            }
            CoderPanel::Diff => {
                self.show_diff(ui, &job, &mut actions);
            }
            CoderPanel::Vnc => {
                if let Some(port) = vnc_port {
                    self.show_vnc(ui, port);
                }
            }
        });

        // The log itself is shown in its own window; the session only keeps the
        // prompts loaded so opening it from the conversation is instant.
        if (job.prompt_count as usize) > self.prompts.len() && !self.log_loading {
            let index = self.prompts.len() as u32;
            self.log_loading = true;
            self.pending_log_job = Some(job.id.clone());
            actions.push(CoderAction::LoadLog {
                job_id: job.id.clone(),
                index,
            });
        }
        self.show_image_viewer(ui.ctx());

        actions
    }

    /// Whether the diff tab has anything to show. While the agent is still
    /// running (or waiting on an answer) changes may still appear, so the tab
    /// stays available. Once the run is over, hide it when there are neither
    /// commits nor a recorded diff.
    fn has_diff(&self, job: &AgentJob) -> bool {
        if job.merged {
            return false;
        }
        match &job.state {
            AgentJobState::Running | AgentJobState::AwaitingInput { .. } => true,
            AgentJobState::Done { commits }
            | AgentJobState::Paused { commits, .. }
            | AgentJobState::Cancelled { commits } => {
                !commits.is_empty() || !job.commits.is_empty() || job.diff_bytes > 0
            }
            AgentJobState::Failed { .. } => !job.commits.is_empty() || job.diff_bytes > 0,
        }
    }

    /// Whether a paused or finished run still has changes waiting for a merge.
    /// Merged results, live checkouts and main-worktree sessions have nothing
    /// left to merge.
    pub fn has_changes_to_merge(&self) -> bool {
        let Some(job) = self.selected_job().or_else(|| self.jobs.last()) else {
            return false;
        };
        job.has_changes_to_merge()
    }

    /// The pending question is actionable, so it is pinned at the bottom of the
    /// body, right above the follow-up composer: with `stick_to_bottom(true)` a
    /// card at the top of the transcript scrolls out of view as soon as there
    /// is history. Being in the bottom panel, it may push the transcript's tail
    /// (including the todo list) out of view while it waits for an answer.
    fn show_pending_question(
        &mut self,
        ui: &mut egui::Ui,
        job: &AgentJob,
        actions: &mut Vec<CoderAction>,
    ) {
        let AgentJobState::AwaitingInput { question } = &job.state else {
            return;
        };
        let palette = crate::theme::active_palette(ui);
        let conversation = palette.conversation();
        ui.add(
            egui::Label::new(
                egui::RichText::new("Needs your answer")
                    .font(super::controls::conversation_label_font())
                    .color(conversation.question_role),
            )
            .truncate(),
        );
        egui::Frame::new()
            .fill(conversation.question_fill)
            .stroke(egui::Stroke::new(1.0, conversation.question_stroke))
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.label(&question.prompt);
                for option in &question.options {
                    if show_question_option(ui, &option.label, option.description.as_deref()) {
                        self.answer_text.clear();
                        actions.push(CoderAction::Answer {
                            job_id: job.id.clone(),
                            question_id: question.id.clone(),
                            answer: AgentAnswer {
                                option: Some(option.label.clone()),
                                free_text: None,
                            },
                        });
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
                            actions.push(CoderAction::Answer {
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
        ui.add_space(6.0);
    }

    fn show_conversation(
        &mut self,
        ui: &mut egui::Ui,
        job: &AgentJob,
        actions: &mut Vec<CoderAction>,
    ) {
        self.show_finish_status(ui, job);

        if (job.history_count as usize) > self.history.len() && !self.history_loading {
            self.history_loading = true;
            self.pending_history_job = Some(job.id.clone());
            actions.push(CoderAction::LoadHistory(job.id.clone()));
        }
        if self.history.is_empty() {
            if self.history_loading {
                ui.weak("Loading conversation…");
            } else {
                ui.weak("No prompts yet.");
            }
        }
        // Render a bounded window of a long transcript and skip the older
        // turns instead of laying out every message on every frame. The full
        // transcript remains in the session log and on disk.
        const MAX_RENDERED_TURNS: usize = 400;
        let history = std::mem::take(&mut self.history);
        let total_turns = history.len();
        let start_turn = total_turns.saturating_sub(MAX_RENDERED_TURNS);
        if start_turn > 0 {
            ui.weak(format!(
                "Showing the latest {MAX_RENDERED_TURNS} of {total_turns} turns."
            ));
        }
        let mut trace_index = 0;
        if let Some(first) = history.get(start_turn) {
            while trace_index < job.trace.len() && job.trace[trace_index].step < first.step {
                trace_index += 1;
            }
        }
        for (index, turn) in history.iter().enumerate().skip(start_turn) {
            // Tool calls from steps before this turn belong between the previous
            // turn and this one.
            let before = trace_index;
            while trace_index < job.trace.len() && job.trace[trace_index].step < turn.step {
                trace_index += 1;
            }
            if trace_index > before {
                show_tool_calls(ui, &job.id, &job.trace[before..trace_index], actions);
            }

            ui.add_space(4.0);
            let conversation = crate::theme::active_palette(ui).conversation();
            let (label, color) = match turn.role {
                AgentTurnRole::User => ("You", conversation.user_role),
                AgentTurnRole::Answer => ("You answered", conversation.user_role),
                AgentTurnRole::Assistant => ("Agent", conversation.agent_role),
                AgentTurnRole::Question => ("Agent question", conversation.question_role),
            };
            let user_turn = matches!(turn.role, AgentTurnRole::User | AgentTurnRole::Answer);
            if user_turn {
                super::controls::show_user_role_label(ui, label, color);
                super::controls::show_user_turn_with_images(ui, &turn.text, |ui| {
                    self.show_turn_images(ui, &turn.images)
                });
            } else {
                super::controls::show_role_label(ui, label, color);
                super::controls::show_assistant_turn(ui, &turn.text);
            }

            // Hold a step's tool calls until the last turn of that step, so a
            // question and its answer stay together before the call's trace.
            let next_step = history.get(index + 1).map(|next| next.step);
            if next_step != Some(turn.step) {
                let before = trace_index;
                while trace_index < job.trace.len() && job.trace[trace_index].step <= turn.step {
                    trace_index += 1;
                }
                if trace_index > before {
                    show_tool_calls(ui, &job.id, &job.trace[before..trace_index], actions);
                }
            }
        }
        self.history = history;
        if trace_index < job.trace.len() {
            show_tool_calls(ui, &job.id, &job.trace[trace_index..], actions);
        }
        if !job.todos.is_empty() {
            ui.add_space(2.0);
            let conversation = crate::theme::active_palette(ui).conversation();
            tool_divider(ui, conversation.tool_divider);
            super::controls::show_caption(ui, "TO-DO");
            super::controls::show_compact_rows(ui, |ui| {
                for todo in &job.todos {
                    let (mark, mark_color) = match todo.status {
                        AgentTodoStatus::Pending => ("○", conversation.todo_pending),
                        AgentTodoStatus::InProgress => ("◐", conversation.todo_in_progress),
                        AgentTodoStatus::Done => ("✓", conversation.todo_done),
                    };
                    let font = super::controls::conversation_label_font();
                    let mut line = egui::text::LayoutJob::default();
                    line.append(
                        mark,
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: mark_color,
                            ..Default::default()
                        },
                    );
                    line.append(
                        &format!(" {}", todo.text),
                        0.0,
                        egui::TextFormat {
                            font_id: font,
                            color: conversation.todo_text,
                            ..Default::default()
                        },
                    );
                    ui.add(egui::Label::new(line).truncate());
                }
            });
        }
    }

    fn show_edit_attachment_shelf(ui: &mut egui::Ui, pending: &mut PendingImages, _id_salt: &str) {
        if pending.is_empty() {
            return;
        }
        pending.ensure_textures(ui.ctx());
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (index, item) in pending.images.iter().enumerate() {
                if let Some(texture) = &item.texture {
                    crate::agent::image::thumbnail(
                        ui,
                        texture,
                        48.0,
                        &format!("Attached image {}", index + 1),
                    );
                }
                if crate::widgets::controls::compact_secondary_icon_button(
                    ui,
                    crate::icons::Icon::Close,
                    "Remove image",
                    "Remove attached image",
                    true,
                )
                .clicked()
                {
                    remove = Some(index);
                }
            }
        });
        if let Some(index) = remove {
            pending.images.remove(index);
        }
    }

    fn attach_images(
        status: &mut StatusMessage,
        pending: &mut PendingImages,
        paths: &[std::path::PathBuf],
    ) {
        let mut errors = Vec::new();
        for path in paths {
            if let Err(error) = pending.add_path(path) {
                errors.push(error);
            }
        }
        if let Some(error) = errors.into_iter().next() {
            status.set_error(error);
        } else {
            status.clear();
        }
    }

    fn paste_clipboard_image(ui: &egui::Ui, pending: &mut PendingImages) -> Result<bool, String> {
        let pasted: Vec<std::sync::Arc<egui::ColorImage>> = {
            let mut events = Vec::new();
            ui.ctx().input_mut(|input| {
                input.events.retain(|event| {
                    if let egui::Event::PasteImage(image) = event {
                        events.push(image.clone());
                        false
                    } else {
                        true
                    }
                });
            });
            events
        };
        if pasted.is_empty() {
            return Ok(false);
        }
        for image in pasted {
            pending.add_color_image(&image)?;
        }
        Ok(true)
    }

    /// Conversation thumbnails for a user turn's attached images. Clicking one
    /// opens it in the image viewer dialog.
    fn show_turn_images(&mut self, ui: &mut egui::Ui, images: &[git_centola_types::AgentImage]) {
        if images.is_empty() {
            return;
        }
        for (index, image) in images.iter().enumerate() {
            let hash = image_hash(image);
            if !self.image_textures.contains_key(&hash)
                && let Ok(color) = super::image::decode_image(image)
            {
                let texture = ui.ctx().load_texture(
                    format!("agent-turn-image-{index}"),
                    color,
                    egui::TextureOptions::LINEAR,
                );
                self.image_textures.insert(hash, texture);
            }
            if let Some(texture) = self.image_textures.get(&hash)
                && super::image::thumbnail(
                    ui,
                    texture,
                    CONVERSATION_THUMBNAIL_SIZE,
                    &attachment_label(index),
                )
                .clicked()
            {
                self.image_viewer = Some((image.clone(), attachment_label(index)));
            }
        }
    }

    fn show_image_viewer(&mut self, ctx: &egui::Context) {
        let Some((image, title)) = self.image_viewer.clone() else {
            return;
        };
        let texture = self.image_textures.get(&image_hash(&image)).cloned();
        if !super::image::show_viewer(ctx, &image, &title, texture.as_ref()) {
            self.image_viewer = None;
        }
    }

    pub(super) fn model_log_status(&self) -> Option<String> {
        let job = self.selected_job().or_else(|| self.jobs.first())?;
        let mut status = format!(
            "{} · {} prompts",
            agent_state_label(&job.state),
            job.prompt_count
        );
        if job.llm_duration_ms > 0 {
            status.push_str(" · ");
            status.push_str(&crate::agent::format_duration_ms(job.llm_duration_ms));
        }
        super::controls::append_token_totals(&mut status, job.context_usage.as_ref());
        super::controls::append_context_usage(&mut status, job.context_usage.as_ref());
        Some(status)
    }

    /// The conversation keeps the run's final result, while the single session
    /// metadata row (task title and model-log/status button) stays above the
    /// tabs.
    fn show_finish_status(&self, ui: &mut egui::Ui, job: &AgentJob) {
        if let AgentJobState::Paused { reason, .. } = &job.state {
            if let Some(note) = paused_reason_note(reason) {
                ui.horizontal(|ui| {
                    super::controls::show_caption(ui, "Paused");
                    super::controls::show_caption(ui, note);
                });
                ui.add_space(2.0);
            }
            return;
        }
        let (commits, note) = match &job.state {
            AgentJobState::Done { commits } => (Some(commits.len()), None),
            AgentJobState::Cancelled { commits } => {
                (Some(commits.len()), Some("The run was cancelled."))
            }
            AgentJobState::Failed { .. } => (None, None),
            AgentJobState::Running
            | AgentJobState::AwaitingInput { .. }
            | AgentJobState::Paused { .. } => return,
        };
        // Keep the "Finished" label separate from its details so the state is
        // still announced as its own element.
        ui.horizontal(|ui| {
            super::controls::show_caption(ui, "Finished");
            if let Some(note) = note {
                super::controls::show_caption(ui, note);
            }
            if let Some(commits) = commits.filter(|commits| *commits > 0) {
                super::controls::show_caption(ui, &format!("{commits} commit(s)"));
            }
        });
        ui.add_space(2.0);
    }

    fn show_diff(&mut self, ui: &mut egui::Ui, job: &AgentJob, actions: &mut Vec<CoderAction>) {
        if self.diff_for.as_deref() != Some(job.id.as_str()) && !self.diff_loading {
            self.diff_loading = true;
            self.pending_diff_job = Some(job.id.clone());
            actions.push(CoderAction::LoadDiff(job.id.clone()));
        }
        match &self.diff {
            Some(diff) if !diff.is_empty() => {
                let files = patch_files(diff);
                let height = ui.available_height().max(160.0);
                crate::agent::show_file_changes(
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

    /// The VNC tab: a live view of the sandbox's X11 desktop on the job's
    /// published loopback port.
    fn show_vnc(&mut self, ui: &mut egui::Ui, port: u16) {
        let stale = self
            .vnc
            .as_ref()
            .is_none_or(|(current, _)| *current != port);
        if stale {
            self.vnc = Some((port, crate::widgets::vnc::VncViewer::new("127.0.0.1", port)));
        }
        if let Some((_, viewer)) = self.vnc.as_mut() {
            viewer.show(ui);
        }
    }

    /// Render the task composer for a draft agent session. The caller pins this
    /// to the bottom of the session body so the text input sits at the bottom
    /// of the pane, above the window status bar.
    pub fn show_composer(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
        ai: &PublicAiSettings,
        repo: &mut git_centola_types::RepoId,
        repos: &[(git_centola_types::RepoId, String)],
    ) -> Vec<CoderAction> {
        let mut actions = Vec::new();
        if !ai_available || !self.jobs.is_empty() {
            return actions;
        }
        let (mut mode, task, bare) = parse_sticky_prompt(&self.task, self.mode);
        let (task, merge_command) = git_centola_types::strip_merge_command(&task);
        Self::show_edit_attachment_shelf(ui, &mut self.draft_images, "draft-images");
        let response = super::controls::composer_input(
            ui,
            "coding-agent-task",
            &mut self.task,
            3,
            "Describe the task (fix a bug, add a feature, write tests…). Start with /plan, /ask, or /build to switch modes. Paste or attach images.",
        );
        if std::mem::take(&mut self.focus_prompt) {
            response.request_focus();
        }
        // egui-winit only emits `PasteImage` when the clipboard has no usable
        // text, so handling it while the composer is visible cannot steal an
        // ordinary text paste from the focused text field.
        match Self::paste_clipboard_image(ui, &mut self.draft_images) {
            Ok(true) => self.status.clear(),
            Ok(false) => {}
            Err(error) => self.status.set_error(error),
        }
        let enter_pressed = response.has_focus() && plain_enter_pressed(ui);
        let can_submit =
            !self.starting && (!task.is_empty() || bare || !self.draft_images.is_empty());
        ui.horizontal(|ui| {
            let repo_caption = super::controls::show_composer_caption(ui, "Repo:");
            egui::ComboBox::from_id_salt("coding-agent-repo")
                .selected_text(repo_label(*repo, repos))
                .show_ui(ui, |ui| {
                    for (id, name) in repos {
                        ui.selectable_value(repo, *id, name);
                    }
                })
                .response
                .labelled_by(repo_caption.id);
            if show_mode_combo(ui, "coding-agent-mode", &mut mode) {
                self.mode = mode;
                self.task = rewrite_mode_command(&self.task, mode);
            }
            let main_worktree = self.main_worktree;
            if !main_worktree {
                super::controls::composer_checkbox(
                    ui,
                    &mut self.merge_on_finish,
                    "Merge on finish",
                );
            }
            let main = super::controls::composer_checkbox(
                ui,
                &mut self.main_worktree,
                "Run in main worktree",
            )
            .on_hover_text(
                "Work directly in the repository's checkout with writable git. Edits and commits affect your current branch.",
            );
            if main.changed() && self.main_worktree {
                self.merge_on_finish = false;
            }
            let main_worktree = self.main_worktree;
            let merge_on_finish = !main_worktree && (self.merge_on_finish || merge_command);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let start_clicked = if bare {
                    ui.add_enabled(
                        can_submit,
                        egui::Button::new(if mode == self.mode {
                            "Mode unchanged"
                        } else {
                            "Switch mode"
                        })
                        .min_size(egui::vec2(0.0, 30.0)),
                    )
                    .clicked()
                } else {
                    crate::widgets::controls::primary_icon_button(
                        ui,
                        crate::icons::Icon::Play,
                        "Start",
                        "Start the agent",
                        can_submit,
                    )
                    .clicked()
                };
                if crate::widgets::controls::compact_secondary_icon_button(
                    ui,
                    crate::icons::Icon::Image,
                    "Attach image",
                    "Attach images to the prompt",
                    true,
                )
                .clicked()
                    && let Some(paths) = crate::host::pick_images()
                {
                    Self::attach_images(&mut self.status, &mut self.draft_images, &paths);
                }
                let model =
                    super::controls::model_combo(ui, "coding-agent-model", &mut self.model, ai);
                if (start_clicked || enter_pressed) && can_submit {
                    // The mode is sticky: it follows the last command sent.
                    self.mode = mode;
                    if bare && self.draft_images.is_empty() {
                        self.task.clear();
                        return;
                    }
                    let images = self.draft_images.agent_images();
                    self.draft_images.clear();
                    self.starting = true;
                    self.status.set_info("Starting…");
                    self.selected = None;
                    self.prompts.clear();
                    self.history.clear();
                    self.panel = CoderPanel::Conversation;
                    self.diff = None;
                    self.diff_for = None;
                    self.diff_selected = 0;
                    self.diff_viewer.reset();
                    self.task.clear();
                    actions.push(CoderAction::Start {
                        mode,
                        task,
                        images,
                        model,
                        merge_on_finish,
                        main_worktree,
                    });
                }
            });
        });
        actions
    }

    /// Composer for adding a prompt to an existing session. Pinned below the
    /// subtabs so it is available from either the conversation or the diff.
    pub fn show_follow_up_composer(
        &mut self,
        ui: &mut egui::Ui,
        ai_available: bool,
        repo: Option<&str>,
    ) -> Vec<CoderAction> {
        let mut actions = Vec::new();
        if !ai_available || self.jobs.is_empty() {
            self.focus_prompt = false;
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
            self.focus_prompt = false;
            ui.weak("Start a new run to continue this session.");
            return actions;
        }
        let live = matches!(
            job.state,
            AgentJobState::Running | AgentJobState::AwaitingInput { .. }
        );
        let (mut mode, raw_prompt, bare) = parse_sticky_prompt(&self.follow_up_text, job.mode);
        let (prompt, merge_command) = git_centola_types::strip_merge_command(&raw_prompt);
        // A bare `/merge` (no prompt or images) rebases and merges a finished
        // or paused worktree instead of waiting for more work.
        let merge_only = prompt.is_empty()
            && merge_command
            && self.follow_up_images.is_empty()
            && job.has_changes_to_merge()
            && matches!(
                job.state,
                AgentJobState::Done { .. } | AgentJobState::Paused { .. }
            );
        Self::show_edit_attachment_shelf(ui, &mut self.follow_up_images, "follow-up-images");
        let can_submit = !self.starting
            && (!prompt.is_empty() || bare || merge_only || !self.follow_up_images.is_empty());
        let response = super::controls::composer_input(
            ui,
            ("coding-agent-follow-up", job.id.as_str()),
            &mut self.follow_up_text,
            2,
            "Add another prompt to this session… (/plan, /ask, or /build to switch modes)",
        );
        if std::mem::take(&mut self.focus_prompt) {
            response.request_focus();
        }
        match Self::paste_clipboard_image(ui, &mut self.follow_up_images) {
            Ok(true) => self.status.clear(),
            Ok(false) => {}
            Err(error) => self.status.set_error(error),
        }
        let enter_pressed = response.has_focus() && plain_enter_pressed(ui);
        let merge_on_finish = (!job.live && !job.main_worktree && merge_command).then_some(true);
        let mut merge_toggle = job.merge_on_finish;
        ui.horizontal(|ui| {
            if let Some(repo) = repo {
                super::controls::show_composer_caption(ui, &format!("Repo: {repo}"));
            }
            if show_mode_combo(ui, ("coding-agent-mode", job.id.as_str()), &mut mode) {
                let had_command = AgentTaskMode::parse_command(&self.follow_up_text).is_some();
                self.follow_up_text = rewrite_mode_command(&self.follow_up_text, mode);
                if !had_command && mode != job.mode {
                    self.status.set_info(format!("{} mode", mode.label()));
                    if let Some(existing) = self.jobs.first_mut() {
                        existing.mode = mode;
                    }
                    actions.push(CoderAction::SetMode {
                        job_id: job.id.clone(),
                        mode,
                    });
                }
            }
            if job.main_worktree {
                super::controls::show_composer_caption(ui, "Main worktree");
            } else if !job.live
                && super::controls::composer_checkbox(ui, &mut merge_toggle, "Merge on finish")
                    .changed()
            {
                actions.push(CoderAction::SetMergeOnFinish {
                    job_id: job.id.clone(),
                    enabled: merge_toggle,
                });
            }
            let starts_implementation =
                bare && !live && mode != job.mode && bare_command_starts_implementation(&job, mode);
            let label = if live {
                "Queue prompt"
            } else if merge_only {
                "Rebase & merge"
            } else if bare {
                if mode == job.mode {
                    "Mode unchanged"
                } else if starts_implementation {
                    "Implement plan"
                } else {
                    "Switch mode"
                }
            } else if mode == job.mode {
                "Send and continue"
            } else {
                "Switch and send"
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let clicked = ui
                    .add_enabled(
                        can_submit,
                        egui::Button::new(label).min_size(egui::vec2(0.0, 30.0)),
                    )
                    .clicked();
                if crate::widgets::controls::compact_secondary_icon_button(
                    ui,
                    crate::icons::Icon::Image,
                    "Attach image",
                    "Attach images to the prompt",
                    true,
                )
                .clicked()
                    && let Some(paths) = crate::host::pick_images()
                {
                    Self::attach_images(&mut self.status, &mut self.follow_up_images, &paths);
                }
                if (clicked || enter_pressed) && can_submit {
                    self.starting = true;
                    self.scroll_to_bottom = true;
                    if starts_implementation {
                        self.status.set_info("Sending prompt…");
                        self.follow_up_text.clear();
                        let images = self.follow_up_images.agent_images();
                        self.follow_up_images.clear();
                        actions.push(CoderAction::SendPrompt {
                            job_id: job.id.clone(),
                            text: IMPLEMENT_PLAN_PROMPT.to_owned(),
                            images,
                            mode: Some(mode),
                            merge_on_finish: None,
                        });
                        return;
                    }
                    if bare && self.follow_up_images.is_empty() {
                        self.follow_up_text.clear();
                        if mode != job.mode {
                            self.status.set_info(format!("{} mode", mode.label()));
                            actions.push(CoderAction::SetMode {
                                job_id: job.id.clone(),
                                mode,
                            });
                        } else {
                            self.starting = false;
                        }
                        return;
                    }
                    self.status.set_info("Sending prompt…");
                    let images = self.follow_up_images.agent_images();
                    self.follow_up_images.clear();
                    actions.push(CoderAction::SendPrompt {
                        job_id: job.id.clone(),
                        text: prompt,
                        images,
                        mode: Some(mode),
                        merge_on_finish,
                    });
                    self.follow_up_text.clear();
                }
            });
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
                let previous_state = self
                    .jobs
                    .iter()
                    .find(|existing| existing.id == job.id)
                    .map(|existing| existing.state.clone());
                let was_failed = previous_state
                    .as_ref()
                    .is_some_and(|state| matches!(state, AgentJobState::Failed { .. }));
                let state_changed = previous_state.as_ref() != Some(&job.state);
                let pending_status = matches!(
                    self.status.text(),
                    "Starting…" | "Sending prompt…" | "Plan mode" | "Ask mode" | "Build mode"
                );
                let merged = job.merged;
                self.upsert(job.clone());
                self.selected = Some(job.id.clone());
                self.starting = false;
                self.poll.clear_refresh();
                if merged {
                    self.pausing = None;
                    self.starting = false;
                    self.status.set_info("Agent result merged");
                    self.diff = None;
                    self.diff_for = None;
                    self.diff_loading = false;
                    // Merge on finish has no command result to trigger an
                    // explicit fetch, so let the conversation request the
                    // transcript with the merge note right away.
                    self.history_loading = false;
                    self.pending_history_job = None;
                    return true;
                }
                if self.is_pausing(&job.id) && !matches!(job.state, AgentJobState::Running) {
                    self.pausing = None;
                }
                if matches!(job.state, AgentJobState::Failed { .. }) {
                    if !was_failed {
                        self.status = job_error_message(job);
                    }
                } else if was_failed || self.status.is_error() || state_changed || pending_status {
                    self.status.clear();
                }
                if matches!(
                    job.state,
                    AgentJobState::Done { .. }
                        | AgentJobState::Paused { .. }
                        | AgentJobState::Cancelled { .. }
                ) {
                    self.diff = None;
                    self.diff_for = None;
                } else if self.panel == CoderPanel::Diff
                    && self.selected.as_deref() == Some(job.id.as_str())
                {
                    self.diff_for = None;
                }
                true
            }
            CommandResult::AgentRebased { job } => {
                self.upsert(job.clone());
                self.selected = Some(job.id.clone());
                self.starting = false;
                self.poll.clear_refresh();
                self.diff = None;
                self.diff_for = None;
                self.diff_loading = false;
                self.status.set_info("Rebased onto current HEAD");
                true
            }
            CommandResult::AgentRebaseFixStarted { job } => {
                self.upsert(job.clone());
                self.selected = Some(job.id.clone());
                self.starting = false;
                self.poll.clear_refresh();
                self.diff = None;
                self.diff_for = None;
                self.diff_loading = false;
                self.panel = CoderPanel::Conversation;
                self.status.set_info("Fixing conflicts and merging…");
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
                let previous_path = self.diff.as_deref().and_then(|previous| {
                    patch_files(previous)
                        .get(self.diff_selected)
                        .map(|file| file.new_path.clone())
                });
                if self.diff.as_deref() != Some(patch.as_str()) {
                    self.diff = Some(patch.clone());
                    self.diff_selected = previous_path
                        .and_then(|path| {
                            patch_files(patch)
                                .iter()
                                .position(|file| file.new_path == path)
                        })
                        .unwrap_or(0);
                    self.diff_viewer.reset();
                }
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
            CommandResult::AgentPaused { paused } => {
                self.starting = false;
                self.poll.request_refresh();
                if *paused {
                    // The pending marker is cleared by the next AgentStatus once
                    // the job reports itself paused.
                    if self.pausing.is_some() {
                        self.status.set_info("Pausing agent…");
                    }
                } else {
                    self.pausing = None;
                    self.status.set_error("could not pause agent");
                }
                true
            }
            CommandResult::AgentAnswered { .. } => {
                self.starting = false;
                self.poll.request_refresh();
                self.status.set_info("Answer sent");
                true
            }
            CommandResult::AgentCancelled { .. } => {
                self.starting = false;
                self.pausing = None;
                self.poll.request_refresh();
                self.status.set_info("Agent cancelled");
                true
            }
            CommandResult::AgentDiscarded { .. } => {
                if let Some(id) = self.selected.take() {
                    self.jobs.retain(|job| job.id != id);
                }
                self.prompts.clear();
                self.history.clear();
                self.scroll_to_bottom = false;
                self.diff = None;
                self.diff_for = None;
                true
            }
            CommandResult::AgentMerged { .. } => {
                // Merging removes the worktree but keeps the session open; the
                // event layer fetches the updated status and chat transcript.
                // Mark the transcript fetch pending here so the merge note that
                // the backend appended is accepted and not requested twice.
                self.starting = false;
                self.history_loading = false;
                self.pending_history_job = None;
                if let Some(job_id) = self
                    .selected_job()
                    .or_else(|| self.jobs.last())
                    .map(|job| job.id.clone())
                {
                    self.history_loading = true;
                    self.pending_history_job = Some(job_id);
                }
                self.poll.request_refresh();
                self.diff = None;
                self.diff_for = None;
                self.diff_loading = false;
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

/// Compact tool-call row height: a single line of small text.
pub(super) const TOOL_CALL_ROW_HEIGHT: f32 = 16.0;

/// One answer option drawn as a single full-width card: the label sits directly
/// above its description inside the same border, and the whole card is one
/// clickable button. A description therefore can never be read as belonging to
/// the neighbouring option. The card is one accessible button named by its
/// label, with the description as its accessible description.
fn show_question_option(ui: &mut egui::Ui, label: &str, description: Option<&str>) -> bool {
    let conversation = crate::theme::active_palette(ui).conversation();
    let padding = egui::vec2(12.0, 9.0);
    let gap = 3.0;
    let wrap = (ui.available_width() - padding.x * 2.0).max(80.0);
    let label_galley = ui.painter().layout(
        label.to_owned(),
        crate::theme::control_font(),
        conversation.question_label,
        wrap,
    );
    let description_galley = description.map(|text| {
        ui.painter().layout(
            text.to_owned(),
            egui::FontId::proportional(12.0),
            conversation.question_description,
            wrap,
        )
    });
    let mut text_height = label_galley.size().y;
    if let Some(galley) = &description_galley {
        text_height += gap + galley.size().y;
    }
    let size = egui::vec2(ui.available_width(), text_height + padding.y * 2.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let highlighted = response.hovered() || response.has_focus();
    let (fill, stroke) = if highlighted {
        (
            conversation.question_option_hover,
            egui::Stroke::new(1.0, conversation.question_option_hover_stroke),
        )
    } else {
        (
            conversation.question_option_fill,
            egui::Stroke::new(1.0, conversation.question_option_stroke),
        )
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        egui::CornerRadius::same(6),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    let text_pos = rect.min + padding;
    let label_height = label_galley.size().y;
    painter.galley(text_pos, label_galley, conversation.question_label);
    if let Some(galley) = description_galley {
        painter.galley(
            text_pos + egui::vec2(0.0, label_height + gap),
            galley,
            conversation.question_description,
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    if let Some(description) = description {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            if node.description().is_none() {
                node.set_description(description);
            }
        });
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// List a step's tool calls in the conversation, including calls whose
/// assistant turn had no text and therefore is not part of the transcript. The
/// call's result stays out of the chat; open the model log to read it.
fn show_tool_calls(
    ui: &mut egui::Ui,
    job_id: &str,
    traces: &[LeanTraceStep],
    actions: &mut Vec<CoderAction>,
) {
    if traces.is_empty() {
        return;
    }
    let conversation = crate::theme::active_palette(ui).conversation();
    ui.add_space(2.0);
    tool_divider(ui, conversation.tool_divider);
    egui::CollapsingHeader::new(
        egui::RichText::new("Tool calls")
            .font(super::controls::conversation_label_font())
            .color(conversation.tool_header),
    )
    .id_salt(("tool-calls", traces[0].step, traces[0].batch_index))
    .default_open(true)
    .show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for trace in traces {
            show_tool_call_row(ui, job_id, trace, actions);
        }
    });
}

/// Thin horizontal divider colored from the theme palette.
fn tool_divider(ui: &mut egui::Ui, color: egui::Color32) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 2.0), egui::Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        egui::Stroke::new(1.0, color),
    );
}

fn show_tool_call_row(
    ui: &mut egui::Ui,
    job_id: &str,
    trace: &LeanTraceStep,
    actions: &mut Vec<CoderAction>,
) {
    let conversation = crate::theme::active_palette(ui).conversation();
    let tool_font = egui::FontId::new(11.0, egui::FontFamily::Monospace);
    ui.horizontal(|ui| {
        ui.set_height(TOOL_CALL_ROW_HEIGHT);
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::icons::small_button(
                ui,
                crate::icons::Icon::Info,
                "Show tool call input and output",
                true,
            )
            .clicked()
            {
                actions.push(CoderAction::OpenTrace {
                    job_id: job_id.to_owned(),
                    trace: trace.clone(),
                });
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&trace.tool)
                            .font(tool_font)
                            .color(conversation.tool_name),
                    )
                    .truncate()
                    .selectable(false),
                );
                if let Some(argument) = trace.arg.as_deref() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(argument)
                                .font(super::controls::conversation_label_font())
                                .color(conversation.tool_arg),
                        )
                        .truncate()
                        .selectable(false),
                    );
                }
            });
        });
    });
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

    if old_path.is_empty()
        && new_path.is_empty()
        && let Some(header) = chunk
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

fn repo_name(
    repo: git_centola_types::RepoId,
    repos: &[(git_centola_types::RepoId, String)],
) -> Option<String> {
    repos
        .iter()
        .find(|(id, _)| *id == repo)
        .map(|(_, name)| name.clone())
}

fn repo_label(
    repo: git_centola_types::RepoId,
    repos: &[(git_centola_types::RepoId, String)],
) -> String {
    repo_name(repo, repos).unwrap_or_else(|| format!("Repository {}", repo.0))
}

/// Resolve the prompt text against the sticky mode: a leading `/plan`, `/ask`,
/// or `/build` selects that mode and is stripped; otherwise the mode stays as
/// it was and the text is kept.
fn resolve_prompt(text: &str, sticky: AgentTaskMode) -> (AgentTaskMode, String) {
    match AgentTaskMode::parse_command(text) {
        Some((mode, rest)) => (mode, rest.to_owned()),
        None => (sticky, text.trim().to_owned()),
    }
}

/// Prompt sent when a bare `/build` follows a finished Plan run, so one
/// command both switches to Build mode and starts the implementation.
pub(super) const IMPLEMENT_PLAN_PROMPT: &str = "Implement the plan above.";

/// Whether a bare mode command should also send a prompt. After a finished
/// Plan run, a single `/build` switches to Build and starts the
/// implementation; every other bare command only switches the mode.
fn bare_command_starts_implementation(job: &AgentJob, mode: AgentTaskMode) -> bool {
    job.mode == AgentTaskMode::Plan
        && mode == AgentTaskMode::Build
        && matches!(job.state, AgentJobState::Done { .. })
}

/// Like [`resolve_prompt`], plus whether the text is a bare mode command with
/// no prompt after it.
fn parse_sticky_prompt(text: &str, sticky: AgentTaskMode) -> (AgentTaskMode, String, bool) {
    let (mode, prompt) = resolve_prompt(text, sticky);
    let bare = prompt.is_empty() && AgentTaskMode::parse_command(text).is_some();
    (mode, prompt, bare)
}

/// Combo box for the task mode the next prompt uses. Shows the same caption as
/// the old static indicator (`Mode: build`) but lets the user switch modes
/// without typing a slash command. Returns true when the selection changed.
fn show_mode_combo(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    mode: &mut AgentTaskMode,
) -> bool {
    let before = *mode;
    let selected_label = format!("Mode: {}", mode.label().to_ascii_lowercase());
    let response = egui::ComboBox::from_id_salt(id_salt)
        .selected_text(selected_label.clone())
        .show_ui(ui, |ui| {
            for candidate in AgentTaskMode::ALL {
                ui.selectable_value(mode, *candidate, candidate.label());
            }
        })
        .response;
    let response = response.on_hover_text(
        "Task mode for the next prompt. It stays active until you switch it here or with /plan, /ask, or /build.",
    );
    // Announce the current mode as the combo's label (and keep it readable for
    // tests), instead of the hover text egui would otherwise attach.
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ComboBox, true, selected_label.clone())
    });
    *mode != before
}

/// Replace a leading mode command in `text` with `mode`'s command, keeping the
/// rest of the prompt (and its spacing) intact. Text without a command is
/// returned unchanged.
fn rewrite_mode_command(text: &str, mode: AgentTaskMode) -> String {
    let trimmed = text.trim_start();
    for existing in AgentTaskMode::ALL {
        let command = existing.command();
        let Some(rest) = trimmed.strip_prefix(command) else {
            continue;
        };
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            let leading = &text[..text.len() - trimmed.len()];
            return format!("{leading}{}{rest}", mode.command());
        }
    }
    text.to_owned()
}

fn plain_enter_pressed(ui: &egui::Ui) -> bool {
    ui.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: egui::Key::Enter,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if !modifiers.shift
                    && !modifiers.ctrl
                    && !modifiers.command
                    && !modifiers.alt
            )
        })
    })
}

/// Longest caption shown on a coder session tab, in characters. Long titles
/// are ellipsized so a single tab never crowds the title bar.
const TAB_TITLE_MAX_CHARS: usize = 32;

fn tab_title(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= TAB_TITLE_MAX_CHARS {
        return text.to_owned();
    }
    let mut title: String = text.chars().take(TAB_TITLE_MAX_CHARS - 1).collect();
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
    fn paused_reason_note_shows_actionable_pause_reasons() {
        assert_eq!(
            paused_reason_note("agent prompt is too large for the model context"),
            Some("agent prompt is too large for the model context")
        );
        assert_eq!(
            paused_reason_note("  round limit reached  "),
            Some("round limit reached")
        );
        assert_eq!(paused_reason_note("paused by user"), None);
        assert_eq!(paused_reason_note("   "), None);
    }

    #[test]
    fn mode_commands_switch_mode_and_are_stripped() {
        assert_eq!(
            resolve_prompt(
                "  /plan investigate the bug\nwith detail  ",
                AgentTaskMode::Build
            ),
            (
                AgentTaskMode::Plan,
                "investigate the bug\nwith detail".to_owned()
            )
        );
        assert_eq!(
            resolve_prompt("/plan", AgentTaskMode::Build),
            (AgentTaskMode::Plan, String::new())
        );
        assert_eq!(
            resolve_prompt(
                "  /ask where is the agent loop implemented?\nwith detail  ",
                AgentTaskMode::Plan
            ),
            (
                AgentTaskMode::Ask,
                "where is the agent loop implemented?\nwith detail".to_owned()
            )
        );
        assert_eq!(
            resolve_prompt("/build", AgentTaskMode::Ask),
            (AgentTaskMode::Build, String::new())
        );
        assert_eq!(
            resolve_prompt("  /build  fix the test  ", AgentTaskMode::Plan),
            (AgentTaskMode::Build, "fix the test".to_owned())
        );
    }

    #[test]
    fn prompts_without_a_command_keep_the_sticky_mode() {
        for mode in AgentTaskMode::ALL {
            assert_eq!(
                resolve_prompt("  fix the test  ", *mode),
                (*mode, "fix the test".to_owned())
            );
        }
        assert_eq!(
            resolve_prompt("/planning the work", AgentTaskMode::Ask),
            (AgentTaskMode::Ask, "/planning the work".to_owned())
        );
        assert_eq!(
            resolve_prompt("please /plan this", AgentTaskMode::Ask),
            (AgentTaskMode::Ask, "please /plan this".to_owned())
        );
        assert_eq!(
            resolve_prompt("/asking the work", AgentTaskMode::Plan),
            (AgentTaskMode::Plan, "/asking the work".to_owned())
        );
        assert_eq!(
            resolve_prompt("please /ask this", AgentTaskMode::Plan),
            (AgentTaskMode::Plan, "please /ask this".to_owned())
        );
    }

    #[test]
    fn any_mode_switches_to_any_other() {
        for from in AgentTaskMode::ALL {
            for to in AgentTaskMode::ALL {
                assert_eq!(
                    resolve_prompt(&format!("{} do it", to.command()), *from),
                    (*to, "do it".to_owned())
                );
            }
        }
    }

    #[test]
    fn bare_build_after_a_finished_plan_starts_implementation() {
        let plan_done = job(
            "agent-plan",
            "plan the change",
            AgentJobState::Done { commits: vec![] },
        );
        let mut plan_done = plan_done;
        plan_done.mode = AgentTaskMode::Plan;
        assert!(bare_command_starts_implementation(
            &plan_done,
            AgentTaskMode::Build
        ));
        assert!(!bare_command_starts_implementation(
            &plan_done,
            AgentTaskMode::Ask
        ));
        assert!(!bare_command_starts_implementation(
            &plan_done,
            AgentTaskMode::Plan
        ));

        // Only a finished plan implements; live, paused, cancelled and failed
        // runs just switch the mode.
        for state in [
            AgentJobState::Running,
            AgentJobState::Paused {
                reason: "paused by user".to_owned(),
                commits: vec![],
            },
            AgentJobState::Cancelled { commits: vec![] },
            AgentJobState::Failed {
                error: "boom".to_owned(),
            },
        ] {
            let mut other = job("agent-plan", "plan the change", state);
            other.mode = AgentTaskMode::Plan;
            assert!(!bare_command_starts_implementation(
                &other,
                AgentTaskMode::Build
            ));
        }

        // A Build-mode session keeps a bare /build as "Mode unchanged".
        let build_done = job(
            "agent-build",
            "fix it",
            AgentJobState::Done { commits: vec![] },
        );
        assert!(!bare_command_starts_implementation(
            &build_done,
            AgentTaskMode::Build
        ));
    }

    #[test]
    fn bare_mode_command_is_detected() {
        assert_eq!(
            parse_sticky_prompt("/plan", AgentTaskMode::Build),
            (AgentTaskMode::Plan, String::new(), true)
        );
        assert_eq!(
            parse_sticky_prompt("  /build  ", AgentTaskMode::Ask),
            (AgentTaskMode::Build, String::new(), true)
        );
        assert_eq!(
            parse_sticky_prompt("/plan fix it", AgentTaskMode::Build),
            (AgentTaskMode::Plan, "fix it".to_owned(), false)
        );
        assert_eq!(
            parse_sticky_prompt("fix it", AgentTaskMode::Ask),
            (AgentTaskMode::Ask, "fix it".to_owned(), false)
        );
    }

    #[test]
    fn rewriting_a_mode_command_preserves_spacing_and_prompt() {
        assert_eq!(
            rewrite_mode_command("/plan fix it", AgentTaskMode::Ask),
            "/ask fix it"
        );
        assert_eq!(
            rewrite_mode_command("  /plan", AgentTaskMode::Build),
            "  /build"
        );
        assert_eq!(
            rewrite_mode_command("fix /plan it", AgentTaskMode::Ask),
            "fix /plan it"
        );
        assert_eq!(
            rewrite_mode_command("/planning", AgentTaskMode::Ask),
            "/planning"
        );
        assert_eq!(rewrite_mode_command("fix it", AgentTaskMode::Ask), "fix it");
    }

    #[test]
    fn tab_label_uses_the_task_title_without_the_status() {
        let state = CoderState {
            jobs: vec![job("agent-1", "Fix the flaky test", AgentJobState::Running)],
            selected: Some("agent-1".to_owned()),
            ..CoderState::default()
        };
        assert_eq!(state.tab_label(), "Fix the flaky test");
    }

    #[test]
    fn tab_label_ellipsizes_long_titles_at_32_characters() {
        let title = "a".repeat(100);
        let state = CoderState {
            jobs: vec![job("agent-1", &title, AgentJobState::Running)],
            selected: Some("agent-1".to_owned()),
            ..CoderState::default()
        };
        let label = state.tab_label();
        assert_eq!(label, format!("{}…", "a".repeat(31)));
        assert_eq!(label.chars().count(), 32);
    }

    #[test]
    fn tab_label_keeps_titles_of_up_to_32_characters() {
        let title = "a".repeat(32);
        let state = CoderState {
            jobs: vec![job("agent-1", &title, AgentJobState::Running)],
            selected: Some("agent-1".to_owned()),
            ..CoderState::default()
        };
        assert_eq!(state.tab_label(), title);
    }

    #[test]
    fn tab_label_ellipsizes_long_draft_tasks() {
        let state = CoderState {
            task: "Add a settings page with every option".to_owned(),
            ..CoderState::default()
        };
        assert_eq!(state.tab_label(), "Add a settings page with every …");
    }

    #[test]
    fn tab_label_falls_back_to_the_task_for_a_draft() {
        let state = CoderState {
            task: "\n  Add a settings page\nwith details".to_owned(),
            ..CoderState::default()
        };
        assert_eq!(state.tab_label(), "Add a settings page");
    }

    #[test]
    fn starting_status_clears_instead_of_duplicating_job_state() {
        let mut state = CoderState {
            starting: true,
            ..CoderState::default()
        };
        state.status.set_info("Starting…");
        let running = job("agent-1", "Fix the flaky test", AgentJobState::Running);

        assert!(state.apply_result(&CommandResult::AgentStarted {
            job: running.clone(),
        }));
        assert!(state.status.is_empty());
        assert_eq!(
            state.model_log_status().as_deref(),
            Some("Agent Running · 0 prompts")
        );

        let mut with_tool_call = running;
        with_tool_call.prompt_count = 3;
        assert!(state.apply_result(&CommandResult::AgentStatus {
            job: with_tool_call,
        }));
        assert!(state.status.is_empty());
        assert_eq!(
            state.model_log_status().as_deref(),
            Some("Agent Running · 3 prompts")
        );

        let done = job(
            "agent-1",
            "Fix the flaky test",
            AgentJobState::Done { commits: vec![] },
        );
        assert!(state.apply_result(&CommandResult::AgentStatus { job: done }));
        assert!(state.status.is_empty());
        assert_eq!(
            state.model_log_status().as_deref(),
            Some("Agent Done · 0 prompts")
        );
    }

    fn two_file_patch(first_old: &str, first_new: &str) -> String {
        format!(
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-{first_old}\n+{first_new}\ndiff --git a/b.txt b/b.txt\n--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n-old\n+new\n"
        )
    }

    #[test]
    fn live_poll_refreshes_open_diff_without_losing_selection() {
        let patch = two_file_patch("one", "two");
        let mut state = CoderState {
            panel: CoderPanel::Diff,
            selected: Some("agent-1".to_owned()),
            jobs: vec![job("agent-1", "Fix the flaky test", AgentJobState::Running)],
            diff: Some(patch.clone()),
            diff_for: Some("agent-1".to_owned()),
            diff_selected: 1,
            ..CoderState::default()
        };

        assert!(state.apply_result(&CommandResult::AgentStatus {
            job: job("agent-1", "Fix the flaky test", AgentJobState::Running),
        }));
        assert_eq!(state.diff_for, None);

        state.pending_diff_job = Some("agent-1".to_owned());
        assert!(state.apply_result(&CommandResult::AgentDiff {
            patch: patch.clone(),
        }));
        assert_eq!(state.diff_for.as_deref(), Some("agent-1"));
        assert_eq!(state.diff_selected, 1);

        state.pending_diff_job = Some("agent-1".to_owned());
        let reordered = "diff --git a/b.txt b/b.txt\n--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n-old\n+new\ndiff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-one\n+three\n".to_owned();
        assert!(state.apply_result(&CommandResult::AgentDiff {
            patch: reordered.clone(),
        }));
        assert_eq!(state.diff_selected, 0);
        assert_eq!(state.diff.as_deref(), Some(reordered.as_str()));
    }

    #[test]
    fn merged_job_resets_history_loading_so_the_transcript_reloads() {
        let mut state = CoderState {
            history_loading: true,
            pending_history_job: Some("agent-1".to_owned()),
            ..CoderState::default()
        };
        let mut merged = job(
            "agent-1",
            "Fix the flaky test",
            AgentJobState::Done { commits: vec![] },
        );
        merged.merged = true;

        assert!(state.apply_result(&CommandResult::AgentStatus { job: merged }));
        assert!(!state.history_loading);
        assert_eq!(state.pending_history_job, None);
    }

    #[test]
    fn merge_in_progress_keeps_polling_a_finished_job() {
        let mut job = job(
            "agent-1",
            "Fix the flaky test",
            AgentJobState::Done { commits: vec![] },
        );
        let state = CoderState {
            selected: Some("agent-1".to_owned()),
            jobs: vec![job.clone()],
            ..CoderState::default()
        };
        assert!(!state.job_is_live(&job), "a finished job is idle");
        // The merge loop keeps working after the turn reported Done; the UI must
        // keep polling so it observes the conflict-fix turn or the merge result.
        job.merge_in_progress = true;
        assert!(state.job_is_live(&job));
        job.merge_in_progress = false;
        job.merged = true;
        assert!(!state.job_is_live(&job));
    }

    #[test]
    fn queued_prompt_clears_transient_status() {
        let mut state = CoderState::default();
        let running = job("agent-1", "Fix the flaky test", AgentJobState::Running);
        state.apply_result(&CommandResult::AgentStarted {
            job: running.clone(),
        });
        state.starting = true;
        state.status.set_info("Sending prompt…");

        assert!(state.apply_result(&CommandResult::AgentPromptQueued { job: running }));
        assert!(state.status.is_empty());
        assert_eq!(
            state.model_log_status().as_deref(),
            Some("Agent Running · 0 prompts")
        );
    }
}
