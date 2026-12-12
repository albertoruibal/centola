use super::*;

pub struct AgentSession {
    pub id: AgentKey,
    pub repo: RepoId,
    pub repo_path: PathBuf,
    pub changes: ReviewChanges,
    pub job: Option<ReviewJob>,
    /// Present for implementation sessions driven by the coding-agent harness.
    pub agent: Option<CodingAgentState>,
    pub selected_file: usize,
    pub panel: ReviewPanelTab,
    pub show_hidden_comments: bool,
    pub pending_save: bool,
    pub status: String,
}

impl AgentSession {
    pub fn with_job(repo: RepoId, changes: ReviewChanges, job: ReviewJob) -> Self {
        Self {
            id: AgentKey::default(),
            repo,
            repo_path: PathBuf::new(),
            changes,
            job: Some(job),
            agent: None,
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: String::new(),
        }
    }

    pub fn from_view(repo: RepoId, view: ReviewSessionView) -> Self {
        Self {
            id: AgentKey::default(),
            repo,
            repo_path: PathBuf::new(),
            changes: view.changes,
            job: Some(view.job),
            agent: None,
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: format!("loaded session {}", view.session.id),
        }
    }

    /// A new implementation session: a coding-agent task form waiting for input.
    pub fn new_agent(repo: RepoId) -> Self {
        let mut agent = CodingAgentState::default();
        agent.mode = AgentTaskMode::Feature;
        Self {
            id: AgentKey::default(),
            repo,
            repo_path: PathBuf::new(),
            changes: placeholder_changes(),
            job: None,
            agent: Some(agent),
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: String::new(),
        }
    }

    /// An implementation session restored from a persisted agent job.
    pub fn new_agent_with_job(repo: RepoId, job: AgentJob) -> Self {
        let mut agent = CodingAgentState::default();
        agent.mode = job.mode;
        agent.selected = Some(job.id.clone());
        agent.jobs = vec![job.clone()];
        agent.loaded = true;
        agent.status = format!("restored agent session {}", job.id);
        Self {
            id: AgentKey::default(),
            repo,
            repo_path: PathBuf::new(),
            changes: placeholder_changes(),
            job: None,
            agent: Some(agent),
            selected_file: 0,
            panel: ReviewPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: String::new(),
        }
    }

    pub fn job_id(&self) -> Option<&str> {
        self.job.as_ref().map(|job| job.id.as_str())
    }

    /// The ref the reviewed changes were taken from, so a fix starts from the
    /// same code the reviewer saw.
    pub fn reviewed_ref(&self) -> Option<String> {
        if let Some(compare) = &self.changes.compare
            && !compare.head_sha.trim().is_empty()
        {
            return Some(compare.head_sha.clone());
        }
        if let Some(commit) = &self.changes.commit
            && !commit.hash.trim().is_empty()
        {
            return Some(commit.hash.clone());
        }
        let head = self.changes.diff_refs.head_sha.trim();
        if !head.is_empty() {
            return Some(head.to_owned());
        }
        let branch = self.changes.mr.source_branch.trim();
        (!branch.is_empty()).then(|| branch.to_owned())
    }

    /// Build the coding-agent task for a "Fix with AI" request on a comment.
    pub fn fix_task(&self, comment: &ReviewComment) -> String {
        let mut task = String::from("Fix the issue reported by this code review comment.\n\n");
        task.push_str(&format!("File: {}\n", comment.file_path));
        if let Some(line) = comment.new_line {
            task.push_str(&format!("New line: {line}\n"));
        }
        if let Some(line) = comment.old_line {
            task.push_str(&format!("Old line: {line}\n"));
        }
        task.push_str(&format!("Severity: {:?}\n\n", comment.severity));
        let body = comment.body.trim();
        if body.is_empty() {
            task.push_str("Review comment: (no text provided)\n");
        } else {
            task.push_str("Review comment:\n");
            task.push_str(body);
            task.push('\n');
        }
        if let Some(file) = comment_file(&self.changes.files, &comment.file_path) {
            let lines = excerpt_lines(
                &file.diff,
                comment.old_line,
                comment.new_line,
                EXCERPT_CONTEXT,
            );
            if !lines.is_empty() {
                task.push_str("\nDiff context:\n```diff\n");
                for line in lines {
                    task.push_str(&line.text);
                    task.push('\n');
                }
                task.push_str("```\n");
            }
        }
        task.push_str(
            "\nMake the minimal change that resolves the comment and run the relevant tests.",
        );
        task
    }

    pub fn running_job_id(&self) -> Option<&str> {
        self.job
            .as_ref()
            .filter(|job| job.state == ReviewJobState::Running)
            .map(|job| job.id.as_str())
    }

