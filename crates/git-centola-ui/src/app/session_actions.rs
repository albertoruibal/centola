use super::*;

impl CentolaApp {
    pub(in crate::app) fn handle_reviewer_response(
        &mut self,
        ctx: &egui::Context,
        response: AgentWindowResponse,
    ) {
        let sessions_repo = response
            .sessions_repo
            .or(self.reviewer.saved_repo)
            .or_else(|| self.repo_id());
        if response.refresh_sessions
            && let Some(repo) = sessions_repo
        {
            self.send_with(
                Command::ListSavedSessions { repo },
                Some(PendingTarget::SavedSessions {
                    repo,
                    kind: AgentWindowKind::Reviewer,
                }),
            );
        }
        if let Some(session) = response.open_saved_session
            && let Some(repo) = sessions_repo
        {
            self.open_saved_session(repo, session);
        }
        if let Some(session) = response.delete_saved_session
            && let Some(repo) = sessions_repo
        {
            self.delete_saved_session(session, repo);
        }
        let changed = response.changed;
        for (index, action) in response.session_actions {
            self.handle_reviewer_action(ctx, index, action);
        }
        for key in response.close_sessions {
            if let Some(index) = self.reviewer.index_of_key(key) {
                self.close_reviewer_session(index);
            }
        }
        if changed {
            self.persist_workspace();
        }
    }

    pub(in crate::app) fn handle_coder_response(
        &mut self,
        _ctx: &egui::Context,
        response: AgentWindowResponse,
    ) {
        let opened_saved = response.open_saved_session.is_some();
        let changed = response.changed;
        let sessions_repo = response
            .sessions_repo
            .or(self.coder.saved_repo)
            .or_else(|| self.repo_id());
        if let Some(repo) = response.load_coder_jobs {
            self.send_with(
                Command::ListAgentSessions { repo },
                Some(PendingTarget::CoderJobList { repo }),
            );
        }
        if response.refresh_sessions
            && let Some(repo) = sessions_repo
        {
            self.send_with(
                Command::ListSavedSessions { repo },
                Some(PendingTarget::SavedSessions {
                    repo,
                    kind: AgentWindowKind::Coder,
                }),
            );
        }
        if let Some(session) = response.open_saved_session
            && let Some(repo) = sessions_repo
        {
            self.open_saved_session(repo, session);
        }
        if let Some(session) = response.delete_saved_session
            && let Some(repo) = sessions_repo
        {
            self.delete_saved_session(session, repo);
        }
        for (key, action) in response.coding_actions {
            let Some(index) = self.coder.index_of_key(key) else {
                continue;
            };
            let repo = self.coder.sessions[index].repo;
            let command = match action {
                CoderAction::Start {
                    mode,
                    task,
                    images,
                    model,
                    merge_on_finish,
                    main_worktree,
                } => {
                    if self.ai_available {
                        let base_ref = self.coder.sessions[index]
                            .coder
                            .as_ref()
                            .and_then(|agent| agent.base_ref.clone());
                        if let Some(agent) = self.coder.sessions[index].coder.as_mut() {
                            agent.task = task.clone();
                            agent.starting = true;
                            agent.status.set_info("Starting…");
                        }
                        self.send_with(
                            Command::StartAgentJob {
                                repo,
                                mode,
                                task,
                                images,
                                base_ref,
                                provider_id: model.as_ref().map(|model| model.provider_id.clone()),
                                model: model.as_ref().map(|model| model.model_id.clone()),
                                network_allowed: None,
                                test_command: None,
                                merge_on_finish,
                                fix_conflicts: false,
                                main_worktree,
                            },
                            Some(PendingTarget::CoderWindow { key }),
                        );
                    }
                    continue;
                }
                CoderAction::Poll(job_id) => Command::AgentStatus { repo, job_id },
                CoderAction::LoadLog { job_id, index } => Command::AgentLog {
                    repo,
                    job_id,
                    index,
                },
                CoderAction::OpenTrace { job_id, trace } => {
                    let trace_index = trace.index;
                    if let Some(agent) = self.coder.sessions[index].coder.as_ref()
                        && let Some(job) = agent.jobs.iter().find(|job| job.id == job_id)
                    {
                        let trace = job
                            .trace
                            .iter()
                            .find(|step| step.index == trace_index)
                            .cloned()
                            .unwrap_or(trace);
                        self.dialogs.review_log.open_trace(&job_id, &trace);
                    }
                    self.send(Command::AgentTrace {
                        repo,
                        job_id,
                        index: trace_index,
                    });
                    continue;
                }
                CoderAction::LoadDiff(job_id) => Command::AgentDiff { repo, job_id },
                CoderAction::LoadHistory(job_id) => Command::AgentHistory { repo, job_id },
                CoderAction::SendPrompt {
                    job_id,
                    text,
                    images,
                    mode,
                    merge_on_finish,
                } => Command::SendAgentPrompt {
                    repo,
                    job_id,
                    prompt: text,
                    images,
                    mode,
                    merge_on_finish,
                },
                CoderAction::SetMode { job_id, mode } => {
                    Command::SetAgentMode { repo, job_id, mode }
                }
                CoderAction::SetMergeOnFinish { job_id, enabled } => {
                    if let Some(agent) = self.coder.sessions[index].coder.as_mut() {
                        agent.merge_on_finish = enabled;
                    }
                    Command::SetAgentMergeOnFinish {
                        repo,
                        job_id,
                        merge_on_finish: enabled,
                    }
                }
                CoderAction::OpenLog { job, prompts } => {
                    self.dialogs
                        .review_log
                        .start_coder_for_repo(repo, &job, prompts);
                    continue;
                }
                CoderAction::Pause(job_id) => {
                    if let Some(agent) = self.coder.sessions[index].coder.as_mut() {
                        agent.begin_pause(&job_id);
                    }
                    Command::PauseAgent { repo, job_id }
                }
                CoderAction::Resume(job_id) => Command::ResumeAgent { repo, job_id },
                CoderAction::Cancel(job_id) => Command::CancelAgent { repo, job_id },
                CoderAction::RebaseWorktree(job_id) => {
                    Command::RebaseAgentWorktree { repo, job_id }
                }
                CoderAction::RebaseMerge(job_id) => {
                    self.dialogs.confirm.ask(
                        "Rebase and merge agent result",
                        format!(
                            "Rebase the agent worktree for {job_id} onto HEAD and fast-forward merge it? If the rebase conflicts, the coder resolves the markers and retries up to 5 times."
                        ),
                        "Rebase & merge",
                        false,
                        Some(
                            "The rebase and merge are retried up to five times. On success the agent worktree and scratch branch are removed and the session stays open."
                                .to_owned(),
                        ),
                        ConfirmIntent::RebaseMergeAgentSession { key, job_id },
                    );
                    continue;
                }
                CoderAction::Answer {
                    job_id,
                    question_id,
                    answer,
                } => Command::AnswerAgentQuestion {
                    repo,
                    job_id,
                    question_id,
                    answer,
                },
            };
            self.send_with(command, Some(PendingTarget::CoderWindow { key }));
        }
        for key in response.close_sessions {
            if let Some(index) = self.coder.index_of_key(key) {
                self.close_coder_session(index);
            }
        }
        if changed || opened_saved {
            self.persist_workspace();
        }
    }

