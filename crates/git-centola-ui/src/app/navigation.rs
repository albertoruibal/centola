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

pub(super) const SIDEBAR_WIDTH: f32 = 176.0;
pub(super) const SIDEBAR_COLLAPSED_WIDTH: f32 = 44.0;
pub(super) const SIDEBAR_PADDING: i8 = 4;
pub(super) const SIDEBAR_COLLAPSED_PADDING: i8 = 4;
pub(super) const SIDEBAR_BORDER_WIDTH: f32 = 1.0;
pub(super) const NAV_ROW_HEIGHT: f32 = 34.0;
const SIDEBAR_TOGGLE_HEIGHT: f32 = 30.0;

enum NavIcon {
    Glyph(Icon),
    Paint(fn(&egui::Painter, egui::Rect)),
}

impl CentolaApp {
    pub(in crate::app) fn page_title(&self) -> &'static str {
        match self.page {
            AppPage::History => "Git",
            AppPage::Editor => "Editor",
            AppPage::Coder => "Coder",
            AppPage::Reviewer => "Reviewer",
            AppPage::Auditor => "Auditor",
            AppPage::Settings => "Settings",
            AppPage::About => "About",
        }
    }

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
            SIDEBAR_WIDTH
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
        if nav_item(
            ui,
            &palette,
            "Git",
            NavIcon::Paint(icons::paint_logo),
            self.page == AppPage::History,
            false,
            collapsed,
        ) {
            selected = Some(AppPage::History);
        }

        if nav_item(
            ui,
            &palette,
            "Editor",
            NavIcon::Glyph(Icon::Document),
            self.page == AppPage::Editor,
            false,
            collapsed,
        ) {
            selected = Some(AppPage::Editor);
        }

        if self.ai_available {
            ui.add_space(14.0);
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
    let icon_x = rect.left() + 17.0;
    let icon_rect =
        egui::Rect::from_center_size(egui::pos2(icon_x, rect.center().y), egui::vec2(20.0, 20.0));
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
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, NAV_ROW_HEIGHT), egui::Sense::click());
    let response = response.on_hover_text(label);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.to_owned()));
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 7.0, palette.tab_selected());
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.top() + 7.0),
            egui::vec2(3.0, rect.height() - 14.0),
        );
        painter.rect_filled(bar, 2.0, palette.accent);
    } else if response.hovered() {
        painter.rect_filled(rect, 7.0, palette.hover);
    }
    let foreground = if selected {
        palette.text
    } else {
        palette.text_muted
    };
    let icon_x = rect.left() + 17.0;
    let icon_rect =
        egui::Rect::from_center_size(egui::pos2(icon_x, rect.center().y), egui::vec2(20.0, 20.0));
    match icon {
        NavIcon::Glyph(glyph) => icons::paint(painter, icon_rect, glyph, foreground),
        NavIcon::Paint(paint) => paint(painter, icon_rect),
    }
    if !collapsed {
        painter.text(
            egui::pos2(rect.left() + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.5),
            foreground,
        );
    }
    if running {
        let center = if collapsed {
            egui::pos2(icon_rect.center().x + 9.0, icon_rect.center().y - 9.0)
        } else {
            egui::pos2(rect.right() - 12.0, rect.center().y)
        };
        painter.circle_filled(center, 3.0, palette.accent);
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