    /// Whether this session has work in progress (review or implementation).
    pub fn is_busy(&self) -> bool {
        self.running_job_id().is_some()
            || self.agent.as_ref().is_some_and(CodingAgentState::is_busy)
    }

    pub fn is_implementation(&self) -> bool {
        self.agent.is_some()
    }

    pub fn is_merge_request(&self) -> bool {
        self.changes.commit.is_none() && self.changes.compare.is_none()
    }

    pub fn tab_author(&self) -> &str {
        if let Some(commit) = &self.changes.commit {
            commit.author.trim()
        } else {
            self.changes.mr.author.trim()
        }
    }

    pub fn tab_label(&self) -> String {
        if let Some(agent) = &self.agent {
            return agent.tab_label();
        }
        if let Some(compare) = &self.changes.compare {
            format!("{} → {}", compare.base_ref, compare.head_ref)
        } else if let Some(commit) = &self.changes.commit {
            commit.subject.clone()
        } else {
            self.changes.mr.title.clone()
        }
    }

    pub fn handle_result(&mut self, result: &CommandResult) -> bool {
        use git_centola_types::CommandResult as R;
        match result {
            R::ReviewStarted { job } => {
                self.job = Some(job.clone());
                self.status.clear();
                true
            }
            R::ReviewStartedWithChanges { job, changes } => {
                self.changes = changes.clone();
                self.job = Some(job.clone());
                self.selected_file = 0;
                self.status.clear();
                true
            }
            R::ReviewStatus { job } => {
                if self.job.as_ref().is_none_or(|current| current.id == job.id) {
                    self.job = Some(job.clone());
                }
                true
            }
            R::ReviewSessions { sessions } => {
                self.status = format!("{} saved session(s)", sessions.len());
                true
            }
            R::ReviewSessionLoaded { view } => {
                self.changes = view.changes.clone();
                self.job = Some(view.job.clone());
                self.selected_file = 0;
                self.show_hidden_comments = false;
                self.pending_save = false;
                self.status = format!("loaded session {}", view.session.id);
                true
            }
            R::ReviewSessionSaved { saved } => {
                self.status = if *saved {
                    "saved review comments".to_owned()
                } else {
                    "could not save review comments".to_owned()
                };
                true
            }
            R::ReviewSessionDeleted { deleted } => {
                self.status = if *deleted {
                    "deleted review session".to_owned()
                } else {
                    "could not delete review session".to_owned()
                };
                true
            }
            R::ReviewPosted { results } => {
                if let Some(job) = self.job.as_mut() {
                    for result in results {
                        if let Some(comment) = job
                            .comments
                            .iter_mut()
                            .find(|comment| comment.id == result.id)
                        {
                            if result.ok {
                                comment.status = ReviewCommentStatus::Posted;
                                comment.discussion_id = result.discussion_id.clone();
                                comment.error = None;
                            } else {
                                comment.status = ReviewCommentStatus::Failed;
                                comment.error = result.error.clone();
                            }
                        }
                    }
                }
                let posted = results.iter().filter(|result| result.ok).count();
                self.pending_save = true;
                self.status = format!("posted {posted} comment(s)");
                true
            }
            R::ReviewPaused { paused } => {
                if *paused {
                    if let Some(job) = self.job.as_mut() {
                        job.state = ReviewJobState::Paused;
                    }
                    self.status = "review paused".to_owned();
                } else {
                    self.status = "review not running".to_owned();
                }
                true
            }
            R::ReviewResumed { job } => {
                self.job = Some(job.clone());
                self.status = "review resumed".to_owned();
                true
            }
            R::ReviewCancelled { cancelled } => {
                if *cancelled {
                    if let Some(job) = self.job.as_mut() {
                        job.state = ReviewJobState::Cancelled;
                    }
                    self.status = "review cancelled".to_owned();
                } else {
                    self.status = "review could not be cancelled".to_owned();
                }
                true
            }
            R::ReviewApproved => {
                self.status = "request approved".to_owned();
                true
            }
            R::ReviewBranchCheckedOut { branch, message } => {
                self.status = format!("checked out {branch}: {message}");
                true
            }
            _ => false,
        }
    }

