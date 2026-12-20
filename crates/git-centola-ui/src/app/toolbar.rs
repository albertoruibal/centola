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
        let title_font = egui::FontId::new(theme::CONTROL_FONT_SIZE, theme::semibold_family());
        let title_width = ui
            .painter()
            .layout_no_wrap(
                self.page_title().to_owned(),
                title_font.clone(),
                palette.text,
            )
            .size()
            .x;
        let left_compact_width = inset + title_width + 24.0;
        let bar_rect = ui.max_rect();
        let compact_right =
            self.section_top_bar_width(ui, false) + left_compact_width > total_width;
        let drag_response = ui.interact(
            bar_rect,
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

                let mut bar = TopBar::new(ui, *palette, compact_right, bar_rect);
                self.section_top_bar(&mut bar);

                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add_space(inset);
                    ui.label(
                        egui::RichText::new(self.page_title())
                            .font(title_font)
                            .color(palette.text),
                    );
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
                let width = window.top_bar_actions_width(ui, &self.ai_settings, compact);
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
            AppPage::Coder => self.agent_top_bar(bar, AppPage::Coder),
            AppPage::Reviewer => self.agent_top_bar(bar, AppPage::Reviewer),
            AppPage::Auditor => self.agent_top_bar(bar, AppPage::Auditor),
            AppPage::Settings | AppPage::About => {}
        }
    }

    fn agent_top_bar(&mut self, bar: &mut TopBar<'_>, page: AppPage) {
        let compact = bar.compact();
        let response = match page {
            AppPage::Coder => self
                .coder
                .show_top_bar_actions(bar.ui(), &self.ai_settings, compact),
            AppPage::Reviewer => {
                self.reviewer
                    .show_top_bar_actions(bar.ui(), &self.ai_settings, compact)
            }
            AppPage::Auditor => {
                self.auditor
                    .show_top_bar_actions(bar.ui(), &self.ai_settings, compact)
            }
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
        let items = [
            controls::primary_icon_button_width(ui, "Commit", compact),
            controls::toolbar_button_width(ui, "Terminal", compact),
            controls::toolbar_button_width(ui, "Stash", compact),
            controls::toolbar_button_width(ui, "Push", compact),
            controls::toolbar_button_width(ui, "Pull", compact),
            search_width,
        ];
        items.iter().sum::<f32>() + (items.len() as f32 - 1.0) * spacing + 8.0 + 2.0 * spacing
    }

    fn history_top_bar(&mut self, bar: &mut TopBar<'_>) {
        let palette = bar.palette();
        let compact_right = bar.compact();
        let bar_rect = bar.bar_rect();
        let has_repo = self.repo_id().is_some();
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
        let commit_clicked = if compact_right {
            has_repo
                && controls::compact_primary_icon_button(ui, Icon::Commit, "Commit", "Commit", true)
                    .clicked()
        } else {
            has_repo
                && controls::primary_icon_button(ui, Icon::Commit, "Commit", "Commit", true)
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
            self.start_terminal();
        }
        let stash = if compact_right {
            controls::compact_toolbar_button(ui, Icon::Stash, "Stash", "Stash changes", has_repo)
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
