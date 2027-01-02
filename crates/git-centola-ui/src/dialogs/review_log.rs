use eframe::egui;
use git_centola_types::{
    AgentJob, AgentJobState, AuditJob, AuditJobState, LeanTraceStep, RepoId, ReviewJob,
    ReviewJobState, ReviewPromptStep,
};

use super::review_step::{ReviewStepContent, ReviewStepDialog};
use super::{DialogAction, header_body, tokens_per_second};
use crate::agent::{context_ratio, format_clock, format_duration_ms, format_timestamp};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum LogSource {
    #[default]
    Review,
    Coder,
    Audit,
}

#[derive(Debug, Default)]
pub struct ReviewLogDialog {
    pub open: bool,
    pub job: Option<ReviewJob>,
    repo: Option<RepoId>,
    viewer: ReviewStepDialog,
    source: LogSource,
    pub status: String,
}

impl ReviewLogDialog {
    pub fn start(&mut self, job: Option<ReviewJob>) {
        self.start_with_repo(None, job);
    }

    /// Open the log for a job that may belong to a repository other than the
    /// active tab. The on-demand step request must use this repository.
    pub fn start_for_repo(&mut self, repo: RepoId, job: Option<ReviewJob>) {
        self.start_with_repo(Some(repo), job);
    }

    /// Open the model log for a coding-agent job. Agent prompts are already
    /// loaded in the panel, so the log renders without extra backend requests.
    pub fn start_coder_for_repo(
        &mut self,
        repo: RepoId,
        job: &AgentJob,
        prompts: Vec<ReviewPromptStep>,
    ) {
        self.start_with_repo(Some(repo), Some(agent_log_job(job, prompts)));
        self.source = LogSource::Coder;
    }

    /// Open the model log for an audit job, which loads step input and output
    /// on demand from the audit log command.
    pub fn start_audit_for_repo(&mut self, repo: RepoId, job: &AuditJob) {
        self.start_with_repo(Some(repo), Some(audit_log_job(job)));
        self.source = LogSource::Audit;
    }

    fn start_with_repo(&mut self, repo: Option<RepoId>, job: Option<ReviewJob>) {
        self.open = true;
        self.repo = repo;
        self.job = job;
        self.viewer = ReviewStepDialog::default();
        self.source = LogSource::Review;
        self.status.clear();
    }

    pub fn repo(&self) -> Option<RepoId> {
        self.repo
    }

    /// Keep an open log in sync with its own job. Background updates for other
    /// jobs must not replace it while the user is reading the timeline.
    pub fn set_job(&mut self, job: ReviewJob) {
        if self.open
            && self
                .job
                .as_ref()
                .is_some_and(|current| current.id != job.id)
        {
            return;
        }
        self.job = Some(job);
    }

    pub fn set_state(&mut self, state: ReviewJobState) {
        if let Some(job) = self.job.as_mut() {
            job.state = state;
        }
    }

    /// Keep an open agent model log current with its job. Agent prompts arrive
    /// separately, so this refreshes the state and the tool-call trace; the
    /// function calls then appear in the log as the agent makes them.
    pub fn sync_agent_job(&mut self, job: &AgentJob) {
        if !(self.open && self.source == LogSource::Coder) {
            return;
        }
        let Some(current) = self.job.as_mut() else {
            return;
        };
        if current.id != job.id {
            return;
        }
        current.state = agent_review_state(&job.state);
        current.error = job.error.clone();
        current.trace = agent_trace(&job.trace);
        current.context_usage = job.context_usage;
        current.llm_duration_ms = prompt_duration_ms(&current.prompts);
    }

    /// Append an agent prompt that was journaled after the log was opened,
    /// keeping one row per step as the session loads the journal lazily.
    pub fn sync_agent_prompt(&mut self, job_id: &str, prompt: &ReviewPromptStep) {
        if !(self.open && self.source == LogSource::Coder) {
            return;
        }
        let Some(current) = self.job.as_mut() else {
            return;
        };
        if current.id != job_id
            || current
                .prompts
                .iter()
                .any(|existing| existing.step == prompt.step)
        {
            return;
        }
        let mut prompt = prompt.clone();
        prompt.batch_index = prompt.batch_index.saturating_add(1);
        current.prompts.push(prompt);
        current.llm_duration_ms = prompt_duration_ms(&current.prompts);
    }

    /// Keep an open audit model log current with its job as batches, prompts
    /// and tool calls are appended by status updates.
    pub fn sync_audit_job(&mut self, job: &AuditJob) {
        if !(self.open && self.source == LogSource::Audit) {
            return;
        }
        let Some(current) = self.job.as_mut() else {
            return;
        };
        if current.id != job.id {
            return;
        }
        let updated = audit_log_job(job);
        current.state = updated.state;
        current.batch_index = updated.batch_index;
        current.batch_total = updated.batch_total;
        current.batch_step = updated.batch_step;
        current.trace = updated.trace;
        current.prompts = updated.prompts;
        current.llm_duration_ms = updated.llm_duration_ms;
        current.error = updated.error;
        current.stalled_batch = updated.stalled_batch;
        current.context_usage = updated.context_usage;
    }

    /// Store the fetched tool call when it belongs to the open viewer.
    pub fn load_trace(&mut self, job_id: &str, trace: git_centola_types::ReviewTraceStep) {
        if self.viewer.load_trace(job_id, trace) {
            self.status.clear();
        }
    }

