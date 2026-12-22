use super::*;

impl CentolaApp {
    pub(in crate::app) fn terminal_panel(&mut self, ui: &mut egui::Ui, tab_index: usize) {
        let repo = self
            .workspace
            .tabs()
            .get(tab_index)
            .and_then(|tab| tab.repo.as_ref())
            .map(|repo| (repo.path.clone(), repo.git_dir.clone()));
        let mut terminals = std::mem::take(&mut self.workspace.tabs_mut()[tab_index].terminals);
        let mut terminal_failed =
            std::mem::take(&mut self.workspace.tabs_mut()[tab_index].terminal_failed);
        let active = repo.as_ref().map(|(path, _)| path.clone());
        if let Some(path) = &active {
            terminals.retain(|key, _| key == path);
            terminal_failed.retain(|key| key == path);
        } else {
            terminals.clear();
            terminal_failed.clear();
        }

        let mut error = None;
        if let (Some(path), Some((_, common_dir))) = (active.as_ref(), repo.as_ref())
            && !terminals.contains_key(path)
            && !terminal_failed.contains(path)
        {
            let repaint_context = ui.ctx().clone();
            match TerminalSession::spawn_for_repo_with_wake(path, common_dir, 24, 80, move || {
                repaint_context.request_repaint()
            }) {
                Ok(session) => {
                    terminal_failed.remove(path);
                    terminals.insert(path.clone(), session);
                }
                Err(message) => {
                    terminal_failed.insert(path.clone());
                    error = Some(format!("terminal failed: {message}"));
                }
            }
        }
        if let Some(path) = &active
            && let Some(terminal) = terminals.get_mut(path)
        {
            ui.allocate_ui(
                egui::vec2(ui.available_width(), ui.available_height()),
                |ui| {
                    terminal.show(ui);
                },
            );
        } else if repo.is_none() {
            ui.weak("Open a repository to use the terminal.");
        } else {
            ui.weak("Unable to start a terminal for this repository.");
        }

        if let Some(error) = error {
            self.state.set_error(error);
        }
        if let Some(tab) = self.workspace.tabs_mut().get_mut(tab_index) {
            tab.terminals = terminals;
            tab.terminal_failed = terminal_failed;
            tab.active_terminal = active;
        }
    }
}
