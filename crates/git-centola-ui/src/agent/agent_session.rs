use super::*;

/// Status mark shown as a session tab icon: waiting for the user's answer to
/// a question, running, paused or finished with nothing left to merge, or
/// paused or finished with changes to merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionTabStatus {
    Question,
    Running,
    Idle,
    Changes,
}

pub(crate) enum SessionLogAction {
    Reviewer(ReviewerAction),
    Coder(AgentKey, CoderAction),
    Auditor(AgentKey, AuditorAction),
}

pub struct AgentSession {
    pub id: AgentKey,
    pub repo: RepoId,
    pub repo_path: PathBuf,
    pub changes: ReviewChanges,
    pub job: Option<ReviewJob>,
    /// Present for implementation sessions driven by the coding-agent harness.
    pub coder: Option<CoderState>,
    pub auditor: Option<AuditorState>,
    pub selected_file: usize,
    pub panel: ReviewerPanelTab,
    pub show_hidden_comments: bool,
    pub pending_save: bool,
    pub status: StatusMessage,
    /// Editable initial prompt for a pending review, or the prompt a started
    /// review was launched with.
    pub review_prompt: String,
    /// Model selected for a pending review; `None` uses the preferred model.
    pub review_model: Option<ModelRef>,
    /// Set while a review is being composed in the Conversation tab.
    pub pending_review: Option<ReviewStartTarget>,
    pub review_starting: bool,
}

impl AgentSession {
    fn base(repo: RepoId) -> Self {
        Self {
            id: AgentKey::default(),
            repo,
            repo_path: PathBuf::new(),
            changes: placeholder_changes(),
            job: None,
            coder: None,
            auditor: None,
            selected_file: 0,
            panel: ReviewerPanelTab::Diff,
            show_hidden_comments: false,
            pending_save: false,
            status: StatusMessage::default(),
            review_prompt: String::new(),
            review_model: None,
            pending_review: None,
            review_starting: false,
        }
    }

    pub fn with_job(repo: RepoId, changes: ReviewChanges, job: ReviewJob) -> Self {
        let review_prompt = job.instructions.clone();
        let status = Self::status_for_review_job(&job);
        Self {
            changes,
            job: Some(job),
            status,
            review_prompt,
            ..Self::base(repo)
        }
    }

    pub fn from_view(repo: RepoId, view: ReviewSessionView) -> Self {
        let review_prompt = view.job.instructions.clone();
        let status = if view.job.state == ReviewJobState::Error {
            Self::status_for_review_job(&view.job)
        } else {
            StatusMessage::info(format!("loaded session {}", view.session.id))
        };
        Self {
            changes: view.changes,
            job: Some(view.job),
            status,
            review_prompt,
            ..Self::base(repo)
        }
    }

    fn status_for_review_job(job: &ReviewJob) -> StatusMessage {
        if job.state != ReviewJobState::Error {
            return StatusMessage::default();
        }
        let error = job.error.as_deref().map(str::trim).unwrap_or("");
        StatusMessage::error(if error.is_empty() {
            "Review failed"
        } else {
            error
        })
    }

    /// A new review draft waiting for its initial prompt in the Conversation
    /// tab.
    pub fn new_pending_review(repo: RepoId, target: ReviewStartTarget, prompt: String) -> Self {
        Self {
            panel: ReviewerPanelTab::Conversation,
            review_prompt: prompt,
            pending_review: Some(target),
            ..Self::base(repo)
        }
    }

    pub fn finish_review_start(&mut self, changes: ReviewChanges, job: ReviewJob) {
        if !job.instructions.trim().is_empty() {
            self.review_prompt = job.instructions.clone();
        }
        self.changes = changes;
        self.job = Some(job);
        self.pending_review = None;
        self.review_starting = false;
        self.status.clear();
        self.selected_file = 0;
    }

