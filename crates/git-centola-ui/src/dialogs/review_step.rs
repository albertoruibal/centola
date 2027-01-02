use eframe::egui;
use git_centola_types::{
    LeanTraceStep, ReviewOutputKind, ReviewOutputSegment, ReviewPromptStep, ReviewTraceStep,
};

use super::{header, tokens_per_second};
use crate::widgets::code_editor::{show_readonly, show_readonly_wrapped};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReviewStepContent {
    #[default]
    Input,
    Output,
    /// One tool call's full input and output together, opened from the
    /// conversation.
    ToolCall,
}

impl ReviewStepContent {
    fn model_title(self) -> &'static str {
        match self {
            Self::Input => "Model input",
            Self::Output => "Model output",
            Self::ToolCall => "Tool call",
        }
    }

    fn function_title(self) -> &'static str {
        match self {
            Self::Input => "Function call input",
            Self::Output => "Function call output",
            Self::ToolCall => "Tool call",
        }
    }

    fn loading(self) -> &'static str {
        match self {
            Self::Input => "Loading model input…",
            Self::Output => "Loading model output…",
            Self::ToolCall => "Loading tool call…",
        }
    }
}

#[derive(Debug)]
struct TraceContent {
    tool: String,
    args: String,
    result: String,
    duration_ms: u64,
    started_at_ms: u64,
}

/// Shows one step's input or output in its own modal.
#[derive(Debug, Default)]
pub struct ReviewStepDialog {
    open: bool,
    content: ReviewStepContent,
    job_id: String,
    batch_index: u32,
    step: u32,
    /// Tool name of the trace step being shown, so the title and subtitle are
    /// readable while the full call is still loading.
    tool: String,
    prompt: Option<ReviewPromptStep>,
    trace: Option<TraceContent>,
    /// True when the open dialog is waiting for a tool call to be fetched.
    trace_pending: bool,
    status: String,
}

impl ReviewStepDialog {
    pub fn open(&mut self, job_id: &str, prompt: &ReviewPromptStep, content: ReviewStepContent) {
        self.open = true;
        self.content = content;
        self.job_id = job_id.to_owned();
        self.batch_index = prompt.batch_index;
        self.step = prompt.step;
        self.tool.clear();
        self.prompt = None;
        self.trace = None;
        self.trace_pending = false;
        self.status = content.loading().to_owned();
    }

    pub fn open_loaded(
        &mut self,
        job_id: &str,
        prompt: &ReviewPromptStep,
        content: ReviewStepContent,
    ) {
        self.open = true;
        self.content = content;
        self.job_id = job_id.to_owned();
        self.batch_index = prompt.batch_index;
        self.step = prompt.step;
        self.tool.clear();
        self.prompt = Some(prompt.clone());
        self.trace = None;
        self.trace_pending = false;
        self.status.clear();
    }

    pub fn open_trace(
        &mut self,
        job_id: &str,
        trace: &ReviewTraceStep,
        content: ReviewStepContent,
    ) {
        self.open = true;
        self.content = content;
        self.job_id = job_id.to_owned();
        self.batch_index = trace.batch_index;
        self.step = trace.step;
        self.tool = trace.tool.clone();
        self.prompt = None;
        self.trace_pending = false;
        self.trace = Some(TraceContent {
            tool: trace.tool.clone(),
            args: serde_json::to_string_pretty(&trace.args).unwrap_or_default(),
            result: if trace.result.is_empty() {
                trace.result_summary.clone()
            } else {
                trace.result.clone()
            },
            duration_ms: trace.duration_ms,
            started_at_ms: trace.started_at_ms,
        });
        self.status.clear();
    }

