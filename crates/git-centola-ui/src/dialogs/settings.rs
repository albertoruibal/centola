use std::path::PathBuf;

use eframe::egui;
use git_centola_backend::Theme;
use git_centola_types::{
    AgentSettingsPatch, AiModelInfo, AiSettingsPatch, CommitRule, CommitRulePatch, DiffView,
    ForgeInfo, ForgeKind, ForgePreference, GitHubPatch, GitLabPatch, ProviderPatch, PublicProvider,
    PublicSettings, ReviewRule, ReviewRulePatch, ReviewSeverity, SettingsPatch, UiSettingsPatch,
};

use super::{DialogAction, header};

const K: f64 = 1024.0;
const DIALOG_WIDTH: f32 = 860.0;
const FIELD_WIDTH: f32 = 280.0;
const BODY_MIN_HEIGHT: f32 = 240.0;
const BODY_MAX_HEIGHT: f32 = 520.0;
const DIALOG_CHROME_HEIGHT: f32 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Theme,
    Ai,
    Agent,
    Review,
    Commit,
    Forge,
}

#[derive(Debug, Clone)]
pub struct ProviderDraft {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub new_key: String,
    pub has_key: bool,
    pub context_window: u32,
    pub max_tokens: u32,
    pub unlimited_tokens: bool,
    pub tool_result_chars: u32,
    pub unlimited_chars: bool,
}

impl From<&PublicProvider> for ProviderDraft {
    fn from(provider: &PublicProvider) -> Self {
        Self {
            id: provider.id.clone(),
            name: provider.name.clone(),
            base_url: provider.base_url.clone(),
            model: provider.model.clone(),
            new_key: String::new(),
            has_key: provider.has_key,
            context_window: provider.context_window,
            max_tokens: provider.max_tokens,
            unlimited_tokens: provider.max_tokens == 0,
            tool_result_chars: provider.tool_result_chars,
            unlimited_chars: provider.tool_result_chars == 0,
        }
    }
}

impl Default for ProviderDraft {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "New provider".to_owned(),
            base_url: "http://localhost:11434/v1".to_owned(),
            model: String::new(),
            new_key: String::new(),
            has_key: false,
            context_window: 8192,
            max_tokens: 1024,
            unlimited_tokens: false,
            tool_result_chars: 2048,
            unlimited_chars: false,
        }
    }
}

/// Format a stored token/char count as a K input value (e.g. 8192 → 8).
fn to_k(value: u32) -> f64 {
    (value as f64 / K * 10.0).round() / 10.0
}

/// Parse a K input value back to a stored count (rounding to whole units).
fn from_k(value: f64, fallback: u32) -> u32 {
    if value.is_finite() && value > 0.0 {
        (value * K).round().clamp(1.0, u32::MAX as f64) as u32
    } else {
        fallback
    }
}

fn new_provider_id(existing: &[ProviderDraft]) -> String {
    let mut index = existing.len() + 1;
    while existing
        .iter()
        .any(|provider| provider.id == format!("p{index}"))
    {
        index += 1;
    }
    format!("p{index}")
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).small().weak()).wrap());
}

/// A form row with the label pinned left and the field flush to the right edge.
/// Widgets are added in the nested right-to-left layout, so pass composite
/// fields in reverse visual order.
fn field_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
}

/// A boolean row with the label pinned left and the check flush to the right edge.
fn toggle_row(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        ui.add(egui::WidgetAtom::new(crate::icons::agent_icon(16.0)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.checkbox(value, "").labelled_by(label.id);
        });
    });
}

#[derive(Debug, Default)]
pub struct SettingsDialog {
    pub open: bool,
    pub tab: Option<SettingsTab>,
    pub loaded: bool,
    pub providers: Vec<ProviderDraft>,
    pub active_provider: Option<String>,
    pub instructions: String,
    pub comment_prefix: String,
    pub severity: ReviewSeverity,
    pub ignore_globs: String,
    pub max_comments: u32,
    pub batch_by_file: bool,
    pub commit_instructions: String,
    pub include_history: bool,
    pub max_diff_chars: u32,
    pub agent_docker_image: String,
    pub agent_docker_network: bool,
    pub agent_mount_git: bool,
    pub agent_exec_timeout_ms: u64,
    pub agent_question_timeout_ms: u64,
    pub agent_test_command: String,
    pub agent_worktree_root: String,
    pub gitlab_base_url: String,
    pub gitlab_token: String,
    pub gitlab_has_token: bool,
    pub github_base_url: String,
    pub github_token: String,
    pub github_has_token: bool,
    pub forge: ForgePreference,
    pub theme: Theme,
    pub diff_view: DiffView,
    pub ai_enabled: bool,
    pub models: Vec<AiModelInfo>,
    pub models_for: Option<String>,
    pub pending_models_for: Option<String>,
    pub testing_forge: Option<ForgeKind>,
    pub saving: bool,
    pub status: String,
}

