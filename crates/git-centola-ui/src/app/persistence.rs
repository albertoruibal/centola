use super::*;

impl CentolaApp {
    pub(in crate::app) fn persist_active_selection(&mut self) {
        let selected_commit = self.state.selected_commit.clone();
        let diff_path = self.state.diff_path.clone();
        let search = self.state.search.clone();
        let branch_search = self.state.branch_search.clone();
        let tag_search = self.state.tag_search.clone();
        let graph = self.graph.clone();
        if let Some(tab) = self.workspace.active_tab_mut() {
            tab.selection.selected_commit = selected_commit;
            tab.selection.diff_path = diff_path;
            tab.selection.search = search;
            tab.selection.branch_search = branch_search;
            tab.selection.tag_search = tag_search;
            tab.selection.graph_zoom = graph.zoom;
            tab.selection.graph_pan_x = graph.pan_x;
            if let Some((_, panel)) = tab.dock.find_active_focused() {
                tab.selection.active_panel = *panel;
            }
        }
    }

    pub(in crate::app) fn persist_workspace(&mut self) {
        self.persist_active_selection();
        self.backfill_agent_session_paths();
        let mut agent_state = self.reviewer.persisted();
        for entry in self.reviewer_restore.iter().flatten() {
            let already_stored = agent_state.sessions.iter().any(|session| {
                session.repo_path == entry.repo_path && session.session_id == entry.session_id
            });
            if !already_stored {
                agent_state.sessions.push(entry.clone());
            }
        }
        self.workspace.set_agent_state(agent_state);
        let mut coder_state = self.coder.persisted();
        for entry in self.coder_restore.iter().flatten() {
            let already_stored = coder_state.sessions.iter().any(|session| {
                session.repo_path == entry.repo_path && session.session_id == entry.session_id
            });
            if !already_stored {
                coder_state.sessions.push(entry.clone());
            }
        }
        self.workspace.set_coder_state(coder_state);
        let mut auditor_state = self.auditor.persisted();
        for entry in self.auditor_restore.iter().flatten() {
            let already_stored = auditor_state.sessions.iter().any(|session| {
                session.repo_path == entry.repo_path && session.session_id == entry.session_id
            });
            if !already_stored {
                auditor_state.sessions.push(entry.clone());
            }
        }
        self.workspace.set_auditor_state(auditor_state);
        let editor_tabs = self
            .editor
            .tabs
            .iter()
            .map(|tab| PersistedEditorTab {
                repo_path: tab.repo_path.clone(),
                path: tab.path.clone(),
                source: match &tab.source {
                    crate::editor::EditorSource::Worktree => PersistedEditorSource {
                        kind: "worktree".to_owned(),
                        id: String::new(),
                        short_id: String::new(),
                    },
                    crate::editor::EditorSource::Commit { id, short_id } => PersistedEditorSource {
                        kind: "commit".to_owned(),
                        id: id.clone(),
                        short_id: short_id.clone(),
                    },
                },
            })
            .collect();
        self.workspace.set_editor_state(PersistedEditor {
            tabs: editor_tabs,
            active: self.editor.active,
        });
        if let Err(error) = self.workspace.save(&self.ui_state_path) {
            self.state
                .set_error(format!("could not save UI state: {error}"));
        }
    }

    fn backfill_agent_session_paths(&mut self) {
        let mut repo_paths: Vec<(RepoId, PathBuf)> = Vec::new();
        if let Some(repo) = self.state.repo.as_ref() {
            repo_paths.push((repo.id, repo.path.clone()));
        }
        for tab in self.workspace.tabs() {
            if let Some(repo) = tab.repo.as_ref()
                && !repo_paths.iter().any(|(id, _)| *id == repo.id)
            {
                repo_paths.push((repo.id, repo.path.clone()));
            }
        }
        for window in [&mut self.coder, &mut self.reviewer, &mut self.auditor] {
            for session in &mut window.sessions {
                if session.repo_path.as_os_str().is_empty()
                    && let Some((_, path)) = repo_paths.iter().find(|(id, _)| *id == session.repo)
                {
                    session.repo_path = path.clone();
                }
            }
        }
    }

    pub(in crate::app) fn stash_active_history(&mut self) {
        if !self.state.history_loaded {
            return;
        }
        let Some(index) = self.workspace.active_index() else {
            return;
        };
        let layout = if self.history_layout_revision == self.state.history_revision {
            self.history_layout.take()
        } else {
            None
        };
        let snapshot = HistorySnapshot {
            commits: std::mem::take(&mut self.state.commits),
            stashes: std::mem::take(&mut self.state.stashes),
            operation: self.state.history_operation.or_else(|| {
                self.state
                    .status
                    .as_ref()
                    .and_then(|status| status.operation)
            }),
            status: self.state.status.clone(),
            exhausted: self.state.history_exhausted,
            layout,
        };
        if let Some(tab) = self.workspace.tabs_mut().get_mut(index) {
            tab.history = Some(snapshot);
        }
    }

    pub(in crate::app) fn restore_history(&mut self, index: usize) {
        let snapshot = self
            .workspace
            .tabs_mut()
            .get_mut(index)
            .and_then(|tab| tab.history.take());
        if let Some(snapshot) = snapshot {
            self.state.commits = snapshot.commits;
            self.state.stashes = snapshot.stashes;
            self.state.status = snapshot.status;
            self.state.history_exhausted = snapshot.exhausted;
            self.state.history_loaded = true;
            self.state.history_loading = false;
            self.state.history_operation = snapshot.operation;
            self.history_layout = snapshot.layout;
        } else {
            self.state.history_loaded = false;
            self.state.history_loading = true;
            self.history_layout = None;
        }
        self.history_layout_revision = self.state.history_revision;
    }

    pub(in crate::app) fn reset_history_layout(&mut self) {
        self.history_layout = None;
        self.history_layout_revision = self.state.history_revision;
    }
}