    /// Open a tool call straight away from its lean conversation row and let
    /// the caller fetch the full input and output.
    pub fn open_trace_stub(
        &mut self,
        job_id: &str,
        trace: &LeanTraceStep,
        content: ReviewStepContent,
    ) {
        self.open = true;
        self.content = content;
        self.job_id = job_id.to_owned();
        self.batch_index = trace.batch_index;
        self.step = trace.step;
        self.tool = trace.tool.clone();
        self.prompt = None;
        self.trace = None;
        self.trace_pending = true;
        self.status = content.loading().to_owned();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.trace_pending = false;
        self.status.clear();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the open dialog is waiting for a tool call of `job_id`.
    pub fn trace_pending_for(&self, job_id: &str) -> bool {
        self.open && self.trace_pending && self.job_id == job_id
    }

    /// Store the loaded step when it belongs to the dialog currently open.
    /// Returns whether the content was accepted, so callers keep the loading
    /// state for stale or out-of-order responses instead of showing a blank body.
    pub fn load(&mut self, job_id: &str, prompt: ReviewPromptStep) -> bool {
        if self.open
            && !self.trace_pending
            && self.trace.is_none()
            && self.job_id == job_id
            && self.batch_index == prompt.batch_index
            && self.step == prompt.step
        {
            self.prompt = Some(prompt);
            self.status.clear();
            true
        } else {
            false
        }
    }

    /// Store the fetched tool call when it belongs to the dialog currently
    /// open.
    pub fn load_trace(&mut self, job_id: &str, trace: ReviewTraceStep) -> bool {
        if self.open && self.trace_pending && self.job_id == job_id {
            self.batch_index = trace.batch_index;
            self.step = trace.step;
            self.tool = trace.tool.clone();
            self.trace = Some(TraceContent {
                tool: trace.tool.clone(),
                args: serde_json::to_string_pretty(&trace.args).unwrap_or_default(),
                result: if trace.result.is_empty() {
                    trace.result_summary.clone()
                } else {
                    trace.result.clone()
                },
                duration_ms: trace.duration_ms,
                started_at_ms: trace.started_at_ms,
            });
            self.trace_pending = false;
            self.status.clear();
            true
        } else {
            false
        }
    }

    /// Replace the loading state with a failure message.
    pub fn fail(&mut self, message: impl Into<String>) {
        if self.open {
            self.trace_pending = false;
            self.status = message.into();
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let content = self.content;
        let prompt = self.prompt.as_ref();
        let trace = self.trace.as_ref();
        let has_trace =
            trace.is_some() || self.trace_pending || content == ReviewStepContent::ToolCall;
        let title = if has_trace {
            content.function_title()
        } else {
            content.model_title()
        };
        let subtitle = match (prompt, trace) {
            (_, Some(trace)) => trace_subtitle(content, trace, self.batch_index, self.step),
            (Some(prompt), None) => model_subtitle(content, prompt),
            (None, None) => {
                let mut subtitle =
                    format!("Batch {} · step {}", self.batch_index.max(1), self.step);
                if !self.tool.is_empty() {
                    subtitle.push_str(&format!(" · {}", self.tool));
                }
                subtitle
            }
        };
        let status = self.status.clone();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("review-step-dialog"), |ui| {
            let content_rect = ctx.content_rect();
            let width = (content_rect.width() - 64.0).clamp(480.0, 960.0);
            let body_height = (content_rect.height() - 220.0).clamp(200.0, 720.0);
            ui.set_width(width);
            close = header(ui, title, &subtitle);
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), body_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_height(body_height);
                    match (prompt, trace) {
                        (_, Some(trace)) => show_trace_body(ui, content, trace, body_height),
                        (Some(prompt), None) => show_prompt_body(ui, content, prompt),
                        (None, None) => {}
                    }
                },
            );
            ui.add_space(8.0);
            super::footer_bar(ui, &status, |ui| {
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if close || response.should_close() {
            self.open = false;
            self.trace_pending = false;
            self.status.clear();
        }
    }
}

fn show_prompt_body(ui: &mut egui::Ui, content: ReviewStepContent, prompt: &ReviewPromptStep) {
    match content {
        ReviewStepContent::Input => {
            if prompt.text.is_empty() {
                ui.weak("No model input captured.");
            } else {
                show_readonly(ui, "model-input.json", &prompt.text, false);
            }
        }
        ReviewStepContent::Output => {
            if let Some(error) = &prompt.error {
                ui.label(
                    egui::RichText::new(format!("Request failed: {error}"))
                        .strong()
                        .color(egui::Color32::from_rgb(220, 80, 80)),
                );
                ui.add_space(6.0);
            }
            let text = output_text(&prompt.segments);
            if text.is_empty() {
                if prompt.error.is_none() {
                    ui.weak("No model output captured.");
                }
            } else {
                show_readonly_wrapped(ui, "model-output.txt", &text, false);
            }
        }
        ReviewStepContent::ToolCall => {}
    }
}

fn show_trace_body(
    ui: &mut egui::Ui,
    content: ReviewStepContent,
    trace: &TraceContent,
    body_height: f32,
) {
    match content {
        ReviewStepContent::Input => {
            if trace.args.is_empty() {
                ui.weak("No function call input captured.");
            } else {
                show_readonly(ui, "function-input.json", &trace.args, false);
            }
        }
        ReviewStepContent::Output => {
            if trace.result.is_empty() {
                ui.weak("No function call output captured.");
            } else {
                show_readonly(ui, "function-output.txt", &trace.result, false);
            }
        }
        ReviewStepContent::ToolCall => {
            let half = ((body_height - 40.0) / 2.0).max(80.0);
            ui.label(egui::RichText::new("Input").strong());
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), half),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    if trace.args.is_empty() {
                        ui.weak("No function call input captured.");
                    } else {
                        show_readonly(ui, "function-input.json", &trace.args, false);
                    }
                },
            );
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Output").strong());
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), half),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    if trace.result.is_empty() {
                        ui.weak("No function call output captured.");
                    } else {
                        show_readonly(ui, "function-output.txt", &trace.result, false);
                    }
                },
            );
        }
    }
}