    fn open_saved_session(&mut self, repo: RepoId, session: git_centola_types::SessionSummary) {
        match session.kind {
            SessionKind::Reviewer => {
                self.send_with(
                    Command::LoadReviewSession {
                        repo,
                        session_id: session.id,
                    },
                    Some(PendingTarget::ReviewerNewSession { repo, key: None }),
                );
            }
            SessionKind::Coder => {
                self.workspace.reopen_coder_job(&session.id);
                if let Some(job) = session.coder {
                    let key = self.coder.add_coder_session(repo, Some(job));
                    if let Some(index) = self.coder.index_of_key(key)
                        && let Some(path) = self.repo_path_for(repo)
                    {
                        self.coder.sessions[index].repo_path = path;
                    }
                    self.coder.saved_open = false;
                }
            }
            SessionKind::Auditor => {
                self.auditor.saved_open = false;
                if let Some(job) = session.auditor {
                    let key = self.auditor.add_auditor_session(repo, Some(job));
                    if let Some(index) = self.auditor.index_of_key(key)
                        && let Some(path) = self.repo_path_for(repo)
                    {
                        self.auditor.sessions[index].repo_path = path;
                    }
                } else {
                    let key = self.auditor.add_auditor_session(repo, None);
                    self.send_with(
                        Command::LoadAuditSession {
                            repo,
                            session_id: session.id,
                        },
                        Some(PendingTarget::AuditorJob { key }),
                    );
                }
            }
        }
    }

