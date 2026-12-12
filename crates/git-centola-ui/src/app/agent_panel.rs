use super::*;

impl CentolaApp {
    pub(in crate::app) fn agent_panel(&mut self, ui: &mut egui::Ui, tab_index: usize) {
        let repo = self
            .workspace
            .tabs()
            .get(tab_index)
            .and_then(|tab| tab.repo.as_ref())
            .map(|repo| repo.id);
        let mut state = std::mem::take(&mut self.workspace.tabs_mut()[tab_index].coding_agent);
        let ai_available = self.ai_available;
        let actions = {
            let mut actions = Vec::new();
            egui::ScrollArea::vertical()
                .id_salt(("repo-agent-panel", tab_index))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    actions = state.show(ui, ai_available);
                });
            actions
        };
        let needs_load = repo.is_some() && self.ai_available && !state.loaded;
        if needs_load {
            state.loaded = true;
        }
        self.workspace.tabs_mut()[tab_index].coding_agent = state;
        let Some(repo) = repo else {
            if let Some(tab) = self.workspace.tabs_mut().get_mut(tab_index) {
                tab.coding_agent.status = "Open the repository first".to_owned();
            }
            return;
        };
        if needs_load {
            self.send_with(
                Command::ListAgentSessions { repo },
                Some(PendingTarget::CodingAgent { tab: tab_index }),
            );
        }
        for action in actions {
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
                CodingAgentAction::Load => Command::ListAgentSessions { repo },
                CodingAgentAction::Poll(job_id) => Command::AgentStatus { repo, job_id },
                CodingAgentAction::LoadLog { job_id, index } => Command::AgentLog {
                    repo,
                    job_id,
                    index,
                },
                CodingAgentAction::LoadDiff(job_id) => Command::AgentDiff { repo, job_id },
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
                        ConfirmIntent::MergeAgent {
                            tab: tab_index,
                            job_id,
                        },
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
            self.send_with(command, Some(PendingTarget::CodingAgent { tab: tab_index }));
        }
    }

    pub(in crate::app) fn handle_agent_response(
        &mut self,
        ctx: &egui::Context,
        response: AgentWindowResponse,
    ) {
        let active_repo = self.repo_id();
        let sessions_repo = response.sessions_repo.or(active_repo);
        if response.refresh_sessions
            && let Some(repo) = sessions_repo
        {
            self.send_with(
                Command::ListReviewSessions { repo },
                Some(PendingTarget::AgentSessions { repo }),
            );
            self.send_with(
                Command::ListAgentSessions { repo },
                Some(PendingTarget::AgentCodingSessions { repo }),
            );
        }
        if let Some(session_id) = response.load_session
            && let Some(repo) = sessions_repo
        {
            self.send_with(
                Command::LoadReviewSession { repo, session_id },
                Some(PendingTarget::AgentNewSession { repo }),
            );
        }
        if let Some(session_id) = response.delete_session
            && let Some(repo) = sessions_repo
        {
            self.send_with(
                Command::DeleteReviewSession { repo, session_id },
                Some(PendingTarget::AgentSessions { repo }),
            );
        }
        let changed = response.changed;
        for (index, action) in response.session_actions {
            self.handle_agent_action(ctx, index, action);
        }
        for (key, action) in response.coding_actions {
            let Some(index) = self.agent.index_of_key(key) else {
                continue;
            };
            let repo = self.agent.sessions[index].repo;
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
                CodingAgentAction::Load => Command::ListAgentSessions { repo },
                CodingAgentAction::Poll(job_id) => Command::AgentStatus { repo, job_id },
                CodingAgentAction::LoadLog { job_id, index } => Command::AgentLog {
                    repo,
                    job_id,
                    index,
                },
                CodingAgentAction::LoadDiff(job_id) => Command::AgentDiff { repo, job_id },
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
            if let Some(index) = self.agent.index_of_key(key) {
                self.close_agent_session(index);
            }
        }
        if changed {
            self.persist_workspace();
        }
    }

    pub(in crate::app) fn handle_agent_action(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        action: ReviewAction,
    ) {
        let Some(session) = self.agent.sessions.get(index) else {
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
                let Some(session) = self.agent.sessions.get(index) else {
                    return;
                };
                let repo = session.repo;
                let task = session.fix_task(&comment);
                let base_ref = session.reviewed_ref();
                let key = self.agent.add_agent_session(repo, None);
                if let Some(new_index) = self.agent.index_of_key(key)
                    && let Some(agent) = self.agent.sessions[new_index].agent.as_mut()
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

    pub(in crate::app) fn close_agent_session(&mut self, index: usize) {
        let Some(session) = self.agent.sessions.get(index) else {
            return;
        };
        let repo = session.repo;
        let key = session.id;
        let review_job = session.running_job_id().map(str::to_owned);
        let coding_job = session
            .agent
            .as_ref()
            .and_then(|agent| agent.running_job_id().map(str::to_owned));
        if let Some(job_id) = review_job {
            self.send_with(
                Command::PauseReview {
                    repo,
                    job_id: job_id.clone(),
                },
                Some(PendingTarget::AgentSession { session_id: job_id }),
            );
        }
        if let Some(job_id) = coding_job {
            self.send_with(
                Command::PauseAgent {
                    repo,
                    job_id: job_id.clone(),
                },
                Some(PendingTarget::AgentWindowCoding { key }),
            );
        }
        self.agent.remove_session(index);
        self.persist_workspace();
    }
}
