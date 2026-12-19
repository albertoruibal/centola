use super::*;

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
        self.reviewer_instructions = review.instructions;
        self.reviewer_comment_prefix = review.comment_prefix;
        self.reviewer_severity = review.severity_threshold;
        self.reviewer_ignore_globs = review.ignore_globs.join("\n");
        self.reviewer_max_comments = review.max_comments;
        self.reviewer_batch_by_file = review.batch_by_file;
        self.reviewer_suggest_changes = review.suggest_changes;
        self.reviewer_dockerfile = settings.reviewer.dockerfile;
        self.reviewer_sandbox_backend = settings.reviewer.sandbox_backend;
        self.reviewer_docker_network = settings.reviewer.docker_network;
        self.reviewer_exec_timeout_ms = settings.reviewer.exec_timeout_ms;
        self.reviewer_worktree_root = settings
            .reviewer
            .worktree_root
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let commit: CommitRule = settings.commit;
        self.commit_instructions = commit.instructions;
        self.include_history = commit.include_history;
        self.max_diff_chars = commit.max_diff_chars;
        self.coder_dockerfile = settings.agent.dockerfile;
        self.coder_sandbox_backend = settings.agent.sandbox_backend;
        self.coder_docker_network = settings.agent.docker_network;
        self.coder_exec_timeout_ms = settings.agent.exec_timeout_ms;
        self.coder_question_timeout_ms = settings.agent.question_timeout_ms;
        self.coder_worktree_root = settings
            .agent
            .worktree_root
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let audit: AuditRule = settings.audit;
        self.auditor_instructions = audit.instructions;
        self.auditor_severity = audit.severity_threshold;
        self.auditor_ignore_globs = audit.ignore_globs.join("\n");
        self.auditor_max_findings = audit.max_findings;
        self.auditor_batch_by_file = audit.batch_by_file;
        self.auditor_dockerfile = settings.auditor.dockerfile;
        self.auditor_sandbox_backend = settings.auditor.sandbox_backend;
        self.auditor_docker_network = settings.auditor.docker_network;
        self.auditor_exec_timeout_ms = settings.auditor.exec_timeout_ms;
        self.auditor_worktree_root = settings
            .auditor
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

    pub(in crate::dialogs::settings) fn patch(&self) -> Box<SettingsPatch> {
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
                sanitize_samplers: Some(provider.sanitize_samplers),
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
                instructions: Some(self.reviewer_instructions.clone()),
                comment_prefix: Some(self.reviewer_comment_prefix.clone()),
                severity_threshold: Some(self.reviewer_severity),
                ignore_globs: Some(
                    self.reviewer_ignore_globs
                        .lines()
                        .map(|line| line.trim().to_owned())
                        .filter(|line| !line.is_empty())
                        .collect(),
                ),
                max_comments: Some(self.reviewer_max_comments),
                batch_by_file: Some(self.reviewer_batch_by_file),
                suggest_changes: Some(self.reviewer_suggest_changes),
            }),
            reviewer: Some(AgentSettingsPatch {
                dockerfile: Some(self.reviewer_dockerfile.clone()),
                sandbox_backend: Some(self.reviewer_sandbox_backend),
                docker_network: Some(self.reviewer_docker_network),
                exec_timeout_ms: Some(self.reviewer_exec_timeout_ms),
                question_timeout_ms: None,
                worktree_root: Some(
                    (!self.reviewer_worktree_root.trim().is_empty())
                        .then(|| PathBuf::from(self.reviewer_worktree_root.trim())),
                ),
            }),
            audit: Some(AuditRulePatch {
                instructions: Some(self.auditor_instructions.clone()),
                severity_threshold: Some(self.auditor_severity),
                ignore_globs: Some(
                    self.auditor_ignore_globs
                        .lines()
                        .map(|line| line.trim().to_owned())
                        .filter(|line| !line.is_empty())
                        .collect(),
                ),
                max_findings: Some(self.auditor_max_findings),
                batch_by_file: Some(self.auditor_batch_by_file),
            }),
            commit: Some(CommitRulePatch {
                instructions: Some(self.commit_instructions.clone()),
                include_history: Some(self.include_history),
                max_diff_chars: Some(self.max_diff_chars),
            }),
            agent: Some(AgentSettingsPatch {
                dockerfile: Some(self.coder_dockerfile.clone()),
                sandbox_backend: Some(self.coder_sandbox_backend),
                docker_network: Some(self.coder_docker_network),
                exec_timeout_ms: Some(self.coder_exec_timeout_ms),
                question_timeout_ms: Some(self.coder_question_timeout_ms),
                worktree_root: Some(
                    (!self.coder_worktree_root.trim().is_empty())
                        .then(|| PathBuf::from(self.coder_worktree_root.trim())),
                ),
            }),
            auditor: Some(AgentSettingsPatch {
                dockerfile: Some(self.auditor_dockerfile.clone()),
                sandbox_backend: Some(self.auditor_sandbox_backend),
                docker_network: Some(self.auditor_docker_network),
                exec_timeout_ms: Some(self.auditor_exec_timeout_ms),
                question_timeout_ms: None,
                worktree_root: Some(
                    (!self.auditor_worktree_root.trim().is_empty())
                        .then(|| PathBuf::from(self.auditor_worktree_root.trim())),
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
        let response = crate::dialogs::show_modal(ctx, egui::Id::unique("settings-dialog"), |ui| {
            ui.set_width(DIALOG_WIDTH);
            close = header(ui, "Settings", "");
            ui.horizontal(|ui| {
                let selected_fill = crate::theme::active_palette(ui).tab_selected();
                for (tab, label) in [
                    (SettingsTab::General, "General"),
                    (SettingsTab::Theme, "Theme"),
                    (SettingsTab::Forge, "Git hosting"),
                    (SettingsTab::Ai, "AI providers"),
                    (SettingsTab::Commit, "AI commit"),
                    (SettingsTab::Coder, "AI coder"),
                    (SettingsTab::Reviewer, "AI reviewer"),
                    (SettingsTab::Auditor, "AI auditor"),
                ]
                .into_iter()
                .filter(|(tab, _)| {
                    self.ai_enabled
                        || !matches!(
                            *tab,
                            SettingsTab::Ai
                                | SettingsTab::Coder
                                | SettingsTab::Reviewer
                                | SettingsTab::Auditor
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
                                SettingsTab::Coder => self.show_coder(ui),
                                SettingsTab::Reviewer => self.show_reviewer(ui),
                                SettingsTab::Auditor => self.show_auditor(ui),
                                SettingsTab::Commit => self.show_commit(ui),
                                SettingsTab::Forge => self.show_forge(ui, &mut actions),
                                SettingsTab::Theme => self.show_theme(ui, &mut actions),
                            }
                        });
                },
            );
            let status = self.status.clone();
            ui.add_space(8.0);
            crate::dialogs::footer_bar(ui, &status, |ui| {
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
}