    /// Render the review actions for the Centola Reviewer window footer.
    ///
    /// Must be called from a right-to-left layout so the buttons line up with
    /// the dialog's bottom-right edge.
    pub(super) fn show_footer_actions(&self, ui: &mut egui::Ui) -> Vec<ReviewAction> {
        use crate::widgets::controls;

        let mut actions = Vec::new();
        if self.is_implementation() {
            return actions;
        }
        let is_merge_request = self.is_merge_request();
        let has_merge_request = is_merge_request && self.changes.mr.iid > 0;

        // The footer is laid out right-to-left, so widgets are added from the
        // right edge leftwards. Add them in reverse of the visual order:
        // Checkout · Open in browser · Pause/Resume · Approve.
        if has_merge_request {
            let response = controls::secondary_icon_button(
                ui,
                crate::icons::Icon::Review,
                "Approve",
                "Approve the merge request",
                true,
            );
            if response.clicked() {
                actions.push(ReviewAction::Approve {
                    iid: self.changes.mr.iid,
                    forge: Some(self.changes.forge),
                });
            }
        }
        if let Some(job) = &self.job {
            let toggle = match job.state {
                ReviewJobState::Running => Some((
                    crate::icons::Icon::Pause,
                    "Pause",
                    "Pause review",
                    ReviewAction::Pause(job.id.clone()),
                )),
                ReviewJobState::Paused | ReviewJobState::Error | ReviewJobState::Cancelled => {
                    Some((
                        crate::icons::Icon::Play,
                        "Resume",
                        "Resume review",
                        ReviewAction::Resume(job.id.clone()),
                    ))
                }
                ReviewJobState::Done => None,
            };
            if let Some((toggle_icon, toggle_label, toggle_tooltip, toggle_action)) = toggle {
                let response = controls::secondary_icon_button(
                    ui,
                    toggle_icon,
                    toggle_label,
                    toggle_tooltip,
                    true,
                );
                if response.clicked() {
                    actions.push(toggle_action);
                }
            }
        }
        if is_merge_request {
            let openable = crate::host::is_openable_url(&self.changes.mr.web_url);
            let response = controls::secondary_icon_button(
                ui,
                crate::icons::Icon::Open,
                "Open in browser",
                "Open the merge request in your browser",
                openable,
            );
            if response.clicked() {
                actions.push(ReviewAction::OpenUrl(self.changes.mr.web_url.clone()));
            }
        }
        if has_merge_request {
            let response = controls::secondary_icon_button(
                ui,
                crate::icons::Icon::Branch,
                "Checkout",
                "Checkout the merge request branch",
                true,
            );
            if response.clicked() {
                actions.push(ReviewAction::Checkout {
                    iid: self.changes.mr.iid,
                    kind: Some(self.changes.forge),
                    branch: self.changes.mr.source_branch.clone(),
                });
            }
        }
        actions
    }