    fn delete_saved_session(&mut self, session: git_centola_types::SessionSummary, repo: RepoId) {
        match session.kind {
            SessionKind::Reviewer => {
                self.send_with(
                    Command::DeleteSavedSession {
                        repo,
                        id: session.id,
                    },
                    Some(PendingTarget::SavedSessions {
                        repo,
                        kind: AgentWindowKind::Reviewer,
                    }),
                );
            }
            SessionKind::Auditor => {
                self.send_with(
                    Command::DeleteSavedSession {
                        repo,
                        id: session.id,
                    },
                    Some(PendingTarget::SavedSessions {
                        repo,
                        kind: AgentWindowKind::Auditor,
                    }),
                );
            }
            SessionKind::Coder => {
                self.dialogs.confirm.ask(
                    "Delete agent session",
                    format!(
                        "Delete {} and discard its scratch worktree and branch?",
                        session.id
                    ),
                    "Delete",
                    true,
                    Some(
                        "The saved session and any unmerged agent work will be removed.".to_owned(),
                    ),
                    ConfirmIntent::DeleteSavedSession {
                        repo,
                        id: session.id,
                        window: AgentWindowKind::Coder,
                    },
                );
            }
        }
    }

    pub(in crate::app) fn handle_auditor_response(&mut self, response: AgentWindowResponse) {
        let opened_saved = response.open_saved_session.is_some();
        let sessions_repo = response
            .sessions_repo
            .or(self.auditor.saved_repo)
            .or_else(|| self.repo_id());
        if response.refresh_sessions
            && let Some(repo) = sessions_repo
        {
            self.send_with(
                Command::ListSavedSessions { repo },
                Some(PendingTarget::SavedSessions {
                    repo,
                    kind: AgentWindowKind::Auditor,
                }),
            );
        }
        if let Some(session) = response.open_saved_session
            && let Some(repo) = sessions_repo
        {
            self.open_saved_session(repo, session);
        }
        if let Some(session) = response.delete_saved_session
            && let Some(repo) = sessions_repo
        {
            self.delete_saved_session(session, repo);
        }
        for (key, action) in response.auditor_actions {
            self.handle_auditor_action(key, action);
        }
        for key in response.close_sessions {
            if let Some(index) = self.auditor.index_of_key(key) {
                self.close_auditor_session(index);
            }
        }
        if response.changed || opened_saved {
            self.persist_workspace();
        }
    }

    pub(in crate::app) fn handle_auditor_action(&mut self, key: AgentKey, action: AuditorAction) {
        let Some(index) = self.auditor.index_of_key(key) else {
            return;
        };
        let repo = self.auditor.sessions[index].repo;
        match action {
            AuditorAction::Start {
                repo,
                scope,
                model,
                instructions,
            } => {
                if self.ai_available {
                    let rule = self.audit_rule_with_instructions(instructions);
                    self.auditor.sessions[index].repo = repo;
                    if let Some(path) = self.repo_path_for(repo) {
                        self.auditor.sessions[index].repo_path = path;
                    }
                    if let Some(auditor) = self.auditor.sessions[index].auditor.as_mut() {
                        auditor.job = None;
                        auditor.starting = true;
                        auditor.status.set_info("Starting audit…");
                    }
                    let status = self.auditor.sessions[index]
                        .auditor
                        .as_ref()
                        .map(|auditor| auditor.status.clone())
                        .unwrap_or_default();
                    self.auditor.sessions[index].status = status;
                    self.send_with(
                        Command::StartAudit {
                            repo,
                            scope,
                            provider_id: model.as_ref().map(|model| model.provider_id.clone()),
                            model: model.as_ref().map(|model| model.model_id.clone()),
                            rule: Some(rule),
                        },
                        Some(PendingTarget::AuditorStart { key }),
                    );
                }
            }
            AuditorAction::Status { job_id, .. } => {
                self.send_with(
                    Command::AuditStatus { repo, job_id },
                    Some(PendingTarget::AuditorJob { key }),
                );
            }
            AuditorAction::Pause { job_id, .. } => {
                self.send_with(
                    Command::PauseAudit { repo, job_id },
                    Some(PendingTarget::AuditorJob { key }),
                );
            }
            AuditorAction::Resume { job_id, .. } => {
                self.send_with(
                    Command::ResumeAudit { repo, job_id },
                    Some(PendingTarget::AuditorJob { key }),
                );
            }
            AuditorAction::Cancel { job_id, .. } => {
                self.send_with(
                    Command::CancelAudit { repo, job_id },
                    Some(PendingTarget::AuditorJob { key }),
                );
            }
            AuditorAction::Export {
                job_id,
                format,
                path,
                ..
            } => {
                self.send_with(
                    Command::ExportAuditReport {
                        repo,
                        job_id,
                        format,
                        path,
                    },
                    Some(PendingTarget::AuditorJob { key }),
                );
            }
            AuditorAction::OpenLog(job) => {
                self.dialogs.review_log.start_audit_for_repo(repo, &job);
            }
        }
    }