    pub fn load(&mut self, prompt: ReviewPromptStep) {
        let loaded = self
            .job
            .as_ref()
            .is_some_and(|job| self.viewer.load(&job.id, prompt));
        if loaded {
            self.status.clear();
        }
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        self.viewer.fail(message);
    }

    pub fn exported(&mut self, path: &std::path::Path, bytes: u64) {
        self.status = format!("Saved model log ({bytes} bytes) to {}", path.display());
    }

    pub fn fail_export(&mut self, message: impl Into<String>) {
        self.status = message.into();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        let actions = if self.open {
            if self.source == LogSource::Review {
                self.show_modal(ctx)
            } else {
                self.show_agent_window(ctx)
            }
        } else {
            Vec::new()
        };
        // A tool call opened from the conversation shows its own modal even
        // when the model log itself is closed.
        self.viewer.show(ctx);
        actions
    }

    /// Open a tool-call dialog from a conversation row, before the full call
    /// has been fetched.
    pub fn open_trace(&mut self, job_id: &str, trace: &LeanTraceStep) {
        self.viewer
            .open_trace_stub(job_id, trace, ReviewStepContent::ToolCall);
    }

    pub fn viewer_open(&self) -> bool {
        self.viewer.is_open()
    }

    fn show_modal(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        let mut actions = Vec::new();
        let mut close = false;
        let content = ctx.content_rect();
        let width = (content.width() - 64.0).clamp(480.0, 1440.0);
        let body_height = (content.height() - 220.0).clamp(200.0, 760.0);
        let mut viewer = std::mem::take(&mut self.viewer);
        let job = self.job.as_ref();
        let status = self.status.as_str();
        let response = super::show_modal(ctx, egui::Id::unique("review-log-dialog"), |ui| {
            ui.set_width(width);
            close = header_body(ui, "Model log", &log_subtitle(job));
            let Some(job) = job else {
                ui.weak("No review job selected.");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                return;
            };
            show_model_log_body(
                ui,
                job,
                &mut viewer,
                &mut actions,
                body_height,
                LogSource::Review,
            );
            ui.add_space(8.0);
            super::footer_bar(ui, status, |ui| {
                if ui.button("Close").clicked() {
                    close = true;
                }
                if ui
                    .button("Download")
                    .on_hover_text(
                        "Save the full model log as JSON so another model can diagnose it",
                    )
                    .clicked()
                {
                    actions.push(DialogAction::ExportReviewLog {
                        job_id: job.id.clone(),
                        suggested_name: export_file_name(job),
                    });
                }
            });
        });
        self.viewer = viewer;
        if close || response.should_close() {
            self.open = false;
            self.viewer.close();
        }
        actions
    }

    /// Agent logs open as their own window so they can stay open beside the
    /// agent session instead of covering it like a modal dialog.
    fn show_agent_window(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        let mut actions = Vec::new();
        let mut close = false;
        let content = ctx.content_rect();
        let default_size = egui::vec2(
            (content.width() - 80.0).clamp(560.0, 1280.0),
            (content.height() - 120.0).clamp(280.0, 760.0),
        );
        let mut viewer = std::mem::take(&mut self.viewer);
        let job = self.job.as_ref();
        let status = self.status.as_str();
        let window = egui::Window::new("model-log")
            .id(egui::Id::unique("model-log-window"))
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .order(egui::Order::Foreground)
            .default_size(default_size)
            .default_pos(content.center() - default_size * 0.5)
            .min_size(egui::vec2(480.0, 260.0))
            .show(ctx, |ui| {
                close = header_body(ui, "Model log", &log_subtitle(job));
                let Some(job) = job else {
                    ui.weak("No job selected.");
                    return;
                };
                let body_height = (ui.available_height() - 56.0).max(120.0);
                show_model_log_body(ui, job, &mut viewer, &mut actions, body_height, self.source);
                ui.add_space(8.0);
                super::footer_bar(ui, status, |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                    if ui
                        .button("Download")
                        .on_hover_text(
                            "Save the full model log as JSON so another model can diagnose it",
                        )
                        .clicked()
                    {
                        match self.source {
                            LogSource::Coder => actions.push(DialogAction::ExportAgentLog {
                                job_id: job.id.clone(),
                                suggested_name: export_file_name(job),
                            }),
                            LogSource::Audit => actions.push(DialogAction::ExportAuditLog {
                                job_id: job.id.clone(),
                                suggested_name: export_file_name(job),
                            }),
                            LogSource::Review => {}
                        }
                    }
                });
            });
        self.viewer = viewer;
        if close || window.is_none() {
            self.open = false;
            self.viewer.close();
        }
        actions
    }
}

fn log_subtitle(job: Option<&ReviewJob>) -> String {
    job.map(|job| {
        let (input_tokens, output_tokens) =
            job.prompts
                .iter()
                .fold((0u64, 0u64), |(input, output), prompt| {
                    (
                        input + u64::from(prompt.prompt_tokens.unwrap_or(0)),
                        output + u64::from(prompt.completion_tokens.unwrap_or(0)),
                    )
                });
        let mut subtitle = format!(
            "{} prompts · {} tool calls · batch {} / {} · input {} · output {}",
            job.prompts.len(),
            job.trace.len(),
            job.batch_index.max(1),
            job.batch_total.max(1),
            crate::agent::format_token_millions(input_tokens),
            crate::agent::format_token_millions(output_tokens)
        );
        if let Some(rate) = tokens_per_second(output_tokens, job.llm_duration_ms) {
            subtitle.push_str(&format!(" · {rate:.1} tok/s"));
        }
        let total_duration_ms = total_duration_ms(job);
        if total_duration_ms > 0 {
            subtitle.push_str(&format!(
                " · total {}",
                format_duration_ms(total_duration_ms)
            ));
        }
        subtitle
    })
    .unwrap_or_default()
}

