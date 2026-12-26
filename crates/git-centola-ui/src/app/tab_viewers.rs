use super::*;

/// Whether any sidebar leaf overflows and can fit the reserved arrow gutters.
/// Returns `None` until a sidebar leaf has been laid out at least once.
pub(super) fn sidebar_wants_arrows(
    ui: &egui::Ui,
    dock: &DockState<PanelKind>,
    spacing: f32,
    gutter: f32,
) -> Option<bool> {
    controls::tab_wants_arrows(
        ui,
        dock,
        spacing,
        gutter,
        0.0,
        |tabs| {
            tabs.iter()
                .any(|tab| PanelKind::SIDEBAR_PANELS.contains(tab))
        },
        sidebar_content_width,
    )
}

pub(super) fn sidebar_content_width(ui: &egui::Ui, tabs: &[PanelKind], spacing: f32) -> f32 {
    let mut width = 0.0;
    for (index, tab) in tabs.iter().enumerate() {
        if index > 0 {
            width += spacing;
        }
        let galley = egui::WidgetText::from(tab.title()).into_galley(
            ui,
            None,
            f32::INFINITY,
            crate::workspace::tab_font(),
        );
        width += galley.size().x + 16.0;
    }
    width
}

pub(super) struct RepoDockViewer<'a> {
    pub(super) app: &'a mut CentolaApp,
    pub(super) tab_index: usize,
    pub(super) palette: theme::Palette,
    pub(super) close_terminal: bool,
}

impl TabViewer for RepoDockViewer<'_> {
    type Tab = PanelKind;

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::unique(("centola-panel", *tab))
    }

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        if matches!(*tab, PanelKind::History) {
            return egui::WidgetText::default();
        }
        if PanelKind::SIDEBAR_PANELS.contains(tab) {
            return egui::text::LayoutJob::single_section(
                tab.title().to_owned(),
                egui::TextFormat {
                    font_id: crate::workspace::tab_font(),
                    color: egui::Color32::PLACEHOLDER,
                    ..Default::default()
                },
            )
            .into();
        }
        let icon = tab.icon();
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &format!("{} ", icon_label(icon)),
            0.0,
            egui::TextFormat {
                font_id: crate::workspace::tab_font(),
                color: self.app.theme_color(),
                ..Default::default()
            },
        );
        job.append(
            tab.title(),
            0.0,
            egui::TextFormat {
                font_id: crate::workspace::tab_font(),
                color: egui::Color32::PLACEHOLDER,
                ..Default::default()
            },
        );
        job.into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        match *tab {
            PanelKind::History => self.app.history_panel(ui),
            PanelKind::Commit => self.app.detail_panel(ui),
            PanelKind::Status => self.app.status_panel(ui),
            PanelKind::Branches => self.app.branches_panel(ui),
            PanelKind::Tags => self.app.tags_panel(ui),
            PanelKind::Remotes => self.app.remotes_panel(ui),
            PanelKind::Submodules => self.app.submodules_panel(ui),
            PanelKind::Worktrees => self.app.worktrees_panel(ui),
            PanelKind::Stashes => self.app.stashes_panel(ui),
            PanelKind::Operations => self.app.operations_panel(ui),
            PanelKind::Terminal => self.app.terminal_panel(ui, self.tab_index),
            // Legacy panels: agent tasks live in the Centola Coder window and
            // the worktree explorer is a full page now.
            PanelKind::Agent | PanelKind::Explorer => {}
            PanelKind::MergeRequests => self.app.merge_requests_panel(ui, self.tab_index),
        }
    }

    fn tab_style_override(
        &self,
        tab: &Self::Tab,
        global_style: &egui_dock::TabStyle,
    ) -> Option<egui_dock::TabStyle> {
        let mut style = global_style.clone();
        if PanelKind::SIDEBAR_PANELS.contains(tab) {
            style.tab_body.bg_fill = self.palette.elevated;
        }
        if matches!(*tab, PanelKind::History) {
            style.tab_body.inner_margin = egui::Margin::ZERO;
        } else {
            style.tab_body.inner_margin.left += crate::workspace::DOCK_AREA_PADDING;
            style.tab_body.inner_margin.right += crate::workspace::DOCK_AREA_PADDING;
            style.tab_body.inner_margin.top += crate::workspace::DOCK_AREA_PADDING;
            style.tab_body.inner_margin.bottom += crate::workspace::DOCK_AREA_PADDING;
        }
        Some(style)
    }

    fn clear_background(&self, tab: &Self::Tab) -> bool {
        // The history graph renders straight on the page background.
        !matches!(*tab, PanelKind::History)
    }

    fn is_closeable(&self, tab: &Self::Tab) -> bool {
        matches!(tab, PanelKind::Terminal)
    }

    fn on_tab_button(&mut self, tab: &mut Self::Tab, response: &egui::Response) {
        if matches!(*tab, PanelKind::Terminal) && response.clicked() {
            self.close_terminal = true;
        }
    }

    fn allowed_in_windows(&self, _tab: &mut Self::Tab) -> bool {
        false
    }
}
