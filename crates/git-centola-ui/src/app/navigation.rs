use super::*;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum AppPage {
    #[default]
    History,
    Editor,
    Coder,
    Reviewer,
    Auditor,
    Settings,
    About,
}

#[cfg(test)]
pub(super) const SIDEBAR_WIDTH: f32 = crate::workspace::DEFAULT_SIDEBAR_WIDTH;
pub(super) const SIDEBAR_MIN_WIDTH: f32 = crate::workspace::MIN_SIDEBAR_WIDTH;
pub(super) const SIDEBAR_MAX_WIDTH: f32 = crate::workspace::MAX_SIDEBAR_WIDTH;
pub(super) const SIDEBAR_COLLAPSED_WIDTH: f32 = 44.0;
pub(super) const SIDEBAR_PADDING: i8 = 4;
pub(super) const SIDEBAR_COLLAPSED_PADDING: i8 = 4;
pub(super) const SIDEBAR_BORDER_WIDTH: f32 = 1.0;
pub(super) const NAV_ROW_HEIGHT: f32 = 34.0;
const NAV_PROGRESS_DOT_RADIUS: f32 = 3.0;
/// Horizontal distance from the row's right edge to the expanded progress dot.
const NAV_PROGRESS_DOT_INSET: f32 = 12.0;
const SIDEBAR_TOGGLE_HEIGHT: f32 = 30.0;
const SIDEBAR_FOOTER_RESERVE: f32 = 132.0;

#[derive(Clone, Copy)]
enum NavIcon {
    Glyph(Icon),
    Paint(fn(&egui::Painter, egui::Rect)),
}

impl CentolaApp {
    pub(in crate::app) fn navigate_to(&mut self, page: AppPage) {
        if self.page == page {
            return;
        }
        if self.page == AppPage::Settings {
            self.dialogs.settings.close();
        }
        if page == AppPage::Settings {
            self.open_settings();
        }
        self.page = page;
        if page == AppPage::Coder {
            self.coder.request_prompt_focus();
        }
    }

    pub(in crate::app) fn show_agent_page(&mut self, page: AppPage) {
        match page {
            AppPage::Coder => self.coder.open = true,
            AppPage::Reviewer => self.reviewer.open = true,
            AppPage::Auditor => self.auditor.open = true,
            _ => {}
        }
        self.navigate_to(page);
    }

    pub(in crate::app) fn sidebar_width(&self) -> f32 {
        if self.workspace.sidebar_collapsed() {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            self.workspace.sidebar_width()
        }
    }

    pub(in crate::app) fn sidebar_margin(&self) -> egui::Margin {
        let horizontal = if self.workspace.sidebar_collapsed() {
            SIDEBAR_COLLAPSED_PADDING
        } else {
            SIDEBAR_PADDING
        };
        egui::Margin::symmetric(horizontal, SIDEBAR_PADDING)
    }

    pub(in crate::app) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let palette = *theme::active_palette(ui);
        let collapsed = self.workspace.sidebar_collapsed();
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
        let mut selected = None;

