use super::*;
use crate::icons::Icon;
use crate::workspace::TabIcon;

impl SettingsDialog {
    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn start(&mut self, theme: Theme) {
        self.open = true;
        self.tab = Some(self.tab.unwrap_or(SettingsTab::General));
        self.theme = theme;
        self.ai_enabled = true;
        self.loaded = false;
        self.rebuilding_sandbox = false;
        self.loading_sandbox_containers = false;
        self.stopping_sandbox_containers = None;
        self.status = "Loading settings…".to_owned();
    }

    pub fn load(&mut self, settings: PublicSettings) {
        self.theme = settings.ui.theme;
        self.diff_view = settings.ui.diff_view;
        self.agent_finish_sound = settings.ui.agent_finish_sound;
        self.sandbox_backend = settings.sandbox_backend;
        self.docker_network = settings.docker_network;
        self.dockerfile = settings.dockerfile;
        self.sandbox_memory_mb = settings.sandbox_memory_mb;
        self.sandbox_cpus = settings.sandbox_cpus;
        self.sandbox_tmpfs_mb = settings.sandbox_tmpfs_mb;
        self.sandbox_gpu = settings.sandbox_gpu;
        self.exec_timeout_ms = settings.exec_timeout_ms;
        self.worktree_root = settings
            .worktree_root
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.ignore_globs = settings.ignore_globs.join("\n");
        self.firecrawl_enabled = settings.function_plugins.firecrawl.enabled;
        self.firecrawl_url = settings.function_plugins.firecrawl.url;
        self.firecrawl_has_api_key = settings.function_plugins.firecrawl.has_api_key;
        self.firecrawl_api_key.clear();
        self.ask_user_enabled = settings.function_plugins.ask_user.enabled;
        self.browser_enabled = settings.function_plugins.browser.enabled;
        self.skills_enabled = settings.skills.enabled;
        self.skills_allow_editing = settings.skills.allow_editing;
        self.ai_enabled = settings.ai.enabled;
        self.providers = settings
            .ai
            .providers
            .iter()
            .map(ProviderDraft::from)
            .collect();
        self.preferred_model = settings.ai.preferred_model;
        let review: ReviewRule = settings.review;
        self.reviewer_instructions = review.instructions;
        self.reviewer_comment_prefix = review.comment_prefix;
        self.reviewer_severity = review.severity_threshold;
        self.reviewer_max_comments = review.max_comments;
        self.reviewer_batch_by_file = review.batch_by_file;
        self.reviewer_suggest_changes = review.suggest_changes;
        let commit: CommitRule = settings.commit;
        self.commit_instructions = commit.instructions;
        self.include_history = commit.include_history;
        self.max_diff_chars = commit.max_diff_chars;
        self.coder_question_timeout_ms = settings.agent.question_timeout_ms;
        self.coder_context_budget_percent = settings.agent.context_budget_percent;
        self.coder_vnc_enabled = settings.agent.vnc_enabled;
        let audit: AuditRule = settings.audit;
        self.auditor_instructions = audit.instructions;
        self.auditor_severity = audit.severity_threshold;
        self.auditor_max_findings = audit.max_findings;
        self.auditor_batch_by_file = audit.batch_by_file;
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
                    SettingsTab::Sandbox
                        | SettingsTab::Ai
                        | SettingsTab::Coder
                        | SettingsTab::Reviewer
                        | SettingsTab::Auditor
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
        } else if self.testing_forge.is_none()
            && self.pending_models_for.is_none()
            && !self.rebuilding_sandbox
        {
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

    pub fn set_sandbox_rebuilt(&mut self, image: String) {
        self.rebuilding_sandbox = false;
        self.status = format!("Sandboxes rebuilt: {image}");
    }

    pub fn fail_sandbox_rebuild(&mut self, error: String) {
        self.rebuilding_sandbox = false;
        self.status = format!("Sandbox rebuild failed: {error}");
    }

    pub fn list_sandbox_containers(&mut self) {
        self.loading_sandbox_containers = true;
        self.status = "Listing sandbox containers…".to_owned();
    }

    pub fn set_sandbox_containers(&mut self, containers: Vec<SandboxContainerInfo>) {
        self.loading_sandbox_containers = false;
        let running = containers.iter().filter(|item| item.running).count();
        self.sandbox_containers = containers;
        self.status = if self.sandbox_containers.is_empty() {
            "No sandbox containers found.".to_owned()
        } else {
            format!(
                "{} sandbox container(s), {running} running.",
                self.sandbox_containers.len()
            )
        };
    }

    pub fn set_sandbox_containers_stopping(&mut self, remove: bool) {
        self.stopping_sandbox_containers = Some(remove);
        self.status = if remove {
            "Removing inactive sandbox containers…".to_owned()
        } else {
            "Stopping inactive sandbox containers…".to_owned()
        };
    }

    pub fn set_sandbox_containers_stopped(&mut self, stopped: Vec<String>, removed: Vec<String>) {
        self.stopping_sandbox_containers = None;
        let mut parts = Vec::new();
        if !stopped.is_empty() {
            parts.push(format!("stopped {}", stopped.len()));
        }
        if !removed.is_empty() {
            parts.push(format!("removed {}", removed.len()));
        }
        self.status = if parts.is_empty() {
            "No inactive sandbox containers to stop.".to_owned()
        } else {
            format!("Sandbox containers: {}.", parts.join(", "))
        };
        self.sandbox_containers
            .retain(|item| !removed.contains(&item.name));
        for item in &mut self.sandbox_containers {
            if stopped.contains(&item.name) {
                item.running = false;
            }
        }
    }

    pub fn fail_sandbox_containers(&mut self, error: String) {
        self.loading_sandbox_containers = false;
        self.stopping_sandbox_containers = None;
        self.status = format!("Sandbox containers: {error}");
    }

    pub(in crate::dialogs::settings) fn patch(&self) -> Box<SettingsPatch> {
        let providers = self
            .providers
            .iter()
            .map(|provider| ProviderPatch {
                id: Some(provider.id.clone()),
                name: Some(provider.name.clone()),
                base_url: Some(provider.base_url.clone()),
                api_key: (!provider.new_key.is_empty()).then(|| provider.new_key.clone()),
                models: Some(
                    provider
                        .models
                        .iter()
                        .filter(|model| !model.id.trim().is_empty())
                        .map(|model| ProviderModel {
                            id: model.id.trim().to_owned(),
                            context_window: model.context_window,
                            max_tokens: if model.unlimited_tokens {
                                0
                            } else {
                                model.max_tokens
                            },
                            tool_result_chars: if model.unlimited_chars {
                                0
                            } else {
                                model.tool_result_chars
                            },
                        })
                        .collect(),
                ),
            })
            .collect();
        Box::new(SettingsPatch {
            ui: Some(UiSettingsPatch {
                theme: Some(self.theme),
                diff_view: Some(self.diff_view),
                agent_finish_sound: Some(self.agent_finish_sound),
            }),
            sandbox_backend: Some(self.sandbox_backend),
            docker_network: Some(self.docker_network),
            dockerfile: Some(self.dockerfile.clone()),
            sandbox_memory_mb: Some(self.sandbox_memory_mb),
            sandbox_cpus: Some(self.sandbox_cpus),
            sandbox_tmpfs_mb: Some(self.sandbox_tmpfs_mb),
            sandbox_gpu: Some(self.sandbox_gpu),
            exec_timeout_ms: Some(self.exec_timeout_ms),
            worktree_root: Some(
                (!self.worktree_root.trim().is_empty())
                    .then(|| PathBuf::from(self.worktree_root.trim())),
            ),
            ignore_globs: Some(
                self.ignore_globs
                    .lines()
                    .map(str::trim)
                    .filter(|glob| !glob.is_empty())
                    .map(str::to_owned)
                    .collect(),
            ),
            function_plugins: Some(FunctionPluginsPatch {
                firecrawl: Some(FirecrawlPluginPatch {
                    enabled: Some(self.firecrawl_enabled),
                    url: Some(self.firecrawl_url.trim().to_owned()),
                    api_key: (!self.firecrawl_api_key.is_empty())
                        .then(|| self.firecrawl_api_key.clone()),
                }),
                ask_user: Some(AskUserPluginPatch {
                    enabled: Some(self.ask_user_enabled),
                }),
                browser: Some(BrowserPluginPatch {
                    enabled: Some(self.browser_enabled),
                }),
            }),
            skills: Some(SkillsPatch {
                enabled: Some(self.skills_enabled),
                allow_editing: Some(self.skills_allow_editing),
            }),
            theme: Some(self.theme),
            ai: Some(AiSettingsPatch {
                enabled: Some(self.ai_enabled),
                providers: Some(providers),
                preferred_model: Some(self.preferred_model.clone()),
            }),
            review: Some(ReviewRulePatch {
                instructions: Some(self.reviewer_instructions.clone()),
                comment_prefix: Some(self.reviewer_comment_prefix.clone()),
                severity_threshold: Some(self.reviewer_severity),
                max_comments: Some(self.reviewer_max_comments),
                batch_by_file: Some(self.reviewer_batch_by_file),
                suggest_changes: Some(self.reviewer_suggest_changes),
            }),
            reviewer: Some(AgentSettingsPatch {
                exec_timeout_ms: None,
                question_timeout_ms: None,
                context_budget_percent: None,
                vnc_enabled: None,
                worktree_root: None,
            }),
            audit: Some(AuditRulePatch {
                instructions: Some(self.auditor_instructions.clone()),
                severity_threshold: Some(self.auditor_severity),
                max_findings: Some(self.auditor_max_findings),
                batch_by_file: Some(self.auditor_batch_by_file),
            }),
            commit: Some(CommitRulePatch {
                instructions: Some(self.commit_instructions.clone()),
                include_history: Some(self.include_history),
                max_diff_chars: Some(self.max_diff_chars),
            }),
            agent: Some(AgentSettingsPatch {
                exec_timeout_ms: None,
                question_timeout_ms: Some(self.coder_question_timeout_ms),
                context_budget_percent: Some(self.coder_context_budget_percent.clamp(1, 100)),
                vnc_enabled: Some(self.coder_vnc_enabled),
                worktree_root: None,
            }),
            auditor: Some(AgentSettingsPatch {
                exec_timeout_ms: None,
                question_timeout_ms: None,
                context_budget_percent: None,
                vnc_enabled: None,
                worktree_root: None,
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

    pub(crate) fn visible_tabs(&self) -> Vec<(SettingsTab, TabIcon, &'static str)> {
        [
            (
                SettingsTab::General,
                TabIcon::Icon(Icon::Settings),
                "General",
            ),
            (SettingsTab::Theme, TabIcon::Icon(Icon::Theme), "Theme"),
            (
                SettingsTab::Forge,
                TabIcon::Icon(Icon::Globe),
                "Git hosting",
            ),
            (
                SettingsTab::Ai,
                TabIcon::Icon(Icon::Sparkles),
                "AI providers",
            ),
            (
                SettingsTab::Sandbox,
                TabIcon::Icon(Icon::Terminal),
                "AI sandbox",
            ),
            (SettingsTab::Plugins, TabIcon::Icon(Icon::Puzzle), "Plugins"),
            (
                SettingsTab::Commit,
                TabIcon::Icon(Icon::Commit),
                "AI commit",
            ),
            (
                SettingsTab::Coder,
                TabIcon::Paint(crate::icons::paint_coder_logo),
                "AI coder",
            ),
            (
                SettingsTab::Reviewer,
                TabIcon::Paint(crate::icons::paint_reviewer_logo),
                "AI reviewer",
            ),
            (
                SettingsTab::Auditor,
                TabIcon::Paint(crate::icons::paint_auditor_logo),
                "AI auditor",
            ),
        ]
        .into_iter()
        .filter(|(tab, _, _)| {
            self.ai_enabled
                || !matches!(
                    *tab,
                    SettingsTab::Sandbox
                        | SettingsTab::Ai
                        | SettingsTab::Coder
                        | SettingsTab::Reviewer
                        | SettingsTab::Auditor
                        | SettingsTab::Commit
                )
        })
        .collect()
    }

    fn show_tabs(&mut self, ui: &mut egui::Ui) {
        let tabs = self.visible_tabs();
        let spacing = crate::workspace::REPO_TAB_SPACING;
        let total_width = tabs
            .iter()
            .map(|(_, _, label)| crate::workspace::tab_button_width(ui, label))
            .sum::<f32>()
            + spacing * tabs.len().saturating_sub(1) as f32;
        let left_inset = ((ui.available_width() - total_width) / 2.0).max(0.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            ui.add_space(left_inset);
            for (tab, icon, label) in tabs {
                let selected = self.tab == Some(tab);
                if crate::workspace::tab_button(ui, icon, label, selected).clicked() {
                    self.tab = Some(tab);
                }
            }
        });
    }

    fn show_body(&mut self, ui: &mut egui::Ui, body_height: f32, actions: &mut Vec<DialogAction>) {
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
                            SettingsTab::Sandbox => self.show_sandbox(ui, actions),
                            SettingsTab::Ai => self.show_ai(ui, actions),
                            SettingsTab::Coder => self.show_coder(ui),
                            SettingsTab::Reviewer => self.show_reviewer(ui),
                            SettingsTab::Auditor => self.show_auditor(ui),
                            SettingsTab::Commit => self.show_commit(ui),
                            SettingsTab::Forge => self.show_forge(ui, actions),
                            SettingsTab::Theme => self.show_theme(ui, actions),
                            SettingsTab::Plugins => self.show_plugins(ui, actions),
                        }
                    });
            },
        );
    }

