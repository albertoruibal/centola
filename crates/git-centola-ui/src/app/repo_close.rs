use super::*;
use crate::editor::EditorKey;
use std::path::Path;

impl CentolaApp {
    /// Repositories with at least one open agent session tab (coder, reviewer,
    /// or auditor). Their sandbox containers must survive cleanup while the tab
    /// stays open, even when no agent run is currently active.
    pub(in crate::app) fn open_session_repo_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Vec::new();
        for session in self
            .coder
            .sessions
            .iter()
            .chain(self.reviewer.sessions.iter())
            .chain(self.auditor.sessions.iter())
        {
            let path = if session.repo_path.as_os_str().is_empty() {
                self.repo_path_for(session.repo)
            } else {
                Some(session.repo_path.clone())
            };
            let Some(path) = path else {
                continue;
            };
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        paths.sort();
        paths
    }

    /// Mirror the open agent session repositories to the backend so its
    /// container cleanup never kills a sandbox that has an open session tab.
    pub(in crate::app) fn sync_open_session_repos(&mut self) {
        let paths = self.open_session_repo_paths();
        if paths == self.open_session_repos {
            return;
        }
        // Keep the existing holds where possible so a repository that stays
        // open never drops its lock, even for a moment.
        let old_paths = std::mem::take(&mut self.open_session_repos);
        let old_holds = std::mem::take(&mut self.open_session_holds);
        let mut kept: Vec<(PathBuf, git_centola_backend::agent::sandbox::OpenSessionHold)> =
            old_paths.into_iter().zip(old_holds).collect();
        for path in paths {
            if let Some(position) = kept.iter().position(|(known, _)| *known == path) {
                let (known, hold) = kept.remove(position);
                self.open_session_repos.push(known);
                self.open_session_holds.push(hold);
            } else {
                let hold = git_centola_backend::agent::sandbox::hold_open_session_repo(&path);
                self.open_session_repos.push(path);
                self.open_session_holds.push(hold);
            }
        }
    }

    /// A running (or still starting) agent session belonging to `repo_path`,
    /// which must block closing the repository until it finishes or is
    /// cancelled.
    pub(in crate::app) fn active_agent_session_for_repo(&self, repo_path: &Path) -> Option<String> {
        let matches_repo = |session: &AgentSession| session_repo_path(self, session, repo_path);
        for session in self
            .coder
            .sessions
            .iter()
            .filter(|session| matches_repo(session))
        {
            if let Some(agent) = session.coder.as_ref()
                && agent.is_busy()
            {
                let label = session.tab_label();
                return Some(format!(
                    "Cannot close this repository while the agent session “{label}” is active — pause or cancel it first."
                ));
            }
        }
        for session in self
            .reviewer
            .sessions
            .iter()
            .filter(|session| matches_repo(session))
        {
            if session.is_busy() {
                let label = session.tab_label();
                return Some(format!(
                    "Cannot close this repository while the review “{label}” is active — pause or cancel it first."
                ));
            }
        }
        for session in self
            .auditor
            .sessions
            .iter()
            .filter(|session| matches_repo(session))
        {
            if session.is_busy() {
                let label = session.tab_label();
                return Some(format!(
                    "Cannot close this repository while the audit “{label}” is active — pause or cancel it first."
                ));
            }
        }
        None
    }

    /// Close every agent session tab that belongs to a repository being closed.
    pub(in crate::app) fn close_repo_agent_sessions(&mut self, repo_path: &Path) {
        for window in [
            AgentWindowKind::Coder,
            AgentWindowKind::Reviewer,
            AgentWindowKind::Auditor,
        ] {
            let indices: Vec<usize> = self
                .window(window)
                .sessions
                .iter()
                .enumerate()
                .filter(|(_, session)| session_repo_path(self, session, repo_path))
                .map(|(index, _)| index)
                .collect();
            for index in indices.into_iter().rev() {
                match window {
                    AgentWindowKind::Coder => {
                        self.coder.remove_session(index);
                    }
                    AgentWindowKind::Reviewer => {
                        self.reviewer.remove_session(index);
                    }
                    AgentWindowKind::Auditor => {
                        self.auditor.remove_session(index);
                    }
                }
            }
        }
    }

    /// Whether any editor file tab opened from `repo_path` has unsaved changes.
    pub(in crate::app) fn dirty_editor_tab_count_for_repo(&self, repo_path: &Path) -> usize {
        self.editor
            .tabs
            .iter()
            .filter(|tab| same_path(&tab.repo_path, repo_path) && tab.dirty())
            .count()
    }

    /// Close every clean editor file tab opened from a repository being closed.
    /// Dirty tabs are left alone so their contents are never discarded silently.
    pub(in crate::app) fn close_repo_editor_tabs(&mut self, repo_path: &Path) {
        let keys: Vec<EditorKey> = self
            .editor
            .tabs
            .iter()
            .filter(|tab| same_path(&tab.repo_path, repo_path) && !tab.dirty())
            .map(|tab| tab.key)
            .collect();
        for key in keys {
            self.editor.close(key);
        }
    }
}

/// An agent session belongs to `repo_path` either through its recorded repo
/// path or through the repository id of the repo being closed.
fn session_repo_path(app: &CentolaApp, session: &AgentSession, repo_path: &Path) -> bool {
    if !session.repo_path.as_os_str().is_empty() {
        return same_path(&session.repo_path, repo_path);
    }
    app.repo_path_for(session.repo)
        .is_some_and(|path| same_path(&path, repo_path))
}