    /// A new implementation session: a coding-agent task form waiting for input.
    pub fn new_coder(repo: RepoId) -> Self {
        Self {
            coder: Some(CoderState::default()),
            ..Self::base(repo)
        }
    }

    /// An implementation session restored from a persisted agent job.
    pub fn new_coder_with_job(repo: RepoId, job: AgentJob) -> Self {
        let mut agent = CoderState::default();
        agent.selected = Some(job.id.clone());
        agent.jobs = vec![job.clone()];
        agent.loaded = true;
        agent.status = if matches!(job.state, git_centola_types::AgentJobState::Failed { .. }) {
            super::coder::job_error_message(&job)
        } else {
            StatusMessage::info(format!("restored agent session {}", job.id))
        };
        let status = agent.status.clone();
        Self {
            coder: Some(agent),
            status,
            ..Self::base(repo)
        }
    }

    pub fn new_auditor(repo: RepoId) -> Self {
        Self {
            auditor: Some(AuditorState::default()),
            ..Self::base(repo)
        }
    }

    pub fn new_pending_audit(repo: RepoId, scope: AuditScope, instructions: String) -> Self {
        Self {
            auditor: Some(AuditorState::for_scope(&scope, instructions)),
            ..Self::base(repo)
        }
    }

    pub fn new_auditor_with_job(repo: RepoId, job: AuditJob) -> Self {
        let mut auditor = AuditorState::default();
        auditor.set_scope(&job.scope);
        if !job.instructions.trim().is_empty() {
            auditor.instructions = job.instructions.clone();
        }
        auditor.status = if job.state == git_centola_types::AuditJobState::Error {
            super::auditor::job_error_message(&job)
        } else {
            StatusMessage::info(format!("loaded audit session {}", job.id))
        };
        auditor.job = Some(job);
        let status = auditor.status.clone();
        Self {
            auditor: Some(auditor),
            status,
            ..Self::base(repo)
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
        if let Some(suggestion) = comment
            .suggestion
            .as_deref()
            .filter(|text| !text.trim().is_empty())
        {
            task.push_str("\nSuggested replacement:\n```\n");
            task.push_str(suggestion.trim_end_matches('\n'));
            task.push_str("\n```\n");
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
        self.review_starting
            || self.running_job_id().is_some()
            || self.coder.as_ref().is_some_and(CoderState::is_busy)
            || self.auditor.as_ref().is_some_and(AuditorState::is_busy)
    }

    /// Whether a coding-agent session is parked on a question for the user.
    pub fn is_awaiting_input(&self) -> bool {
        self.coder
            .as_ref()
            .is_some_and(CoderState::is_awaiting_input)
    }

    /// Status mark for this session's tab icon. Waiting for an answer wins
    /// over running, then a paused or finished session with changes to merge
    /// gets the changes mark, and everything else is idle.
    pub fn tab_status(&self) -> SessionTabStatus {
        if self.is_awaiting_input() {
            return SessionTabStatus::Question;
        }
        if self.is_busy() {
            return SessionTabStatus::Running;
        }
        if self.has_changes_to_merge() {
            SessionTabStatus::Changes
        } else {
            SessionTabStatus::Idle
        }
    }

    /// Whether a paused or finished session still has changes to merge.
    pub fn has_changes_to_merge(&self) -> bool {
        if let Some(agent) = &self.coder {
            return agent.has_changes_to_merge();
        }
        if let Some(auditor) = &self.auditor {
            return auditor.has_changes_to_merge();
        }
        self.job.as_ref().is_some_and(|job| {
            job.state != ReviewJobState::Running && !self.changes.files.is_empty()
        })
    }

    pub fn is_implementation(&self) -> bool {
        self.coder.is_some()
    }

    pub fn is_auditor(&self) -> bool {
        self.auditor.is_some()
    }

    pub fn is_merge_request(&self) -> bool {
        self.pending_review.is_none()
            && self.changes.commit.is_none()
            && self.changes.compare.is_none()
    }

    pub fn tab_author(&self) -> &str {
        if let Some(commit) = &self.changes.commit {
            commit.author.trim()
        } else {
            self.changes.mr.author.trim()
        }
    }

    pub fn tab_label(&self) -> String {
        if let Some(auditor) = &self.auditor {
            return auditor.tab_label();
        }
        if let Some(agent) = &self.coder {
            return agent.tab_label();
        }
        if let Some(target) = &self.pending_review {
            return target.label();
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
                    let was_error = self
                        .job
                        .as_ref()
                        .is_some_and(|current| current.state == ReviewJobState::Error);
                    self.job = Some(job.clone());
                    if job.state == ReviewJobState::Error && !was_error {
                        self.status = Self::status_for_review_job(job);
                    }
                }
                true
            }
            R::ReviewSessions { sessions } => {
                self.status
                    .set_info(format!("{} saved session(s)", sessions.len()));
                true
            }
            R::ReviewSessionLoaded { view } => {
                self.changes = view.changes.clone();
                self.job = Some(view.job.clone());
                self.selected_file = 0;
                self.show_hidden_comments = false;
                self.pending_save = false;
                self.status
                    .set_info(format!("loaded session {}", view.session.id));
                true
            }
            R::ReviewSessionSaved { saved } => {
                if *saved {
                    self.status.set_info("saved review comments");
                } else {
                    self.status.set_error("could not save review comments");
                }
                true
            }
            R::ReviewSessionDeleted { deleted } => {
                if *deleted {
                    self.status.set_info("deleted review session");
                } else {
                    self.status.set_error("could not delete review session");
                }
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
                let failed = results.iter().any(|result| !result.ok);
                self.pending_save = true;
                if failed && posted == 0 {
                    self.status.set_error("could not post review comments");
                } else {
                    self.status.set_info(format!("posted {posted} comment(s)"));
                }
                true
            }
            R::ReviewPaused { paused } => {
                if *paused {
                    if let Some(job) = self.job.as_mut() {
                        job.state = ReviewJobState::Paused;
                    }
                    self.status.set_info("review paused");
                } else {
                    self.status.set_error("review not running");
                }
                true
            }
            R::ReviewResumed { job } => {
                self.job = Some(job.clone());
                self.status.set_info("review resumed");
                true
            }
            R::ReviewCancelled { cancelled } => {
                if *cancelled {
                    if let Some(job) = self.job.as_mut() {
                        job.state = ReviewJobState::Cancelled;
                    }
                    self.status.set_info("review cancelled");
                } else {
                    self.status.set_error("review could not be cancelled");
                }
                true
            }
            R::ReviewApproved => {
                self.status.set_info("request approved");
                true
            }
            R::ReviewBranchCheckedOut { branch, message } => {
                self.status
                    .set_info(format!("checked out {branch}: {message}"));
                true
            }
            _ => false,
        }
    }

