use super::*;

impl CentolaApp {
    pub(in crate::app) fn start_terminal(&mut self) {
        let Some(index) = self.workspace.active_index() else {
            return;
        };
        let Some((path, common_dir)) = self
            .workspace
            .tabs()
            .get(index)
            .and_then(|tab| tab.repo.as_ref())
            .map(|repo| (repo.path.clone(), repo.git_dir.clone()))
        else {
            return;
        };
        self.workspace.reveal_terminal(index);
        let mut error = None;
        {
            let tab = &mut self.workspace.tabs_mut()[index];
            if !tab.terminals.contains_key(&path) {
                match TerminalSession::spawn_for_repo(&path, &common_dir, 24, 80) {
                    Ok(session) => {
                        tab.terminals.insert(path.clone(), session);
                    }
                    Err(message) => error = Some(format!("terminal failed: {message}")),
                }
            }
            tab.active_terminal = Some(path);
        }
        if let Some(error) = error {
            self.state.error = Some(error);
        }
        self.persist_workspace();
    }

    pub(in crate::app) fn terminal_open_at(&self, index: usize) -> bool {
        self.workspace.tabs().get(index).is_some_and(|tab| {
            tab.dock
                .main_surface()
                .find_tab(&PanelKind::Terminal)
                .is_some()
        })
    }

    pub(in crate::app) fn terminal_open(&self) -> bool {
        self.workspace
            .active_index()
            .is_some_and(|index| self.terminal_open_at(index))
    }

    pub(in crate::app) fn close_terminal_at(&mut self, index: usize) {
        {
            let Some(tab) = self.workspace.tabs_mut().get_mut(index) else {
                return;
            };
            let Some((node, tab_index)) = tab.dock.main_surface().find_tab(&PanelKind::Terminal)
            else {
                return;
            };
            let _ = tab.dock.main_surface_mut().remove_tab((node, tab_index));
            tab.terminals.clear();
            tab.terminal_failed.clear();
            tab.active_terminal = None;
        }
        self.persist_workspace();
    }
}
