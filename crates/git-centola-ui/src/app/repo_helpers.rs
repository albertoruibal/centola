use super::*;

impl CentolaApp {
    pub(in crate::app) fn start_watcher(&mut self, repo: git_centola_types::RepoInfo) {
        self.watcher_stop_deadline = None;
        if self.watcher_repo == Some(repo.id) && self.watcher.is_some() {
            return;
        }
        self.stop_watcher();
        match RepoWatcher::spawn(
            repo.git_dir.clone(),
            repo.path.clone(),
            repo.id,
            self.ignore_globs.clone(),
            self.event_tx.clone(),
        ) {
            Ok(watcher) => {
                self.watcher = Some(watcher);
                self.watcher_repo = Some(repo.id);
            }
            Err(error) => self.state.error = Some(format!("file watcher failed: {error}")),
        }
    }

    pub(in crate::app) fn stop_watcher(&mut self) {
        self.watcher_repo = None;
        self.watcher_stop_deadline = None;
        let _ = self.watcher.take();
    }

    /// Keep the file watcher running only while the repository's git tab is
    /// shown. Other pages (editor, agents, settings) do not display git state,
    /// so watching them only triggers refreshes for changes nobody is seeing.
    ///
    /// Leaving the git tab arms a grace period instead of stopping the watcher
    /// right away: dropping it joins the watcher thread, and respawning it
    /// re-registers every recursive watch. Short hops to the editor or an agent
    /// page therefore keep watching, while staying away stops it.
    pub(in crate::app) fn sync_watcher(&mut self) {
        let wanted = if self.page == AppPage::History {
            self.workspace
                .active_tab()
                .and_then(|tab| tab.repo.clone())
                .or_else(|| self.state.repo.clone())
        } else {
            None
        };
        match wanted {
            Some(repo) => self.start_watcher(repo),
            None if self.watcher.is_none() => self.watcher_stop_deadline = None,
            None => match self.watcher_stop_deadline {
                Some(deadline) if deadline <= std::time::Instant::now() => self.stop_watcher(),
                Some(_) => {}
                None => {
                    self.watcher_stop_deadline =
                        Some(std::time::Instant::now() + WATCHER_STOP_GRACE);
                }
            },
        }
    }

    /// How long until a pending watcher stop fires, so the frame loop can
    /// schedule a repaint and stop the watcher even when no input arrives.
    pub(in crate::app) fn pending_watcher_stop(&self) -> Option<Duration> {
        let deadline = self.watcher_stop_deadline?;
        Some(deadline.saturating_duration_since(std::time::Instant::now()))
    }

    pub(in crate::app) fn repo_id(&self) -> Option<RepoId> {
        self.state.repo.as_ref().map(|repo| repo.id)
    }

    pub(in crate::app) fn pending_files(&self) -> Vec<&git_centola_types::StatusFile> {
        if !self.state.conflicts.is_empty() {
            return Vec::new();
        }
        self.state
            .status
            .as_ref()
            .filter(|status| !status.clean)
            .map(|status| {
                status
                    .files
                    .iter()
                    .filter(|file| !file.status.is_unmerged())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(in crate::app) fn pending_changes(&self) -> usize {
        self.pending_files().len()
    }

    pub(in crate::app) fn in_flight_action(&self) -> Option<String> {
        let active_repo = self.repo_id();
        self.pending
            .iter()
            .filter(|(_, request)| request.kind.is_user_initiated())
            .filter(|(_, request)| request.repo.is_none() || request.repo == active_repo)
            .filter(|(_, request)| !matches!(request.target, Some(PendingTarget::WorkspaceRepo)))
            .max_by_key(|(request_id, _)| request_id.0)
            .map(|(_, request)| {
                request
                    .label
                    .clone()
                    .unwrap_or_else(|| request.kind.as_str().to_owned())
            })
    }

    pub(in crate::app) fn selected_stash(&self) -> Option<StashEntry> {
        let id = self.state.selected_commit.as_deref()?;
        self.state
            .stashes
            .iter()
            .find(|stash| stash.id == id)
            .cloned()
    }

    pub(in crate::app) fn clear_commit_selection(&mut self) {
        self.state.selected_commit = None;
        self.state.commit_details = None;
        self.state.diff = None;
        self.state.diff_path = None;
    }

    pub(in crate::app) fn select_stash(&mut self, selector: &str) {
        let Some(stash) = self
            .state
            .stashes
            .iter()
            .find(|stash| stash.selector == selector)
            .cloned()
        else {
            self.state.set_notice(format!("selected {selector}"));
            return;
        };
        self.state.commit_details = None;
        self.state.diff = None;
        self.state.diff_path = None;
        self.state.selected_commit = Some(stash.id.clone());
        self.detail_view = DetailView::Commit;
        if let Some(repo) = self.repo_id() {
            self.send(Command::CommitDetails { repo, id: stash.id });
        }
        self.reveal_detail = true;
    }

    pub(in crate::app) fn branch(&self) -> String {
        self.state
            .status
            .as_ref()
            .and_then(|status| status.branch.clone())
            .unwrap_or_else(|| "main".to_owned())
    }
}
