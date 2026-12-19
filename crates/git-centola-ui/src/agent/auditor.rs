use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use git_centola_types::{
    AuditJob, AuditJobState, AuditReportFormat, AuditScope, AuditSession, AuditSessionView,
    AuditSeverity, RepoId,
};

const POLL_INTERVAL: Duration = Duration::from_millis(800);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AuditScopeKind {
    #[default]
    Repository,
    Commit,
    Compare,
}

#[derive(Debug, Clone)]
pub enum AuditorAction {
    Start {
        repo: RepoId,
        scope: AuditScope,
    },
    Refresh {
        repo: RepoId,
    },
    Load {
        repo: RepoId,
        job_id: String,
    },
    Status {
        repo: RepoId,
        job_id: String,
    },
    Delete {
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
}

pub struct AuditorState {
    pub open: bool,
    pub scope_kind: AuditScopeKind,
    pub rev: String,
    pub hash: String,
    pub base: String,
    pub head: String,
    pub job: Option<AuditJob>,
    pub sessions: Vec<AuditSession>,
    pub status: String,
    pub starting: bool,
    pub loaded: bool,
    pub export_path: String,
    pub sessions_repo: Option<RepoId>,
    last_poll: Instant,
}

impl Default for AuditorState {
    fn default() -> Self {
        Self {
            open: false,
            scope_kind: AuditScopeKind::Repository,
            rev: "HEAD".to_owned(),
            hash: String::new(),
            base: String::new(),
            head: String::new(),
            job: None,
            sessions: Vec::new(),
            status: String::new(),
            starting: false,
            loaded: false,
            export_path: "audit-report.json".to_owned(),
            sessions_repo: None,
            last_poll: Instant::now(),
        }
    }
}

impl AuditorState {
    pub fn has_running_auditor(&self) -> bool {
        self.starting
            || self
                .job
                .as_ref()
                .is_some_and(|job| job.state == AuditJobState::Running)
    }

    pub fn apply_job(&mut self, job: AuditJob) {
        self.starting = false;
        self.status = format!("audit {:?}", job.state);
        self.job = Some(job);
    }

