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
            self.handle_agent_action(ctx, index, action);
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
        let sessions_repo = response
            .sessions_repo
            .or(self.coder.saved_repo)
            .or_else(|| self.repo_id());
        if let Some(repo) = response.load_agent_jobs {
            self.send_with(
                Command::ListAgentSessions { repo },
                Some(PendingTarget::AgentCodingList { repo }),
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
                CodingAgentAction::Start { mode, task } => Command::StartAgentJob {
                    repo,
                    mode,
                    task,
                    base_ref: None,
                    provider_id: None,
                    network_allowed: None,
                    mount_git: None,
                    test_command: None,
                },
                CodingAgentAction::Poll(job_id) => Command::AgentStatus { repo, job_id },
                CodingAgentAction::LoadLog { job_id, index } => Command::AgentLog {
                    repo,
                    job_id,
                    index,
                },
                CodingAgentAction::LoadDiff(job_id) => Command::AgentDiff { repo, job_id },
                CodingAgentAction::LoadHistory(job_id) => Command::AgentHistory { repo, job_id },
                CodingAgentAction::SendPrompt { job_id, text, mode } => Command::SendAgentPrompt {
                    repo,
                    job_id,
                    prompt: text,
                    mode,
                },
                CodingAgentAction::OpenLog { job, prompts } => {
                    self.dialogs
                        .review_log
                        .start_agent_for_repo(repo, &job, prompts);
                    continue;
                }
                CodingAgentAction::Pause(job_id) => Command::PauseAgent { repo, job_id },
                CodingAgentAction::Resume(job_id) => Command::ResumeAgent { repo, job_id },
                CodingAgentAction::Cancel(job_id) => Command::CancelAgent { repo, job_id },
                CodingAgentAction::Discard(job_id) => Command::DiscardAgent { repo, job_id },
                CodingAgentAction::Merge(job_id) => {
                    self.dialogs.confirm.ask(
                        "Merge agent result",
                        format!(
                            "Fast-forward the current branch to the agent branch for {job_id}?"
                        ),
                        "Merge",
                        false,
                        Some(
                            "The agent worktree and scratch branch are removed after a successful \
                             ff-only merge."
                                .to_owned(),
                        ),
                        ConfirmIntent::MergeAgentSession { key, job_id },
                    );
                    continue;
                }
                CodingAgentAction::Answer {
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
            self.send_with(command, Some(PendingTarget::AgentWindowCoding { key }));
        }
        for key in response.close_sessions {
            if let Some(index) = self.coder.index_of_key(key) {
                self.close_coder_session(index);
            }
        }
    }

    fn open_saved_session(&mut self, repo: RepoId, session: git_centola_types::SessionSummary) {
        match session.kind {
            SessionKind::Review => {
                self.send_with(
                    Command::LoadReviewSession {
                        repo,
                        session_id: session.id,
                    },
                    Some(PendingTarget::AgentNewSession { repo }),
                );
            }
            SessionKind::Agent => {
                self.workspace.reopen_agent_job(&session.id);
                if let Some(job) = session.agent {
                    self.coder.add_agent_session(repo, Some(job));
                    self.coder.saved_open = false;
                }
            }
        }
    }

    fn delete_saved_session(&mut self, session: git_centola_types::SessionSummary, repo: RepoId) {
        match session.kind {
            SessionKind::Review => {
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
            SessionKind::Agent => {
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

    pub(in crate::app) fn handle_agent_action(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        action: ReviewAction,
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
            .map(|session_id| PendingTarget::AgentSession { session_id });
        match action {
            ReviewAction::OpenLog(job) => {
                self.dialogs.review_log.start_for_repo(repo, Some(*job));
            }
            ReviewAction::OpenUrl(url) => {
                host::open_external(ctx, &url);
            }
            ReviewAction::Pause(job_id) => {
                self.send_with(Command::PauseReview { repo, job_id }, target);
            }
            ReviewAction::Resume(job_id) => {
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
            ReviewAction::SaveComments {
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
            ReviewAction::PostComments {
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
            ReviewAction::Approve { iid, forge } => {
                self.send_with(Command::ApproveReview { repo, iid, forge }, target);
            }
            ReviewAction::Checkout { iid, kind, branch } => {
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
            ReviewAction::FixWithAi { comment } => {
                let Some(session) = self.reviewer.sessions.get(index) else {
                    return;
                };
                let repo = session.repo;
                let task = session.fix_task(&comment);
                let base_ref = session.reviewed_ref();
                let key = self.coder.add_agent_session(repo, None);
                if let Some(new_index) = self.coder.index_of_key(key)
                    && let Some(agent) = self.coder.sessions[new_index].agent.as_mut()
                {
                    agent.mode = git_centola_types::AgentTaskMode::Fix;
                    agent.task = task.clone();
                    agent.starting = true;
                    agent.status = "Starting fix from review comment…".to_owned();
                }
                self.send_with(
                    Command::StartAgentJob {
                        repo,
                        mode: git_centola_types::AgentTaskMode::Fix,
                        task,
                        base_ref,
                        provider_id: None,
                        network_allowed: None,
                        mount_git: None,
                        test_command: None,
                    },
                    Some(PendingTarget::AgentWindowCoding { key }),
                );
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
                Some(PendingTarget::AgentSession { session_id: job_id }),
            );
        }
        self.reviewer.remove_session(index);
        self.persist_workspace();
    }

    pub(in crate::app) fn close_coder_session(&mut self, index: usize) {
        let Some(session) = self.coder.sessions.get(index) else {
            return;
        };
        let repo = session.repo;
        let key = session.id;
        let job_ids: Vec<String> = session
            .agent
            .as_ref()
            .map(|agent| agent.jobs.iter().map(|job| job.id.clone()).collect())
            .unwrap_or_default();
        let coding_job = session
            .agent
            .as_ref()
            .and_then(|agent| agent.running_job_id().map(str::to_owned));
        if let Some(job_id) = coding_job {
            self.send_with(
                Command::PauseAgent {
                    repo,
                    job_id: job_id.clone(),
                },
                Some(PendingTarget::AgentWindowCoding { key }),
            );
        }
        self.coder.remove_session(index);
        for job_id in job_ids {
            self.workspace.close_agent_job(job_id);
        }
        self.persist_workspace();
    }
}