impl SettingsDialog {
    pub fn start(&mut self, theme: Theme) {
        self.open = true;
        self.tab = Some(self.tab.unwrap_or(SettingsTab::General));
        self.theme = theme;
        self.ai_enabled = true;
        self.loaded = false;
        self.status = "Loading settings…".to_owned();
    }

    pub fn load(&mut self, settings: PublicSettings) {
        self.theme = settings.ui.theme;
        self.diff_view = settings.ui.diff_view;
        self.ai_enabled = settings.ai.enabled;
        self.providers = settings
            .ai
            .providers
            .iter()
            .map(ProviderDraft::from)
            .collect();
        self.active_provider = settings.ai.active_provider_id;
        let review: ReviewRule = settings.review;
        self.instructions = review.instructions;
        self.comment_prefix = review.comment_prefix;
        self.severity = review.severity_threshold;
        self.ignore_globs = review.ignore_globs.join("\n");
        self.max_comments = review.max_comments;
        self.batch_by_file = review.batch_by_file;
        let commit: CommitRule = settings.commit;
        self.commit_instructions = commit.instructions;
        self.include_history = commit.include_history;
        self.max_diff_chars = commit.max_diff_chars;
        self.agent_docker_image = settings.agent.docker_image;
        self.agent_docker_network = settings.agent.docker_network;
        self.agent_mount_git = settings.agent.mount_git_in_container;
        self.agent_exec_timeout_ms = settings.agent.exec_timeout_ms;
        self.agent_question_timeout_ms = settings.agent.question_timeout_ms;
        self.agent_test_command = settings.agent.test_command.clone().unwrap_or_default();
        self.agent_worktree_root = settings
            .agent
            .worktree_root
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.gitlab_base_url = settings.gitlab.base_url;
        self.gitlab_has_token = settings.gitlab.has_token;
        self.gitlab_token.clear();
        self.github_base_url = settings.github.base_url;
        self.github_has_token = settings.github.has_token;
        self.github_token.clear();
        self.forge = settings.forge;
        if !self.ai_enabled
            && matches!(
                self.tab,
                Some(
                    SettingsTab::Ai
                        | SettingsTab::Agent
                        | SettingsTab::Review
                        | SettingsTab::Commit
                )
            )
        {
            self.tab = Some(SettingsTab::General);
        }
        self.loaded = true;
        if self.saving {
            self.saving = false;
            self.status = "Saved.".to_owned();
        } else if self.testing_forge.is_none() && self.pending_models_for.is_none() {
            self.status.clear();
        }
    }

    pub fn set_models(&mut self, models: Vec<AiModelInfo>) {
        self.models_for = self.pending_models_for.take();
        self.models = models;
        self.status = if self.models.is_empty() {
            "The endpoint reported no models. Enter one manually.".to_owned()
        } else {
            format!("{} model(s) retrieved", self.models.len())
        };
    }