    /// Render the review actions for the Centola Reviewer top bar.
    ///
    /// Called from a right-to-left layout so the buttons sit to the left of
    /// the window controls.
    pub(super) fn show_review_actions(
        &mut self,
        ui: &mut egui::Ui,
        compact: bool,
    ) -> Vec<ReviewerAction> {
        use super::controls::{RunControl, run_control_button};

        let mut actions = Vec::new();
        if self.is_implementation() || self.pending_review.is_some() {
            return actions;
        }
        let is_merge_request = self.is_merge_request();
        let has_merge_request = is_merge_request && self.changes.mr.iid > 0;

        // The bar is laid out right-to-left, so widgets are added from the
        // right edge leftwards. Add them in reverse of the visual order:
        // Checkout · Open in browser · Pause/Resume · Approve.
        if has_merge_request
            && super::controls::action_button(
                ui,
                crate::icons::Icon::Review,
                "Approve",
                "Approve the merge request",
                true,
                compact,
            )
        {
            actions.push(ReviewerAction::Approve {
                iid: self.changes.mr.iid,
                forge: Some(self.changes.forge),
            });
        }
        if let Some(job) = &self.job {
            let toggle = match job.state {
                ReviewJobState::Running => {
                    Some((RunControl::Pause, ReviewerAction::Pause(job.id.clone())))
                }
                ReviewJobState::Paused | ReviewJobState::Error | ReviewJobState::Cancelled => {
                    Some((RunControl::Resume, ReviewerAction::Resume(job.id.clone())))
                }
                ReviewJobState::Done => None,
            };
            if let Some((control, action)) = toggle
                && run_control_button(ui, control, "review", compact)
            {
                actions.push(action);
            }
        }
        if is_merge_request {
            let openable = crate::host::is_openable_url(&self.changes.mr.web_url);
            if super::controls::action_button(
                ui,
                crate::icons::Icon::Open,
                "Open in browser",
                "Open the merge request in your browser",
                openable,
                compact,
            ) {
                actions.push(ReviewerAction::OpenUrl(self.changes.mr.web_url.clone()));
            }
        }
        if has_merge_request
            && super::controls::action_button(
                ui,
                crate::icons::Icon::Branch,
                "Checkout",
                "Checkout the merge request branch",
                true,
                compact,
            )
        {
            actions.push(ReviewerAction::Checkout {
                iid: self.changes.mr.iid,
                kind: Some(self.changes.forge),
                branch: self.changes.mr.source_branch.clone(),
            });
        }
        actions
    }

