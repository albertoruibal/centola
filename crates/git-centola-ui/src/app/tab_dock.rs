use super::*;

impl CentolaApp {
    pub(in crate::app) fn repo_tab_dock(&mut self, ui: &mut egui::Ui) {
        let mut dock = self.workspace.take_repo_dock();
        let reserve = repo_wants_arrows(
            ui,
            &dock,
            &self.workspace,
            crate::workspace::REPO_TAB_SPACING,
            crate::workspace::SIDEBAR_TAB_GUTTER as f32,
        )
        .unwrap_or(false);
        let order_before: Vec<RepoKey> = dock.main_surface().tabs().copied().collect();
        self.repo_dock_suspended = true;
        let mut viewer = RepoTabViewer {
            app: self,
            activated: false,
            open_requested: false,
            init_requested: false,
        };
        DockArea::new(&mut dock)
            .id(egui::Id::unique("repo-tab-dock"))
            .style(repo_dock_style(ui, reserve))
            .allowed_splits(AllowedSplits::None)
            .show_add_buttons(true)
            .show_add_popup(true)
            .show_close_buttons(true)
            .show_leaf_close_all_buttons(false)
            .show_leaf_collapse_buttons(false)
            .hidable_tab_bars(false)
            .tab_context_menus(false)
            .show_inside(ui, &mut viewer);
        let activated = std::mem::take(&mut viewer.activated);
        let open_requested = std::mem::take(&mut viewer.open_requested);
        let init_requested = std::mem::take(&mut viewer.init_requested);
        self.repo_dock_suspended = false;
        Self::repo_tab_arrows(ui, &mut dock, &self.workspace, reserve);
        self.workspace.put_repo_dock(dock);
        let order_after = self.workspace.repo_order();
        let removed: Vec<RepoKey> = order_before
            .iter()
            .copied()
            .filter(|key| !order_after.contains(key))
            .collect();
        let reordered = removed.is_empty() && order_before != order_after;
        for key in removed {
            if let Some(index) = self.workspace.index_of_key(key) {
                let position = order_before.iter().position(|candidate| *candidate == key);
                self.close_tab(index, position);
            }
        }
        if open_requested && let Some(path) = host::pick_repository_folder() {
            self.state.repo_path = path.display().to_string();
            self.send(Command::OpenRepo {
                path: self.state.repo_path.clone().into(),
            });
        }
        if init_requested && let Some(path) = host::pick_initialize_folder() {
            self.state.repo_path = path.display().to_string();
            self.send(Command::InitRepo {
                path: self.state.repo_path.clone().into(),
            });
        }
        if activated || reordered || self.pending_persist {
            self.pending_persist = false;
            self.persist_workspace();
        }
    }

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

    pub(in crate::app) fn repo_tab_arrows(
        ui: &mut egui::Ui,
        dock: &mut DockState<RepoKey>,
        workspace: &Workspace,
        reserve: bool,
    ) {
        let style = repo_dock_style(ui, reserve);
        controls::paint_tab_arrows(
            ui,
            dock,
            &style,
            reserve,
            crate::workspace::SIDEBAR_TAB_GUTTER as f32,
            0.0,
            |position| egui::Id::unique(("repo-tabs", position)),
            "Scroll repo tabs left",
            "Scroll repo tabs right",
            |_| true,
            |ui, tabs, spacing| repo_content_width(ui, workspace, tabs, spacing),
        );
    }
}