    pub fn set_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
    }

    pub fn set_forge(&mut self, forge: ForgeInfo) {
        self.status = format!("resolved forge: {}", forge.label);
    }

    pub fn set_forge_tested(&mut self, username: String) {
        let label = match self.testing_forge.take() {
            Some(ForgeKind::GitHub) => "GitHub",
            _ => "GitLab",
        };
        self.status = format!("{label} OK as {username}.");
    }

    fn patch(&self) -> Box<SettingsPatch> {
        let providers = self
            .providers
            .iter()
            .map(|provider| ProviderPatch {
                id: Some(provider.id.clone()),
                name: Some(provider.name.clone()),
                base_url: Some(provider.base_url.clone()),
                model: Some(provider.model.clone()),
                api_key: (!provider.new_key.is_empty()).then(|| provider.new_key.clone()),
                context_window: Some(provider.context_window),
                max_tokens: Some(if provider.unlimited_tokens {
                    0
                } else {
                    provider.max_tokens
                }),
                tool_result_chars: Some(if provider.unlimited_chars {
                    0
                } else {
                    provider.tool_result_chars
                }),
            })
            .collect();
        Box::new(SettingsPatch {
            ui: Some(UiSettingsPatch {
                theme: Some(self.theme),
                diff_view: Some(self.diff_view),
            }),
            theme: Some(self.theme),
            ai: Some(AiSettingsPatch {
                enabled: Some(self.ai_enabled),
                providers: Some(providers),
                active_provider_id: Some(self.active_provider.clone()),
            }),
            review: Some(ReviewRulePatch {
                instructions: Some(self.instructions.clone()),
                comment_prefix: Some(self.comment_prefix.clone()),
                severity_threshold: Some(self.severity),
                ignore_globs: Some(
                    self.ignore_globs
                        .lines()
                        .map(|line| line.trim().to_owned())
                        .filter(|line| !line.is_empty())
                        .collect(),
                ),
                max_comments: Some(self.max_comments),
                batch_by_file: Some(self.batch_by_file),
            }),
            commit: Some(CommitRulePatch {
                instructions: Some(self.commit_instructions.clone()),
                include_history: Some(self.include_history),
                max_diff_chars: Some(self.max_diff_chars),
            }),
            agent: Some(AgentSettingsPatch {
                docker_image: Some(self.agent_docker_image.clone()),
                docker_network: Some(self.agent_docker_network),
                mount_git_in_container: Some(self.agent_mount_git),
                exec_timeout_ms: Some(self.agent_exec_timeout_ms),
                question_timeout_ms: Some(self.agent_question_timeout_ms),
                test_command: Some(
                    (!self.agent_test_command.trim().is_empty())
                        .then(|| self.agent_test_command.trim().to_owned()),
                ),
                worktree_root: Some(
                    (!self.agent_worktree_root.trim().is_empty())
                        .then(|| PathBuf::from(self.agent_worktree_root.trim())),
                ),
            }),
            gitlab: Some(GitLabPatch {
                base_url: Some(self.gitlab_base_url.clone()),
                token: (!self.gitlab_token.is_empty()).then(|| self.gitlab_token.clone()),
            }),
            github: Some(GitHubPatch {
                base_url: Some(self.github_base_url.clone()),
                token: (!self.github_token.is_empty()).then(|| self.github_token.clone()),
            }),
            forge: Some(self.forge),
        })
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let body_height = (ctx.content_rect().height() * 0.88 - DIALOG_CHROME_HEIGHT)
            .clamp(BODY_MIN_HEIGHT, BODY_MAX_HEIGHT);
        let response = super::show_modal(ctx, egui::Id::unique("settings-dialog"), |ui| {
            ui.set_width(DIALOG_WIDTH);
            close = header(ui, "Settings", "");
            ui.horizontal(|ui| {
                let selected_fill = crate::theme::active_palette(ui).tab_selected();
                for (tab, label) in [
                    (SettingsTab::General, "General"),
                    (SettingsTab::Theme, "Theme"),
                    (SettingsTab::Forge, "Git hosting"),
                    (SettingsTab::Ai, "AI providers"),
                    (SettingsTab::Agent, "AI agent"),
                    (SettingsTab::Review, "AI review rules"),
                    (SettingsTab::Commit, "AI commit"),
                ]
                .into_iter()
                .filter(|(tab, _)| {
                    self.ai_enabled
                        || !matches!(
                            *tab,
                            SettingsTab::Ai
                                | SettingsTab::Agent
                                | SettingsTab::Review
                                | SettingsTab::Commit
                        )
                }) {
                    let selected = self.tab == Some(tab);
                    let mut button = egui::Button::selectable(selected, label);
                    if selected {
                        button = button.fill(selected_fill);
                    }
                    if ui.add(button).clicked() {
                        self.tab = Some(tab);
                    }
                }
            });
            ui.add_space(8.0);
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), body_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let scroll = ui.style().spacing.scroll;
                    ui.style_mut().spacing.scroll.floating_allocated_width =
                        scroll.bar_width + scroll.bar_inner_margin;
                    egui::ScrollArea::vertical()
                        .id_salt("settings-body")
                        .auto_shrink([false, false])
                        .max_height(body_height)
                        .show(ui, |ui| {
                            ui.set_min_height(body_height);
                            match self.tab.unwrap_or(SettingsTab::General) {
                                SettingsTab::General => self.show_general(ui),
                                SettingsTab::Ai => self.show_ai(ui, &mut actions),
                                SettingsTab::Agent => self.show_agent(ui),
                                SettingsTab::Review => self.show_review(ui),
                                SettingsTab::Commit => self.show_commit(ui),
                                SettingsTab::Forge => self.show_forge(ui, &mut actions),
                                SettingsTab::Theme => self.show_theme(ui, &mut actions),
                            }
                        });
                },
            );
            let status = self.status.clone();
            ui.add_space(8.0);
            super::footer_bar(ui, &status, |ui| {
                if ui
                    .add_enabled(self.loaded, egui::Button::new("Save"))
                    .clicked()
                {
                    self.status = "Saving…".to_owned();
                    self.saving = true;
                    actions.push(DialogAction::UpdateSettings {
                        patch: self.patch(),
                    });
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if close || response.should_close() {
            self.open = false;
        }
        actions
    }

    fn show_ai(&mut self, ui: &mut egui::Ui, actions: &mut Vec<DialogAction>) {
        hint(
            ui,
            "AI providers connect the assistant to an OpenAI-compatible endpoint. API keys are \
             stored locally in a 0600 config file and never shown again once saved.",
        );
        ui.add_space(4.0);
        if ui.button("Add provider").clicked() {
            let id = new_provider_id(&self.providers);
            self.providers.push(ProviderDraft {
                id: id.clone(),
                ..ProviderDraft::default()
            });
            if self.active_provider.is_none() {
                self.active_provider = Some(id);
            }
        }
        if self.providers.is_empty() {
            ui.weak("No providers yet. Add one to get started.");
        }

        let mut remove = None;
        let mut retrieve: Option<String> = None;
        let mut test: Option<String> = None;
        let models = std::mem::take(&mut self.models);
        let models_for = self.models_for.clone();
        let mut active = self.active_provider.clone();
        for (index, provider) in self.providers.iter_mut().enumerate() {
            let provider_id = provider.id.clone();
            let provider_models =
                (models_for.as_deref() == Some(provider_id.as_str())).then_some(models.as_slice());
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .radio(active.as_deref() == Some(provider_id.as_str()), "")
                        .on_hover_text("Use this provider")
                        .clicked()
                    {
                        active = Some(provider_id.clone());
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut provider.name)
                            .hint_text("Name")
                            .desired_width(FIELD_WIDTH),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Remove").clicked() {
                            remove = Some(index);
                        }
                        if ui.small_button("Test").clicked() {
                            test = Some(provider_id.clone());
                        }
                        if ui.small_button("Retrieve").clicked() {
                            retrieve = Some(provider_id.clone());
                        }
                    });
                });
                ui.spacing_mut().indent = 32.0;
                ui.indent(("provider-fields", provider_id.as_str()), |ui| {
                    field_row(ui, "Model", |ui| {
                        if let Some(models) = provider_models {
                            egui::ComboBox::from_id_salt(("provider-model", provider_id.as_str()))
                                .selected_text("Retrieved")
                                .show_ui(ui, |ui| {
                                    for model in models {
                                        let selected = provider.model == model.id;
                                        if ui.selectable_label(selected, &model.id).clicked() {
                                            provider.model = model.id.clone();
                                            if let Some(context) =
                                                model.context_window.filter(|value| *value > 0)
                                            {
                                                provider.context_window = context;
                                            }
                                            if let Some(max_tokens) =
                                                model.max_tokens.filter(|value| *value > 0)
                                            {
                                                provider.max_tokens = max_tokens;
                                                provider.unlimited_tokens = false;
                                            }
                                        }
                                    }
                                });
                        }
                        ui.add(
                            egui::TextEdit::singleline(&mut provider.model)
                                .hint_text("Model (e.g. qwen2.5-coder:7b)")
                                .desired_width(FIELD_WIDTH),
                        );
                    });
                    field_row(ui, "Base URL", |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut provider.base_url)
                                .hint_text("Base URL (…/v1)")
                                .desired_width(FIELD_WIDTH),
                        );
                    });
                    field_row(ui, "API key", |ui| {
                        let hint_text = if provider.has_key {
                            "Token saved — leave blank to keep"
                        } else {
                            "API token (optional for local models)"
                        };
                        ui.add(
                            egui::TextEdit::singleline(&mut provider.new_key)
                                .password(true)
                                .hint_text(hint_text)
                                .desired_width(FIELD_WIDTH),
                        );
                    });
                    field_row(ui, "Context (K)", |ui| {
                        let mut context_k = to_k(provider.context_window);
                        if ui
                            .add(
                                egui::DragValue::new(&mut context_k)
                                    .range(0.5..=4_000_000.0)
                                    .speed(0.1)
                                    .suffix(" K"),
                            )
                            .changed()
                        {
                            provider.context_window = from_k(context_k, provider.context_window);
                        }
                    });
                    field_row(ui, "Max tokens (K)", |ui| {
                        let mut max_k = to_k(if provider.max_tokens == 0 {
                            1024
                        } else {
                            provider.max_tokens
                        });
                        if ui
                            .checkbox(&mut provider.unlimited_tokens, "Unlimited")
                            .changed()
                            && !provider.unlimited_tokens
                            && provider.max_tokens == 0
                        {
                            provider.max_tokens = 1024;
                        }
                        if ui
                            .add_enabled(
                                !provider.unlimited_tokens,
                                egui::DragValue::new(&mut max_k)
                                    .range(0.1..=4_000_000.0)
                                    .speed(0.1)
                                    .suffix(" K"),
                            )
                            .changed()
                        {
                            provider.max_tokens = from_k(max_k, 1024);
                        }
                    });
                    field_row(ui, "Result chars (K)", |ui| {
                        let mut chars_k = to_k(if provider.tool_result_chars == 0 {
                            2048
                        } else {
                            provider.tool_result_chars
                        });
                        if ui
                            .checkbox(&mut provider.unlimited_chars, "Unlimited")
                            .changed()
                            && !provider.unlimited_chars
                            && provider.tool_result_chars == 0
                        {
                            provider.tool_result_chars = 2048;
                        }
                        if ui
                            .add_enabled(
                                !provider.unlimited_chars,
                                egui::DragValue::new(&mut chars_k)
                                    .range(0.2..=4_000_000.0)
                                    .speed(0.1)
                                    .suffix(" K"),
                            )
                            .changed()
                        {
                            provider.tool_result_chars = from_k(chars_k, 2048);
                        }
                    });
                });
            });
        }
        self.models = models;
        self.active_provider = active;

        if let Some(index) = remove {
            let removed = self.providers.remove(index);
            if self.active_provider.as_deref() == Some(removed.id.as_str()) {
                self.active_provider = self.providers.first().map(|provider| provider.id.clone());
            }
        }
        if let Some(provider_id) = test {
            actions.push(DialogAction::UpdateSettings {
                patch: self.patch(),
            });
            actions.push(DialogAction::TestAi {
                provider_id: Some(provider_id),
            });
        }
        if let Some(provider_id) = retrieve {
            self.pending_models_for = Some(provider_id.clone());
            self.status = "Retrieving models…".to_owned();
            actions.push(DialogAction::UpdateSettings {
                patch: self.patch(),
            });
            actions.push(DialogAction::LoadAiModels {
                provider_id: Some(provider_id),
            });
        }

        hint(
            ui,
            "An OpenAI-compatible endpoint (llama.cpp, Ollama, LM Studio, vLLM, …). The model must \
             support native function calling (tools / tool_calls). Use Retrieve to list the \
             endpoint's models: the API-reported context window and max tokens are filled in \
             automatically.",
        );
        hint(
            ui,
            "Context (K) must match what your server is actually running (llama.cpp --ctx-size); \
             bigger than the server causes failed reviews, smaller just splits the diff into more \
             batches. Max tokens (K) caps each AI reply including any reasoning — 8 K is a \
             sensible default; Unlimited (0) lets a looping model run until the whole context is \
             filled, which is how reviews stall. Result \
             chars (K) limits how much of each tool output (file reads, git log) reaches the \
             model — 4 K is a good trade-off; Unlimited is capped at a quarter of the context.",
        );
    }

    fn show_agent(&mut self, ui: &mut egui::Ui) {
        hint(
            ui,
            "The coding agent edits a scratch git worktree and runs shell commands in a Docker \
             container. Changes stay on a separate branch until you review and merge them.",
        );
        ui.add_space(4.0);
        field_row(ui, "Docker image", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.agent_docker_image)
                    .hint_text("rust:1-slim")
                    .desired_width(FIELD_WIDTH),
            );
        });
        hint(
            ui,
            "Image for the agent's shell. It must provide bash and timeout (e.g. rust:1-slim). The \
             first run may pull it.",
        );
        toggle_row(
            ui,
            "Allow network in the agent container",
            &mut self.agent_docker_network,
        );
        hint(
            ui,
            "Off by default. Enable when the task needs to fetch dependencies; the model can then \
             reach the network.",
        );
        toggle_row(ui, "Mount .git read-only", &mut self.agent_mount_git);
        hint(
            ui,
            "Lets bash run read-only git commands. This exposes .git/config (which may contain \
             tokens) to the container. Off by default.",
        );
        field_row(ui, "Shell timeout (seconds)", |ui| {
            ui.add(egui::DragValue::new(&mut self.agent_exec_timeout_ms).range(1..=3600));
        });
        field_row(ui, "Question timeout (seconds)", |ui| {
            ui.add(egui::DragValue::new(&mut self.agent_question_timeout_ms).range(0..=86_400));
        });
        hint(
            ui,
            "How long the agent waits for an answer. 0 waits indefinitely.",
        );
        field_row(ui, "Test command", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.agent_test_command)
                    .hint_text("cargo test")
                    .desired_width(FIELD_WIDTH),
            );
        });
        hint(
            ui,
            "Optional hint for Feature/Tests modes, e.g. cargo test. The agent still runs it \
             through bash, so the network policy applies.",
        );
        field_row(ui, "Worktree root", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.agent_worktree_root)
                    .hint_text("System temp dir")
                    .desired_width(FIELD_WIDTH),
            );
        });
        hint(
            ui,
            "Parent directory for scratch worktrees. Leave empty for the system temp dir; choose a \
             persistent, shared path if /tmp is cleaned or not visible to Docker.",
        );
    }

    fn show_review(&mut self, ui: &mut egui::Ui) {
        hint(
            ui,
            "AI review rules decide how the AI reviews changes and how its comments are reported.",
        );
        ui.add_space(4.0);
        ui.label("Reviewer instructions");
        ui.add(
            egui::TextEdit::multiline(&mut self.instructions)
                .desired_rows(10)
                .desired_width(f32::INFINITY)
                .hint_text("What should the reviewer focus on?"),
        );
        field_row(ui, "Minimum severity", |ui| {
            egui::ComboBox::from_id_salt("review-severity")
                .selected_text(format!("{:?}", self.severity).to_lowercase())
                .show_ui(ui, |ui| {
                    for severity in [
                        ReviewSeverity::Info,
                        ReviewSeverity::Warning,
                        ReviewSeverity::Error,
                    ] {
                        ui.selectable_value(
                            &mut self.severity,
                            severity,
                            format!("{severity:?}").to_lowercase(),
                        );
                    }
                });
        });
        field_row(ui, "Max comments (0 = unlimited)", |ui| {
            ui.add(egui::DragValue::new(&mut self.max_comments).range(0..=u32::MAX));
        });
        ui.label("Ignore globs (one per line)");
        ui.add(
            egui::TextEdit::multiline(&mut self.ignore_globs)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("**/dist/**\n**/node_modules/**"),
        );
        field_row(ui, "Comment prefix", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.comment_prefix)
                    .hint_text("Text placed directly before every AI-generated comment")
                    .desired_width(FIELD_WIDTH),
            );
        });
        ui.checkbox(
            &mut self.batch_by_file,
            "Batch changed files to fit small context windows",
        );
    }

    fn show_commit(&mut self, ui: &mut egui::Ui) {
        ui.label("Commit message instructions");
        ui.add(
            egui::TextEdit::multiline(&mut self.commit_instructions)
                .desired_rows(8)
                .desired_width(f32::INFINITY)
                .hint_text("How should commit messages read?"),
        );
        field_row(ui, "Max diff characters", |ui| {
            ui.add(egui::DragValue::new(&mut self.max_diff_chars).range(1000..=u32::MAX));
        });
        ui.checkbox(
            &mut self.include_history,
            "Include recent commit subjects so the model matches the repo's style",
        );
        hint(
            ui,
            "Used by Generate with AI in the Create-commit dialog. The selected files' diffs and \
             the recent subjects are sent to the active OpenAI-compatible provider.",
        );
    }

    fn show_forge(&mut self, ui: &mut egui::Ui, actions: &mut Vec<DialogAction>) {
        hint(
            ui,
            "Git hosting connections link this repository to GitLab or GitHub. Tokens are stored \
             locally in a 0600 config file and never shown again once saved.",
        );
        ui.add_space(4.0);
        field_row(ui, "Forge", |ui| {
            egui::ComboBox::from_id_salt("forge-preference")
                .selected_text(match self.forge {
                    ForgePreference::Auto => "Auto (from origin)",
                    ForgePreference::GitLab => "GitLab",
                    ForgePreference::GitHub => "GitHub",
                })
                .show_ui(ui, |ui| {
                    for (preference, label) in [
                        (ForgePreference::Auto, "Auto (from origin)"),
                        (ForgePreference::GitLab, "GitLab"),
                        (ForgePreference::GitHub, "GitHub"),
                    ] {
                        ui.selectable_value(&mut self.forge, preference, label);
                    }
                });
        });
        hint(
            ui,
            "Auto detects the forge from the repository's origin, falling back to GitLab.",
        );

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("GitLab");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Test").clicked() {
                    self.testing_forge = Some(ForgeKind::GitLab);
                    self.status = "Testing GitLab…".to_owned();
                    actions.push(DialogAction::UpdateSettings {
                        patch: self.patch(),
                    });
                    actions.push(DialogAction::TestForge {
                        forge: ForgeKind::GitLab,
                    });
                }
            });
        });
        ui.spacing_mut().indent = 32.0;
        ui.indent("gitlab-fields", |ui| {
            field_row(ui, "GitLab base URL", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.gitlab_base_url)
                        .hint_text("https://gitlab.com")
                        .desired_width(FIELD_WIDTH),
                );
            });
            field_row(ui, "Personal access token (api scope)", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.gitlab_token)
                        .password(true)
                        .hint_text("Leave blank to keep the saved token")
                        .desired_width(FIELD_WIDTH),
                );
            });
            ui.weak(if self.gitlab_has_token {
                "A token is saved. Leave the field blank to keep it."
            } else {
                "No token saved yet."
            });
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("GitHub");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Test").clicked() {
                    self.testing_forge = Some(ForgeKind::GitHub);
                    self.status = "Testing GitHub…".to_owned();
                    actions.push(DialogAction::UpdateSettings {
                        patch: self.patch(),
                    });
                    actions.push(DialogAction::TestForge {
                        forge: ForgeKind::GitHub,
                    });
                }
            });
        });
        ui.spacing_mut().indent = 32.0;
        ui.indent("github-fields", |ui| {
            field_row(ui, "GitHub API base URL", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.github_base_url)
                        .hint_text("https://api.github.com")
                        .desired_width(FIELD_WIDTH),
                );
            });
            field_row(ui, "Personal access token", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.github_token)
                        .password(true)
                        .hint_text("Leave blank to keep the saved token")
                        .desired_width(FIELD_WIDTH),
                );
            });
            ui.weak(if self.github_has_token {
                "A token is saved. Leave the field blank to keep it."
            } else {
                "No token saved yet."
            });
        });
    }

    fn show_general(&mut self, ui: &mut egui::Ui) {
        toggle_row(ui, "Enable AI features", &mut self.ai_enabled);
        hint(
            ui,
            "Show AI actions such as the review agent, AI-drafted commit messages, and conflict \
             fixes. Turning this off hides every AI button and menu option.",
        );
        ui.add_space(10.0);
        field_row(ui, "Diff layout", |ui| {
            ui.radio_value(
                &mut self.diff_view,
                DiffView::Split,
                DiffView::Split.label(),
            );
            ui.radio_value(
                &mut self.diff_view,
                DiffView::Unified,
                DiffView::Unified.label(),
            );
        });
        hint(
            ui,
            "Choose how diffs are shown. This layout is shared by every diff view in the app.",
        );
    }

    fn show_theme(&mut self, ui: &mut egui::Ui, actions: &mut Vec<DialogAction>) {
        ui.label("Theme");
        hint(
            ui,
            "Choose how the app looks. System follows the operating system's light or dark setting.",
        );
        egui::Grid::new("theme-options")
            .num_columns(4)
            .spacing([12.0, 10.0])
            .show(ui, |ui| {
                for (index, (theme, label, description)) in
                    crate::theme::THEMES.into_iter().enumerate()
                {
                    if theme_card(ui, theme, label, self.theme == theme, description).clicked() {
                        self.theme = theme;
                        actions.push(DialogAction::SetTheme(theme));
                    }
                    if (index + 1) % 4 == 0 {
                        ui.end_row();
                    }
                }
            });
    }
}