fn output_text(segments: &[ReviewOutputSegment]) -> String {
    let mut text = String::new();
    for segment in segments {
        if segment.text.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        let heading = match segment.kind {
            ReviewOutputKind::Reasoning => "Reasoning",
            ReviewOutputKind::Content => "Content",
        };
        text.push_str("--- ");
        text.push_str(heading);
        text.push_str(" ---\n");
        text.push_str(&segment.text);
    }
    text
}

fn model_subtitle(content: ReviewStepContent, prompt: &ReviewPromptStep) -> String {
    let mut subtitle = format!("Batch {} · step {}", prompt.batch_index.max(1), prompt.step);
    if prompt.error.is_some() {
        subtitle.push_str(" · failed");
    }
    match content {
        ReviewStepContent::Input => {
            subtitle.push_str(&format!(" · {} chars", prompt.chars));
            if prompt.truncated {
                subtitle.push_str(" · truncated");
            }
            if let Some(tokens) = prompt.prompt_tokens {
                subtitle.push_str(&format!(" · input {tokens} tok"));
            }
        }
        ReviewStepContent::Output => {
            if let Some(tokens) = prompt.completion_tokens {
                subtitle.push_str(&format!(" · output {tokens} tok"));
            }
            if prompt.started_at_ms > 0 {
                subtitle.push_str(&format!(
                    " · started {}",
                    crate::agent::format_clock(prompt.started_at_ms)
                ));
            }
            if prompt.duration_ms > 0 {
                subtitle.push_str(&format!(" · {} ms", prompt.duration_ms));
            }
            if let Some(tokens) = prompt.completion_tokens
                && let Some(rate) = tokens_per_second(u64::from(tokens), prompt.duration_ms)
            {
                subtitle.push_str(&format!(" · {rate:.1} tok/s"));
            }
            if prompt.usage_estimated {
                subtitle.push_str(" · estimated usage");
            }
        }
        ReviewStepContent::ToolCall => {}
    }
    subtitle
}