fn show_model_log_body(
    ui: &mut egui::Ui,
    job: &ReviewJob,
    viewer: &mut ReviewStepDialog,
    actions: &mut Vec<DialogAction>,
    body_height: f32,
    source: LogSource,
) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), body_height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            egui::ScrollArea::vertical()
                .id_salt("model-log-timeline")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    show_log(ui, job, viewer, actions, source);
                });
        },
    );
}

fn show_log(
    ui: &mut egui::Ui,
    job: &ReviewJob,
    viewer: &mut ReviewStepDialog,
    actions: &mut Vec<DialogAction>,
    source: LogSource,
) {
    if job.prompts.is_empty() && job.trace.is_empty() {
        ui.weak("Nothing logged yet.");
        return;
    }

    let columns = ReviewLogColumns::for_width(ui.available_width());
    let row_height = ui.spacing().interact_size.y.max(28.0);
    show_log_header(ui, &columns, row_height);

    let mut entries: Vec<(u32, u32, u8, usize, bool)> = Vec::new();
    for (index, prompt) in job.prompts.iter().enumerate() {
        entries.push((prompt.batch_index, prompt.step, 0, index, true));
    }
    for (index, trace) in job.trace.iter().enumerate() {
        entries.push((trace.batch_index, trace.step, 1, index, false));
    }
    entries.sort_by_key(|(batch, step, order, _, _)| (*batch, *step, *order));

    let mut current_batch = None;
    for (row_index, (batch, _, _, index, is_prompt)) in entries.into_iter().enumerate() {
        if current_batch != Some(batch) {
            if current_batch.is_some() {
                ui.add_space(8.0);
            }
            show_batch_header(ui, job, batch);
            current_batch = Some(batch);
        }
        let striped = row_index % 2 == 1;
        if is_prompt {
            show_prompt(
                ui, job, index, viewer, actions, &columns, row_height, striped, source,
            );
        } else {
            let has_output = job.trace[index].has_output;
            show_trace(
                ui,
                job,
                &job.trace[index],
                viewer,
                actions,
                &columns,
                row_height,
                striped,
                source,
                has_output,
            );
        }
    }
}

struct ReviewLogColumns {
    step: f32,
    kind: f32,
    input: f32,
    output: f32,
    context: f32,
    start: f32,
    time: f32,
    actions: f32,
    resume: f32,
}

impl ReviewLogColumns {
    fn for_width(width: f32) -> Self {
        let spacing = crate::agent::TABLE_SPACING * 8.0;
        // Input/Output have their own actions column and Resume gets a separate
        // one so the three buttons never compete for the same space. The kind
        // column absorbs whatever is left.
        let fixed = [40.0_f32, 72.0, 78.0, 84.0, 84.0, 72.0, 110.0, 136.0];
        let fixed_width: f32 = fixed.iter().sum();
        let kind_min = 60.0;
        let scale = ((width - spacing - kind_min) / fixed_width).clamp(0.0, 1.0);
        let kind = (width - spacing - fixed_width * scale).max(kind_min);
        Self {
            step: fixed[0] * scale,
            kind,
            input: fixed[1] * scale,
            output: fixed[2] * scale,
            context: fixed[3] * scale,
            start: fixed[4] * scale,
            time: fixed[5] * scale,
            actions: fixed[6] * scale,
            resume: fixed[7] * scale,
        }
    }
}

fn show_log_header(ui: &mut egui::Ui, columns: &ReviewLogColumns, height: f32) {
    let response = crate::agent::table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width, align_right) in [
            ("Step", columns.step, false),
            ("Kind", columns.kind, false),
            ("Input tok", columns.input, true),
            ("Output tok", columns.output, true),
            ("Context", columns.context, true),
            ("Start", columns.start, true),
            ("Time", columns.time, true),
            ("Actions", columns.actions, false),
            ("Resume", columns.resume, false),
        ] {
            let text = egui::RichText::new(label).strong();
            if align_right {
                crate::agent::table_cell_right(row, width, height, text);
            } else {
                crate::agent::table_cell(row, width, height, text);
            }
        }
    });
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom(),
        egui::Stroke::new(1.0, crate::theme::active_palette(ui).border),
    );
}

fn show_batch_header(ui: &mut egui::Ui, job: &ReviewJob, batch: u32) {
    let steps = job
        .prompts
        .iter()
        .filter(|prompt| prompt.batch_index == batch)
        .count();
    let tools = job
        .trace
        .iter()
        .filter(|trace| trace.batch_index == batch)
        .count();
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("Batch {} / {}", batch, job.batch_total.max(1)));
        ui.weak(format!(
            "{steps} prompt{}",
            if steps == 1 { "" } else { "s" }
        ));
        if tools > 0 {
            ui.weak(format!(
                "{tools} tool call{}",
                if tools == 1 { "" } else { "s" }
            ));
        }
    });
    ui.separator();
}

