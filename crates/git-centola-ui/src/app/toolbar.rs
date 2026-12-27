use super::*;

impl CentolaApp {
    pub(in crate::app) fn toolbar(&mut self, ui: &mut egui::Ui) {
        let palette = theme::active_palette(ui);
        let viewport = ui.ctx().input(|input| input.viewport().clone());
        let maximized = viewport.maximized.unwrap_or(false);
        let fullscreen = viewport.fullscreen.unwrap_or(false);
        let total_width = ui.available_width();
        let inset = if cfg!(target_os = "macos") {
            MACOS_TRAFFIC_LIGHTS_INSET
        } else {
            8.0
        };
        let window_controls_width = if cfg!(target_os = "macos") {
            0.0
        } else {
            3.0 * 36.0 + 6.0
        };
        let management_width = self.title_management_width(ui);
        let left_compact_width = inset + self.title_tabs_width(ui) + management_width;
        let bar_rect = ui.max_rect();
        let compact_right =
            self.section_top_bar_width(ui, false) + left_compact_width + window_controls_width
                > total_width;
        let drag_response = ui.interact(
            bar_rect,
            egui::Id::unique("centola-title-bar-drag"),
            egui::Sense::click_and_drag(),
        );

        let row_rect = egui::Rect::from_min_size(
            bar_rect.min,
            egui::vec2(total_width, TITLE_BAR_CONTENT_HEIGHT),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !cfg!(target_os = "macos") {
                        let button_spacing = ui.spacing().item_spacing.x;
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if controls::window_control(ui, Icon::Close, "Close", true).clicked() {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        let (maximize_icon, maximize_tooltip) = if maximized {
                            (Icon::WindowRestore, "Restore")
                        } else {
                            (Icon::WindowMaximize, "Maximize")
                        };
                        if controls::window_control(ui, maximize_icon, maximize_tooltip, false)
                            .clicked()
                        {
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                        }
                        if controls::window_control(ui, Icon::WindowMinimize, "Minimize", false)
                            .clicked()
                        {
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        ui.spacing_mut().item_spacing.x = button_spacing;
                        ui.add_space(6.0);
                    }

                    let mut bar = TopBar::new(ui, *palette, compact_right, bar_rect);
                    self.section_top_bar(&mut bar);

                    let available = ui.available_rect_before_wrap();
                    let title_rect = egui::Rect::from_min_max(
                        egui::pos2(
                            available.left(),
                            row_rect.center().y - TITLE_BAR_CONTENT_HEIGHT / 2.0,
                        ),
                        egui::pos2(
                            available.right(),
                            row_rect.center().y + TITLE_BAR_CONTENT_HEIGHT / 2.0,
                        ),
                    );
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(title_rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        |ui| {
                            ui.add_space(inset);
                            let available = ui.available_width();
                            let management = self.title_management_width(ui);
                            let tabs_max = (available - management).max(0.0);
                            self.title_tabs(ui, tabs_max);
                            self.title_management(ui);
                        },
                    );
                });
            },
        );

        if !fullscreen {
            if drag_response.drag_started_by(egui::PointerButton::Primary)
                && self.title_tab_drag.is_none()
            {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if drag_response.double_clicked_by(egui::PointerButton::Primary)
                && !drag_response.dragged()
            {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }
        }
    }

