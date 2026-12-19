use super::*;

impl CentolaApp {
    pub(in crate::app) fn toolbar(&mut self, ui: &mut egui::Ui) {
        let mut push = false;
        let mut pull = false;
        let has_repo = self.repo_id().is_some();
        let palette = theme::active_palette(ui);
        let active_index = self.workspace.active_index();
        let terminal_open = self.terminal_open();
        let dismiss_terminal = terminal_open
            && ui.input(|input| {
                input.pointer.any_click()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|pos| ui.max_rect().contains(pos))
            });

        let focus_search =
            ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
        let open_commit_key = has_repo
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
        let refresh_key = has_repo
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::F5));
        let viewport = ui.ctx().input(|input| input.viewport().clone());
        let maximized = viewport.maximized.unwrap_or(false);
        let fullscreen = viewport.fullscreen.unwrap_or(false);
        let total_width = ui.available_width();
        let spacing = ui.spacing().item_spacing.x;
        let inset = if cfg!(target_os = "macos") {
            MACOS_TRAFFIC_LIGHTS_INSET
        } else {
            8.0
        };
        let left_compact_width = if self.ai_available {
            inset + 4.0 * icons::labeled_button_width(ui, "Centola", true) + 3.0 * spacing + 8.0
        } else {
            inset + icons::labeled_button_width(ui, "Centola", true) + 8.0
        };
        let search_width = 16.0
            + 190.0
            + 8.0
            + 15.0
            + if self.state.search.is_empty() {
                0.0
            } else {
                16.0 + 8.0
            };
        let right_width = |compact: bool| {
            let mut items = Vec::new();
            if !cfg!(target_os = "macos") {
                items.push(3.0 * 36.0 + 6.0);
            }
            items.extend([
                controls::toolbar_button_width(ui, "Settings", compact),
                controls::primary_icon_button_width(ui, "Commit", compact),
                controls::toolbar_button_width(ui, "Terminal", compact),
                controls::toolbar_button_width(ui, "Stash", compact),
                controls::toolbar_button_width(ui, "Push", compact),
                controls::toolbar_button_width(ui, "Pull", compact),
                search_width,
            ]);
            items.iter().sum::<f32>() + (items.len() as f32 - 1.0) * spacing + 8.0 + 2.0 * spacing
        };
        let compact_right = right_width(false) + left_compact_width > total_width;
        let drag_response = ui.interact(
            ui.max_rect(),
            egui::Id::unique("centola-title-bar-drag"),
            egui::Sense::click_and_drag(),
        );

        ui.horizontal(|ui| {
            ui.set_min_height(TITLE_BAR_CONTENT_HEIGHT);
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

                let settings = if compact_right {
                    controls::compact_toolbar_button(
                        ui,
                        Icon::Settings,
                        "Settings",
                        "Settings",
                        true,
                    )
                } else {
                    controls::toolbar_button(ui, Icon::Settings, "Settings", "Settings", true)
                };
                if settings.clicked() {
                    self.open_settings();
                }
                ui.add_space(4.0);
                let commit_clicked = if compact_right {
                    has_repo
                        && controls::compact_primary_icon_button(
                            ui,
                            Icon::Commit,
                            "Commit",
                            "Commit",
                            true,
                        )
                        .clicked()
                } else {
                    has_repo
                        && controls::primary_icon_button(ui, Icon::Commit, "Commit", "Commit", true)
                            .clicked()
                };
                if commit_clicked || open_commit_key {
                    self.open_commit();
                }
                ui.add_space(4.0);
                let terminal = if compact_right {
                    controls::compact_toolbar_button(
                        ui,
                        Icon::Terminal,
                        "Terminal",
                        "Terminal",
                        has_repo,
                    )
                } else {
                    controls::toolbar_button(ui, Icon::Terminal, "Terminal", "Terminal", has_repo)
                };
                if terminal.clicked() && !terminal_open {
                    self.start_terminal();
                }
                let stash = if compact_right {
                    controls::compact_toolbar_button(
                        ui,
                        Icon::Stash,
                        "Stash",
                        "Stash changes",
                        has_repo,
                    )
                } else {
                    controls::toolbar_button(ui, Icon::Stash, "Stash", "Stash changes", has_repo)
                };
                if stash.clicked() {
                    self.open_stash();
                }
                let push_button = if compact_right {
                    controls::compact_toolbar_button(ui, Icon::Push, "Push", "Push", has_repo)
                } else {
                    controls::toolbar_button(ui, Icon::Push, "Push", "Push", has_repo)
                };
                if push_button.clicked() {
                    push = true;
                }
                let pull_button = if compact_right {
                    controls::compact_toolbar_button(ui, Icon::Pull, "Pull", "Pull", has_repo)
                } else {
                    controls::toolbar_button(ui, Icon::Pull, "Pull", "Pull", has_repo)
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
                        top: 3,
                        bottom: 3,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if !self.state.search.is_empty()
                                && icons::small_button(ui, Icon::Close, "Clear search", true)
                                    .clicked()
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
                            let (icon_rect, _) = ui
                                .allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                            icons::paint(ui.painter(), icon_rect, Icon::Search, palette.text_faint);
                        });
                    });

                let available = ui.available_width();
                let logo_full = icons::labeled_button_width(ui, "Centola", false);
                let coder_full = icons::labeled_button_width(ui, "Coder", false);
                let coder_compact = icons::labeled_button_width(ui, "Coder", true);
                let reviewer_full = icons::labeled_button_width(ui, "Reviewer", false);
                let reviewer_compact = icons::labeled_button_width(ui, "Reviewer", true);
                let auditor_full = icons::labeled_button_width(ui, "Auditor", false);
                let auditor_compact = icons::labeled_button_width(ui, "Auditor", true);
                let cluster = |logo: f32, coder: f32, reviewer: f32, auditor: f32| {
                    inset + logo + coder + reviewer + auditor + spacing * 3.0 + 8.0
                };
                let compact_agents = self.ai_available
                    && cluster(logo_full, coder_full, reviewer_full, auditor_full) > available;
                let compact_logo = if self.ai_available {
                    compact_agents
                        && cluster(logo_full, coder_compact, reviewer_compact, auditor_compact)
                            > available
                } else {
                    inset + logo_full + 8.0 > available
                };

                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add_space(inset);
                    if icons::logo_button(ui, "About Centola", compact_logo).clicked() {
                        self.dialogs.about.start();
                    }
                    if self.ai_available {
                        let coder_running = self.coder.has_running_coder();
                        let coder_tooltip = if coder_running {
                            "Centola Coder · running"
                        } else {
                            "Centola Coder"
                        };
                        if icons::coder_button(ui, coder_running, coder_tooltip, compact_agents)
                            .clicked()
                        {
                            self.toggle_coder();
                        }
                        let review_running = self.reviewer.has_running_reviewer();
                        let reviewer_tooltip = if review_running {
                            "Centola Reviewer · review in progress"
                        } else {
                            "Centola Reviewer"
                        };
                        if icons::reviewer_button(
                            ui,
                            review_running,
                            reviewer_tooltip,
                            compact_agents,
                        )
                        .clicked()
                        {
                            self.toggle_reviewer();
                        }
                        let audit_running = self.auditor.has_running_auditor();
                        let auditor_tooltip = if audit_running {
                            "Centola Auditor · audit in progress"
                        } else {
                            "Centola Auditor"
                        };
                        if icons::auditor_button(ui, audit_running, auditor_tooltip, compact_agents)
                            .clicked()
                        {
                            self.toggle_auditor();
                        }
                        ui.add_space(8.0);
                    }
                });
            });
        });

        if !fullscreen {
            if drag_response.drag_started_by(egui::PointerButton::Primary) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if drag_response.double_clicked_by(egui::PointerButton::Primary)
                && !drag_response.dragged()
            {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }
        }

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