#[allow(clippy::too_many_arguments)]
fn show_prompt(
    ui: &mut egui::Ui,
    job: &ReviewJob,
    index: usize,
    viewer: &mut ReviewStepDialog,
    actions: &mut Vec<DialogAction>,
    columns: &ReviewLogColumns,
    row_height: f32,
    striped: bool,
    source: LogSource,
) {
    let prompt = &job.prompts[index];
    let token = |value: Option<u32>| {
        value
            .map(|value| {
                if prompt.usage_estimated {
                    format!("~{value}")
                } else {
                    value.to_string()
                }
            })
            .unwrap_or_default()
    };
    let input_tokens = token(prompt.prompt_tokens);
    let output_tokens = token(prompt.completion_tokens);
    let context = job
        .context_usage
        .as_ref()
        .filter(|usage| usage.window > 0)
        .and_then(|usage| {
            let input = prompt.prompt_tokens?;
            let tokens = input.saturating_add(prompt.completion_tokens.unwrap_or(0));
            Some(context_ratio(tokens, usage.window, prompt.usage_estimated))
        })
        .unwrap_or_default();
    let time = format_duration_ms(prompt.duration_ms);
    let start = format_clock(prompt.started_at_ms);
    let start_tooltip = format_timestamp(prompt.started_at_ms);
    let can_resume = matches!(source, LogSource::Review | LogSource::Audit)
        && matches!(
            job.state,
            ReviewJobState::Paused | ReviewJobState::Error | ReviewJobState::Cancelled
        );
    crate::agent::table_row(
        ui,
        row_height,
        striped,
        false,
        egui::Sense::hover(),
        |row| {
            crate::agent::table_cell(
                row,
                columns.step,
                row_height,
                egui::RichText::new(prompt.step.to_string()),
            );
            let kind_text = if prompt.error.is_some() {
                egui::RichText::new("Failed").strong()
            } else {
                egui::RichText::new("Model").strong()
            };
            if let Some(error) = &prompt.error {
                crate::agent::table_cell_with_tooltip(
                    row,
                    columns.kind,
                    row_height,
                    kind_text,
                    error.clone(),
                );
            } else {
                crate::agent::table_cell(row, columns.kind, row_height, kind_text);
            }
            crate::agent::table_cell_right(
                row,
                columns.input,
                row_height,
                egui::RichText::new(input_tokens),
            );
            crate::agent::table_cell_right(
                row,
                columns.output,
                row_height,
                egui::RichText::new(output_tokens),
            );
            crate::agent::table_cell_right(
                row,
                columns.context,
                row_height,
                egui::RichText::new(context),
            );
            crate::agent::table_cell_right_with_tooltip(
                row,
                columns.start,
                row_height,
                egui::RichText::new(start),
                start_tooltip,
            );
            crate::agent::table_cell_right(
                row,
                columns.time,
                row_height,
                egui::RichText::new(time),
            );
            crate::agent::table_actions(row, columns.actions, row_height, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding = egui::vec2(6.0, 4.0);
                if ui
                    .small_button("Input")
                    .on_hover_text("Show model input")
                    .clicked()
                {
                    open_step(
                        viewer,
                        job,
                        index,
                        prompt,
                        ReviewStepContent::Input,
                        actions,
                        source,
                    );
                }
                if (!prompt.segments.is_empty() || prompt.error.is_some())
                    && ui
                        .small_button("Output")
                        .on_hover_text("Show model output")
                        .clicked()
                {
                    open_step(
                        viewer,
                        job,
                        index,
                        prompt,
                        ReviewStepContent::Output,
                        actions,
                        source,
                    );
                }
            });
            crate::agent::table_actions(row, columns.resume, row_height, |ui| {
                ui.spacing_mut().button_padding = egui::vec2(6.0, 4.0);
                if can_resume && ui.small_button("Resume from here").clicked() {
                    match source {
                        LogSource::Review => actions.push(DialogAction::ResumeReviewAtStep {
                            job_id: job.id.clone(),
                            index,
                        }),
                        LogSource::Audit => actions.push(DialogAction::ResumeAuditAtStep {
                            job_id: job.id.clone(),
                            index,
                        }),
                        LogSource::Coder => {}
                    }
                }
            });
        },
    );
}

fn open_step(
    viewer: &mut ReviewStepDialog,
    job: &ReviewJob,
    index: usize,
    prompt: &ReviewPromptStep,
    content: ReviewStepContent,
    actions: &mut Vec<DialogAction>,
    source: LogSource,
) {
    match source {
        LogSource::Coder => viewer.open_loaded(&job.id, prompt, content),
        LogSource::Review => {
            viewer.open(&job.id, prompt, content);
            actions.push(DialogAction::ReviewLog {
                job_id: job.id.clone(),
                index,
            });
        }
        LogSource::Audit => {
            viewer.open(&job.id, prompt, content);
            actions.push(DialogAction::AuditLog {
                job_id: job.id.clone(),
                index,
            });
        }
    }
}

