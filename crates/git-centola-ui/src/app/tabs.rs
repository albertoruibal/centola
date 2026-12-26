use super::*;

impl CentolaApp {
    #[cfg(test)]
    pub(in crate::app) fn activate_tab(&mut self, index: usize) {
        if self.activate_tab_inner(index) {
            self.persist_workspace();
        }
    }

    pub(in crate::app) fn activate_tab_inner(&mut self, index: usize) -> bool {
        if self.workspace.active_index() == Some(index) {
            return false;
        }
        self.persist_active_selection();
        self.stash_active_history();
        self.workspace.set_active(index);
        let Some(tab) = self.workspace.tabs().get(index) else {
            return false;
        };
        let repo = tab.repo.clone();
        let path = tab.path.clone();
        let selection = tab.selection.clone();
        self.state.repo = repo.clone();
        self.state.repo_path = path.display().to_string();
        self.state.search = selection.search;
        self.state.branch_search = selection.branch_search;
        self.state.tag_search = selection.tag_search;
        self.state.selected_commit = selection.selected_commit.clone();
        self.state.diff_path = selection.diff_path.clone();
        self.state.commit_details = None;
        self.state.diff = None;
        self.state.clear_repo_data();
        self.reset_history_layout();
        self.restore_history(index);
        self.state.selected_commit = selection.selected_commit.clone();
        self.detail_view = if selection.selected_commit.is_some() {
            DetailView::Commit
        } else {
            DetailView::Empty
        };
        self.state.diff_path = selection.diff_path;
        self.graph.zoom = selection.graph_zoom;
        self.graph.pan_x = selection.graph_pan_x;
        if repo.is_some() {
            self.sync_watcher();
            self.state.needs_refresh = true;
            if let Some(id) = self.state.selected_commit.clone()
                && let Some(repo) = self.repo_id()
            {
                self.send(Command::CommitDetails { repo, id });
            }
            if let (Some(id), Some(path)) = (
                self.state.selected_commit.clone(),
                self.state.diff_path.clone(),
            ) && let Some(repo) = self.repo_id()
            {
                self.send(Command::Diff { repo, id, path });
            }
        } else {
            self.send(Command::OpenRepo { path });
        }
        true
    }

    pub(in crate::app) fn close_tab(&mut self, index: usize, display_position: Option<usize>) {
        let active_before = self.workspace.active_path();
        let closing_active = self.workspace.active_index() == Some(index);
        let closing_tab = self.workspace.tabs().get(index);
        let closing_repo = closing_tab.and_then(|tab| tab.repo.as_ref().map(|repo| repo.id));
        let closing_path = closing_tab.map(|tab| tab.path.clone());
        if let Some(path) = closing_path.as_deref()
            && let Some(reason) = self.active_agent_session_for_repo(path)
        {
            self.state.set_error(reason);
            return;
        }
        if let Some(path) = closing_path.as_deref() {
            let dirty = self.dirty_editor_tab_count_for_repo(path);
            if dirty > 0 {
                self.state.set_error(format!(
                    "Cannot close this repository while {dirty} editor file(s) have unsaved changes — save or close them first."
                ));
                return;
            }
        }
        if closing_active {
            self.persist_active_selection();
        }
        if let Some(path) = closing_path.as_deref() {
            self.close_repo_agent_sessions(path);
            self.close_repo_editor_tabs(path);
        }
        self.workspace.close_at(index, display_position);
        if let Some(repo) = closing_repo {
            self.send(Command::CloseRepo { repo });
        }
        let Some(active) = self.workspace.active_index() else {
            self.state = AppState::default();
            self.detail_view = DetailView::Empty;
            self.reset_history_layout();
            self.stop_watcher();
            self.persist_workspace();
            return;
        };
        if !closing_active && self.workspace.active_path() == active_before {
            self.persist_workspace();
            return;
        }
        let Some(tab) = self.workspace.tabs().get(active) else {
            return;
        };
        let repo = tab.repo.clone();
        let path = tab.path.clone();
        let selection = tab.selection.clone();
        self.state = AppState::default();
        self.reset_history_layout();
        self.state.repo = repo.clone();
        self.state.repo_path = path.display().to_string();
        self.state.search = selection.search;
        self.state.branch_search = selection.branch_search;
        self.state.tag_search = selection.tag_search;
        self.state.selected_commit = selection.selected_commit;
        self.detail_view = if self.state.selected_commit.is_some() {
            DetailView::Commit
        } else {
            DetailView::Empty
        };
        self.state.diff_path = selection.diff_path;
        self.graph.zoom = selection.graph_zoom;
        self.graph.pan_x = selection.graph_pan_x;
        self.restore_history(active);
        if repo.is_some() {
            self.sync_watcher();
            self.state.needs_refresh = true;
        } else {
            self.send(Command::OpenRepo { path });
        }
        self.persist_workspace();
    }

    #[cfg(test)]
    pub(in crate::app) fn toggle_coder(&mut self) {
        if self.ai_available {
            if self.page == AppPage::Coder {
                self.navigate_to(AppPage::History);
            } else {
                self.show_agent_page(AppPage::Coder);
            }
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn toggle_reviewer(&mut self) {
        if self.ai_available {
            if self.page == AppPage::Reviewer {
                self.navigate_to(AppPage::History);
            } else {
                self.show_agent_page(AppPage::Reviewer);
            }
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn toggle_auditor(&mut self) {
        if self.ai_available {
            if self.page == AppPage::Auditor {
                self.navigate_to(AppPage::History);
            } else {
                self.show_agent_page(AppPage::Auditor);
            }
        }
    }

    pub(in crate::app) fn set_ai_available(&mut self, available: bool) {
        self.ai_available = available;
        if !available {
            self.coder.open = false;
            self.reviewer.open = false;
            self.auditor.open = false;
            if matches!(
                self.page,
                AppPage::Coder | AppPage::Reviewer | AppPage::Auditor
            ) {
                self.navigate_to(AppPage::History);
            }
        }
    }
}
