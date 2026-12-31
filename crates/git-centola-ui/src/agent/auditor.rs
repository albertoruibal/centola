use std::path::PathBuf;

use eframe::egui;
use git_centola_types::{
    AuditJob, AuditJobState, AuditReportFormat, AuditRule, AuditScope, AuditSessionView,
    AuditSeverity, ModelRef, PublicAiSettings, RepoId,
};

use crate::status::StatusMessage;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AuditScopeKind {
    #[default]
    Repository,
    Commit,
    Compare,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AuditorPanel {
    #[default]
    Audit,
    Issues,
}

#[derive(Debug, Clone)]
pub enum AuditorAction {
    Start {
        repo: RepoId,
        scope: AuditScope,
        model: Option<ModelRef>,
        instructions: String,
    },
    Status {
        repo: RepoId,
        job_id: String,
    },
    Pause {
        repo: RepoId,
        job_id: String,
    },
    Resume {
        repo: RepoId,
        job_id: String,
    },
    Cancel {
        repo: RepoId,
        job_id: String,
    },
    Export {
        repo: RepoId,
        job_id: String,
        format: AuditReportFormat,
        path: PathBuf,
    },
    OpenLog(Box<AuditJob>),
}

pub struct AuditorState {
    pub scope_kind: AuditScopeKind,
    pub instructions: String,
    pub model: Option<ModelRef>,
    pub rev: String,
    pub hash: String,
    pub base: String,
    pub head: String,
    pub job: Option<AuditJob>,
    pub status: StatusMessage,
    pub starting: bool,
    pub export_path: String,
    pub panel: AuditorPanel,
    poll: super::controls::PollState,
}

impl Default for AuditorState {
    fn default() -> Self {
        Self {
            scope_kind: AuditScopeKind::Repository,
            instructions: AuditRule::default().instructions,
            model: None,
            rev: "HEAD".to_owned(),
            hash: String::new(),
            base: String::new(),
            head: String::new(),
            job: None,
            status: StatusMessage::default(),
            starting: false,
            export_path: "audit-report.json".to_owned(),
            panel: AuditorPanel::Audit,
            poll: super::controls::PollState::default(),
        }
    }
}

pub(super) fn job_error_message(job: &AuditJob) -> StatusMessage {
    let error = job.error.as_deref().map(str::trim).unwrap_or("");
    StatusMessage::error(if error.is_empty() {
        "Audit failed"
    } else {
        error
    })
}

impl AuditorState {
    pub fn for_scope(scope: &AuditScope, instructions: String) -> Self {
        let mut state = Self {
            instructions,
            ..Self::default()
        };
        state.set_scope(scope);
        state
    }

    pub(super) fn set_scope(&mut self, scope: &AuditScope) {
        match scope {
            AuditScope::Repository { rev } => {
                self.scope_kind = AuditScopeKind::Repository;
                if !rev.trim().is_empty() {
                    self.rev = rev.trim().to_owned();
                }
            }
            AuditScope::Commit { hash } => {
                self.scope_kind = AuditScopeKind::Commit;
                self.hash = hash.trim().to_owned();
            }
            AuditScope::Compare { base, head } => {
                self.scope_kind = AuditScopeKind::Compare;
                self.base = base.trim().to_owned();
                self.head = head.trim().to_owned();
            }
            AuditScope::Request { .. } => {}
        }
    }

    pub fn scope_label(&self) -> String {
        match self.scope_kind {
            AuditScopeKind::Repository => {
                let rev = self.rev.trim();
                let rev = if rev.is_empty() { "HEAD" } else { rev };
                format!("Whole repository at {rev}")
            }
            AuditScopeKind::Commit => {
                let hash = self.hash.trim();
                let short: String = hash.chars().take(8).collect();
                if short.is_empty() {
                    "Commit".to_owned()
                } else {
                    format!("Commit {short}")
                }
            }
            AuditScopeKind::Compare => {
                let base = self.base.trim();
                let head = self.head.trim();
                if base.is_empty() && head.is_empty() {
                    "Branch compare".to_owned()
                } else {
                    format!("Branch compare: {base} → {head}")
                }
            }
        }
    }

    pub fn has_running_auditor(&self) -> bool {
        self.starting
            || self
                .job
                .as_ref()
                .is_some_and(|job| job.state == AuditJobState::Running)
    }

    pub fn is_busy(&self) -> bool {
        self.has_running_auditor()
    }

    pub fn tab_label(&self) -> String {
        self.job
            .as_ref()
            .map(|job| job.scope.summary())
            .unwrap_or_else(|| "New audit".to_owned())
    }

    /// Whether the audit recorded findings that are still worth acting on.
    pub fn has_changes_to_merge(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| !job.findings.is_empty())
    }

    pub fn job_id(&self) -> Option<&str> {
        self.job.as_ref().map(|job| job.id.as_str())
    }

    pub(super) fn model_log_status(&self) -> Option<String> {
        let job = self.job.as_ref()?;
        let mut status = format!("Audit {:?} · {} prompts", job.state, job.prompts.len());
        super::controls::append_token_totals(&mut status, job.context_usage.as_ref());
        super::controls::append_context_usage(&mut status, job.context_usage.as_ref());
        Some(status)
    }

    pub fn apply_job(&mut self, job: AuditJob) {
        let was_error = self
            .job
            .as_ref()
            .is_some_and(|current| current.state == AuditJobState::Error);
        let is_error = job.state == AuditJobState::Error;
        self.starting = false;
        if is_error && !was_error {
            self.status = job_error_message(&job);
        } else if !is_error {
            self.status.set_info(format!("audit {:?}", job.state));
        }
        if !job.instructions.trim().is_empty() {
            self.instructions = job.instructions.clone();
        }
        self.job = Some(job);
    }

    pub fn apply_view(&mut self, view: AuditSessionView) {
        self.status
            .set_info(format!("loaded audit session {}", view.session.id));
        self.set_scope(&view.job.scope);
        if !view.job.instructions.trim().is_empty() {
            self.instructions = view.job.instructions.clone();
        }
        self.job = Some(view.job);
    }

    fn selected_scope(&self) -> AuditScope {
        match self.scope_kind {
            AuditScopeKind::Repository => AuditScope::Repository {
                rev: if self.rev.trim().is_empty() {
                    "HEAD".to_owned()
                } else {
                    self.rev.trim().to_owned()
                },
            },
            AuditScopeKind::Commit => AuditScope::Commit {
                hash: self.hash.trim().to_owned(),
            },
            AuditScopeKind::Compare => AuditScope::Compare {
                base: self.base.trim().to_owned(),
                head: self.head.trim().to_owned(),
            },
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        repo: &mut RepoId,
        repos: &[(RepoId, String)],
        ai: &PublicAiSettings,
    ) -> Vec<AuditorAction> {
        let mut actions = Vec::new();
        let palette = crate::theme::active_palette(ui);

        let scope_label = self.scope_label();
        let summary = self.job.as_ref().map(|job| {
            format!(
                "{:?} · batch {}/{} · {} finding(s)",
                job.state,
                job.batch_index,
                job.batch_total.max(1),
                job.findings.len()
            )
        });
        let issue_count = self.job.as_ref().map(|job| job.findings.len()).unwrap_or(0);
        let issues_label = if issue_count > 0 {
            format!("Issues ({issue_count})")
        } else {
            "Issues".to_owned()
        };
        super::controls::session_tab_bar(
            ui,
            &mut self.panel,
            &[
                (AuditorPanel::Audit, "Audit".to_owned()),
                (AuditorPanel::Issues, issues_label),
            ],
        );
        ui.add_space(8.0);

        super::controls::session_content(ui, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(scope_label).strong()).truncate());
            if let Some(summary) = &summary {
                ui.add(egui::Label::new(egui::RichText::new(summary).weak()).truncate());
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt(ui.scope_id().with("auditor-body"))
                .auto_shrink([false, false])
                .show(ui, |ui| match self.panel {
                AuditorPanel::Audit => {
                    let instructions_caption = ui.label("Instructions");
                    if self.job.is_some() || self.starting {
                        ui.add(egui::Label::new(&self.instructions).wrap())
                            .labelled_by(instructions_caption.id);
                    } else {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.instructions)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY)
                                .hint_text("What should the security auditor focus on?"),
                        )
                        .labelled_by(instructions_caption.id);
                    }
                    ui.add_space(4.0);
                    let can_start = !self.has_running_auditor() && !self.starting;
                    ui.horizontal(|ui| {
                        if self.scope_kind == AuditScopeKind::Repository {
                            let repo_caption = ui.label("Repo");
                            egui::ComboBox::from_id_salt(ui.scope_id().with("auditor-repo"))
                                .selected_text(repo_label(*repo, repos))
                                .show_ui(ui, |ui| {
                                    for (id, name) in repos {
                                        ui.selectable_value(repo, *id, name);
                                    }
                                })
                                .response
                                .labelled_by(repo_caption.id);
                            ui.label("Revision");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.rev)
                                    .hint_text("HEAD")
                                    .desired_width(120.0),
                            );
                        }
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                let start_clicked = crate::widgets::controls::primary_icon_button(
                                    ui,
                                    crate::icons::Icon::Play,
                                    "Start audit",
                                    "Start the audit",
                                    can_start,
                                )
                                .clicked();
                                let model = super::controls::model_combo(
                                    ui,
                                    ui.scope_id().with("auditor-model"),
                                    &mut self.model,
                                    ai,
                                );
                                if start_clicked {
                                    let scope = self.selected_scope();
                                    let valid = match &scope {
                                        AuditScope::Commit { hash } => !hash.is_empty(),
                                        AuditScope::Compare { base, head } => {
                                            !base.is_empty() && !head.is_empty()
                                        }
                                        _ => true,
                                    };
                                    if valid {
                                        self.starting = true;
                                        self.status.set_info("Starting audit…");
                                        actions.push(AuditorAction::Start {
                                            repo: *repo,
                                            scope,
                                            model,
                                            instructions: self.instructions.trim().to_owned(),
                                        });
                                    } else {
                                        self.status.set_error(
                                            "Enter the commit/ref fields for this scope.",
                                        );
                                    }
                                }
                            },
                        );
                    });
                    ui.separator();

                    let Some(job) = self.job.clone() else {
                        ui.weak("No audit selected. Configure a scope and start an audit.");
                        return;
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Export to");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.export_path).desired_width(220.0),
                        );
                        let base = self.export_path.trim().to_owned();
                        if ui.button("JSON").clicked() {
                            let path = if base.is_empty() {
                                PathBuf::from("audit-report.json")
                            } else {
                                PathBuf::from(with_extension(&base, "json"))
                            };
                            actions.push(AuditorAction::Export {
                                repo: *repo,
                                job_id: job.id.clone(),
                                format: AuditReportFormat::Json,
                                path,
                            });
                        }
                        if ui.button("Markdown").clicked() {
                            let path = if base.is_empty() {
                                PathBuf::from("audit-report.md")
                            } else {
                                PathBuf::from(with_extension(&base, "md"))
                            };
                            actions.push(AuditorAction::Export {
                                repo: *repo,
                                job_id: job.id.clone(),
                                format: AuditReportFormat::Markdown,
                                path,
                            });
                        }
                        if ui.button("SARIF").clicked() {
                            let path = if base.is_empty() {
                                PathBuf::from("audit-report.sarif.json")
                            } else {
                                PathBuf::from(with_extension(&base, "sarif.json"))
                            };
                            actions.push(AuditorAction::Export {
                                repo: *repo,
                                job_id: job.id.clone(),
                                format: AuditReportFormat::Sarif,
                                path,
                            });
                        }
                    });
                }
                AuditorPanel::Issues => {
                    let Some(job) = self.job.clone() else {
                        ui.weak("No audit selected. Configure a scope and start an audit.");
                        return;
                    };
                    let mut findings = job.findings.clone();
                    findings.sort_by_key(|finding| std::cmp::Reverse(finding.severity));
                    if findings.is_empty() {
                        ui.weak("No findings reported yet.");
                    }
                    for finding in findings {
                        let color = severity_color(finding.severity, palette);
                        egui::Frame::new()
                            .fill(palette.panel)
                            .stroke(egui::Stroke::new(1.0, palette.border))
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.colored_label(
                                        color,
                                        egui::RichText::new(finding.severity.label()).strong(),
                                    );
                                    ui.label(egui::RichText::new(&finding.title).strong());
                                    ui.weak(format!(
                                        "{} · {}",
                                        finding.category,
                                        finding.cwe.as_deref().unwrap_or("")
                                    ));
                                });
                                let location = match (finding.line_start, finding.line_end) {
                                    (Some(start), Some(end)) if end != start => {
                                        format!("{}:{start}-{end}", finding.file_path)
                                    }
                                    (Some(start), _) => {
                                        format!("{}:{start}", finding.file_path)
                                    }
                                    _ => finding.file_path.clone(),
                                };
                                ui.weak(format!(
                                    "{location} · confidence {:?}{}",
                                    finding.confidence,
                                    if finding.in_diff { " · changed line" } else { "" }
                                ));
                                ui.add_space(3.0);
                                ui.label(format!("Evidence: {}", finding.evidence));
                                ui.label(format!("Impact: {}", finding.impact));
                                ui.label(format!("Remediation: {}", finding.remediation));
                                if ui.small_button("Copy fix task").clicked() {
                                    let task = format!(
                                        "Fix this security finding.\n\nTitle: {}\nSeverity: {}\nFile: {}\nEvidence: {}\nImpact: {}\nRemediation: {}",
                                        finding.title,
                                        finding.severity.label(),
                                        location,
                                        finding.evidence,
                                        finding.impact,
                                        finding.remediation
                                    );
                                    ui.ctx().copy_text(task);
                                    self.status.set_info("copied fix task to clipboard");
                                }
                            });
                        ui.add_space(4.0);
                    }
                }
            });
        });

        if let Some(job) = self.job.as_ref()
            && self.poll.due(ui, job.state == AuditJobState::Running)
        {
            actions.push(AuditorAction::Status {
                repo: *repo,
                job_id: job.id.clone(),
            });
        }
        actions
    }

    pub(super) fn show_actions(
        &self,
        ui: &mut egui::Ui,
        repo: RepoId,
        compact: bool,
    ) -> Vec<AuditorAction> {
        use super::controls::{RunControl, run_control_button};

        let mut actions = Vec::new();
        let Some(job) = &self.job else {
            return actions;
        };
        if matches!(job.state, AuditJobState::Running | AuditJobState::Paused)
            && run_control_button(ui, RunControl::Cancel, "audit", compact)
        {
            actions.push(AuditorAction::Cancel {
                repo,
                job_id: job.id.clone(),
            });
        }
        match job.state {
            AuditJobState::Running => {
                if run_control_button(ui, RunControl::Pause, "audit", compact) {
                    actions.push(AuditorAction::Pause {
                        repo,
                        job_id: job.id.clone(),
                    });
                }
            }
            AuditJobState::Paused | AuditJobState::Error => {
                if run_control_button(ui, RunControl::Resume, "audit", compact) {
                    actions.push(AuditorAction::Resume {
                        repo,
                        job_id: job.id.clone(),
                    });
                }
            }
            AuditJobState::Done | AuditJobState::Cancelled => {}
        }
        actions
    }

    pub(super) fn actions_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        use super::controls::{RunControl, run_control_width};
        let spacing = ui.spacing().item_spacing.x;
        let Some(job) = &self.job else {
            return 0.0;
        };
        let mut controls = Vec::new();
        if matches!(job.state, AuditJobState::Running | AuditJobState::Paused) {
            controls.push(RunControl::Cancel);
        }
        match job.state {
            AuditJobState::Running => controls.push(RunControl::Pause),
            AuditJobState::Paused | AuditJobState::Error => controls.push(RunControl::Resume),
            AuditJobState::Done | AuditJobState::Cancelled => {}
        }
        let widths: f32 = controls
            .iter()
            .map(|control| run_control_width(ui, *control, compact))
            .sum();
        widths + spacing * (controls.len().saturating_sub(1) as f32)
    }
}

fn repo_label(repo: RepoId, repos: &[(RepoId, String)]) -> String {
    repos
        .iter()
        .find(|(id, _)| *id == repo)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| format!("Repository {}", repo.0))
}

fn with_extension(base: &str, extension: &str) -> String {
    let lower = base.to_ascii_lowercase();
    for known in [".json", ".md", ".markdown", ".sarif"] {
        if lower.ends_with(known) {
            return format!("{}.{extension}", &base[..base.len() - known.len()]);
        }
    }
    format!("{base}.{extension}")
}

fn severity_color(severity: AuditSeverity, palette: &crate::theme::Palette) -> egui::Color32 {
    match severity {
        AuditSeverity::Critical | AuditSeverity::High => palette.danger,
        AuditSeverity::Medium => palette.warning,
        AuditSeverity::Low | AuditSeverity::Info => palette.accent,
    }
}