/// Present an agent job through the same model-log view as a review job. Agent
/// prompts have no batches, so they are logged as one batch.
fn agent_log_job(job: &AgentJob, mut prompts: Vec<ReviewPromptStep>) -> ReviewJob {
    for prompt in &mut prompts {
        prompt.batch_index = prompt.batch_index.saturating_add(1);
    }
    let llm_duration_ms = prompt_duration_ms(&prompts);
    ReviewJob {
        id: job.id.clone(),
        instructions: String::new(),
        state: agent_review_state(&job.state),
        batch_index: 1,
        batch_total: 1,
        batch_step: 0,
        trace: agent_trace(&job.trace),
        prompts,
        llm_duration_ms,
        comments: Vec::new(),
        error: job.error.clone(),
        stalled_batch: None,
        context_usage: job.context_usage,
    }
}

/// Present an audit job through the same model-log view as a review job.
/// Audit prompts and traces already use the reviewer's one-based batches.
fn audit_log_job(job: &AuditJob) -> ReviewJob {
    ReviewJob {
        id: job.id.clone(),
        instructions: job.instructions.clone(),
        state: audit_review_state(job.state),
        batch_index: job.batch_index.max(1),
        batch_total: job.batch_total.max(1),
        batch_step: job.batch_step,
        trace: job.trace.clone(),
        prompts: job.prompts.clone(),
        llm_duration_ms: job.llm_duration_ms,
        comments: Vec::new(),
        error: job.error.clone(),
        stalled_batch: job.stalled_batch,
        context_usage: job.context_usage,
    }
}

fn audit_review_state(state: AuditJobState) -> ReviewJobState {
    match state {
        AuditJobState::Running => ReviewJobState::Running,
        AuditJobState::Paused => ReviewJobState::Paused,
        AuditJobState::Done => ReviewJobState::Done,
        AuditJobState::Error => ReviewJobState::Error,
        AuditJobState::Cancelled => ReviewJobState::Cancelled,
    }
}

/// Map an agent state onto the model log's review states.
fn agent_review_state(state: &AgentJobState) -> ReviewJobState {
    match state {
        AgentJobState::Running | AgentJobState::AwaitingInput { .. } => ReviewJobState::Running,
        AgentJobState::Done { .. } => ReviewJobState::Done,
        AgentJobState::Paused { .. } => ReviewJobState::Paused,
        AgentJobState::Cancelled { .. } => ReviewJobState::Cancelled,
        AgentJobState::Failed { .. } => ReviewJobState::Error,
    }
}

/// Agent traces carry batch 0; the model log renders them in its single batch.
fn agent_trace(trace: &[LeanTraceStep]) -> Vec<LeanTraceStep> {
    trace
        .iter()
        .cloned()
        .map(|mut trace| {
            trace.batch_index = trace.batch_index.saturating_add(1);
            trace
        })
        .collect()
}

fn prompt_duration_ms(prompts: &[ReviewPromptStep]) -> u64 {
    prompts
        .iter()
        .map(|prompt| prompt.duration_ms)
        .fold(0u64, u64::saturating_add)
}

/// Default file name for an exported model log. Job ids are generated, but
/// sanitize anyway so a hand-edited session cannot inject path separators.
fn export_file_name(job: &ReviewJob) -> String {
    let id: String = job
        .id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect();
    if id.is_empty() {
        "centola-model-log.json".to_owned()
    } else {
        format!("centola-model-log-{id}.json")
    }
}

fn total_duration_ms(job: &ReviewJob) -> u64 {
    job.prompts
        .iter()
        .map(|prompt| prompt.duration_ms)
        .chain(job.trace.iter().map(|trace| trace.duration_ms))
        .fold(0u64, u64::saturating_add)
}

/// Draw the function name with the argument that identifies the call beside it,
/// so a tool call is recognizable without opening its input.
fn show_trace_kind(row: &mut egui::Ui, width: f32, height: f32, trace: &LeanTraceStep) {
    row.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, height));
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add(
                egui::Label::new(egui::RichText::new(&trace.tool).strong())
                    .truncate()
                    .selectable(false),
            );
            if let Some(argument) = trace.arg.as_deref() {
                ui.add(
                    egui::Label::new(egui::RichText::new(argument).weak())
                        .truncate()
                        .selectable(false),
                );
            }
        },
    );
}

/// Ask the app to fetch the full input and output of one tool call.
fn push_trace_action(
    actions: &mut Vec<DialogAction>,
    source: LogSource,
    job: &ReviewJob,
    trace: &LeanTraceStep,
) {
    let index = trace.index;
    match source {
        LogSource::Review => actions.push(DialogAction::ReviewTrace {
            job_id: job.id.clone(),
            index,
        }),
        LogSource::Audit => actions.push(DialogAction::AuditTrace {
            job_id: job.id.clone(),
            index,
        }),
        LogSource::Coder => actions.push(DialogAction::AgentTrace {
            job_id: job.id.clone(),
            index,
        }),
    }
}

/// The arguments that identify each tool call, in the order they should be
/// tried. This comes from the tool schema rather than serde's field order, so a
/// `read_file` call always shows `path` even when other fields serialize first.
///
/// Kept for tests that exercise the caption rules; the caption itself is now
/// computed by the agent and carried on the lean trace step.
#[cfg(test)]
pub(crate) fn trace_argument_value(tool: &str, args: &serde_json::Value) -> Option<String> {
    git_centola_types::trace_argument_value(tool, args)
}