fn theme_card(
    ui: &mut egui::Ui,
    theme: Theme,
    label: &str,
    selected: bool,
    description: &str,
) -> egui::Response {
    let system_dark = ui.visuals().dark_mode;
    let palette = crate::theme::palette(theme, system_dark);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(180.0, 60.0), egui::Sense::click());
    let painter = ui.painter();
    let fill = if selected {
        palette.accent_soft()
    } else if response.hovered() {
        palette.hover
    } else {
        palette.panel
    };
    painter.rect_filled(rect, egui::CornerRadius::same(8), fill);
    painter.text(
        rect.left_top() + egui::vec2(12.0, 11.0),
        egui::Align2::LEFT_TOP,
        label,
        egui::FontId::new(12.5, crate::theme::semibold_family()),
        palette.text,
    );
    for (index, color) in [
        palette.accent,
        palette.success,
        palette.warning,
        palette.danger,
    ]
    .into_iter()
    .enumerate()
    {
        painter.circle_filled(
            egui::pos2(
                rect.left() + 16.0 + index as f32 * 13.0,
                rect.bottom() - 15.0,
            ),
            3.6,
            color,
        );
    }
    painter.text(
        egui::pos2(rect.right() - 10.0, rect.bottom() - 15.5),
        egui::Align2::RIGHT_CENTER,
        if selected { "\u{2713}" } else { "" },
        egui::FontId::new(12.0, crate::theme::semibold_family()),
        palette.accent,
    );
    response.on_hover_text(description)
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_partial_patch_that_preserves_blank_secrets() {
        let mut dialog = SettingsDialog::default();
        dialog.loaded = true;
        dialog.instructions = "review".to_owned();
        dialog.ignore_globs = "a\n\nb\n".to_owned();
        dialog.gitlab_token.clear();
        dialog.github_token.clear();
        let patch = dialog.patch();
        assert_eq!(
            patch
                .review
                .as_ref()
                .expect("review")
                .ignore_globs
                .as_deref(),
            Some(&["a".to_owned(), "b".to_owned()][..])
        );
        assert!(patch.gitlab.as_ref().expect("gitlab").token.is_none());
        assert!(patch.github.as_ref().expect("github").token.is_none());
    }

    #[test]
    fn sends_newly_typed_secrets_once() {
        let mut dialog = SettingsDialog::default();
        dialog.loaded = true;
        dialog.gitlab_token = "glpat".to_owned();
        dialog.github_token = "ghp".to_owned();
        let patch = dialog.patch();
        assert_eq!(
            patch.gitlab.as_ref().expect("gitlab").token.as_deref(),
            Some("glpat")
        );
        assert_eq!(
            patch.github.as_ref().expect("github").token.as_deref(),
            Some("ghp")
        );
    }

    #[test]
    fn provider_drafts_preserve_unlimited_zero_values() {
        let provider = PublicProvider {
            id: "p1".to_owned(),
            name: "Local".to_owned(),
            base_url: "http://localhost".to_owned(),
            model: "m".to_owned(),
            has_key: false,
            context_window: 8192,
            max_tokens: 0,
            tool_result_chars: 0,
        };
        let mut dialog = SettingsDialog::default();
        dialog.loaded = true;
        dialog.providers = vec![ProviderDraft::from(&provider)];
        let patch = dialog.patch();
        let patch_provider = &patch
            .ai
            .as_ref()
            .expect("ai")
            .providers
            .as_ref()
            .expect("providers")[0];
        assert_eq!(patch_provider.max_tokens, Some(0));
        assert_eq!(patch_provider.tool_result_chars, Some(0));
        assert!(patch_provider.api_key.is_none());
    }

    #[test]
    fn k_values_round_trip_whole_units() {
        assert_eq!(to_k(8192), 8.0);
        assert_eq!(from_k(8.0, 1024), 8192);
        assert_eq!(from_k(0.0, 2048), 2048);
    }

    #[test]
    fn new_provider_ids_skip_existing_ones() {
        let mut dialog = SettingsDialog::default();
        dialog.providers.push(ProviderDraft {
            id: "p1".to_owned(),
            ..ProviderDraft::default()
        });
        dialog.providers.push(ProviderDraft {
            id: "p2".to_owned(),
            ..ProviderDraft::default()
        });
        assert_eq!(new_provider_id(&dialog.providers), "p3");
    }

    #[test]
    fn forge_tested_status_names_the_forge() {
        let mut dialog = SettingsDialog::default();
        dialog.testing_forge = Some(ForgeKind::GitHub);
        dialog.set_forge_tested("octocat".to_owned());
        assert_eq!(dialog.status, "GitHub OK as octocat.");
        assert!(dialog.testing_forge.is_none());
    }
}
