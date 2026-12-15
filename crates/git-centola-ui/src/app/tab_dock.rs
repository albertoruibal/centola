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
        };
        DockArea::new(&mut dock)
            .id(egui::Id::unique("repo-tab-dock"))
            .style(repo_dock_style(ui, reserve))
            .allowed_splits(AllowedSplits::None)
            .show_add_buttons(true)
            .show_add_popup(false)
            .show_close_buttons(true)
            .show_leaf_close_all_buttons(false)
            .show_leaf_collapse_buttons(false)
            .hidable_tab_bars(false)
            .tab_context_menus(false)
            .show_inside(ui, &mut viewer);
        let activated = std::mem::take(&mut viewer.activated);
        let open_requested = std::mem::take(&mut viewer.open_requested);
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
        let margin = style.tab_bar.inner_margin.left as f32;
        let spacing = style.tab.spacing;
        let bar_height = (style.tab_bar.height
            - style.tab_bar.inner_margin.top as f32
            - style.tab_bar.inner_margin.bottom as f32)
            .max(0.0);
        let bar_top = style.tab_bar.inner_margin.top as f32;
        let gutter = crate::workspace::SIDEBAR_TAB_GUTTER as f32;
        let mut any_wants = false;

        for (position, node) in dock.main_surface_mut().iter_mut().enumerate() {
            let egui_dock::Node::Leaf(leaf) = node else {
                continue;
            };
            if leaf.tab_bar_hidden
                || leaf.rect.width() <= 0.0
                || !leaf
                    .tabs
                    .iter()
                    .any(|tab| PanelKind::SIDEBAR_PANELS.contains(tab))
            {
                continue;
            }

            let content_width = sidebar_content_width(ui, &leaf.tabs, spacing);
            let full_width = (leaf.rect.width() - 12.0).max(0.0);
            let usable = leaf.rect.width() - 2.0 * gutter;
            let wants = content_width > full_width + 0.5 && usable > 40.0;
            any_wants |= wants;
            if content_width <= full_width + 0.5 {
                leaf.scroll = 0.0;
                continue;
            }
            if !reserve || !wants {
                continue;
            }

            let (inner, left_rect, right_rect) = controls::tab_arrow_rects(
                leaf.rect,
                margin,
                controls::TAB_SCROLL_ARROW_WIDTH,
                leaf.rect.min.y + bar_top,
                bar_height,
            );
            let available = inner.width().max(1.0);
            let overflow = (content_width - available).max(0.0);
            leaf.scroll = leaf.scroll.clamp(-overflow, 0.0);

            let arrow = controls::TAB_SCROLL_ARROW_WIDTH;
            let step = (available * 0.8).max(arrow);
            let id = egui::Id::unique(("sidebar-tabs", position));
            if controls::tab_scroll_arrow(
                ui,
                id.with("left"),
                left_rect,
                Icon::ChevronLeft,
                "Scroll sidebar tabs left",
                leaf.scroll < -0.5,
            )
            .clicked()
            {
                leaf.scroll = (leaf.scroll + step).min(0.0);
            }
            if controls::tab_scroll_arrow(
                ui,
                id.with("right"),
                right_rect,
                Icon::ChevronRight,
                "Scroll sidebar tabs right",
                leaf.scroll > -overflow + 0.5,
            )
            .clicked()
            {
                leaf.scroll = (leaf.scroll - step).max(-overflow);
            }
        }
        if reserve != any_wants {
            ui.ctx().request_repaint();
        }
    }

    pub(in crate::app) fn repo_tab_arrows(
        ui: &mut egui::Ui,
        dock: &mut DockState<RepoKey>,
        workspace: &Workspace,
        reserve: bool,
    ) {
        let style = repo_dock_style(ui, reserve);
        let margin = style.tab_bar.inner_margin.left as f32;
        let spacing = style.tab.spacing;
        let bar_height = (style.tab_bar.height
            - style.tab_bar.inner_margin.top as f32
            - style.tab_bar.inner_margin.bottom as f32)
            .max(0.0);
        let bar_top = style.tab_bar.inner_margin.top as f32;
        let gutter = crate::workspace::SIDEBAR_TAB_GUTTER as f32;
        let mut any_wants = false;

        for (position, node) in dock.main_surface_mut().iter_mut().enumerate() {
            let egui_dock::Node::Leaf(leaf) = node else {
                continue;
            };
            if leaf.tab_bar_hidden || leaf.rect.width() <= 0.0 {
                continue;
            }

            let content_width = repo_content_width(ui, workspace, &leaf.tabs, spacing);
            let full_width = (leaf.rect.width() - 12.0).max(0.0);
            let usable = leaf.rect.width() - 2.0 * gutter;
            let wants = content_width > full_width + 0.5 && usable > 40.0;
            any_wants |= wants;
            if content_width <= full_width + 0.5 {
                leaf.scroll = 0.0;
                continue;
            }
            if !reserve || !wants {
                continue;
            }

            let (inner, left_rect, right_rect) = controls::tab_arrow_rects(
                leaf.rect,
                margin,
                controls::TAB_SCROLL_ARROW_WIDTH,
                leaf.rect.min.y + bar_top,
                bar_height,
            );
            let available = inner.width().max(1.0);
            let overflow = (content_width - available).max(0.0);
            leaf.scroll = leaf.scroll.clamp(-overflow, 0.0);

            let arrow = controls::TAB_SCROLL_ARROW_WIDTH;
            let step = (available * 0.8).max(arrow);
            let id = egui::Id::unique(("repo-tabs", position));
            if controls::tab_scroll_arrow(
                ui,
                id.with("left"),
                left_rect,
                Icon::ChevronLeft,
                "Scroll repo tabs left",
                leaf.scroll < -0.5,
            )
            .clicked()
            {
                leaf.scroll = (leaf.scroll + step).min(0.0);
            }
            if controls::tab_scroll_arrow(
                ui,
                id.with("right"),
                right_rect,
                Icon::ChevronRight,
                "Scroll repo tabs right",
                leaf.scroll > -overflow + 0.5,
            )
            .clicked()
            {
                leaf.scroll = (leaf.scroll - step).max(-overflow);
            }
        }
        if reserve != any_wants {
            ui.ctx().request_repaint();
        }
    }
}