    fn section_top_bar_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        match self.page {
            AppPage::History => self.history_top_bar_width(ui, compact),
            AppPage::Coder | AppPage::Reviewer | AppPage::Auditor => {
                let window = match self.page {
                    AppPage::Coder => &self.coder,
                    AppPage::Reviewer => &self.reviewer,
                    AppPage::Auditor => &self.auditor,
                    _ => unreachable!(),
                };
                let spacing = ui.spacing().item_spacing.x;
                let width = window.top_bar_actions_width(ui, compact);
                if width > 0.0 {
                    width + 8.0 + 2.0 * spacing
                } else {
                    0.0
                }
            }
            AppPage::Editor => {
                let width = self.editor_top_bar_width(ui, compact);
                if width > 0.0 {
                    width + 8.0 + 2.0 * ui.spacing().item_spacing.x
                } else {
                    0.0
                }
            }
            AppPage::Skills => {
                let width = self.skills_top_bar_width(ui, compact);
                if width > 0.0 {
                    width + 8.0 + 2.0 * ui.spacing().item_spacing.x
                } else {
                    0.0
                }
            }
            AppPage::Sandboxes => {
                let width = self.sandboxes_top_bar_width(ui, compact);
                if width > 0.0 {
                    width + 8.0 + 2.0 * ui.spacing().item_spacing.x
                } else {
                    0.0
                }
            }
            AppPage::Settings | AppPage::About => 0.0,
        }
    }

    fn section_top_bar(&mut self, bar: &mut TopBar<'_>) {
        match self.page {
            AppPage::History => self.history_top_bar(bar),
            AppPage::Editor => self.editor_top_bar(bar),
            AppPage::Coder => self.agent_top_bar(bar, AppPage::Coder),
            AppPage::Reviewer => self.agent_top_bar(bar, AppPage::Reviewer),
            AppPage::Auditor => self.agent_top_bar(bar, AppPage::Auditor),
            AppPage::Skills => self.skills_top_bar(bar),
            AppPage::Sandboxes => self.sandboxes_top_bar(bar),
            AppPage::Settings | AppPage::About => {}
        }
    }

    fn sandboxes_top_bar_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        let spacing = ui.spacing().item_spacing.x;
        let items = ["Stop inactive", "Remove inactive", "Reload"];
        let widths: f32 = items
            .iter()
            .map(|label| controls::toolbar_button_width(ui, label, compact))
            .sum();
        widths + (items.len() as f32 - 1.0) * spacing
    }

    fn sandboxes_top_bar(&mut self, bar: &mut TopBar<'_>) {
        let compact = bar.compact();
        let ui = bar.ui();
        let can_list = !self.sandboxes.loading && self.sandboxes.stopping.is_none();
        let can_stop = can_list && !self.sandboxes.containers.is_empty();
        let action = |ui: &mut egui::Ui, icon, label, tooltip: &str, enabled: bool| -> bool {
            if compact {
                controls::compact_toolbar_button(ui, icon, label, tooltip, enabled).clicked()
            } else {
                controls::toolbar_button(ui, icon, label, tooltip, enabled).clicked()
            }
        };
        let stop = action(
            ui,
            Icon::Pause,
            "Stop inactive",
            "Stop inactive containers, including orphaned running ones",
            can_stop,
        );
        let remove = action(
            ui,
            Icon::Close,
            "Remove inactive",
            "Remove inactive containers and discard their filesystem layers",
            can_stop,
        );
        // Added last so right-to-left layout puts Reload at the left end.
        let reload = action(
            ui,
            Icon::Refresh,
            "Reload",
            "Reload the Centola sandbox containers from the runtime",
            can_list,
        );
        if reload {
            self.list_sandbox_containers();
        }
        if stop {
            self.stop_inactive_sandboxes(false);
        }
        if remove {
            self.stop_inactive_sandboxes(true);
        }
    }

    fn skills_top_bar_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        let spacing = ui.spacing().item_spacing.x;
        let items = ["New skill", "Download skill sets", "Reload"];
        let widths: f32 = items
            .iter()
            .map(|label| controls::toolbar_button_width(ui, label, compact))
            .sum();
        widths + (items.len() as f32 - 1.0) * spacing
    }

    fn skills_top_bar(&mut self, bar: &mut TopBar<'_>) {
        let compact = bar.compact();
        let ui = bar.ui();
        let skill_action = |ui: &mut egui::Ui, icon, label, tooltip: &str| -> bool {
            if compact {
                controls::compact_toolbar_button(ui, icon, label, tooltip, true).clicked()
            } else {
                controls::toolbar_button(ui, icon, label, tooltip, true).clicked()
            }
        };
        let new_skill = skill_action(ui, Icon::Plus, "New skill", "Create a new skill");
        let download = skill_action(
            ui,
            Icon::Open,
            "Download skill sets",
            "Install skills from a repository",
        );
        let reload = skill_action(
            ui,
            Icon::Refresh,
            "Reload",
            "Reload the installed skills",
        );
        if new_skill {
            self.open_skill_editor(None);
        }
        if download {
            self.send(Command::ListSkillRepositories);
            self.dialogs.skill_download.start();
        }
        if reload {
            self.reload_skills_page();
        }
    }

    fn editor_top_bar_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        let spacing = ui.spacing().item_spacing.x;
        let (items, count): (&[&str], usize) = if self.editor.active_tab().is_none() {
            (&["Refresh"], 1)
        } else {
            (
                &["Refresh", "Blame", "Replace", "Find", "Reload", "Save"],
                6,
            )
        };
        let widths: f32 = items
            .iter()
            .map(|label| controls::toolbar_button_width(ui, label, compact))
            .sum();
        widths + (count as f32 - 1.0) * spacing
    }

    fn editor_top_bar(&mut self, bar: &mut TopBar<'_>) {
        let compact = bar.compact();
        let active = self.editor.active_tab().map(|tab| {
            (
                tab.key,
                tab.loaded,
                tab.binary,
                !tab.blocker.is_empty(),
                tab.dirty(),
                tab.loading,
                tab.search_open,
                tab.replace_open,
                tab.show_blame,
            )
        });
        let worktree = self.active_editor_worktree();
        let ui = bar.ui();
        let mut save = false;
        let mut reload = false;
        let mut find = false;
        let mut replace = false;
        let mut blame = false;
        let mut refresh_worktree = false;

        if compact {
            if controls::compact_toolbar_button(
                ui,
                Icon::Refresh,
                "Refresh",
                "Reload the worktree files",
                worktree.is_some(),
            )
            .clicked()
            {
                refresh_worktree = true;
            }
        } else if controls::toolbar_button(
            ui,
            Icon::Refresh,
            "Refresh",
            "Reload the worktree files",
            worktree.is_some(),
        )
        .clicked()
        {
            refresh_worktree = true;
        }
        if refresh_worktree && let Some(worktree) = worktree {
            self.apply_actions(vec![UiAction::RefreshExplorer { worktree }], None);
        }
        let Some((
            key,
            loaded,
            binary,
            blocker,
            dirty,
            loading,
            search_open,
            replace_open,
            show_blame,
        )) = active
        else {
            return;
        };

        if compact {
            if controls::compact_toolbar_toggle_button(
                ui,
                Icon::Blame,
                "Blame",
                "Show git blame annotations",
                loaded,
                show_blame,
            )
            .clicked()
            {
                blame = true;
            }
            if controls::compact_toolbar_toggle_button(
                ui,
                Icon::Replace,
                "Replace",
                "Find and replace (Ctrl+H)",
                loaded,
                replace_open,
            )
            .clicked()
            {
                replace = true;
            }
            if controls::compact_toolbar_toggle_button(
                ui,
                Icon::Search,
                "Find",
                "Find in file (Ctrl+F)",
                true,
                search_open,
            )
            .clicked()
            {
                find = true;
            }
            let can_reload = loaded && !dirty && !loading;
            if controls::compact_toolbar_button(
                ui,
                Icon::Refresh,
                "Reload",
                "Reload from disk or commit",
                can_reload,
            )
            .clicked()
            {
                reload = true;
            }
            let can_save = loaded && !binary && !blocker && dirty && !loading;
            if controls::compact_toolbar_button(
                ui,
                Icon::Save,
                "Save",
                "Save changes (Ctrl+S)",
                can_save,
            )
            .clicked()
            {
                save = true;
            }
        } else {
            if controls::toolbar_toggle_button(
                ui,
                Icon::Blame,
                "Blame",
                "Show git blame annotations",
                loaded,
                show_blame,
            )
            .clicked()
            {
                blame = true;
            }
            if controls::toolbar_toggle_button(
                ui,
                Icon::Replace,
                "Replace",
                "Find and replace (Ctrl+H)",
                loaded,
                replace_open,
            )
            .clicked()
            {
                replace = true;
            }
            if controls::toolbar_toggle_button(
                ui,
                Icon::Search,
                "Find",
                "Find in file (Ctrl+F)",
                true,
                search_open,
            )
            .clicked()
            {
                find = true;
            }
            let can_reload = loaded && !dirty && !loading;
            if controls::toolbar_button(
                ui,
                Icon::Refresh,
                "Reload",
                "Reload from disk or commit",
                can_reload,
            )
            .clicked()
            {
                reload = true;
            }
            let can_save = loaded && !binary && !blocker && dirty && !loading;
            if controls::toolbar_button(ui, Icon::Save, "Save", "Save changes (Ctrl+S)", can_save)
                .clicked()
            {
                save = true;
            }
        }

        if save {
            self.editor_save(key);
        }
        if reload {
            self.reload_editor_tab(key);
        }
        if let Some(tab) = self.editor.tab_mut(key) {
            if find {
                tab.search_open = !tab.search_open;
                if tab.search_open {
                    tab.focus_search = true;
                } else {
                    tab.replace_open = false;
                }
            }
            if replace {
                tab.replace_open = !tab.replace_open;
                if tab.replace_open {
                    tab.search_open = true;
                    tab.focus_search = true;
                }
            }
        }
        if blame {
            self.editor_toggle_blame(key);
        }
    }

    fn agent_top_bar(&mut self, bar: &mut TopBar<'_>, page: AppPage) {
        let compact = bar.compact();
        let response = match page {
            AppPage::Coder => self.coder.show_top_bar_actions(bar.ui(), compact),
            AppPage::Reviewer => self.reviewer.show_top_bar_actions(bar.ui(), compact),
            AppPage::Auditor => self.auditor.show_top_bar_actions(bar.ui(), compact),
            _ => return,
        };
        let ctx = bar.ui().ctx().clone();
        match page {
            AppPage::Coder => self.handle_coder_response(&ctx, response),
            AppPage::Reviewer => self.handle_reviewer_response(&ctx, response),
            AppPage::Auditor => self.handle_auditor_response(response),
            _ => {}
        }
    }

    fn title_management_count(&self) -> usize {
        match self.page {
            AppPage::History | AppPage::Coder | AppPage::Reviewer | AppPage::Auditor => 1,
            AppPage::Editor
            | AppPage::Settings
            | AppPage::About
            | AppPage::Skills
            | AppPage::Sandboxes => 0,
        }
    }

    fn title_management_width(&self, ui: &egui::Ui) -> f32 {
        let count = self.title_management_count();
        if count == 0 {
            0.0
        } else {
            let gap = 4.0;
            let button = icons::TITLE_BAR_BUTTON_SIZE.x;
            let spacing = 4.0;
            // The layout also advances by its item spacing before the leading
            // `add_space(gap)`, so the tab strip has to leave that much too.
            gap + ui.spacing().item_spacing.x + count as f32 * button + (count - 1) as f32 * spacing
        }
    }

    fn title_management(&mut self, ui: &mut egui::Ui) {
        let count = self.title_management_count();
        if count == 0 {
            return;
        }
        ui.add_space(4.0);
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 4.0;
        match self.page {
            AppPage::History => {
                let response = icons::title_bar_button(ui, Icon::Plus, "Open repository", true);
                let mut open_repo = false;
                let mut init_repo = false;
                egui::Popup::from_toggle_button_response(&response)
                    .kind(egui::PopupKind::Menu)
                    .style(theme::menu_style)
                    .show(|ui| {
                        ui.set_min_width(theme::MENU_WIDTH);
                        if ui.button("Open repository…").clicked() {
                            open_repo = true;
                            ui.close();
                        }
                        if ui.button("Initialize repository…").clicked() {
                            init_repo = true;
                            ui.close();
                        }
                    });
                ui.spacing_mut().item_spacing.x = spacing;
                let start_directory = self.workspace.last_open_dir().map(PathBuf::from);
                if open_repo
                    && let Some(path) = host::pick_repository_folder(start_directory.as_deref())
                {
                    self.workspace.set_last_open_dir(Some(path.clone()));
                    self.state.repo_path = path.display().to_string();
                    self.send(Command::OpenRepo {
                        path: self.state.repo_path.clone().into(),
                    });
                }
                if init_repo
                    && let Some(path) = host::pick_initialize_folder(start_directory.as_deref())
                {
                    self.workspace.set_last_open_dir(Some(path.clone()));
                    self.state.repo_path = path.display().to_string();
                    self.send(Command::InitRepo {
                        path: self.state.repo_path.clone().into(),
                    });
                }
            }
            AppPage::Coder | AppPage::Reviewer | AppPage::Auditor => {
                let kind = match self.page {
                    AppPage::Coder => AgentWindowKind::Coder,
                    AppPage::Reviewer => AgentWindowKind::Reviewer,
                    AppPage::Auditor => AgentWindowKind::Auditor,
                    _ => unreachable!(),
                };
                let allows_new = matches!(kind, AgentWindowKind::Coder | AgentWindowKind::Auditor);
                let response = icons::title_bar_button(ui, Icon::Plus, "Session actions", true);
                let mut new_session = false;
                let mut restore = false;
                egui::Popup::from_toggle_button_response(&response)
                    .kind(egui::PopupKind::Menu)
                    .style(theme::menu_style)
                    .show(|ui| {
                        ui.set_min_width(theme::MENU_WIDTH);
                        if allows_new && ui.button("New session").clicked() {
                            new_session = true;
                            ui.close();
                        }
                        if ui.button("Restore previous session").clicked() {
                            restore = true;
                            ui.close();
                        }
                    });
                ui.spacing_mut().item_spacing.x = spacing;
                if new_session && self.new_sidebar_agent_session(kind) {
                    self.persist_workspace();
                }
                if restore {
                    self.restore_sidebar_agent_sessions(kind);
                }
            }
            AppPage::Editor
            | AppPage::Settings
            | AppPage::About
            | AppPage::Skills
            | AppPage::Sandboxes => {
                ui.spacing_mut().item_spacing.x = spacing;
            }
        }
    }

    fn history_top_bar_width(&self, ui: &egui::Ui, compact: bool) -> f32 {
        let spacing = ui.spacing().item_spacing.x;
        let search_width = 16.0
            + 190.0
            + 8.0
            + 15.0
            + if self.state.search.is_empty() {
                0.0
            } else {
                16.0 + 8.0
            };
        let (behind_badge, ahead_badge, changed_badge) = self.history_status_badges();
        let items = [
            controls::primary_icon_button_width_with_badge(
                ui,
                "Commit",
                compact,
                changed_badge.as_deref(),
            ),
            controls::toolbar_button_width(ui, "Terminal", compact),
            controls::toolbar_button_width(ui, "Stash", compact),
            controls::toolbar_button_width_with_badge(ui, "Push", compact, ahead_badge.as_deref()),
            controls::toolbar_button_width_with_badge(ui, "Pull", compact, behind_badge.as_deref()),
            search_width,
        ];
        items.iter().sum::<f32>() + (items.len() as f32 - 1.0) * spacing + 8.0 + 2.0 * spacing
    }

    fn history_status_badges(&self) -> (Option<String>, Option<String>, Option<String>) {
        let Some(status) = &self.state.status else {
            return (None, None, None);
        };
        let behind = (status.behind > 0).then(|| status.behind.to_string());
        let ahead = (status.ahead > 0).then(|| status.ahead.to_string());
        let changed = (!status.clean).then(|| status.files.len().to_string());
        (behind, ahead, changed)
    }

    fn history_top_bar(&mut self, bar: &mut TopBar<'_>) {
        let palette = bar.palette();
        let compact_right = bar.compact();
        let bar_rect = bar.bar_rect();
        let has_repo = self.repo_id().is_some();
        let (behind_badge, ahead_badge, changed_badge) = self.history_status_badges();
        let commit_tooltip = self
            .state
            .status
            .as_ref()
            .filter(|status| !status.clean)
            .map_or_else(
                || "Commit".to_owned(),
                |status| format!("Commit\n{}", changed_tooltip(status.files.len())),
            );
        let push_tooltip = self
            .state
            .status
            .as_ref()
            .filter(|status| status.ahead > 0)
            .map_or_else(
                || "Push".to_owned(),
                |status| format!("Push\n{} commits ahead of upstream", status.ahead),
            );
        let pull_tooltip = self
            .state
            .status
            .as_ref()
            .filter(|status| status.behind > 0)
            .map_or_else(
                || "Pull".to_owned(),
                |status| format!("Pull\n{} commits behind upstream", status.behind),
            );
        let terminal_open = self.terminal_open();
        let active_index = self.workspace.active_index();
        let mut dismiss_terminal = terminal_open
            && bar.ui().input(|input| {
                input.pointer.any_click()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|pos| bar_rect.contains(pos))
            });

        let focus_search = bar
            .ui()
            .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
        let open_commit_key = has_repo
            && bar
                .ui()
                .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
        let refresh_key = has_repo
            && bar
                .ui()
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::F5));

        let mut push = false;
        let mut pull = false;

        let ui = bar.ui();
        let commit_badge = changed_badge.as_deref().map(|text| controls::ButtonBadge {
            text,
            color: palette.warning,
        });
        let commit_clicked = if compact_right {
            has_repo
                && controls::compact_primary_icon_button_with_badge(
                    ui,
                    Icon::Commit,
                    "Commit",
                    &commit_tooltip,
                    true,
                    commit_badge,
                )
                .clicked()
        } else {
            has_repo
                && controls::primary_icon_button_with_badge(
                    ui,
                    Icon::Commit,
                    "Commit",
                    &commit_tooltip,
                    true,
                    commit_badge,
                )
                .clicked()
        };
        if commit_clicked || open_commit_key {
            self.open_commit();
            dismiss_terminal = false;
        }
        ui.add_space(4.0);
        let terminal = if compact_right {
            controls::compact_toolbar_button(ui, Icon::Terminal, "Terminal", "Terminal", has_repo)
        } else {
            controls::toolbar_button(ui, Icon::Terminal, "Terminal", "Terminal", has_repo)
        };
        if terminal.clicked() && !terminal_open {
            self.start_terminal(ui.ctx());
        }
        let stash = if compact_right {
            controls::compact_toolbar_button(ui, Icon::Stash, "Stash", "Stash changes", has_repo)
        } else {
            controls::toolbar_button(ui, Icon::Stash, "Stash", "Stash changes", has_repo)
        };
        if stash.clicked() {
            self.open_stash();
        }
        let ahead_badge = ahead_badge.as_deref().map(|text| controls::ButtonBadge {
            text,
            color: palette.success,
        });
        let push_button = if compact_right {
            controls::compact_toolbar_button_with_badge(
                ui,
                Icon::Push,
                "Push",
                &push_tooltip,
                has_repo,
                ahead_badge,
            )
        } else {
            controls::toolbar_button_with_badge(
                ui,
                Icon::Push,
                "Push",
                &push_tooltip,
                has_repo,
                ahead_badge,
            )
        };
        if push_button.clicked() {
            push = true;
        }
        let behind_badge = behind_badge.as_deref().map(|text| controls::ButtonBadge {
            text,
            color: palette.warning,
        });
        let pull_button = if compact_right {
            controls::compact_toolbar_button_with_badge(
                ui,
                Icon::Pull,
                "Pull",
                &pull_tooltip,
                has_repo,
                behind_badge,
            )
        } else {
            controls::toolbar_button_with_badge(
                ui,
                Icon::Pull,
                "Pull",
                &pull_tooltip,
                has_repo,
                behind_badge,
            )
        };
        if pull_button.clicked() {
            pull = true;
        }
        egui::Frame::new()
            .fill(palette.elevated)
            .corner_radius(egui::CornerRadius::same(7))
            .inner_margin(egui::Margin {
                left: 8,
                right: 8,
                top: 2,
                bottom: 2,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if !self.state.search.is_empty()
                        && icons::small_button(ui, Icon::Close, "Clear search", true).clicked()
                    {
                        self.state.search.clear();
                    }
                    let shortcut = if cfg!(target_os = "macos") {
                        "Search commits  ⌘F"
                    } else {
                        "Search commits  Ctrl F"
                    };
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.state.search)
                            .id_salt("toolbar-search")
                            .frame(egui::Frame::NONE)
                            .align(egui::Align2::LEFT_CENTER)
                            .font(theme::control_font())
                            .hint_text(shortcut)
                            .desired_width(190.0),
                    );
                    if focus_search {
                        search.request_focus();
                    }
                    if search.has_focus()
                        && ui.input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                        })
                    {
                        self.state.search.clear();
                        search.request_focus();
                    }
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                    icons::paint(ui.painter(), icon_rect, Icon::Search, palette.text_faint);
                });
            });

        if refresh_key {
            self.fetch_and_refresh();
        }
        if push && let Some(repo) = self.repo_id() {
            self.push_branch(repo, "origin".to_owned(), self.branch(), false);
        }
        if pull && let Some(repo) = self.repo_id() {
            self.send(Command::Pull {
                repo,
                remote: "origin".to_owned(),
                branch: self.branch(),
            });
        }
        if dismiss_terminal && let Some(index) = active_index {
            self.close_terminal_at(index);
        }
    }
}

fn changed_tooltip(count: usize) -> String {
    format!(
        "{count} uncommitted {}",
        if count == 1 { "change" } else { "changes" }
    )
}