    pub fn apply_view(&mut self, view: AuditSessionView) {
        self.status = format!("loaded audit session {}", view.session.id);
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

    pub fn show(&mut self, ctx: &egui::Context, repo: Option<RepoId>) -> Vec<AuditorAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut open = self.open;
        egui::Window::new("centola auditor window")
            .id(egui::Id::unique("centola-auditor-window"))
            .open(&mut open)
            .default_size(egui::vec2(1040.0, 720.0))
            .min_size(egui::vec2(620.0, 440.0))
            .show(ctx, |ui| {
                let palette = crate::theme::active_palette(ui);
                ui.horizontal(|ui| {
                    let (logo_rect, _) =
                        ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                    crate::icons::paint_auditor_logo(ui.painter(), logo_rect);
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Auditor")
                            .font(egui::FontId::new(16.0, crate::theme::semibold_family()))
                            .color(palette.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.status.is_empty() {
                            ui.weak(&self.status);
                        }
                    });
                });
                ui.separator();
                let Some(repo) = repo else {
                    ui.weak("Open a repository to run a security audit.");
                    return;
                };
                if !self.loaded || self.sessions_repo != Some(repo) {
                    self.sessions_repo = Some(repo);
                    self.loaded = true;
                    actions.push(AuditorAction::Refresh { repo });
                }

                ui.label(
                    egui::RichText::new("New audit")
                        .font(egui::FontId::new(13.0, crate::theme::semibold_family()))
                        .color(palette.text),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("Scope");
                    egui::ComboBox::from_id_salt("auditor-scope-kind")
                        .selected_text(match self.scope_kind {
                            AuditScopeKind::Repository => "Whole repository",
                            AuditScopeKind::Commit => "Commit diff",
                            AuditScopeKind::Compare => "Branch compare",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.scope_kind,
                                AuditScopeKind::Repository,
                                "Whole repository",
                            );
                            ui.selectable_value(
                                &mut self.scope_kind,
                                AuditScopeKind::Commit,
                                "Commit diff",
                            );
                            ui.selectable_value(
                                &mut self.scope_kind,
                                AuditScopeKind::Compare,
                                "Branch compare",
                            );
                        });
                    match self.scope_kind {
                        AuditScopeKind::Repository => {
                            ui.label("Revision");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.rev)
                                    .hint_text("HEAD")
                                    .desired_width(120.0),
                            );
                        }
                        AuditScopeKind::Commit => {
                            ui.label("Commit");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.hash)
                                    .hint_text("hash or ref")
                                    .desired_width(180.0),
                            );
                        }
                        AuditScopeKind::Compare => {
                            ui.label("Base");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.base)
                                    .hint_text("main")
                                    .desired_width(120.0),
                            );
                            ui.label("Head");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.head)
                                    .hint_text("feature")
                                    .desired_width(120.0),
                            );
                        }
                    }
                    let can_start = !self.has_running_auditor() && !self.starting;
                    if ui
                        .add_enabled(can_start, egui::Button::new("Start audit"))
                        .clicked()
                    {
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
                            self.status = "Starting audit…".to_owned();
                            actions.push(AuditorAction::Start { repo, scope });
                        } else {
                            self.status = "Enter the commit/ref fields for this scope.".to_owned();
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Sessions")
                            .font(egui::FontId::new(13.0, crate::theme::semibold_family()))
                            .color(palette.text),
                    );
                    if ui.button("Refresh").clicked() {
                        actions.push(AuditorAction::Refresh { repo });
                    }
                    if let Some(job) = self.job.clone() {
                        match job.state {
                            AuditJobState::Running => {
                                if ui.button("Pause").clicked() {
                                    actions.push(AuditorAction::Pause {
                                        repo,
                                        job_id: job.id.clone(),
                                    });
                                }
                            }
                            AuditJobState::Paused | AuditJobState::Error
                                if ui.button("Resume").clicked() =>
                            {
                                actions.push(AuditorAction::Resume {
                                    repo,
                                    job_id: job.id.clone(),
                                });
                            }
                            _ => {}
                        }
                        if matches!(
                            job.state,
                            AuditJobState::Running | AuditJobState::Paused
                        ) && ui.button("Cancel").clicked()
                        {
                            actions.push(AuditorAction::Cancel {
                                repo,
                                job_id: job.id.clone(),
                            });
                        }
                    }
                });
                if !self.sessions.is_empty() {
                    egui::ScrollArea::horizontal()
                        .id_salt("auditor-sessions")
                        .max_height(86.0)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for session in self.sessions.clone() {
                                    ui.group(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(format!(
                                                "{} · {:?}",
                                                session.scope.summary(),
                                                session.state
                                            ));
                                            if ui.small_button("Open").clicked() {
                                                actions.push(AuditorAction::Load {
                                                    repo,
                                                    job_id: session.id.clone(),
                                                });
                                            }
                                            if ui.small_button("Delete").clicked() {
                                                actions.push(AuditorAction::Delete {
                                                    repo,
                                                    job_id: session.id.clone(),
                                                });
                                            }
                                        });
                                        ui.weak(format!(
                                            "{} finding(s) · {} · {}",
                                            session.finding_count,
                                            crate::agent::reviewer::format_timestamp(session.updated_at),
                                            session.id
                                        ));
                                    });
                                }
                            });
                        });
                }
                ui.separator();

                let Some(job) = self.job.clone() else {
                    ui.weak("No audit selected. Start an audit above or open a saved audit session.");
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · {:?} · batch {}/{}",
                            job.scope.summary(),
                            job.state,
                            job.batch_index,
                            job.batch_total.max(1)
                        ))
                        .font(egui::FontId::new(13.0, crate::theme::semibold_family())),
                    );
                    ui.label(format!("{} finding(s)", job.findings.len()));
                    if let Some(error) = &job.error {
                        ui.colored_label(palette.danger, error);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Export to");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.export_path)
                            .desired_width(220.0),
                    );
                    let base = self.export_path.trim().to_owned();
                    if ui.button("JSON").clicked() {
                        let path = if base.is_empty() {
                            PathBuf::from("audit-report.json")
                        } else {
                            PathBuf::from(with_extension(&base, "json"))
                        };
                        actions.push(AuditorAction::Export {
                            repo,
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
                            repo,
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
                            repo,
                            job_id: job.id.clone(),
                            format: AuditReportFormat::Sarif,
                            path,
                        });
                    }
                });
                ui.separator();
                let mut findings = job.findings.clone();
                findings.sort_by_key(|finding| std::cmp::Reverse(finding.severity));
                if findings.is_empty() {
                    ui.weak("No findings reported yet.");
                }
                egui::ScrollArea::vertical()
                    .id_salt("auditor-findings")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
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
                                        ui.label(
                                            egui::RichText::new(&finding.title).strong(),
                                        );
                                        ui.weak(format!(
                                            "{} · {}",
                                            finding.category,
                                            finding
                                                .cwe
                                                .as_deref()
                                                .unwrap_or("")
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
                                        self.status = "copied fix task to clipboard".to_owned();
                                    }
                                });
                            ui.add_space(4.0);
                        }
                    });
                if self.has_running_auditor()
                    && self.last_poll.elapsed() >= POLL_INTERVAL
                {
                    self.last_poll = Instant::now();
                    actions.push(AuditorAction::Status {
                        repo,
                        job_id: job.id,
                    });
                }
            });
        self.open = open;
        actions
    }
}

fn with_extension(base: &str, extension: &str) -> String {
    let lower = base.to_ascii_lowercase();
    for known in [".json", ".md", ".markdown", ".sarif"] {
        if lower.ends_with(known) {
            return format!("{}{extension}", &base[..base.len() - known.len()]);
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