fn trace_subtitle(
    content: ReviewStepContent,
    trace: &TraceContent,
    batch_index: u32,
    step: u32,
) -> String {
    let mut subtitle = format!(
        "Batch {} · step {} · {}",
        batch_index.max(1),
        step,
        trace.tool
    );
    let chars = match content {
        ReviewStepContent::Input => trace.args.chars().count(),
        ReviewStepContent::Output => trace.result.chars().count(),
        ReviewStepContent::ToolCall => {
            subtitle.push_str(&format!(" · input {} chars", trace.args.chars().count()));
            trace.result.chars().count()
        }
    };
    subtitle.push_str(&format!(" · {chars} chars"));
    if trace.started_at_ms > 0 {
        subtitle.push_str(&format!(
            " · started {}",
            crate::agent::format_clock(trace.started_at_ms)
        ));
    }
    if trace.duration_ms > 0 {
        subtitle.push_str(&format!(" · {} ms", trace.duration_ms));
    }
    subtitle
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(batch_index: u32, step: u32) -> ReviewPromptStep {
        ReviewPromptStep {
            batch_index,
            step,
            text: "{}".to_owned(),
            chars: 2,
            truncated: false,
            duration_ms: 0,
            started_at_ms: 0,
            prompt_tokens: None,
            completion_tokens: None,
            usage_estimated: false,
            nudges: 0,
            segments: Vec::new(),
            error: None,
        }
    }

    #[test]
    fn output_text_labels_each_segment() {
        let segments = vec![
            ReviewOutputSegment {
                kind: ReviewOutputKind::Reasoning,
                text: "thinking".to_owned(),
            },
            ReviewOutputSegment {
                kind: ReviewOutputKind::Content,
                text: "answer".to_owned(),
            },
        ];
        assert_eq!(
            output_text(&segments),
            "--- Reasoning ---\nthinking\n\n--- Content ---\nanswer"
        );
    }

    #[test]
    fn output_text_skips_empty_segments() {
        let segments = vec![ReviewOutputSegment {
            kind: ReviewOutputKind::Content,
            text: String::new(),
        }];
        assert!(output_text(&segments).is_empty());
    }

    #[test]
    fn failed_model_steps_are_marked_in_their_subtitle() {
        let mut failed = prompt(1, 2);
        failed.error =
            Some("AI request timed out after 3600s (idle while reading stream)".to_owned());
        failed.segments.push(ReviewOutputSegment {
            kind: ReviewOutputKind::Reasoning,
            text: "partial".to_owned(),
        });
        assert!(model_subtitle(ReviewStepContent::Input, &failed).contains("failed"));
        assert!(model_subtitle(ReviewStepContent::Output, &failed).contains("failed"));
        assert_eq!(output_text(&failed.segments), "--- Reasoning ---\npartial");
    }

    #[test]
    fn load_only_accepts_the_open_step() {
        let mut dialog = ReviewStepDialog::default();
        let expected = prompt(1, 2);
        dialog.open("job-1", &expected, ReviewStepContent::Input);

        dialog.load("job-1", prompt(1, 3));
        assert!(dialog.prompt.is_none());

        dialog.load("job-2", prompt(1, 2));
        assert!(dialog.prompt.is_none());

        dialog.load("job-1", expected);
        assert_eq!(dialog.prompt.as_ref().map(|prompt| prompt.step), Some(2));
    }

    #[test]
    fn trace_dialogs_hold_arguments_and_results() {
        let mut dialog = ReviewStepDialog::default();
        let trace = ReviewTraceStep {
            batch_index: 2,
            step: 4,
            tool: "read_file".to_owned(),
            args: serde_json::json!({ "path": "src/lib.rs" }),
            result_summary: "one".to_owned(),
            result: "one\ntwo\nthree".to_owned(),
            duration_ms: 12,
            started_at_ms: 0,
        };

        dialog.open_trace("job-1", &trace, ReviewStepContent::Input);
        let input = dialog.trace.as_ref().expect("trace");
        assert_eq!(input.tool, "read_file");
        assert!(input.args.contains("src/lib.rs"));
        assert_eq!(input.result, "one\ntwo\nthree");

        dialog.load("job-1", prompt(2, 4));
        assert!(dialog.prompt.is_none(), "trace must not accept a prompt");
    }

    #[test]
    fn trace_output_falls_back_to_the_summary_for_old_sessions() {
        let mut dialog = ReviewStepDialog::default();
        let trace = ReviewTraceStep {
            batch_index: 1,
            step: 2,
            tool: "read_file".to_owned(),
            args: serde_json::json!({ "path": "src/lib.rs" }),
            result_summary: "1 file read".to_owned(),
            result: String::new(),
            duration_ms: 3,
            started_at_ms: 0,
        };

        dialog.open_trace("job-1", &trace, ReviewStepContent::Output);
        let output = dialog.trace.as_ref().expect("trace");
        assert_eq!(output.result, "1 file read");
    }

    #[test]
    fn a_tool_call_opened_from_a_row_loads_its_input_and_output() {
        let mut dialog = ReviewStepDialog::default();
        let stub = LeanTraceStep {
            index: 3,
            batch_index: 1,
            step: 2,
            tool: "read_file".to_owned(),
            arg: Some("src/lib.rs".to_owned()),
            duration_ms: 0,
            started_at_ms: 0,
            has_output: true,
        };
        dialog.open_trace_stub("job-1", &stub, ReviewStepContent::ToolCall);
        assert!(dialog.trace_pending_for("job-1"));
        assert!(dialog.trace.is_none());

        // A response for another job must not fill the open dialog.
        let full = ReviewTraceStep {
            batch_index: 1,
            step: 2,
            tool: "read_file".to_owned(),
            args: serde_json::json!({ "path": "src/lib.rs" }),
            result_summary: "fn main() {}".to_owned(),
            result: "fn main() {}\nsecond line".to_owned(),
            duration_ms: 7,
            started_at_ms: 0,
        };
        assert!(!dialog.load_trace("job-2", full.clone()));
        assert!(dialog.trace_pending_for("job-1"));
        assert!(dialog.load_trace("job-1", full));
        assert!(!dialog.trace_pending_for("job-1"));
        let trace = dialog.trace.as_ref().expect("loaded trace");
        assert_eq!(trace.tool, "read_file");
        assert!(trace.args.contains("src/lib.rs"));
        assert!(trace.result.contains("second line"));
    }
}