    /// Render the implementation session's top status row. Like a review
    /// session, the status button doubles as the model-log opener.
    pub(super) fn show_agent_header(&self, ui: &mut egui::Ui) -> Vec<CodingAgentAction> {
        use crate::widgets::controls;
        use git_centola_types::AgentJobState;

        let mut actions = Vec::new();
        let Some(agent) = &self.agent else {
            return actions;
        };
        let Some(job) = agent.selected_job().or_else(|| agent.jobs.last()) else {
            return actions;
        };
        ui.add_space(8.0);
        let task = agent.task.trim();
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
                    status.push_str(&format_duration_ms(job.llm_duration_ms));
                }
                let response = controls::secondary_icon_button(
                    ui,
                    crate::icons::Icon::Document,
                    &status,
                    "Open model log",
                    true,
                );
                if response.clicked() {
                    actions.push(CodingAgentAction::OpenLog {
                        job: Box::new(job.clone()),
                        prompts: agent.prompts.clone(),
                    });
                }
            },
        );
        actions
    }

    /// Render the model log and pause/resume actions for an implementation
    /// session's footer.
    ///
    /// Must be called from a right-to-left layout so the buttons line up with
    /// the dialog's bottom-right edge.
    pub(super) fn show_footer_agent_actions(&self, ui: &mut egui::Ui) -> Vec<CodingAgentAction> {
        use crate::widgets::controls;
        use git_centola_types::AgentJobState;

        let mut actions = Vec::new();
        let Some(agent) = &self.agent else {
            return actions;
        };

        let actionable = |job: &&AgentJob| {
            matches!(
                job.state,
                AgentJobState::Running
                    | AgentJobState::AwaitingInput { .. }
                    | AgentJobState::Paused { .. }
            )
        };
        if let Some(job) = agent
            .selected_job()
            .filter(actionable)
            .or_else(|| agent.jobs.iter().find(actionable))
        {
            let toggle = match job.state {
                AgentJobState::Running | AgentJobState::AwaitingInput { .. } => Some((
                    crate::icons::Icon::Pause,
                    "Pause",
                    "Pause agent",
                    CodingAgentAction::Pause(job.id.clone()),
                )),
                AgentJobState::Paused { .. } => Some((
                    crate::icons::Icon::Play,
                    "Resume",
                    "Resume agent",
                    CodingAgentAction::Resume(job.id.clone()),
                )),
                _ => None,
            };
            if let Some((icon, label, tooltip, action)) = toggle {
                let response = controls::secondary_icon_button(ui, icon, label, tooltip, true);
                if response.clicked() {
                    actions.push(action);
                }
            }
        }

        actions
    }

    fn review_status(&self) -> Option<String> {
        self.job.as_ref().map(|job| {
            let mut status = format!("Review {:?}", job.state);
            if job.llm_duration_ms > 0 {
                status.push_str(" · ");
                status.push_str(&format_duration_ms(job.llm_duration_ms));
            }
            status.push_str(&format!(
                " · batch {} / {} · step {}",
                job.batch_index.max(1),
                job.batch_total.max(1),
                job.batch_step.max(1)
            ));
            status
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui, diff: &mut DiffViewer) -> Vec<ReviewAction> {
        let mut actions = Vec::new();
        if self.is_implementation() {
            return actions;
        }
        ui.add_space(8.0);
        let is_merge_request = self.is_merge_request();

        let status = self.review_status();

        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                let (description, strong) = if let Some(compare) = &self.changes.compare {
                    (
                        format!(
                            "{} → {} · {:?} · {} ahead / {} behind",
                            compare.base_ref,
                            compare.head_ref,
                            compare.mode,
                            compare.ahead,
                            compare.behind
                        ),
                        false,
                    )
                } else if let Some(commit) = &self.changes.commit {
                    (
                        format!("Commit: {} {}", commit.short_hash, commit.subject),
                        true,
                    )
                } else {
                    let kind = match self.changes.forge {
                        ForgeKind::GitLab => "Merge request",
                        ForgeKind::GitHub => "Pull request",
                    };
                    (
                        format!(
                            "{}: {} → {} · {:?}",
                            kind,
                            self.changes.mr.source_branch,
                            self.changes.mr.target_branch,
                            self.changes.forge
                        ),
                        false,
                    )
                };
                author_icon(ui, self.tab_author());
                let description = egui::RichText::new(description);
                let description = if strong {
                    description.strong()
                } else {
                    description.weak()
                };
                ui.add(egui::Label::new(description).truncate());
            },
            |ui| {
                if let Some(job) = &self.job
                    && let Some(batch) = job.stalled_batch
                {
                    ui.colored_label(
                        theme::WARNING,
                        format!("batch {} appears stalled", batch.max(1)),
                    );
                }
                if let Some(status) = &status {
                    let response = crate::widgets::controls::secondary_icon_button(
                        ui,
                        crate::icons::Icon::Document,
                        status,
                        "Open model log",
                        true,
                    );
                    if response.clicked()
                        && let Some(job) = &self.job
                    {
                        actions.push(ReviewAction::OpenLog(Box::new(job.clone())));
                    }
                }
            },
        );
        if let Some(job) = &self.job
            && let Some(error) = &job.error
        {
            ui.colored_label(theme::DANGER, error);
        }

        let iid = self.changes.mr.iid;
        let diff_refs = self.changes.diff_refs.clone();
        let forge = is_merge_request.then_some(self.changes.forge);
        let comment_count = self.job.as_ref().map(|job| job.comments.len()).unwrap_or(0);

        show_panel_tabs(ui, &mut self.panel, comment_count);
        let panel_height = ui.available_height().max(160.0);
        ui.set_min_height(ui.available_height());
        let comments_salt = format!(
            "agent-comments-{}",
            self.job_id().unwrap_or("pending").to_owned()
        );
        match self.panel {
            ReviewPanelTab::Diff => {
                let diff_height = (panel_height - ui.spacing().item_spacing.y).max(160.0);
                show_changes(
                    ui,
                    &self.changes,
                    &mut self.selected_file,
                    diff,
                    diff_height,
                    "agent-files",
                );
            }
            ReviewPanelTab::Comments => {
                let mut outgoing = Vec::new();
                let mut fixes = Vec::new();
                if let Some(job) = self.job.as_mut() {
                    if job.comments.is_empty() {
                        ui.weak("No review comments yet.");
                    } else {
                        let outcome = show_comments(
                            ui,
                            &mut job.comments,
                            &self.changes.files,
                            true,
                            iid > 0 && is_merge_request,
                            forge,
                            &mut self.show_hidden_comments,
                            (panel_height - 30.0).max(120.0),
                            &comments_salt,
                        );
                        if outcome.dirty {
                            self.pending_save = true;
                        }
                        outgoing = outcome.send;
                        fixes = outcome.fix;
                    }
                } else {
                    ui.weak("Start a review to collect comments.");
                }
                for comment in fixes {
                    actions.push(ReviewAction::FixWithAi { comment });
                }
                for comment in outgoing {
                    actions.push(ReviewAction::PostComments {
                        iid,
                        comments: vec![comment],
                        diff_refs: diff_refs.clone(),
                        forge,
                    });
                }
            }
        }

        if self.pending_save
            && let Some(job) = &self.job
        {
            actions.push(ReviewAction::SaveComments {
                session_id: job.id.clone(),
                comments: job.comments.clone(),
            });
            self.pending_save = false;
        }

        actions
    }
}