#[allow(clippy::too_many_arguments)]
fn show_trace(
    ui: &mut egui::Ui,
    job: &ReviewJob,
    trace: &LeanTraceStep,
    viewer: &mut ReviewStepDialog,
    actions: &mut Vec<DialogAction>,
    columns: &ReviewLogColumns,
    row_height: f32,
    striped: bool,
    source: LogSource,
    has_output: bool,
) {
    let time = format_duration_ms(trace.duration_ms);
    let start = format_clock(trace.started_at_ms);
    let start_tooltip = format_timestamp(trace.started_at_ms);
    crate::agent::table_row(
        ui,
        row_height,
        striped,
        false,
        egui::Sense::hover(),
        |row| {
            // Tool calls belong to the model step directly above them; leave the
            // step/batch field empty instead of repeating it on every call.
            crate::agent::table_cell(row, columns.step, row_height, egui::RichText::new(""));
            show_trace_kind(row, columns.kind, row_height, trace);
            crate::agent::table_cell_right(row, columns.input, row_height, egui::RichText::new(""));
            crate::agent::table_cell_right(
                row,
                columns.output,
                row_height,
                egui::RichText::new(""),
            );
            crate::agent::table_cell_right(
                row,
                columns.context,
                row_height,
                egui::RichText::new(""),
            );
            crate::agent::table_cell_right_with_tooltip(
                row,
                columns.start,
                row_height,
                egui::RichText::new(start),
                start_tooltip,
            );
            crate::agent::table_cell_right(
                row,
                columns.time,
                row_height,
                egui::RichText::new(time),
            );
            crate::agent::table_actions(row, columns.actions, row_height, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding = egui::vec2(6.0, 4.0);
                if ui
                    .small_button("Input")
                    .on_hover_text("Show function call input")
                    .clicked()
                {
                    viewer.open_trace_stub(&job.id, trace, ReviewStepContent::Input);
                    push_trace_action(actions, source, job, trace);
                }
                if has_output
                    && ui
                        .small_button("Output")
                        .on_hover_text("Show function call output")
                        .clicked()
                {
                    viewer.open_trace_stub(&job.id, trace, ReviewStepContent::Output);
                    push_trace_action(actions, source, job, trace);
                }
            });
            crate::agent::table_cell(row, columns.resume, row_height, egui::RichText::new(""));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: &str) -> ReviewJob {
        ReviewJob {
            id: id.to_owned(),
            instructions: String::new(),
            state: ReviewJobState::Error,
            batch_index: 1,
            batch_total: 1,
            batch_step: 0,
            trace: Vec::new(),
            prompts: Vec::new(),
            llm_duration_ms: 0,
            comments: Vec::new(),
            error: None,
            stalled_batch: None,
            context_usage: None,
        }
    }

    #[test]
    fn audit_jobs_render_and_sync_in_the_model_log() {
        let mut job = git_centola_types::AuditJob {
            id: "audit-1".to_owned(),
            instructions: "audit".to_owned(),
            scope: git_centola_types::AuditScope::Repository {
                rev: "HEAD".to_owned(),
            },
            state: AuditJobState::Running,
            batch_index: 1,
            batch_total: 2,
            batch_step: 0,
            trace: Vec::new(),
            prompts: vec![ReviewPromptStep {
                batch_index: 1,
                step: 1,
                text: "step 1".to_owned(),
                chars: 6,
                truncated: false,
                duration_ms: 100,
                started_at_ms: 0,
                prompt_tokens: None,
                completion_tokens: None,
                usage_estimated: false,
                nudges: 0,
                segments: Vec::new(),
                error: None,
            }],
            findings: Vec::new(),
            llm_duration_ms: 100,
            error: None,
            stalled_batch: None,
            context_usage: None,
        };
        let mut dialog = ReviewLogDialog::default();
        dialog.start_audit_for_repo(RepoId(1), &job);
        let logged = dialog.job.as_ref().expect("open log");
        assert_eq!(logged.id, "audit-1");
        assert_eq!(logged.state, ReviewJobState::Running);
        assert_eq!(logged.batch_total, 2);
        assert_eq!(logged.prompts.len(), 1);

        job.state = AuditJobState::Done;
        job.batch_index = 2;
        job.trace.push(LeanTraceStep {
            index: 0,
            batch_index: 2,
            step: 1,
            tool: "read_file".to_owned(),
            arg: Some("src/lib.rs".to_owned()),
            duration_ms: 2,
            started_at_ms: 0,
            has_output: true,
        });
        job.prompts.push(ReviewPromptStep {
            batch_index: 2,
            step: 1,
            text: "step 2".to_owned(),
            chars: 6,
            truncated: false,
            duration_ms: 50,
            started_at_ms: 0,
            prompt_tokens: None,
            completion_tokens: None,
            usage_estimated: false,
            nudges: 0,
            segments: Vec::new(),
            error: None,
        });
        dialog.sync_audit_job(&job);
        let logged = dialog.job.as_ref().expect("open log");
        assert_eq!(logged.state, ReviewJobState::Done);
        assert_eq!(logged.batch_index, 2);
        assert_eq!(logged.trace.len(), 1);
        assert_eq!(logged.trace[0].tool, "read_file");
        assert_eq!(logged.prompts.len(), 2);
        assert_eq!(logged.llm_duration_ms, 100);
    }

    #[test]
    fn agent_jobs_render_as_one_batch_in_the_model_log() {
        let job = AgentJob {
            id: "agent-1".to_owned(),
            title: String::new(),
            mode: git_centola_types::AgentTaskMode::Build,
            state: AgentJobState::Done {
                commits: Vec::new(),
            },
            todos: Vec::new(),
            commits: Vec::new(),
            resumable: false,
            prompt_count: 2,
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
        };
        let prompt = |step: u32, duration_ms: u64| ReviewPromptStep {
            batch_index: 0,
            step,
            text: format!("step {step}"),
            chars: 6,
            truncated: false,
            duration_ms,
            started_at_ms: 1_704_067_200_000 + u64::from(step) * 10_000,
            prompt_tokens: None,
            completion_tokens: None,
            usage_estimated: false,
            nudges: 0,
            segments: Vec::new(),
            error: None,
        };
        let review = agent_log_job(&job, vec![prompt(1, 100), prompt(2, 250)]);
        assert_eq!(review.id, "agent-1");
        assert_eq!(review.state, ReviewJobState::Done);
        assert_eq!(review.batch_total, 1);
        assert!(review.prompts.iter().all(|prompt| prompt.batch_index == 1));
        assert_eq!(review.llm_duration_ms, 350);
    }

    #[test]
    fn agent_model_log_syncs_function_calls_and_late_prompts() {
        let job = AgentJob {
            id: "agent-1".to_owned(),
            title: String::new(),
            mode: git_centola_types::AgentTaskMode::Build,
            state: AgentJobState::Running,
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
        };
        let mut dialog = ReviewLogDialog::default();
        dialog.start_coder_for_repo(RepoId(1), &job, Vec::new());

        let mut updated = job.clone();
        updated.trace.push(LeanTraceStep {
            index: 0,
            batch_index: 0,
            step: 1,
            tool: "read_file".to_owned(),
            arg: Some("src/lib.rs".to_owned()),
            duration_ms: 2,
            started_at_ms: 0,
            has_output: true,
        });
        dialog.sync_agent_job(&updated);
        let logged = dialog.job.as_ref().expect("open log");
        assert_eq!(logged.trace.len(), 1);
        assert_eq!(logged.trace[0].tool, "read_file");
        assert_eq!(logged.trace[0].batch_index, 1);

        let prompt = ReviewPromptStep {
            batch_index: 0,
            step: 1,
            text: "step 1".to_owned(),
            chars: 6,
            truncated: false,
            duration_ms: 30,
            started_at_ms: 0,
            prompt_tokens: None,
            completion_tokens: None,
            usage_estimated: false,
            nudges: 0,
            segments: Vec::new(),
            error: None,
        };
        dialog.sync_agent_prompt("agent-1", &prompt);
        dialog.sync_agent_prompt("agent-1", &prompt);
        let logged = dialog.job.as_ref().expect("open log");
        assert_eq!(logged.prompts.len(), 1);
        assert_eq!(logged.prompts[0].batch_index, 1);
        assert_eq!(logged.llm_duration_ms, 30);
    }

    #[test]
    fn agent_and_audit_logs_keep_the_context_window() {
        let usage = git_centola_types::ContextUsage {
            tokens: Some(12_345),
            window: 128_000,
            estimated: false,
            input_tokens: None,
            output_tokens: None,
        };
        let agent = AgentJob {
            id: "agent-1".to_owned(),
            title: String::new(),
            mode: git_centola_types::AgentTaskMode::Build,
            state: AgentJobState::Running,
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
            context_usage: Some(usage),
            merged: false,
            live: false,
            main_worktree: false,
            merge_on_finish: false,
            merge_in_progress: false,
            vnc_port: None,
        };
        let review = agent_log_job(&agent, Vec::new());
        assert_eq!(review.context_usage, Some(usage));

        let mut updated = agent.clone();
        updated.context_usage = Some(git_centola_types::ContextUsage {
            tokens: Some(2_500),
            window: 8_192,
            estimated: false,
            input_tokens: None,
            output_tokens: None,
        });
        let mut dialog = ReviewLogDialog::default();
        dialog.start_coder_for_repo(RepoId(1), &agent, Vec::new());
        dialog.sync_agent_job(&updated);
        assert_eq!(
            dialog.job.as_ref().and_then(|job| job.context_usage),
            updated.context_usage
        );

        let audit = AuditJob {
            id: "audit-1".to_owned(),
            instructions: String::new(),
            scope: git_centola_types::AuditScope::Repository {
                rev: "HEAD".to_owned(),
            },
            state: AuditJobState::Done,
            batch_index: 1,
            batch_total: 1,
            batch_step: 0,
            trace: Vec::new(),
            prompts: Vec::new(),
            findings: Vec::new(),
            llm_duration_ms: 0,
            error: None,
            stalled_batch: None,
            context_usage: Some(usage),
        };
        assert_eq!(audit_log_job(&audit).context_usage, Some(usage));
        let mut dialog = ReviewLogDialog::default();
        dialog.start_audit_for_repo(RepoId(1), &audit);
        let mut updated_audit = audit;
        updated_audit.context_usage = Some(git_centola_types::ContextUsage {
            tokens: Some(2_500),
            window: 8_192,
            estimated: false,
            input_tokens: None,
            output_tokens: None,
        });
        dialog.sync_audit_job(&updated_audit);
        assert_eq!(
            dialog.job.as_ref().and_then(|job| job.context_usage),
            updated_audit.context_usage
        );
    }

    #[test]
    fn export_file_name_sanitizes_the_job_id() {
        assert_eq!(
            export_file_name(&job("abc-123")),
            "centola-model-log-abc-123.json"
        );
        let sanitized = export_file_name(&job("../etc/passwd"));
        assert!(!sanitized.contains('/'));
        assert!(sanitized.ends_with(".json"));
        assert_eq!(export_file_name(&job("")), "centola-model-log.json");
    }

    #[test]
    fn trace_argument_value_uses_the_argument_that_identifies_the_call() {
        assert_eq!(
            trace_argument_value(
                "read_file",
                &serde_json::json!({ "startLine": 3, "path": "src/lib.rs", "ref": "main" })
            ),
            Some("src/lib.rs".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "list_files",
                &serde_json::json!({ "pattern": "src/**/*.rs" })
            ),
            Some("src/**/*.rs".to_owned())
        );
        assert_eq!(
            trace_argument_value("list_files", &serde_json::json!({ "ref": "main" })),
            Some("main".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "search_code",
                &serde_json::json!({ "glob": "src/**", "pattern": "todo" })
            ),
            Some("todo".to_owned())
        );
        assert_eq!(
            trace_argument_value("git_log", &serde_json::json!({ "max": 5, "path": "src" })),
            Some("src".to_owned())
        );
        assert_eq!(
            trace_argument_value("git_log", &serde_json::json!({ "max": 5 })),
            Some("5".to_owned())
        );
        assert_eq!(
            trace_argument_value("show_commit", &serde_json::json!({ "sha": "abc123" })),
            Some("abc123".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "add_comment",
                &serde_json::json!({ "body": "looks wrong", "filePath": "src/lib.rs" })
            ),
            Some("src/lib.rs".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "firecrawl_search",
                &serde_json::json!({ "limit": 5, "query": "rust egui" })
            ),
            Some("rust egui".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "firecrawl_search",
                &serde_json::json!({ "query": "rust egui", "limit": 8 })
            ),
            Some("rust egui".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "firecrawl_scrape",
                &serde_json::json!({
                    "formats": ["markdown"],
                    "onlyMainContent": true,
                    "url": "https://example.com/docs"
                })
            ),
            Some("https://example.com/docs".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "firecrawl_extract",
                &serde_json::json!({ "prompt": "pricing", "url": "https://example.com/pricing" })
            ),
            Some("https://example.com/pricing".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "browser_run",
                &serde_json::json!({ "url": "http://localhost:3000", "screenshot": true })
            ),
            Some("http://localhost:3000".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "firecrawl_extract",
                &serde_json::json!({
                    "prompt": "pricing",
                    "urls": ["https://example.com/a", "https://example.com/b"]
                })
            ),
            Some(r#"["https://example.com/a","https://example.com/b"]"#.to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "firecrawl_extract",
                &serde_json::json!({ "prompt": "pricing details" })
            ),
            Some("pricing details".to_owned())
        );
        assert_eq!(
            trace_argument_value("finish_batch", &serde_json::json!({})),
            None
        );
        assert_eq!(
            trace_argument_value(
                "finish",
                &serde_json::json!({ "summary": "# Plan\n- step" })
            ),
            None
        );
    }

    #[test]
    fn trace_argument_value_falls_back_for_unknown_or_unexpected_input() {
        assert_eq!(
            trace_argument_value(
                "unknown_tool",
                &serde_json::json!({ "first": "value", "second": 2 })
            ),
            Some("value".to_owned())
        );
        assert_eq!(
            trace_argument_value(
                "add_comment",
                &serde_json::json!({ "body": "line one\nline two" })
            ),
            Some("line one line two".to_owned())
        );
        assert_eq!(
            trace_argument_value("read_file", &serde_json::json!({})),
            None
        );
        assert_eq!(
            trace_argument_value("read_file", &serde_json::json!(null)),
            None
        );
    }

    #[test]
    fn total_duration_sums_prompts_and_tool_calls() {
        let mut job = job("abc");
        job.prompts.push(ReviewPromptStep {
            batch_index: 1,
            step: 1,
            text: String::new(),
            chars: 0,
            truncated: false,
            duration_ms: 1500,
            started_at_ms: 0,
            prompt_tokens: None,
            completion_tokens: None,
            usage_estimated: false,
            nudges: 0,
            segments: Vec::new(),
            error: None,
        });
        job.prompts.push(ReviewPromptStep {
            batch_index: 1,
            step: 2,
            text: String::new(),
            chars: 0,
            truncated: false,
            duration_ms: 2500,
            started_at_ms: 0,
            prompt_tokens: None,
            completion_tokens: None,
            usage_estimated: false,
            nudges: 0,
            segments: Vec::new(),
            error: None,
        });
        job.trace.push(LeanTraceStep {
            index: 0,
            batch_index: 1,
            step: 3,
            tool: "read_file".to_owned(),
            arg: None,
            duration_ms: 500,
            started_at_ms: 0,
            has_output: false,
        });
        assert_eq!(total_duration_ms(&job), 4500);
    }

    #[test]
    fn exported_sets_a_status_message() {
        let mut dialog = ReviewLogDialog::default();
        dialog.exported(std::path::Path::new("/tmp/log.json"), 42);
        assert!(dialog.status.contains("/tmp/log.json"));
        assert!(dialog.status.contains("42"));
    }
}