    pub(in crate::app) fn open_review_prompt(
        &mut self,
        repo: RepoId,
        target: ReviewStartTarget,
        prompt: String,
    ) {
        let mut session = AgentSession::new_pending_review(repo, target, prompt);
        if let Some(path) = self.repo_path_for(repo) {
            session.repo_path = path;
        }
        self.reviewer.add_session(session);
        self.show_agent_page(AppPage::Reviewer);
    }

    pub(in crate::app) fn open_audit_prompt(
        &mut self,
        repo: RepoId,
        scope: AuditScope,
        instructions: String,
    ) {
        let mut session = AgentSession::new_pending_audit(repo, scope, instructions);
        if let Some(path) = self.repo_path_for(repo) {
            session.repo_path = path;
        }
        self.auditor.add_session(session);
        self.show_agent_page(AppPage::Auditor);
    }

    pub(in crate::app) fn handle_reviewer_action(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        action: ReviewerAction,
    ) {
        let Some(session) = self.reviewer.sessions.get(index) else {
            return;
        };
        let repo = session.repo;
        let job_id = session.job_id().map(str::to_owned);
        let resume_step = session.job.as_ref().and_then(|job| {
            matches!(job.state, git_centola_types::ReviewJobState::Cancelled)
                .then(|| job.prompts.len().checked_sub(1))
                .flatten()
        });
        let target = job_id
            .clone()
            .map(|session_id| PendingTarget::ReviewerSession { session_id });
        match action {
            ReviewerAction::Start { prompt, model } => {
                if !self.ai_available {
                    return;
                }
                let Some(session) = self.reviewer.sessions.get_mut(index) else {
                    return;
                };
                let Some(start_target) = session.pending_review.clone() else {
                    return;
                };
                if session.review_starting {
                    return;
                }
                let key = session.id;
                let provider_id = model.as_ref().map(|model| model.provider_id.clone());
                let model_id = model.as_ref().map(|model| model.model_id.clone());
                session.review_starting = true;
                session.review_prompt = prompt.clone();
                session.status.set_info("Starting…");
                let rule = self.review_rule_with_instructions(prompt);
                match start_target {
                    ReviewStartTarget::Commit { hash } => {
                        self.state.selected_commit = Some(hash.clone());
                        self.detail_view = DetailView::Commit;
                        self.show_agent_page(AppPage::Reviewer);
                        self.send_with(
                            Command::StartCommitReview {
                                repo,
                                hash,
                                provider_id,
                                model: model_id,
                                rule: Some(rule),
                            },
                            Some(PendingTarget::ReviewerNewSession {
                                repo,
                                key: Some(key),
                            }),
                        );
                    }
                    ReviewStartTarget::Compare { base, head } => {
                        self.dialogs.compare.open = false;
                        self.show_agent_page(AppPage::Reviewer);
                        self.send_with(
                            Command::StartCompareReview {
                                repo,
                                base,
                                head,
                                provider_id,
                                model: model_id,
                                rule: Some(rule),
                            },
                            Some(PendingTarget::ReviewerNewSession {
                                repo,
                                key: Some(key),
                            }),
                        );
                    }
                    ReviewStartTarget::MergeRequest { tab, iid } => {
                        self.send_with(
                            Command::GetReviewChanges { repo, iid },
                            Some(PendingTarget::MergeRequestStart {
                                tab,
                                iid,
                                rule: Some(rule),
                                key: Some(key),
                                provider_id,
                                model: model_id,
                            }),
                        );
                    }
                }
            }
            ReviewerAction::OpenLog(job) => {
                self.dialogs.review_log.start_for_repo(repo, Some(*job));
            }
            ReviewerAction::OpenUrl(url) => {
                host::open_external(ctx, &url);
            }
            ReviewerAction::Pause(job_id) => {
                self.send_with(Command::PauseReview { repo, job_id }, target);
            }
            ReviewerAction::Resume(job_id) => {
                if let Some(step) = resume_step {
                    self.send_with(
                        Command::ResumeReviewAtStep {
                            repo,
                            job_id,
                            index: step as u32,
                        },
                        target,
                    );
                } else {
                    self.send_with(Command::ResumeReview { repo, job_id }, target);
                }
            }
            ReviewerAction::SaveComments {
                session_id,
                comments,
            } => {
                self.send_with(
                    Command::SaveReviewSessionComments {
                        repo,
                        session_id,
                        comments,
                    },
                    target,
                );
            }
            ReviewerAction::PostComments {
                iid,
                comments,
                diff_refs,
                forge,
            } => {
                self.send_with(
                    Command::PostReviewComments {
                        repo,
                        iid,
                        comments,
                        diff_refs,
                        forge,
                    },
                    target,
                );
            }
            ReviewerAction::Approve { iid, forge } => {
                self.send_with(Command::ApproveReview { repo, iid, forge }, target);
            }
            ReviewerAction::Checkout { iid, kind, branch } => {
                self.send_with(
                    Command::CheckoutReviewBranch {
                        repo,
                        iid,
                        kind,
                        branch,
                    },
                    target,
                );
            }
            ReviewerAction::FixWithAi { comment } => {
                let Some(session) = self.reviewer.sessions.get(index) else {
                    return;
                };
                let repo = session.repo;
                let task = session.fix_task(&comment);
                let base_ref = session.reviewed_ref();
                let key = self.coder.add_coder_session(repo, None);
                if let Some(new_index) = self.coder.index_of_key(key)
                    && let Some(agent) = self.coder.sessions[new_index].coder.as_mut()
                {
                    agent.task = task;
                    agent.base_ref = base_ref;
                    agent.starting = false;
                    agent.status.clear();
                }
            }
        }
    }