    fn show_footer(&mut self, ui: &mut egui::Ui, actions: &mut Vec<DialogAction>) -> bool {
        let status = self.status.clone();
        let close = false;
        ui.add_space(8.0);
        crate::dialogs::footer_bar(ui, &status, |ui| {
            if controls_primary_enabled(ui, self.loaded, "Save") {
                self.status = "Saving…".to_owned();
                self.saving = true;
                actions.push(DialogAction::UpdateSettings {
                    patch: self.patch(),
                });
            }
        });
        close
    }

    pub fn show_page(&mut self, ui: &mut egui::Ui) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let width = ui.available_width().min(DIALOG_WIDTH);
        let height = ui.available_height();
        ui.vertical_centered(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(width);
                    ui.add_space(8.0);
                    let body_height = (ui.available_height() - 48.0).max(120.0);
                    self.show_body(ui, body_height, &mut actions);
                    if self.show_footer(ui, &mut actions) {
                        self.open = false;
                    }
                },
            );
        });
        actions
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let body_height = (ctx.content_rect().height() * 0.88 - DIALOG_CHROME_HEIGHT)
            .clamp(BODY_MIN_HEIGHT, BODY_MAX_HEIGHT);
        let response = crate::dialogs::show_modal(ctx, egui::Id::unique("settings-dialog"), |ui| {
            ui.set_width(DIALOG_WIDTH);
            close = header(ui, "Settings", "");
            self.show_tabs(ui);
            ui.add_space(8.0);
            self.show_body(ui, body_height, &mut actions);
            if self.show_footer(ui, &mut actions) {
                close = true;
            }
        });
        if close || response.should_close() {
            self.open = false;
        }
        actions
    }
}

fn controls_primary_enabled(ui: &mut egui::Ui, enabled: bool, label: &str) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        crate::widgets::controls::primary_button(ui, label)
    })
    .inner
    .clicked()
}