    /// Render the implementation session's job actions for the top bar.
    ///
    /// Called from a right-to-left layout so the buttons sit to the left of
    /// the window controls. The coder has one merge control: it rebases the
    /// scratch branch onto HEAD, has the coder resolve conflicts, and
    /// fast-forward merges, retrying up to five times. Alongside it a rebase
    /// control moves the scratch branch onto HEAD without merging it.
    pub(super) fn show_coder_actions(
        &mut self,
        ui: &mut egui::Ui,
        compact: bool,
    ) -> Vec<CoderAction> {
        use super::controls::{RunControl, run_control_button};
        use git_centola_types::AgentJobState;

        let mut actions = Vec::new();
        let Some(agent) = self.coder.as_mut() else {
            return actions;
        };

        let Some(job) = agent.selected_job().or_else(|| agent.jobs.last()).cloned() else {
            return actions;
        };

        match &job.state {
            AgentJobState::Done { .. } => {
                if run_control_button(ui, RunControl::Discard, "the agent worktree", compact) {
                    actions.push(CoderAction::Discard(job.id.clone()));
                }
                if !job.live
                    && !job.merged
                    && run_control_button(ui, RunControl::Rebase, "the agent worktree", compact)
                {
                    actions.push(CoderAction::RebaseWorktree(job.id.clone()));
                }
                if job.has_changes_to_merge()
                    && run_control_button(ui, RunControl::RebaseMerge, "the agent result", compact)
                {
                    actions.push(CoderAction::RebaseMerge(job.id.clone()));
                }
            }
            AgentJobState::Paused { .. } => {
                if run_control_button(ui, RunControl::Discard, "the agent worktree", compact) {
                    actions.push(CoderAction::Discard(job.id.clone()));
                }
                if run_control_button(ui, RunControl::Resume, "agent", compact) {
                    actions.push(CoderAction::Resume(job.id.clone()));
                }
                if !job.live
                    && !job.merged
                    && run_control_button(ui, RunControl::Rebase, "the agent worktree", compact)
                {
                    actions.push(CoderAction::RebaseWorktree(job.id.clone()));
                }
                if job.has_changes_to_merge()
                    && run_control_button(ui, RunControl::RebaseMerge, "the agent result", compact)
                {
                    actions.push(CoderAction::RebaseMerge(job.id.clone()));
                }
            }
            AgentJobState::Cancelled { .. } | git_centola_types::AgentJobState::Failed { .. } => {
                if run_control_button(ui, RunControl::Discard, "the agent worktree", compact) {
                    actions.push(CoderAction::Discard(job.id.clone()));
                }
            }
            AgentJobState::Running | AgentJobState::AwaitingInput { .. } => {
                let pausing = agent.is_pausing(&job.id);
                if run_control_button(ui, RunControl::Cancel, "the agent run", compact) {
                    actions.push(CoderAction::Cancel(job.id.clone()));
                }
                if pausing {
                    super::controls::action_button(
                        ui,
                        crate::icons::Icon::Pause,
                        super::controls::PAUSING_LABEL,
                        "Pausing the agent",
                        false,
                        compact,
                    );
                } else if run_control_button(ui, RunControl::Pause, "agent", compact) {
                    actions.push(CoderAction::Pause(job.id.clone()));
                }
            }
        }

        actions
    }

