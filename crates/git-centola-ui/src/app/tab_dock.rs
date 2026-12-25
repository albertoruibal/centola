use super::*;

impl CentolaApp {
    pub(in crate::app) fn reveal_detail_panel(&mut self, dock: &mut DockState<PanelKind>) {
        if std::mem::take(&mut self.reveal_detail)
            && let Some((node, tab)) = dock.main_surface().find_tab(&PanelKind::Commit)
        {
            let _ = dock.main_surface_mut().set_active_tab(node, tab);
        }
    }

    pub(in crate::app) fn repo_content(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.workspace.active_index() else {
            if controls::empty_state(
                ui,
                "No repository open",
                "Open a local repository to browse history, review changes, and commit.",
                Some("Open repository"),
            ) && let Some(path) = host::pick_repository_folder()
            {
                self.state.repo_path = path.display().to_string();
                self.send(Command::OpenRepo {
                    path: self.state.repo_path.clone().into(),
                });
            }
            return;
        };
        self.repo_content_at(index, ui);
    }

    pub(in crate::app) fn repo_content_at(&mut self, index: usize, ui: &mut egui::Ui) {
        let Some(key) = self.workspace.key_at(index) else {
            return;
        };
        let mut dock =
            std::mem::replace(&mut self.workspace.tabs_mut()[index].dock, default_dock());
        let had_terminal = dock.main_surface().find_tab(&PanelKind::Terminal).is_some();
        let reserve_tab_arrows = sidebar_wants_arrows(
            ui,
            &dock,
            crate::workspace::SIDEBAR_TAB_SPACING,
            crate::workspace::SIDEBAR_TAB_GUTTER as f32,
        )
        .unwrap_or(false);
        let palette = *theme::active_palette(ui);
        let close_terminal = {
            let mut viewer = RepoDockViewer {
                app: self,
                tab_index: index,
                palette,
                close_terminal: false,
            };
            DockArea::new(&mut dock)
                .id(egui::Id::unique(("panel-dock", key.0)))
                .style(crate::workspace::dock_style(ui, reserve_tab_arrows))
                .hidable_tab_bars(true)
                .show_add_buttons(false)
                .show_add_popup(false)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(false)
                .show_inside(ui, &mut viewer);
            viewer.close_terminal
        };
        Self::sidebar_tab_arrows(ui, &mut dock, reserve_tab_arrows);
        if close_terminal
            && let Some((node, tab)) = dock.main_surface().find_tab(&PanelKind::Terminal)
        {
            let _ = dock.main_surface_mut().remove_tab((node, tab));
        }
        self.reveal_detail_panel(&mut dock);
        if let Some(panel) = self.reveal_sidebar.take()
            && let Some((node, tab)) = dock.main_surface().find_tab(&panel)
        {
            let _ = dock.main_surface_mut().set_active_tab(node, tab);
        }
        let has_terminal = dock.main_surface().find_tab(&PanelKind::Terminal).is_some();
        self.workspace.tabs_mut()[index].dock = dock;
        if had_terminal && !has_terminal {
            let tab = &mut self.workspace.tabs_mut()[index];
            tab.terminals.clear();
            tab.terminal_failed.clear();
            tab.active_terminal = None;
            self.persist_workspace();
        }
    }

    pub(in crate::app) fn sidebar_tab_arrows(
        ui: &mut egui::Ui,
        dock: &mut DockState<PanelKind>,
        reserve: bool,
    ) {
        let style = crate::workspace::dock_style(ui, reserve);
        controls::paint_tab_arrows(
            ui,
            dock,
            &style,
            reserve,
            crate::workspace::SIDEBAR_TAB_GUTTER as f32,
            0.0,
            |position| egui::Id::unique(("sidebar-tabs", position)),
            "Scroll sidebar tabs left",
            "Scroll sidebar tabs right",
            |tabs| {
                tabs.iter()
                    .any(|tab| PanelKind::SIDEBAR_PANELS.contains(tab))
            },
            sidebar_content_width,
        );
    }
}