        if !collapsed {
            let title_center_y = TITLE_BAR_CONTENT_HEIGHT / 2.0 + TITLE_BAR_VERTICAL_MARGIN as f32;
            let header_height = 2.0 * (title_center_y - SIDEBAR_PADDING as f32).max(0.0);
            let title_font = egui::FontId::new(theme::CONTROL_FONT_SIZE, theme::semibold_family());
            let header_rect = egui::Rect::from_min_size(
                ui.cursor().min,
                egui::vec2(ui.available_width(), header_height),
            );
            let history_selected = self.page == AppPage::History;
            let header_hovered = ui.rect_contains_pointer(header_rect);
            if history_selected {
                ui.painter()
                    .rect_filled(header_rect, 7.0, palette.tab_selected());
                let bar = egui::Rect::from_min_size(
                    egui::pos2(header_rect.left() + 4.0, header_rect.top() + 7.0),
                    egui::vec2(2.0, header_rect.height() - 14.0),
                );
                ui.painter().rect_filled(bar, 1.0, palette.accent);
            } else if header_hovered {
                ui.painter().rect_filled(header_rect, 7.0, palette.hover);
            }
            if header_hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), header_height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add_space(10.0);
                    let (logo_rect, _) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    icons::paint_git_icon(ui.painter(), logo_rect);
                    ui.add_space(6.0);
                    let galley =
                        ui.painter()
                            .layout_no_wrap("Git".to_owned(), title_font, palette.text);
                    let (label_rect, _) =
                        ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                    ui.painter().galley(label_rect.min, galley, palette.text);
                },
            );
            let header_response = ui
                .interact(
                    header_rect,
                    ui.scope_id().with("git-nav"),
                    egui::Sense::click(),
                )
                .on_hover_text("Git");
            header_response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Button,
                    true,
                    history_selected,
                    "Git".to_owned(),
                )
            });
            if header_response.clicked() {
                selected = Some(AppPage::History);
            }
            ui.add_space(6.0);
        } else {
            let title_center_y = TITLE_BAR_CONTENT_HEIGHT / 2.0 + TITLE_BAR_VERTICAL_MARGIN as f32;
            let header_height = 2.0 * (title_center_y - SIDEBAR_PADDING as f32).max(0.0);
            let (header_rect, header_response) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), header_height),
                egui::Sense::click(),
            );
            let header_response = header_response.on_hover_text("Git");
            let history_selected = self.page == AppPage::History;
            header_response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Button,
                    true,
                    history_selected,
                    "Git".to_owned(),
                )
            });
            if history_selected {
                ui.painter()
                    .rect_filled(header_rect, 7.0, palette.tab_selected());
                let bar = egui::Rect::from_min_size(
                    egui::pos2(header_rect.left() + 4.0, header_rect.top() + 7.0),
                    egui::vec2(2.0, header_rect.height() - 14.0),
                );
                ui.painter().rect_filled(bar, 1.0, palette.accent);
            } else if header_response.hovered() {
                ui.painter().rect_filled(header_rect, 7.0, palette.hover);
            }
            if header_response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let logo_rect =
                egui::Rect::from_center_size(header_rect.center(), egui::vec2(18.0, 18.0));
            icons::paint_git_icon(ui.painter(), logo_rect);
            if header_response.clicked() {
                selected = Some(AppPage::History);
            }
            ui.add_space(6.0);
        }

        let max_top = (ui.available_height() - SIDEBAR_FOOTER_RESERVE).max(0.0);
        egui::ScrollArea::vertical()
            .id_salt("app-sidebar-content")
            .auto_shrink([false, false])
            .max_height(max_top)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
                ui.set_min_width(ui.available_width());

                if nav_item(
                    ui,
                    &palette,
                    "Editor",
                    NavIcon::Glyph(Icon::Code),
                    self.page == AppPage::Editor,
                    false,
                    collapsed,
                ) {
                    selected = Some(AppPage::Editor);
                }

                if self.ai_available {
                    ui.add_space(6.0);
                    if collapsed {
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.allocate_space(egui::vec2(0.0, section_label_height(ui, "Agents")));
                        });
                        ui.add_space(2.0);
                    } else {
                        section_label(ui, &palette, "Agents");
                        ui.add_space(2.0);
                    }
                    {
                        let agents = [
                            (
                                AppPage::Coder,
                                "Coder",
                                NavIcon::Paint(icons::paint_coder_logo),
                                self.coder.has_running_coder(),
                            ),
                            (
                                AppPage::Reviewer,
                                "Reviewer",
                                NavIcon::Paint(icons::paint_reviewer_logo),
                                self.reviewer.has_running_reviewer(),
                            ),
                            (
                                AppPage::Auditor,
                                "Auditor",
                                NavIcon::Paint(icons::paint_auditor_logo),
                                self.auditor.has_running_auditor(),
                            ),
                        ];
                        for (page, label, icon, running) in agents {
                            if nav_item(
                                ui,
                                &palette,
                                label,
                                icon,
                                self.page == page,
                                running,
                                collapsed,
                            ) {
                                selected = Some(page);
                            }
                        }
                    }
                }
            });

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if sidebar_toggle(ui, &palette, collapsed) {
                self.workspace.set_sidebar_collapsed(!collapsed);
                self.persist_workspace();
            }
            ui.add_space(4.0);
            if nav_item(
                ui,
                &palette,
                "About",
                NavIcon::Glyph(Icon::Info),
                self.page == AppPage::About,
                false,
                collapsed,
            ) {
                selected = Some(AppPage::About);
            }
            if nav_item(
                ui,
                &palette,
                "Settings",
                NavIcon::Glyph(Icon::Settings),
                self.page == AppPage::Settings,
                false,
                collapsed,
            ) {
                selected = Some(AppPage::Settings);
            }
            ui.add_space(4.0);
            ui.separator();
        });

        if let Some(page) = selected {
            self.navigate_to(page);
        }
    }

    pub(in crate::app) fn new_sidebar_agent_session(&mut self, kind: AgentWindowKind) -> bool {
        let Some(repo) = self.sidebar_agent_repo(kind) else {
            match kind {
                AgentWindowKind::Coder => self.coder.notice.set_error("Open a repository first."),
                AgentWindowKind::Reviewer => {
                    self.reviewer.notice.set_error("Open a repository first.");
                }
                AgentWindowKind::Auditor => {
                    self.auditor.notice.set_error("Open a repository first.");
                }
            }
            return false;
        };
        match kind {
            AgentWindowKind::Coder => {
                self.coder.add_coder_session(repo, None);
                self.coder.request_prompt_focus();
                true
            }
            AgentWindowKind::Auditor => {
                let instructions = self.auditor.audit_instructions.clone();
                let key = self.auditor.add_auditor_session(repo, None);
                if let Some(index) = self.auditor.index_of_key(key)
                    && let Some(auditor) = self.auditor.sessions[index].auditor.as_mut()
                {
                    auditor.instructions = instructions;
                }
                true
            }
            AgentWindowKind::Reviewer => false,
        }
    }

    pub(in crate::app) fn restore_sidebar_agent_sessions(&mut self, kind: AgentWindowKind) {
        let repo = self.sidebar_agent_repo(kind);
        let window = match kind {
            AgentWindowKind::Coder => &mut self.coder,
            AgentWindowKind::Reviewer => &mut self.reviewer,
            AgentWindowKind::Auditor => &mut self.auditor,
        };
        window.saved_open = true;
        window.save_just_opened = true;
        window.saved_generation = window.saved_generation.wrapping_add(1);
        if let Some(repo) = repo
            && window.saved_repo != Some(repo)
        {
            window.saved_repo = Some(repo);
            window.saved_sessions.clear();
            window.pending_delete = None;
        }
        let repo = repo.or(window.saved_repo);
        if let Some(repo) = repo {
            self.send_with(
                Command::ListSavedSessions { repo },
                Some(PendingTarget::SavedSessions { repo, kind }),
            );
        }
    }

    fn sidebar_agent_repo(&self, kind: AgentWindowKind) -> Option<RepoId> {
        self.repo_id()
            .or_else(|| {
                self.workspace
                    .active_tab()
                    .and_then(|tab| tab.repo.as_ref().map(|repo| repo.id))
            })
            .or_else(|| {
                let window = match kind {
                    AgentWindowKind::Coder => &self.coder,
                    AgentWindowKind::Reviewer => &self.reviewer,
                    AgentWindowKind::Auditor => &self.auditor,
                };
                window
                    .saved_repo
                    .or_else(|| window.open_repos.first().map(|repo| repo.id))
            })
    }
}