    pub(in crate::app) fn close_reviewer_session(&mut self, index: usize) {
        let Some(session) = self.reviewer.sessions.get(index) else {
            return;
        };
        let repo = session.repo;
        if let Some(job_id) = session.running_job_id().map(str::to_owned) {
            self.send_with(
                Command::PauseReview {
                    repo,
                    job_id: job_id.clone(),
                },
                Some(PendingTarget::ReviewerSession { session_id: job_id }),
            );
        }
        self.reviewer.remove_session(index);
        self.persist_workspace();
    }

    pub(in crate::app) fn close_auditor_session(&mut self, index: usize) {
        let Some(session) = self.auditor.sessions.get(index) else {
            return;
        };
        let repo = session.repo;
        let job_id = session
            .auditor
            .as_ref()
            .and_then(|auditor| auditor.job.as_ref())
            .filter(|job| job.state == git_centola_types::AuditJobState::Running)
            .map(|job| job.id.clone());
        if let Some(job_id) = job_id {
            self.send(Command::PauseAudit { repo, job_id });
        }
        self.auditor.remove_session(index);
        self.persist_workspace();
    }

    pub(in crate::app) fn close_coder_session(&mut self, index: usize) {
        let Some(session) = self.coder.sessions.get(index) else {
            return;
        };
        let repo = session.repo;
        let key = session.id;
        let job_ids: Vec<String> = session
            .coder
            .as_ref()
            .map(|agent| agent.jobs.iter().map(|job| job.id.clone()).collect())
            .unwrap_or_default();
        let coding_job = session
            .coder
            .as_ref()
            .and_then(|agent| agent.running_job_id().map(str::to_owned));
        if let Some(job_id) = coding_job {
            self.send_with(
                Command::PauseAgent {
                    repo,
                    job_id: job_id.clone(),
                },
                Some(PendingTarget::CoderWindow { key }),
            );
        }
        self.coder.remove_session(index);
        for job_id in job_ids {
            self.workspace.close_coder_job(job_id);
        }
        self.persist_workspace();
    }

    fn review_rule_with_instructions(&self, instructions: String) -> ReviewRule {
        let mut rule = self.review_rule.clone();
        rule.instructions = instructions;
        rule
    }

    fn audit_rule_with_instructions(&self, instructions: String) -> git_centola_types::AuditRule {
        let mut rule = self.audit_rule.clone();
        rule.instructions = instructions;
        rule
    }
}
