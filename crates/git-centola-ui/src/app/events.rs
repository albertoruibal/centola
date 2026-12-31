use super::*;

const MAX_EVENTS_PER_FRAME: usize = 128;

#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::app) const EVENT_BUDGET_PER_FRAME: usize = MAX_EVENTS_PER_FRAME;

impl CentolaApp {
    pub(in crate::app) fn window(&self, kind: AgentWindowKind) -> &AgentWindowState {
        match kind {
            AgentWindowKind::Coder => &self.coder,
            AgentWindowKind::Auditor => &self.auditor,
            AgentWindowKind::Reviewer => &self.reviewer,
        }
    }

    pub(in crate::app) fn window_mut(&mut self, kind: AgentWindowKind) -> &mut AgentWindowState {
        match kind {
            AgentWindowKind::Coder => &mut self.coder,
            AgentWindowKind::Auditor => &mut self.auditor,
            AgentWindowKind::Reviewer => &mut self.reviewer,
        }
    }

    pub(in crate::app) fn observe_agent_completions(&mut self) -> bool {
        self.agent_completion
            .observe_windows(&self.coder, &self.reviewer, &self.auditor)
    }

    pub(in crate::app) fn poll_activity(&mut self, ui: &egui::Ui) {
        let running = self
            .state
            .activity
            .as_ref()
            .is_some_and(|activity| activity.running.is_some());
        if self.pending.is_empty() && !running {
            return;
        }
        let now = ui.input(|input| input.time);
        let elapsed = now - self.last_activity_poll;
        if elapsed >= ACTIVITY_POLL_SECONDS {
            self.last_activity_poll = now;
            self.send(Command::Activity);
        } else {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(ACTIVITY_POLL_SECONDS - elapsed));
        }
    }

    pub(in crate::app) fn drain_events(&mut self, context: &egui::Context) {
        let mut more_notices = self.drain_web_notices();
        if self.pump_web_interface() {
            more_notices = true;
        }
        if more_notices {
            context.request_repaint();
        }
        let mut opened = None;
        let mut agent_finished = false;
        let mut drained = 0usize;
        loop {
            if drained >= MAX_EVENTS_PER_FRAME {
                // Leave the rest for the next frame so one event storm cannot
                // starve rendering and input handling.
                context.request_repaint();
                break;
            }
            let Ok(event) = self.event_rx.try_recv() else {
                break;
            };
            drained += 1;
            if let Event::CommandCompleted { request_id, .. }
            | Event::CommandFailed { request_id, .. } = &event
                && git_centola_web::is_web_request_id(*request_id)
            {
                continue;
            }
            if matches!(
                &event,
                Event::CommandCompleted {
                    result: git_centola_types::CommandResult::PushCompleted
                        | git_centola_types::CommandResult::PullCompleted { .. },
                    ..
                } | Event::CommandFailed { .. }
            ) {
                self.dialogs.sync.close();
            }
            let pending = match &event {
                Event::CommandCompleted { request_id, .. }
                | Event::CommandFailed { request_id, .. } => self.pending.remove(request_id),
                _ => None,
            };
            let workspace_repo = matches!(
                pending.as_ref().and_then(|request| request.target.as_ref()),
                Some(PendingTarget::WorkspaceRepo)
            );
            let agent_target = pending
                .as_ref()
                .and_then(|request| request.target.as_ref())
                .is_some_and(PendingTarget::routes_to_agent);
            let user_initiated = pending
                .as_ref()
                .is_some_and(|request| request.kind.is_user_initiated());
            // A command that was already in flight when a newer command failed
            // must not dismiss that failure's error, or the error only flashes
            // for a frame before disappearing. Background housekeeping commands
            // (skill listings, directory listings, UI-state saves) also finish
            // right after a user action and must not dismiss its error.
            let completes_before_error = match &event {
                Event::CommandCompleted { request_id, .. } => self
                    .state
                    .error_request
                    .is_some_and(|error_request| request_id.0 < error_request.0),
                _ => false,
            };
            let background_housekeeping = pending.as_ref().is_some_and(|request| {
                matches!(
                    request.kind,
                    CommandKind::ListSkills
                        | CommandKind::GetSkill
                        | CommandKind::ListSkillRepositories
                        | CommandKind::ListSandboxContainers
                        | CommandKind::ListDirectory
                        | CommandKind::SaveSession
                        | CommandKind::DeleteSession
                        | CommandKind::SaveReviewSessionComments
                        | CommandKind::UpdateSettings
                )
            });
            let success_needs_clear = matches!(&event, Event::CommandCompleted { .. })
                && user_initiated
                && !agent_target
                && !workspace_repo
                && !completes_before_error
                && !background_housekeeping;
            // Keep a failure visible across completions that do not represent a
            // newer successful user action; `apply_event` would otherwise clear
            // it through `set_notice`.
            let keep_error = completes_before_error || background_housekeeping;
            if let Event::CommandCompleted {
                result: git_centola_types::CommandResult::RepoOpened { repo },
                ..
            } = &event
            {
                if workspace_repo {
                    self.workspace.attach_repo(repo);
                    self.restore_reviewer_sessions_for_repo(repo);
                    self.restore_coder_sessions_for_repo(repo);
                    self.restore_auditor_sessions_for_repo(repo);
                    self.restore_editor_tabs_for_repo(repo);
                } else {
                    opened = Some(repo.clone());
                }
            }
            let stale = pending
                .as_ref()
                .and_then(|request| request.repo)
                .is_some_and(|repo| self.repo_id() != Some(repo));
            let rejected_push = match (&event, pending.as_ref()) {
                (
                    Event::CommandFailed { error, .. },
                    Some(PendingRequest {
                        target:
                            Some(PendingTarget::Push {
                                remote,
                                branch,
                                force_with_lease,
                            }),
                        ..
                    }),
                ) if error.code == "push_rejected" && !*force_with_lease => {
                    Some((remote.clone(), branch.clone()))
                }
                _ => None,
            };
            let unmerged_branch = match (&event, pending.as_ref()) {
                (
                    Event::CommandFailed { error, .. },
                    Some(PendingRequest {
                        target:
                            Some(PendingTarget::DeleteBranch {
                                name,
                                remote,
                                force,
                            }),
                        ..
                    }),
                ) if error.code == "branch_not_fully_merged" && !*force && !*remote => {
                    Some(name.clone())
                }
                _ => None,
            };
            let uninitialized_repository = match (&event, pending.as_ref()) {
                (
                    Event::CommandFailed { error, .. },
                    Some(PendingRequest {
                        target: Some(PendingTarget::OpenDirectory { path }),
                        ..
                    }),
                ) if error.code == "not_a_repository" && path.is_dir() => Some(path.clone()),
                _ => None,
            };
            let force_worktree_remove = match (&event, pending.as_ref()) {
                (
                    Event::CommandFailed { error, .. },
                    Some(PendingRequest {
                        target: Some(PendingTarget::RemoveWorktree { path, force }),
                        ..
                    }),
                ) if error.code == "worktree_remove_needs_force" && !*force => {
                    Some((path.clone(), error.message.clone()))
                }
                _ => None,
            };

            if let Event::CommandCompleted {
                result:
                    git_centola_types::CommandResult::SettingsLoaded { settings }
                    | git_centola_types::CommandResult::SettingsUpdated { settings },
                ..
            } = &event
            {
                self.ai_settings = settings.ai.clone();
                self.set_ai_available(settings.ai.is_configured());
                self.coder.vnc_enabled = settings.agent.vnc_enabled;
                self.agent_finish_sound = settings.ui.agent_finish_sound;
                self.review_rule = settings.review.clone();
                self.audit_rule = settings.audit.clone();
                if self.ignore_globs != settings.ignore_globs {
                    self.ignore_globs = settings.ignore_globs.clone();
                    self.stop_watcher();
                    self.sync_watcher();
                }
                self.auditor.audit_instructions = settings.audit.instructions.clone();
                self.skills.network_allowed = settings.docker_network;
                self.skills.skills_enabled = settings.skills.enabled;
                self.skills.skills = settings.skills.skills.clone();
                self.skills.loaded = true;
                self.configure_web_interface(&settings.agent);
            }
            if let (
                Event::CommandCompleted {
                    result: git_centola_types::CommandResult::CommitMessageRead { message, .. },
                    ..
                },
                Some(PendingRequest {
                    target: Some(PendingTarget::CopyComment),
                    ..
                }),
            ) = (&event, pending.as_ref())
            {
                context.copy_text(message.clone());
                self.state.set_notice("copied comment");
            }
            self.handle_skills_event(&event);
            self.handle_sandboxes_event(&event);
            self.handle_editor_event(&event, pending.as_ref());
            self.handle_explorer_event(&event, pending.as_ref());
            self.route_review_event(&event, pending);
            self.dialogs.handle_event(&event);
            if !stale && !workspace_repo {
                if !(matches!(&event, Event::CommandFailed { .. }) && agent_target) {
                    let preserved_error =
                        keep_error.then(|| (self.state.error.clone(), self.state.error_request));
                    if success_needs_clear {
                        self.state.clear_error();
                    }
                    self.state.apply_event(event);
                    if let Some((error, error_request)) = preserved_error
                        && error.is_some()
                    {
                        self.state.error = error;
                        self.state.error_request = error_request;
                    }
                }
                if let Some((remote, branch)) = rejected_push
                    && !self.dialogs.confirm.open
                {
                    self.state.error = None;
                    self.dialogs.confirm.ask(
                        "Push rejected",
                        format!(
                            "The remote rejected the push of {branch} to {remote} because it has commits you do not have. Force-push with lease to overwrite it?"
                        ),
                        "Force-push",
                        true,
                        Some(
                            "Force-pushing replaces the remote branch. With lease, git refuses if the remote changed since your last fetch."
                                .to_owned(),
                        ),
                        ConfirmIntent::ForcePush { remote, branch },
                    );
                }
                if let Some(name) = unmerged_branch
                    && !self.dialogs.confirm.open
                {
                    self.state.error = None;
                    self.dialogs.confirm.ask(
                        "Branch not fully merged",
                        format!(
                            "Branch {name} is not fully merged. Force-delete it anyway?"
                        ),
                        "Force delete",
                        true,
                        Some(
                            "Force-deleting removes the branch even though its commits are not reachable from another branch. The commits remain in the reflog until they expire."
                                .to_owned(),
                        ),
                        ConfirmIntent::DeleteBranch {
                            name,
                            force: true,
                            remote: false,
                        },
                    );
                }
                if let Some((path, message)) = force_worktree_remove
                    && !self.dialogs.confirm.open
                {
                    self.state.error = None;
                    self.dialogs.confirm.ask(
                        "Worktree not clean",
                        format!(
                            "{message}\n\nWorktree {} has modified or untracked files. Force remove it anyway?",
                            path.display()
                        ),
                        "Force remove",
                        true,
                        Some(
                            "Force-removing the worktree discards uncommitted changes and untracked files in it."
                                .to_owned(),
                        ),
                        ConfirmIntent::RemoveWorktree { path, force: true },
                    );
                }
                if let Some(path) = uninitialized_repository
                    && !self.dialogs.confirm.open
                {
                    self.state.error = None;
                    self.dialogs.confirm.ask(
                        "Initialize Git repository?",
                        format!(
                            "{} is not a git repository. Initialize one here?",
                            path.display()
                        ),
                        "Initialize",
                        false,
                        None,
                        ConfirmIntent::InitializeRepository { path },
                    );
                }
            }
            agent_finished |= self.observe_agent_completions();
        }
        if agent_finished {
            if self.agent_finish_sound {
                crate::sound::play_agent_finished();
            }
            // Skills may have been added or edited in the repository worktree.
            self.send(Command::ListSkills);
        }

        if let Some(repo) = opened {
            self.stash_active_history();
            let index = self.workspace.open_repo(repo.clone());
            self.restore_reviewer_sessions_for_repo(&repo);
            self.restore_coder_sessions_for_repo(&repo);
            self.restore_auditor_sessions_for_repo(&repo);
            self.restore_editor_tabs_for_repo(&repo);
            self.workspace.set_active(index);
            let selection = self.workspace.tabs()[index].selection.clone();
            self.state.clear_repo_data();
            self.reset_history_layout();
            self.restore_history(index);
            self.state.selected_commit = selection.selected_commit.clone();
            self.detail_view = if selection.selected_commit.is_some() {
                DetailView::Commit
            } else {
                DetailView::Empty
            };
            self.state.diff_path = selection.diff_path.clone();
            self.state.search = selection.search;
            self.state.branch_search = selection.branch_search;
            self.state.tag_search = selection.tag_search;
            self.graph.zoom = selection.graph_zoom;
            self.graph.pan_x = selection.graph_pan_x;
            self.state.needs_refresh = true;
            self.sync_watcher();
            if let Some(id) = selection.selected_commit
                && let Some(repo) = self.repo_id()
            {
                self.send(Command::CommitDetails { repo, id });
            }
            if let Some((expected, path)) = self.pending_open_file.take() {
                if same_path(&expected, &repo.path) {
                    self.open_worktree_file(path);
                } else {
                    self.pending_open_file = Some((expected, path));
                }
            }
            self.persist_workspace();
        }

        if self.state.needs_refresh {
            self.state.needs_refresh = false;
            self.refresh();
        }
        if self.refresh_pending {
            match self.last_refresh {
                Some(last) if last.elapsed() >= REFRESH_DEBOUNCE => self.refresh(),
                Some(last) => context.request_repaint_after(REFRESH_DEBOUNCE - last.elapsed()),
                None => self.refresh(),
            }
        }
    }

    pub(in crate::app) fn route_to_reviewer_session(
        &mut self,
        target: Option<&PendingTarget>,
        result: &git_centola_types::CommandResult,
    ) -> bool {
        if let Some(PendingTarget::ReviewerSession { session_id }) = target
            && let Some(index) = self.reviewer.session_index(session_id)
        {
            self.reviewer.sessions[index].handle_result(result);
            return true;
        }
        false
    }

    fn fail_pending_review(&mut self, key: Option<AgentKey>, message: &str) {
        let Some(index) = key.and_then(|key| self.reviewer.index_of_key(key)) else {
            return;
        };
        self.reviewer.sessions[index].review_starting = false;
        self.reviewer.sessions[index].status.set_error(message);
        self.reviewer.set_active_index(index);
        self.show_agent_page(AppPage::Reviewer);
    }

    fn apply_review_started(
        &mut self,
        repo: RepoId,
        key: Option<AgentKey>,
        changes: ReviewChanges,
        job: git_centola_types::ReviewJob,
    ) {
        let path = self.repo_path_for(repo);
        if let Some(index) = key.and_then(|key| self.reviewer.index_of_key(key)) {
            if let Some(path) = path {
                self.reviewer.sessions[index].repo_path = path;
            }
            self.reviewer.sessions[index].finish_review_start(changes, job);
            self.reviewer.set_active_index(index);
            self.show_agent_page(AppPage::Reviewer);
        } else {
            let mut session = AgentSession::with_job(repo, changes, job);
            if let Some(path) = path {
                session.repo_path = path;
            }
            self.reviewer.add_session(session);
            self.show_agent_page(AppPage::Reviewer);
        }
        self.persist_workspace();
    }

    pub(in crate::app) fn route_review_failure(
        &mut self,
        message: &str,
        pending: Option<PendingRequest>,
    ) {
        let Some(target) = pending.and_then(|pending| pending.target) else {
            return;
        };
        match target {
            PendingTarget::MergeRequests { tab } => {
                if let Some(tab) = self.workspace.tabs_mut().get_mut(tab) {
                    tab.merge_requests.loading = false;
                    tab.merge_requests.sessions_loading = false;
                    tab.merge_requests.status = message.to_owned();
                }
            }
            PendingTarget::MergeRequestStart { tab, key, .. } => {
                if let Some(tab) = self.workspace.tabs_mut().get_mut(tab) {
                    tab.merge_requests.loading = false;
                    tab.merge_requests.sessions_loading = false;
                    tab.merge_requests.status = message.to_owned();
                }
                self.fail_pending_review(key, message);
            }
            PendingTarget::ReviewerStart { key, .. }
            | PendingTarget::ReviewerNewSession { key, .. } => {
                self.show_agent_page(AppPage::Reviewer);
                self.fail_pending_review(key, message);
            }
            PendingTarget::CoderWindow { key } => {
                if let Some(index) = self.coder.index_of_key(key)
                    && let Some(agent) = self.coder.sessions[index].coder.as_mut()
                {
                    agent.fail_pending(message);
                    let status = agent.status.clone();
                    self.coder.sessions[index].status = status;
                }
            }
            PendingTarget::AuditorStart { key } => {
                if let Some(index) = self.auditor.index_of_key(key) {
                    if let Some(auditor) = self.auditor.sessions[index].auditor.as_mut() {
                        auditor.starting = false;
                        auditor.status.set_error(message);
                    }
                    let status = self.auditor.sessions[index]
                        .auditor
                        .as_ref()
                        .map(|auditor| auditor.status.clone())
                        .unwrap_or_default();
                    self.auditor.sessions[index].status = status;
                }
            }
            PendingTarget::AuditorJob { key } => {
                if let Some(index) = self.auditor.index_of_key(key) {
                    if let Some(auditor) = self.auditor.sessions[index].auditor.as_mut() {
                        auditor.status.set_error(message);
                    }
                    let status = self.auditor.sessions[index]
                        .auditor
                        .as_ref()
                        .map(|auditor| auditor.status.clone())
                        .unwrap_or_default();
                    self.auditor.sessions[index].status = status;
                }
            }
            PendingTarget::SavedSessions { kind, .. } => {
                self.window_mut(kind).saved_status.set_error(message);
            }
            PendingTarget::ReviewerSession { session_id } => {
                if let Some(index) = self.reviewer.session_index(&session_id) {
                    self.reviewer.sessions[index].status.set_error(message);
                }
            }
            PendingTarget::CoderJobList { .. } | PendingTarget::CoderRestore { .. } => {
                self.coder.notice.set_error(message);
                self.coder.saved_status.set_error(message);
            }
            PendingTarget::AuditorRestore {
                entry,
                position,
                active,
                ..
            } => {
                self.auditor.notice.set_error(message);
                self.auditor.saved_status.set_error(message);
                if let Some(slot) = self.auditor_restore.get_mut(position)
                    && slot.is_none()
                {
                    *slot = Some(entry);
                    if active {
                        self.auditor_restore_active = Some(position);
                    }
                }
            }
            PendingTarget::ReviewerRestore {
                repo_path,
                session_id,
                position,
                selected_file,
                panel,
                show_hidden_comments,
                active,
                ..
            } => {
                self.reviewer.notice.set_error(message);
                self.reviewer.saved_status.set_error(message);
                if let Some(slot) = self.reviewer_restore.get_mut(position)
                    && slot.is_none()
                {
                    *slot = Some(PersistedAgentSession {
                        repo_path,
                        session_id,
                        selected_file,
                        panel,
                        show_hidden_comments,
                    });
                    if active {
                        self.reviewer_restore_active = Some(position);
                    }
                }
            }
            _ => {}
        }
    }

    /// Keep an open agent model log current: status results refresh its state
    /// and function-call trace, and streamed prompts fill in its model rows.
    fn sync_open_agent_log(&mut self, index: usize, result: &git_centola_types::CommandResult) {
        use git_centola_types::CommandResult as R;
        match result {
            R::AgentStarted { job }
            | R::AgentStatus { job }
            | R::AgentResumed { job }
            | R::AgentPromptQueued { job }
            | R::AgentRebased { job }
            | R::AgentRebaseFixStarted { job } => {
                self.dialogs.review_log.sync_agent_job(job);
            }
            R::AgentLog { prompt } => {
                let job_id = self.coder.sessions[index]
                    .coder
                    .as_ref()
                    .and_then(|agent| agent.selected_job())
                    .map(|job| job.id.clone());
                if let Some(job_id) = job_id {
                    self.dialogs.review_log.sync_agent_prompt(&job_id, prompt);
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn route_review_event(
        &mut self,
        event: &Event,
        pending: Option<PendingRequest>,
    ) {
        let Event::CommandCompleted { result, .. } = event else {
            if let Event::CommandFailed { error, .. } = event {
                self.route_review_failure(&error.message, pending);
            }
            return;
        };
        use git_centola_types::CommandResult as R;
        let target = pending.and_then(|pending| pending.target);

        match result {
            R::AuditStarted { job } | R::AuditStatus { job } | R::AuditResumed { job } => {
                let key = match target.as_ref() {
                    Some(PendingTarget::AuditorStart { key })
                    | Some(PendingTarget::AuditorJob { key }) => Some(*key),
                    _ => None,
                };
                let index = key
                    .and_then(|key| self.auditor.index_of_key(key))
                    .or_else(|| {
                        self.auditor.sessions.iter().position(|session| {
                            session
                                .auditor
                                .as_ref()
                                .and_then(|auditor| auditor.job.as_ref())
                                .is_some_and(|current| current.id == job.id)
                        })
                    });
                if let Some(index) = index {
                    if let Some(auditor) = self.auditor.sessions[index].auditor.as_mut() {
                        auditor.apply_job(job.clone());
                    }
                    let status = self.auditor.sessions[index]
                        .auditor
                        .as_ref()
                        .map(|auditor| auditor.status.clone())
                        .unwrap_or_default();
                    self.auditor.sessions[index].status = status;
                    if matches!(result, R::AuditStarted { .. } | R::AuditResumed { .. }) {
                        self.persist_workspace();
                    }
                }
                self.dialogs.review_log.sync_audit_job(job);
                return;
            }
            R::AuditLog { .. } => return,
            R::AuditLogExported { path, bytes } | R::AuditReportExported { path, bytes } => {
                let status = format!("exported {} bytes to {}", bytes, path.display());
                if let Some(PendingTarget::AuditorJob { key }) = target.as_ref()
                    && let Some(index) = self.auditor.index_of_key(*key)
                {
                    if let Some(auditor) = self.auditor.sessions[index].auditor.as_mut() {
                        auditor.status.set_info(status);
                    }
                    let status = self.auditor.sessions[index]
                        .auditor
                        .as_ref()
                        .map(|auditor| auditor.status.clone())
                        .unwrap_or_default();
                    self.auditor.sessions[index].status = status;
                }
                return;
            }
            R::AuditPaused { paused } => {
                if !*paused {
                    let message = "could not pause audit".to_owned();
                    if let Some(PendingTarget::AuditorJob { key }) = target.as_ref()
                        && let Some(index) = self.auditor.index_of_key(*key)
                    {
                        if let Some(auditor) = self.auditor.sessions[index].auditor.as_mut() {
                            auditor.status.set_error(message);
                        }
                        let status = self.auditor.sessions[index]
                            .auditor
                            .as_ref()
                            .map(|auditor| auditor.status.clone())
                            .unwrap_or_default();
                        self.auditor.sessions[index].status = status;
                    }
                }
                return;
            }
            R::AuditCancelled { cancelled } => {
                if !*cancelled {
                    let message = "could not cancel audit".to_owned();
                    if let Some(PendingTarget::AuditorJob { key }) = target.as_ref()
                        && let Some(index) = self.auditor.index_of_key(*key)
                    {
                        if let Some(auditor) = self.auditor.sessions[index].auditor.as_mut() {
                            auditor.status.set_error(message);
                        }
                        let status = self.auditor.sessions[index]
                            .auditor
                            .as_ref()
                            .map(|auditor| auditor.status.clone())
                            .unwrap_or_default();
                        self.auditor.sessions[index].status = status;
                    }
                }
                return;
            }
            R::AuditSessions { .. } => return,
            R::AuditSessionLoaded { view } => {
                if let Some(PendingTarget::AuditorRestore {
                    repo,
                    position,
                    entry,
                    active,
                }) = target.as_ref()
                {
                    let existing = self.auditor.sessions.iter().position(|session| {
                        session.repo == *repo
                            && session
                                .auditor
                                .as_ref()
                                .and_then(|auditor| auditor.job_id())
                                == Some(view.job.id.as_str())
                    });
                    let key = if let Some(index) = existing {
                        self.auditor.sessions[index].id
                    } else {
                        let mut session =
                            AgentSession::new_auditor_with_job(*repo, view.job.clone());
                        session.repo_path = entry.repo_path.clone();
                        session
                            .status
                            .set_info(format!("restored audit session {}", view.session.id));
                        self.auditor.insert_session_at(*position, session)
                    };
                    if *active {
                        self.auditor.set_active_key(key);
                    }
                    self.dialogs.review_log.sync_audit_job(&view.job);
                    self.persist_workspace();
                    return;
                }
                if let Some(PendingTarget::AuditorJob { key } | PendingTarget::AuditorStart { key }) =
                    target.as_ref()
                    && let Some(index) = self.auditor.index_of_key(*key)
                {
                    if let Some(auditor) = self.auditor.sessions[index].auditor.as_mut() {
                        auditor.apply_view(view.clone());
                    }
                    let status = self.auditor.sessions[index]
                        .auditor
                        .as_ref()
                        .map(|auditor| auditor.status.clone())
                        .unwrap_or_default();
                    self.auditor.sessions[index].status = status;
                    self.show_agent_page(AppPage::Auditor);
                    self.auditor.set_active_index(index);
                }
                self.dialogs.review_log.sync_audit_job(&view.job);
                self.persist_workspace();
                return;
            }
            R::AuditSessionDeleted { .. } => return,
            _ => {}
        }

        if let R::AgentSessions { sessions } = result {
            if let Some(PendingTarget::CoderRestore { repo }) = target.as_ref() {
                self.restore_coder_jobs(*repo, sessions);
                return;
            }
            let sessions: Vec<_> = sessions
                .iter()
                .filter(|job| !self.workspace.coder_job_closed(&job.id))
                .cloned()
                .collect();
            match target.as_ref() {
                Some(PendingTarget::CoderJobList { repo }) => {
                    let _ = self.coder.sync_coder_jobs(*repo, &sessions, None);
                    self.persist_workspace();
                    return;
                }
                Some(PendingTarget::CoderWindow { key }) => {
                    if let Some(index) = self.coder.index_of_key(*key) {
                        let repo = self.coder.sessions[index].repo;
                        let _ = self.coder.sync_coder_jobs(repo, &sessions, Some(*key));
                        // The session's job may have been removed by the sync.
                        if let Some(index) = self.coder.index_of_key(*key)
                            && let Some(agent) = self.coder.sessions[index].coder.as_mut()
                        {
                            agent.loaded = true;
                        }
                    }
                    self.persist_workspace();
                    return;
                }
                _ => {}
            }
        }

        if let Some(PendingTarget::CoderWindow { key }) = target.as_ref()
            && let Some(index) = self.coder.index_of_key(*key)
        {
            let close = matches!(result, R::AgentDiscarded { .. });
            let applied = self.coder.sessions[index]
                .coder
                .as_mut()
                .is_some_and(|agent| agent.apply_result(result));
            if applied {
                let status = self.coder.sessions[index]
                    .coder
                    .as_ref()
                    .map(|agent| agent.status.clone())
                    .unwrap_or_default();
                self.coder.sessions[index].status = status;
                self.sync_open_agent_log(index, result);
                if close {
                    self.coder.remove_session(index);
                }
                if matches!(result, R::AgentMerged { .. }) {
                    let job_id = self.coder.sessions[index]
                        .coder
                        .as_ref()
                        .and_then(|agent| agent.selected_job().or_else(|| agent.jobs.last()))
                        .map(|job| job.id.clone());
                    if let Some(job_id) = job_id {
                        let repo = self.coder.sessions[index].repo;
                        self.send_with(
                            Command::AgentStatus {
                                repo,
                                job_id: job_id.clone(),
                            },
                            Some(PendingTarget::CoderWindow { key: *key }),
                        );
                        // The merge appends a note to the server-side
                        // transcript; fetch it so the conversation shows that
                        // the changes were merged.
                        self.send_with(
                            Command::AgentHistory { repo, job_id },
                            Some(PendingTarget::CoderWindow { key: *key }),
                        );
                    }
                }
                if close || matches!(result, R::AgentStarted { .. } | R::AgentResumed { .. }) {
                    self.persist_workspace();
                }
                return;
            }
        }

        if let R::ReviewStatus { job } | R::ReviewResumed { job } = result {
            if let Some(index) = self.reviewer.session_index(&job.id) {
                self.reviewer.sessions[index].handle_result(result);
            }
            return;
        }

        match result {
            R::ReviewStarted { job } => {
                if let Some(PendingTarget::ReviewerStart { repo, changes, key }) = target.as_ref() {
                    self.apply_review_started(*repo, *key, *changes.clone(), job.clone());
                }
            }
            R::ReviewStartedWithChanges { job, changes } => {
                if let Some(PendingTarget::ReviewerNewSession { repo, key }) = target.as_ref() {
                    self.apply_review_started(*repo, *key, changes.clone(), job.clone());
                }
            }
            R::ReviewSessionLoaded { view } => match target.as_ref() {
                Some(PendingTarget::ReviewerNewSession { repo, .. }) => {
                    let mut session = AgentSession::from_view(*repo, view.clone());
                    if let Some(path) = self.repo_path_for(*repo) {
                        session.repo_path = path;
                    }
                    if let Some(index) = self.reviewer.session_index(&view.session.id) {
                        let key = self.reviewer.sessions[index].id;
                        session.id = key;
                        self.reviewer.sessions[index] = session;
                        self.reviewer.set_active_index(index);
                        self.show_agent_page(AppPage::Reviewer);
                    } else {
                        self.reviewer.add_session(session);
                    }
                    self.persist_workspace();
                }
                Some(PendingTarget::ReviewerRestore {
                    repo,
                    position,
                    selected_file,
                    panel,
                    show_hidden_comments,
                    active,
                    ..
                }) => {
                    let mut session = AgentSession::from_view(*repo, view.clone());
                    if let Some(path) = self.repo_path_for(*repo) {
                        session.repo_path = path;
                    }
                    session.selected_file = *selected_file;
                    session.panel = *panel;
                    session.show_hidden_comments = *show_hidden_comments;
                    session
                        .status
                        .set_info(format!("restored session {}", view.session.id));
                    let key = self.reviewer.insert_session_at(*position, session);
                    if *active {
                        self.reviewer.set_active_key(key);
                    }
                    self.persist_workspace();
                }
                _ => {}
            },
            R::ReviewSessions { .. } => {
                if let Some(PendingTarget::MergeRequests { tab }) = target.as_ref()
                    && let Some(tab) = self.workspace.tabs_mut().get_mut(*tab)
                {
                    tab.merge_requests.handle_result(result);
                }
            }
            R::AgentSessions { .. } => {}
            R::SavedSessions { sessions } => {
                if let Some(PendingTarget::SavedSessions { repo, kind }) = target.as_ref()
                    && self
                        .window(*kind)
                        .saved_repo
                        .is_none_or(|selected| selected == *repo)
                {
                    let filtered: Vec<_> = sessions
                        .iter()
                        .filter(|session| session_matches_window(session.kind, *kind))
                        .cloned()
                        .collect();
                    let window = self.window_mut(*kind);
                    window.saved_repo = Some(*repo);
                    window
                        .saved_status
                        .set_info(format!("{} saved session(s)", filtered.len()));
                    window.saved_sessions = filtered;
                }
            }
            R::SavedSessionDeleted { id, deleted } => {
                if let Some(PendingTarget::SavedSessions { repo, kind }) = target.as_ref()
                    && self
                        .window(*kind)
                        .saved_repo
                        .is_none_or(|selected| selected == *repo)
                {
                    let window = self.window_mut(*kind);
                    if window.pending_delete.as_deref() == Some(id.as_str()) {
                        window.pending_delete = None;
                    }
                    if *deleted {
                        window.saved_sessions.retain(|session| session.id != *id);
                        window.saved_status.set_info("deleted saved session");
                    } else {
                        window
                            .saved_status
                            .set_error("could not delete saved session");
                    }
                }
            }
            R::ReviewChanges { changes } => {
                if let Some(PendingTarget::MergeRequestStart {
                    tab,
                    iid,
                    rule,
                    key,
                    provider_id,
                    model,
                }) = target.as_ref()
                {
                    let repo = self
                        .workspace
                        .tabs()
                        .get(*tab)
                        .and_then(|tab| tab.repo.as_ref())
                        .map(|repo| repo.id);
                    if let Some(repo) = repo {
                        self.state.set_notice(format!("starting review of #{iid}"));
                        self.send_with(
                            Command::StartReview {
                                repo,
                                changes: Box::new(changes.clone()),
                                provider_id: provider_id.clone(),
                                model: model.clone(),
                                rule: rule.clone(),
                            },
                            Some(PendingTarget::ReviewerStart {
                                repo,
                                changes: Box::new(changes.clone()),
                                key: *key,
                            }),
                        );
                    }
                }
            }
            R::ReviewRequests { requests } => {
                if let Some(PendingTarget::MergeRequests { tab }) = target.as_ref()
                    && let Some(tab) = self.workspace.tabs_mut().get_mut(*tab)
                {
                    tab.merge_requests.handle_result(result);
                }
                let _ = requests;
            }
            R::ReviewSessionDeleted { .. } => {}
            R::ReviewPaused { .. }
            | R::ReviewCancelled { .. }
            | R::ReviewSessionSaved { .. }
            | R::ReviewPosted { .. }
            | R::ReviewBranchCheckedOut { .. } => {
                if !self.route_to_reviewer_session(target.as_ref(), result)
                    && let Some(PendingTarget::MergeRequests { tab }) = target.as_ref()
                    && let Some(tab) = self.workspace.tabs_mut().get_mut(*tab)
                {
                    tab.merge_requests.handle_result(result);
                }
            }
            R::ReviewApproved => {
                if !self.route_to_reviewer_session(target.as_ref(), result)
                    && let Some(PendingTarget::MergeRequests { tab }) = target.as_ref()
                {
                    let repo = self
                        .workspace
                        .tabs()
                        .get(*tab)
                        .and_then(|tab| tab.repo.as_ref())
                        .map(|repo| repo.id);
                    if let Some(tab) = self.workspace.tabs_mut().get_mut(*tab) {
                        tab.merge_requests.handle_result(result);
                    }
                    if let Some(repo) = repo {
                        self.send_with(
                            Command::ListReviewRequests { repo },
                            Some(PendingTarget::MergeRequests { tab: *tab }),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn poll_reviewer_jobs(&mut self, ui: &egui::Ui) {
        let has_running = self.reviewer.has_running_reviewer()
            || self.coder.has_running_coder()
            || self.auditor.has_running_auditor();
        if !has_running {
            return;
        }
        const POLL_SECONDS: f64 = 1.0;
        let now = ui.input(|input| input.time);
        let elapsed = now - self.last_review_poll;
        if elapsed >= POLL_SECONDS {
            self.last_review_poll = now;
            self.poll_running_jobs();
        } else {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(POLL_SECONDS - elapsed));
        }
    }

    /// Refresh every live review and coding-agent job, not only the tabs that
    /// happen to be drawn. An open model log for an agent job must keep
    /// receiving `AgentStatus` so its tool-call trace fills in even when the
    /// Centola Coder window is closed or another tab is active.
    pub(in crate::app) fn poll_running_jobs(&mut self) {
        let polls: Vec<(RepoId, String)> = self
            .reviewer
            .sessions
            .iter()
            .filter_map(|session| {
                session
                    .running_job_id()
                    .map(|job_id| (session.repo, job_id.to_owned()))
            })
            .collect();
        for (repo, job_id) in polls {
            self.send_with(
                Command::ReviewStatus {
                    repo,
                    job_id: job_id.clone(),
                },
                Some(PendingTarget::ReviewerSession { session_id: job_id }),
            );
        }
        let agent_polls: Vec<(RepoId, AgentKey, String)> = self
            .coder
            .sessions
            .iter()
            .filter_map(|session| {
                let job_id = session.coder.as_ref()?.running_job_id()?;
                Some((session.repo, session.id, job_id.to_owned()))
            })
            .collect();
        for (repo, key, job_id) in agent_polls {
            self.send_with(
                Command::AgentStatus { repo, job_id },
                Some(PendingTarget::CoderWindow { key }),
            );
        }
        let audit_polls: Vec<(RepoId, AgentKey, String)> = self
            .auditor
            .sessions
            .iter()
            .filter_map(|session| {
                let job_id = session.auditor.as_ref()?.job_id()?.to_owned();
                let running = session
                    .auditor
                    .as_ref()
                    .and_then(|auditor| auditor.job.as_ref())
                    .is_some_and(|job| job.state == git_centola_types::AuditJobState::Running);
                running.then_some((session.repo, session.id, job_id))
            })
            .collect();
        for (repo, key, job_id) in audit_polls {
            self.send_with(
                Command::AuditStatus { repo, job_id },
                Some(PendingTarget::AuditorJob { key }),
            );
        }
    }
}

impl CentolaApp {
    /// Apply skill-related command results to the Skills page state.
    fn handle_skills_event(&mut self, event: &Event) {
        match event {
            Event::CommandCompleted { result, .. } => match result {
                git_centola_types::CommandResult::Skills { skills } => {
                    self.skills.skills = skills.clone();
                    self.skills.loaded = true;
                    self.skills.retain_selection();
                }
                git_centola_types::CommandResult::SkillLoaded { skill } => {
                    self.dialogs.skill_editor.load(skill.clone());
                }
                git_centola_types::CommandResult::SkillSaved { skill } => {
                    if let Some(existing) = self
                        .skills
                        .skills
                        .iter_mut()
                        .find(|candidate| candidate.id == skill.id)
                    {
                        *existing = skill.clone();
                    } else {
                        self.skills.skills.push(skill.clone());
                    }
                    self.skills.error = None;
                    self.skills.status = Some(format!("Saved \"{}\"", skill.name));
                    self.dialogs
                        .skill_editor
                        .saved(format!("Saved \"{}\"", skill.name));
                    self.send(Command::ListSkills);
                }
                git_centola_types::CommandResult::SkillDeleted { id, deleted } => {
                    self.skills.skills.retain(|skill| &skill.id != id);
                    self.skills.selected.remove(id);
                    if self.dialogs.skill_editor.id.as_deref() == Some(id.as_str()) {
                        self.dialogs.skill_editor.close();
                    }
                    self.skills.status = Some(if *deleted {
                        format!("Removed \"{id}\"")
                    } else {
                        format!("\"{id}\" was already gone")
                    });
                    self.send(Command::ListSkills);
                }
                git_centola_types::CommandResult::SkillRepositories { repositories } => {
                    self.skills.repositories = repositories.clone();
                    self.skills.repositories_loaded = true;
                    self.dialogs
                        .skill_download
                        .set_repositories(repositories.clone());
                }
                git_centola_types::CommandResult::SkillRepositoryInstalled { report } => {
                    self.skills.installing = None;
                    self.skills.error = None;
                    let mut message = format!(
                        "Installed {} skill(s) from {}.",
                        report.installed.len(),
                        report.repository
                    );
                    if !report.skipped.is_empty() {
                        message.push_str(&format!(" Skipped: {}.", report.skipped.join("; ")));
                    }
                    self.skills.status = Some(message.clone());
                    self.dialogs.skill_download.finish(message);
                    self.send(Command::ListSkills);
                }
                _ => {}
            },
            Event::CommandFailed { command, error, .. } => {
                let relevant = matches!(
                    command,
                    git_centola_types::CommandKind::ListSkills
                        | git_centola_types::CommandKind::GetSkill
                        | git_centola_types::CommandKind::SaveSkill
                        | git_centola_types::CommandKind::DeleteSkill
                        | git_centola_types::CommandKind::SetSkillEnabled
                        | git_centola_types::CommandKind::ListSkillRepositories
                        | git_centola_types::CommandKind::InstallSkillRepository
                );
                if relevant {
                    self.skills.installing = None;
                    self.skills.status = None;
                    self.skills.error = Some(error.message.clone());
                    self.dialogs.skill_download.fail(error.message.clone());
                    self.dialogs.skill_editor.fail(error.message.clone());
                    if self.dialogs.settings.open {
                        self.dialogs.settings.status = error.message.clone();
                    }
                    // The row was toggled optimistically; reload the store so
                    // the table matches the files on disk again.
                    if matches!(command, git_centola_types::CommandKind::SetSkillEnabled) {
                        self.send(Command::ListSkills);
                    }
                }
            }
            _ => {}
        }
    }
}