    pub(super) fn show_auditor_actions(
        &self,
        ui: &mut egui::Ui,
        compact: bool,
    ) -> Vec<AuditorAction> {
        self.auditor
            .as_ref()
            .map(|auditor| auditor.show_actions(ui, self.repo, compact))
            .unwrap_or_default()
    }

    pub(super) fn top_bar_actions_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        if self.is_implementation() {
            self.coder_actions_width(ui, compact)
        } else if self.is_auditor() {
            self.auditor
                .as_ref()
                .map(|auditor| auditor.actions_width(ui, compact))
                .unwrap_or(0.0)
        } else {
            self.review_actions_width(ui, compact)
        }
    }

    fn review_actions_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        use crate::widgets::controls::toolbar_button_width as button_width;
        let spacing = ui.spacing().item_spacing.x;
        let mut labels: Vec<String> = Vec::new();
        if self.pending_review.is_some() {
            return 0.0;
        }
        let is_merge_request = self.is_merge_request();
        let has_merge_request = is_merge_request && self.changes.mr.iid > 0;
        if has_merge_request {
            labels.push("Approve".to_owned());
        }
        if let Some(job) = &self.job {
            match job.state {
                ReviewJobState::Running => labels.push("Pause".to_owned()),
                ReviewJobState::Paused | ReviewJobState::Error | ReviewJobState::Cancelled => {
                    labels.push("Resume".to_owned())
                }
                ReviewJobState::Done => {}
            }
        }
        if is_merge_request {
            labels.push("Open in browser".to_owned());
        }
        if has_merge_request {
            labels.push("Checkout".to_owned());
        }
        let widths: f32 = labels
            .iter()
            .map(|label| button_width(ui, label, compact))
            .sum();
        widths + spacing * (labels.len().saturating_sub(1) as f32)
    }

    fn coder_actions_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        use super::controls::RunControl;
        use git_centola_types::AgentJobState;
        let spacing = ui.spacing().item_spacing.x;
        let Some(agent) = &self.coder else {
            return 0.0;
        };
        let Some(job) = agent.selected_job().or_else(|| agent.jobs.last()) else {
            return 0.0;
        };
        let controls: Vec<RunControl> = match &job.state {
            AgentJobState::Done { .. } => {
                let mut controls = vec![RunControl::Discard];
                if !job.live && !job.merged {
                    controls.push(RunControl::Rebase);
                }
                if job.has_changes_to_merge() {
                    controls.push(RunControl::RebaseMerge);
                }
                controls
            }
            AgentJobState::Paused { .. } => {
                let mut controls = vec![RunControl::Discard, RunControl::Resume];
                if !job.live && !job.merged {
                    controls.push(RunControl::Rebase);
                }
                if job.has_changes_to_merge() {
                    controls.push(RunControl::RebaseMerge);
                }
                controls
            }
            AgentJobState::Cancelled { .. } | git_centola_types::AgentJobState::Failed { .. } => {
                vec![RunControl::Discard]
            }
            AgentJobState::Running | AgentJobState::AwaitingInput { .. } => {
                vec![RunControl::Cancel, RunControl::Pause]
            }
        };
        let widths: f32 = controls
            .iter()
            .map(|control| {
                let label = if *control == RunControl::Pause && agent.is_pausing(&job.id) {
                    super::controls::PAUSING_LABEL
                } else {
                    super::controls::run_control_label(*control)
                };
                crate::widgets::controls::toolbar_button_width(ui, label, compact)
            })
            .sum();
        let items = controls.len();
        if items == 0 {
            return 0.0;
        }
        widths + spacing * (items.saturating_sub(1) as f32)
    }

    pub fn status_message(&self) -> &StatusMessage {
        &self.status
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
            super::controls::append_token_totals(&mut status, job.context_usage.as_ref());
            super::controls::append_context_usage(&mut status, job.context_usage.as_ref());
            status
        })
    }

    pub(super) fn show_model_log(&self, ui: &mut egui::Ui) -> Option<SessionLogAction> {
        if let Some(agent) = &self.coder {
            let status = agent.model_log_status()?;
            if super::controls::model_log_button(ui, &status) {
                let job = agent.selected_job().or_else(|| agent.jobs.first())?.clone();
                return Some(SessionLogAction::Coder(
                    self.id,
                    CoderAction::OpenLog {
                        job: Box::new(job),
                        prompts: agent.prompts.clone(),
                    },
                ));
            }
            return None;
        }
        if let Some(auditor) = &self.auditor {
            let status = auditor.model_log_status()?;
            if super::controls::model_log_button(ui, &status) {
                let job = (*auditor.job.as_ref()?).clone();
                return Some(SessionLogAction::Auditor(
                    self.id,
                    AuditorAction::OpenLog(Box::new(job)),
                ));
            }
            return None;
        }
        let job = self.job.as_ref()?;
        let status = self.review_status()?;
        if super::controls::model_log_button(ui, &status) {
            return Some(SessionLogAction::Reviewer(ReviewerAction::OpenLog(
                Box::new(job.clone()),
            )));
        }
        None
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        diff: &mut DiffViewer,
        ai: &PublicAiSettings,
    ) -> Vec<ReviewerAction> {
        let mut actions = Vec::new();
        if self.is_implementation() {
            return actions;
        }
        let pending_review = self.pending_review.clone();
        let is_merge_request = self.is_merge_request();
        let iid = self.changes.mr.iid;
        let diff_refs = self.changes.diff_refs.clone();
        let forge = is_merge_request.then_some(self.changes.forge);
        let comment_count = self.job.as_ref().map(|job| job.comments.len()).unwrap_or(0);
        show_panel_tabs(ui, &mut self.panel, comment_count);
        let comments_salt = format!(
            "agent-comments-{}",
            self.job_id().unwrap_or("pending").to_owned()
        );
        super::controls::session_content(ui, |ui| {
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    if let Some(target) = &pending_review {
                        ui.add(
                            egui::Label::new(egui::RichText::new(target.label()).strong())
                                .truncate(),
                        );
                        return;
                    }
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
                    let description_text = description;
                    let description = egui::RichText::new(&description_text);
                    let description = if strong {
                        description.strong()
                    } else {
                        description.weak()
                    };
                    let elided = egui::WidgetText::from(description.clone())
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Truncate),
                            ui.available_width(),
                            egui::FontSelection::Default,
                        )
                        .elided;
                    let response = ui.add(
                        egui::Label::new(description)
                            .truncate()
                            .show_tooltip_when_elided(false),
                    );
                    if elided {
                        response.on_hover_text_at_pointer(description_text);
                    }
                },
                |ui| {
                    if pending_review.is_some() {
                        return;
                    }
                    if let Some(job) = &self.job
                        && let Some(batch) = job.stalled_batch
                    {
                        ui.colored_label(
                            theme::WARNING,
                            format!("batch {} appears stalled", batch.max(1)),
                        );
                    }
                },
            );

            let panel_height = ui.available_height().max(160.0);
            match self.panel {
                ReviewerPanelTab::Conversation => {
                    super::controls::conversation_column(ui, |ui| {
                        actions.extend(self.show_conversation(ui, pending_review.is_some(), ai));
                    });
                }
                ReviewerPanelTab::Diff => {
                    if pending_review.is_some() {
                        ui.weak("Start the review to load the diff.");
                    } else {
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
                }
                ReviewerPanelTab::Comments => {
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
                        actions.push(ReviewerAction::FixWithAi { comment });
                    }
                    for comment in outgoing {
                        actions.push(ReviewerAction::PostComments {
                            iid,
                            comments: vec![comment],
                            diff_refs: diff_refs.clone(),
                            forge,
                        });
                    }
                }
            }
        });

        if self.pending_save
            && let Some(job) = &self.job
        {
            actions.push(ReviewerAction::SaveComments {
                session_id: job.id.clone(),
                comments: job.comments.clone(),
            });
            self.pending_save = false;
        }

        actions
    }

    fn show_conversation(
        &mut self,
        ui: &mut egui::Ui,
        pending: bool,
        ai: &PublicAiSettings,
    ) -> Vec<ReviewerAction> {
        let mut actions = Vec::new();
        if pending {
            ui.weak(
                "Instructions for this review run only; other reviewer settings are unchanged.",
            );
            ui.add_space(4.0);
            ui.add_enabled(
                !self.review_starting,
                egui::TextEdit::multiline(&mut self.review_prompt)
                    .desired_rows(8)
                    .desired_width(f32::INFINITY)
                    .hint_text("Describe what the reviewer should focus on"),
            );
            ui.add_space(4.0);
            let enabled = !self.review_starting && !self.review_prompt.trim().is_empty();
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let start_clicked = crate::widgets::controls::primary_icon_button(
                        ui,
                        crate::icons::Icon::Play,
                        "Start review",
                        "Start the review",
                        enabled,
                    )
                    .clicked();
                    let model = super::controls::model_combo(
                        ui,
                        ui.scope_id().with("review-model"),
                        &mut self.review_model,
                        ai,
                    );
                    if start_clicked {
                        actions.push(ReviewerAction::Start {
                            prompt: self.review_prompt.trim().to_owned(),
                            model,
                        });
                    }
                });
            });
            return actions;
        }

        let prompt = if self.review_prompt.trim().is_empty() {
            self.job
                .as_ref()
                .map(|job| job.instructions.clone())
                .unwrap_or_default()
        } else {
            self.review_prompt.clone()
        };
        if !prompt.trim().is_empty() {
            super::controls::show_user_role_label(
                ui,
                "You",
                crate::theme::active_palette(ui).conversation().user_role,
            );
            super::controls::show_user_turn(ui, &prompt);
            ui.add_space(6.0);
        }
        if let Some(job) = &self.job {
            super::controls::show_role_label(
                ui,
                "Reviewer",
                crate::theme::active_palette(ui).conversation().agent_role,
            );
            let message = match &job.state {
                ReviewJobState::Running => "Reviewing the changes…".to_owned(),
                ReviewJobState::Paused => "Review paused.".to_owned(),
                ReviewJobState::Done => {
                    format!("Review finished with {} comment(s).", job.comments.len())
                }
                ReviewJobState::Error => "Review failed.".to_owned(),
                ReviewJobState::Cancelled => "Review cancelled.".to_owned(),
            };
            ui.add(egui::Label::new(message).wrap());
        } else if prompt.trim().is_empty() {
            ui.weak("No review prompt available.");
        }
        actions
    }
}
