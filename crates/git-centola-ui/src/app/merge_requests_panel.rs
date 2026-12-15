use super::*;

impl CentolaApp {
    pub(in crate::app) fn merge_requests_panel(&mut self, ui: &mut egui::Ui, tab_index: usize) {
        let repo = self
            .workspace
            .tabs()
            .get(tab_index)
            .and_then(|tab| tab.repo.as_ref())
            .map(|repo| repo.id);
        let mut state = std::mem::take(&mut self.workspace.tabs_mut()[tab_index].merge_requests);
        let needs_load = repo.is_some() && !state.loaded && !state.loading;
        if needs_load {
            state.loading = true;
        }
        let needs_sessions = self.ai_available
            && repo.is_some()
            && !state.sessions_loaded
            && !state.sessions_loading;
        if needs_sessions {
            state.sessions_loading = true;
        }
        let actions = state.show(ui, self.ai_available);
        self.workspace.tabs_mut()[tab_index].merge_requests = state;
        if needs_load && let Some(repo) = repo {
            self.send_with(
                Command::ListReviewRequests { repo },
                Some(PendingTarget::MergeRequests { tab: tab_index }),
            );
        }
        if needs_sessions && let Some(repo) = repo {
            self.send_with(
                Command::ListReviewSessions { repo },
                Some(PendingTarget::MergeRequests { tab: tab_index }),
            );
        }

        for action in actions {
            if let MergeRequestAction::OpenUrl(url) = action {
                host::open_external(ui.ctx(), &url);
                continue;
            }
            let Some(repo) = repo else {
                if let Some(tab) = self.workspace.tabs_mut().get_mut(tab_index) {
                    tab.merge_requests.status = "Open the repository first".to_owned();
                }
                continue;
            };
            match action {
                MergeRequestAction::Refresh => {
                    self.send_with(
                        Command::ListReviewRequests { repo },
                        Some(PendingTarget::MergeRequests { tab: tab_index }),
                    );
                    if self.ai_available {
                        self.send_with(
                            Command::ListReviewSessions { repo },
                            Some(PendingTarget::MergeRequests { tab: tab_index }),
                        );
                    }
                }
                MergeRequestAction::Review(iid) => {
                    if !self.ai_available {
                        continue;
                    }
                    self.dialogs.agent_prompt.start(
                        AgentPromptIntent::MergeRequestReview {
                            repo,
                            tab: tab_index,
                            iid,
                        },
                        "Start code review",
                        format!("Merge request #{iid}"),
                        "Instructions for this review run only; other reviewer settings are unchanged.",
                        self.review_rule.instructions.clone(),
                    );
                }
                MergeRequestAction::Approve { iid, forge } => {
                    self.send_with(
                        Command::ApproveReview { repo, iid, forge },
                        Some(PendingTarget::MergeRequests { tab: tab_index }),
                    );
                }
                MergeRequestAction::Checkout { iid, kind, branch } => {
                    self.send_with(
                        Command::CheckoutReviewBranch {
                            repo,
                            iid,
                            kind,
                            branch,
                        },
                        Some(PendingTarget::MergeRequests { tab: tab_index }),
                    );
                }
                MergeRequestAction::OpenUrl(_) => {}
            }
        }
    }
}
