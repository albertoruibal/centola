use eframe::egui;
use git_centola_types::{ReviewJob, ReviewJobState, ReviewPromptStep, ReviewTraceStep};

use super::review_step::{ReviewStepContent, ReviewStepDialog};
use super::{DialogAction, header_body};

#[derive(Debug, Default)]
pub struct ReviewLogDialog {
    pub open: bool,
    pub job: Option<ReviewJob>,
    viewer: ReviewStepDialog,
    pub status: String,
}

impl ReviewLogDialog {
    pub fn start(&mut self, job: Option<ReviewJob>) {
        self.open = true;
        self.job = job;
        self.viewer = ReviewStepDialog::default();
        self.status.clear();
    }

    pub fn set_job(&mut self, job: ReviewJob) {
        if self.job.as_ref().map(|current| current.id.as_str()) != Some(job.id.as_str()) {
            self.viewer = ReviewStepDialog::default();
        }
        self.job = Some(job);
    }

    pub fn set_state(&mut self, state: ReviewJobState) {
        if let Some(job) = self.job.as_mut() {
            job.state = state;
        }
    }

    pub fn load(&mut self, prompt: ReviewPromptStep) {
        if let Some(job) = &self.job {
            self.viewer.load(&job.id, prompt);
        }
        self.status.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let content = ctx.content_rect();
        let width = (content.width() - 64.0).clamp(480.0, 1120.0);
        let body_height = (content.height() - 220.0).clamp(200.0, 760.0);
        let job = self.job.clone();
        let status = self.status.clone();
        let mut viewer = std::mem::take(&mut self.viewer);
        let response = super::show_modal(ctx, egui::Id::unique("review-log-dialog"), |ui| {
            ui.set_width(width);
            let subtitle = job
                .as_ref()
                .map(|job| {
                    let (input_tokens, output_tokens) =
                        job.prompts.iter().fold((0u64, 0u64), |(input, output), prompt| {
                            (
                                input + u64::from(prompt.prompt_tokens.unwrap_or(0)),
                                output + u64::from(prompt.completion_tokens.unwrap_or(0)),
                            )
                        });
                    let mut subtitle = format!(
                        "{} prompts · {} tool calls · batch {} / {} · input {input_tokens} tok · output {output_tokens} tok",
                        job.prompts.len(),
                        job.trace.len(),
                        job.batch_index.max(1),
                        job.batch_total.max(1)
                    );
                    if let Some(rate) = tokens_per_second(output_tokens, job.llm_duration_ms) {
                        subtitle.push_str(&format!(" · {rate:.1} tok/s"));
                    }
                    subtitle
                })
                .unwrap_or_default();
            close = header_body(ui, "Model log", &subtitle);
            let Some(job) = job.as_ref() else {
                ui.weak("No review job selected.");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                return;
            };
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), body_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("review-log-timeline")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            show_log(ui, job, &mut viewer, &mut actions);
                        });
                },
            );
            if !status.is_empty() {
                ui.weak(&status);
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        self.viewer = viewer;
        if close || response.should_close() {
            self.open = false;
            self.viewer.close();
        }
        self.viewer.show(ctx);
        actions
    }
}

fn show_log(
    ui: &mut egui::Ui,
    job: &ReviewJob,
    viewer: &mut ReviewStepDialog,
    actions: &mut Vec<DialogAction>,
) {
    if job.prompts.is_empty() && job.trace.is_empty() {
        ui.weak("Nothing logged yet.");
        return;
    }

    let mut entries: Vec<(u32, u32, u8, usize, bool)> = Vec::new();
    for (index, prompt) in job.prompts.iter().enumerate() {
        entries.push((prompt.batch_index, prompt.step, 0, index, true));
    }
    for (index, trace) in job.trace.iter().enumerate() {
        entries.push((trace.batch_index, trace.step, 1, index, false));
    }
    entries.sort_by_key(|(batch, step, order, _, _)| (*batch, *step, *order));

    let mut current_batch = None;
    for (batch, _, _, index, is_prompt) in entries {
        if current_batch != Some(batch) {
            if current_batch.is_some() {
                ui.add_space(10.0);
            }
            show_batch_header(ui, job, batch);
            current_batch = Some(batch);
        }
        if is_prompt {
            show_prompt(ui, job, index, viewer, actions);
        } else {
            show_trace(ui, job, &job.trace[index], viewer);
        }
    }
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

fn show_prompt(
    ui: &mut egui::Ui,
    job: &ReviewJob,
    index: usize,
    viewer: &mut ReviewStepDialog,
    actions: &mut Vec<DialogAction>,
) {
    let prompt = &job.prompts[index];
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("Step {}", prompt.step));
        ui.weak(format!("{} chars", prompt.chars));
        if prompt.truncated {
            ui.weak("truncated");
        }
        if prompt.duration_ms > 0 {
            ui.weak(format!("{} ms", prompt.duration_ms));
        }
        if let Some(tokens) = prompt.prompt_tokens {
            ui.weak(format!("input {tokens} tok"));
        }
        if let Some(tokens) = prompt.completion_tokens {
            ui.weak(format!("output {tokens} tok"));
        }
        if let Some(tokens) = prompt.completion_tokens
            && let Some(rate) = tokens_per_second(u64::from(tokens), prompt.duration_ms)
        {
            ui.weak(format!("{rate:.1} tok/s"));
        }
        if prompt.usage_estimated {
            ui.weak("estimated usage");
        }
        if prompt.nudges > 0 {
            ui.weak(format!(
                "{} nudge{}",
                prompt.nudges,
                if prompt.nudges == 1 { "" } else { "s" }
            ));
        }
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
            );
        }
        if ui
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
            );
        }
        if matches!(
            job.state,
            ReviewJobState::Paused | ReviewJobState::Error | ReviewJobState::Cancelled
        ) {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Resume from here").clicked() {
                    actions.push(DialogAction::ResumeReviewAtStep {
                        job_id: job.id.clone(),
                        index,
                    });
                }
            });
        }
    });
}

fn open_step(
    viewer: &mut ReviewStepDialog,
    job: &ReviewJob,
    index: usize,
    prompt: &ReviewPromptStep,
    content: ReviewStepContent,
    actions: &mut Vec<DialogAction>,
) {
    viewer.open(&job.id, prompt, content);
    actions.push(DialogAction::ReviewLog {
        job_id: job.id.clone(),
        index,
    });
}

fn tokens_per_second(tokens: u64, duration_ms: u64) -> Option<f64> {
    if tokens == 0 || duration_ms == 0 {
        return None;
    }
    Some(tokens as f64 / (duration_ms as f64 / 1000.0))
}

fn show_trace(
    ui: &mut egui::Ui,
    job: &ReviewJob,
    trace: &ReviewTraceStep,
    viewer: &mut ReviewStepDialog,
) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(&trace.tool);
        ui.weak(format!("step {}", trace.step));
        if trace.duration_ms > 0 {
            ui.weak(format!("{} ms", trace.duration_ms));
        }
        if ui
            .small_button("Input")
            .on_hover_text("Show function call input")
            .clicked()
        {
            viewer.open_trace(&job.id, trace, ReviewStepContent::Input);
        }
        if ui
            .small_button("Output")
            .on_hover_text("Show function call output")
            .clicked()
        {
            viewer.open_trace(&job.id, trace, ReviewStepContent::Output);
        }
    });
}