pub(super) fn editor_tab_label(tab: &crate::editor::EditorTab) -> String {
    let name = tab
        .path
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(tab.path.as_str());
    if tab.dirty() {
        format!("{name} •")
    } else {
        name.to_owned()
    }
}

fn section_label(ui: &mut egui::Ui, palette: &theme::Palette, label: &str) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(label)
                .size(10.5)
                .color(palette.text_faint)
                .strong(),
        );
    });
}

fn section_label_height(ui: &egui::Ui, label: &str) -> f32 {
    let text: egui::WidgetText = egui::RichText::new(label).size(10.5).strong().into();
    let font = egui::TextStyle::Body.resolve(ui.style());
    text.into_galley(ui, None, f32::INFINITY, font).size().y
}

fn sidebar_toggle(ui: &mut egui::Ui, palette: &theme::Palette, collapsed: bool) -> bool {
    let label = if collapsed {
        "Expand sidebar"
    } else {
        "Collapse sidebar"
    };
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, SIDEBAR_TOGGLE_HEIGHT),
        egui::Sense::click(),
    );
    let response = response.on_hover_text(label);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.to_owned()));
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 7.0, palette.hover);
    }
    let foreground = if response.hovered() {
        palette.text
    } else {
        palette.text_muted
    };
    let icon_x = if collapsed {
        rect.center().x
    } else {
        rect.left() + 17.0
    };
    let icon_rect =
        egui::Rect::from_center_size(egui::pos2(icon_x, rect.center().y), egui::vec2(11.0, 11.0));
    let icon = if collapsed {
        Icon::ChevronRight
    } else {
        Icon::ChevronLeft
    };
    icons::paint(painter, icon_rect, icon, foreground);
    response.clicked()
}

fn nav_item(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    label: &str,
    icon: NavIcon,
    selected: bool,
    running: bool,
    collapsed: bool,
) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, NAV_ROW_HEIGHT), egui::Sense::hover());
    let response = ui.interact(
        rect,
        ui.scope_id().with(("sidebar-nav", label)),
        egui::Sense::click(),
    );
    let response = response.on_hover_text(label);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, label.to_owned())
    });
    let hovered = response.hovered();
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 7.0, palette.tab_selected());
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 4.0, rect.top() + 7.0),
            egui::vec2(2.0, rect.height() - 14.0),
        );
        painter.rect_filled(bar, 1.0, palette.accent);
    } else if hovered {
        painter.rect_filled(rect, 7.0, palette.hover);
    }
    let foreground = if selected || hovered {
        palette.text
    } else {
        palette.text_muted
    };
    let icon_size = 16.0;
    let icon_x = if collapsed {
        rect.center().x
    } else {
        rect.left() + 16.5
    };
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(icon_x, rect.center().y),
        egui::vec2(icon_size, icon_size),
    );
    match icon {
        NavIcon::Glyph(icon) => icons::paint(painter, icon_rect, icon, foreground),
        NavIcon::Paint(paint) => paint(painter, icon_rect),
    }
    if running {
        if collapsed {
            // The compact row has no label to sit beside, so the run marker
            // becomes a badge on the icon's corner.
            let radius = 3.0;
            let center = egui::pos2(
                icon_rect.right() - radius * 0.4,
                icon_rect.top() + radius * 0.4,
            );
            painter.circle_filled(center, radius + 1.2, palette.panel);
            painter.circle_filled(center, radius, palette.accent);
        } else {
            painter.circle_filled(
                egui::pos2(rect.right() - NAV_PROGRESS_DOT_INSET, rect.center().y),
                NAV_PROGRESS_DOT_RADIUS,
                palette.accent,
            );
        }
    }
    if !collapsed {
        let text_left = rect.left() + 38.0;
        let galley = egui::WidgetText::from(
            egui::RichText::new(label)
                .font(egui::FontId::new(
                    theme::CONTROL_FONT_SIZE,
                    theme::medium_family(),
                ))
                .color(foreground),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (rect.right() - text_left).max(0.0),
            egui::FontId::new(theme::CONTROL_FONT_SIZE, theme::medium_family()),
        );
        painter.galley(
            egui::pos2(text_left, rect.center().y - galley.size().y / 2.0),
            galley,
            foreground,
        );
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

impl CentolaApp {
    pub(in crate::app) fn page_content(&mut self, ui: &mut egui::Ui) {
        let page = self.page;
        let margin = if matches!(
            page,
            AppPage::Editor
                | AppPage::Coder
                | AppPage::Reviewer
                | AppPage::Auditor
                | AppPage::Settings
        ) {
            egui::Margin::ZERO
        } else {
            egui::Margin::symmetric(18, 14)
        };
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            match page {
                AppPage::History => {}
                AppPage::Editor => self.editor_page(ui),
                AppPage::Coder => {
                    let repo = self.repo_id();
                    let response =
                        self.coder
                            .show_page(ui, &mut self.diff_viewer, repo, &self.ai_settings);
                    self.handle_coder_response(ui.ctx(), response);
                }
                AppPage::Reviewer => {
                    let repo = self.repo_id();
                    let response =
                        self.reviewer
                            .show_page(ui, &mut self.diff_viewer, repo, &self.ai_settings);
                    self.handle_reviewer_response(ui.ctx(), response);
                }
                AppPage::Auditor => {
                    let repo = self.repo_id();
                    let response =
                        self.auditor
                            .show_page(ui, &mut self.diff_viewer, repo, &self.ai_settings);
                    self.handle_auditor_response(response);
                }
                AppPage::Settings => {
                    let actions = self.dialogs.settings.show_page(ui);
                    self.handle_dialog_actions(ui.ctx(), actions);
                    if !self.dialogs.settings.open {
                        self.navigate_to(AppPage::History);
                    }
                }
                AppPage::About => {
                    self.dialogs.about.show_page(ui);
                }
            }
        });
    }
}
