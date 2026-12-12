use super::*;

/// Whether any sidebar leaf overflows and can fit the reserved arrow gutters.
/// Returns `None` until a sidebar leaf has been laid out at least once.
pub(super) fn sidebar_wants_arrows(
    ui: &egui::Ui,
    dock: &DockState<PanelKind>,
    spacing: f32,
    gutter: f32,
) -> Option<bool> {
    let mut seen = false;
    let mut wants = false;
    for node in dock.main_surface().iter() {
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
        seen = true;
        let content_width = sidebar_content_width(ui, &leaf.tabs, spacing);
        let full_width = leaf.rect.width() - 12.0;
        let usable = leaf.rect.width() - 2.0 * gutter;
        wants |= content_width > full_width + 0.5 && usable > 40.0;
    }
    seen.then_some(wants)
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
            egui::TextStyle::Button,
        );
        width += galley.size().x + 16.0;
    }
    width
}

/// Whether the repository tab bar overflows and can fit the reserved arrow
/// gutters. Returns `None` until the dock has been laid out at least once.
pub(super) fn repo_wants_arrows(
    ui: &egui::Ui,
    dock: &DockState<RepoKey>,
    workspace: &Workspace,
    spacing: f32,
    gutter: f32,
) -> Option<bool> {
    let mut seen = false;
    let mut wants = false;
    for node in dock.main_surface().iter() {
        let egui_dock::Node::Leaf(leaf) = node else {
            continue;
        };
        if leaf.tab_bar_hidden || leaf.rect.width() <= 0.0 {
            continue;
        }
        seen = true;
        let content_width = repo_content_width(ui, workspace, &leaf.tabs, spacing);
        let full_width = leaf.rect.width() - 12.0;
        let usable = leaf.rect.width() - 2.0 * gutter;
        wants |= content_width > full_width + 0.5 && usable > 40.0;
    }
    seen.then_some(wants)
}

pub(super) fn repo_content_width(
    ui: &egui::Ui,
    workspace: &Workspace,
    tabs: &[RepoKey],
    spacing: f32,
) -> f32 {
    let mut width = 0.0;
    for (index, key) in tabs.iter().enumerate() {
        if index > 0 {
            width += spacing;
        }
        let title = workspace.title_of_key(*key).unwrap_or_default();
        let label = format!("{} {title}", icon_label(Icon::Folder));
        let galley = egui::WidgetText::from(label).into_galley(
            ui,
            None,
            f32::INFINITY,
            egui::TextStyle::Button,
        );
        width += galley.size().x + 16.0 + 24.0;
    }
    width
}

/// Inner tab-bar rect plus the two arrow rects, which sit in the reserved
/// gutters outside the inner rect so they never cover a tab.
pub(super) fn sidebar_arrow_rects(
    leaf: egui::Rect,
    gutter: f32,
    arrow: f32,
    top: f32,
    height: f32,
) -> (egui::Rect, egui::Rect, egui::Rect) {
    let inner = egui::Rect::from_min_max(
        egui::pos2(leaf.min.x + gutter, top),
        egui::pos2(leaf.max.x - gutter, top + height),
    );
    let offset = ((gutter - arrow) / 2.0).max(0.0);
    let left = egui::Rect::from_min_size(
        egui::pos2(leaf.min.x + offset, top),
        egui::vec2(arrow, height),
    );
    let right = egui::Rect::from_min_size(
        egui::pos2(leaf.max.x - gutter + offset, top),
        egui::vec2(arrow, height),
    );
    (inner, left, right)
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
            return egui::WidgetText::from(tab.title());
        }
        let icon = tab.icon();
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &format!("{} ", icon_label(icon)),
            0.0,
            egui::TextFormat {
                color: self.app.theme_color(),
                ..Default::default()
            },
        );
        job.append(tab.title(), 0.0, egui::TextFormat::default());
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
            // Legacy panel; agent tasks live in the Centola Coder window.
            PanelKind::Agent => {}
            PanelKind::MergeRequests => self.app.merge_requests_panel(ui, self.tab_index),
        }
    }

    fn tab_style_override(
        &self,
        tab: &Self::Tab,
        global_style: &egui_dock::TabStyle,
    ) -> Option<egui_dock::TabStyle> {
        if !PanelKind::SIDEBAR_PANELS.contains(tab) {
            return None;
        }
        let mut style = global_style.clone();
        style.tab_body.bg_fill = self.palette.elevated;
        Some(style)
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

pub(super) struct RepoTabViewer<'a> {
    pub(super) app: &'a mut CentolaApp,
    pub(super) activated: bool,
    pub(super) open_requested: bool,
}

impl TabViewer for RepoTabViewer<'_> {
    type Tab = RepoKey;

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::unique(("repo-tab", tab.0))
    }

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        let title = self
            .app
            .workspace
            .title_of_key(*tab)
            .unwrap_or("Repository");
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &format!("{} ", icon_label(Icon::Folder)),
            0.0,
            egui::TextFormat {
                color: self.app.theme_color(),
                ..Default::default()
            },
        );
        job.append(title, 0.0, egui::TextFormat::default());
        job.into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        let Some(index) = self.app.workspace.index_of_key(*tab) else {
            return;
        };
        if self.app.workspace.active_index() != Some(index) && self.app.activate_tab_inner(index) {
            self.activated = true;
        }
        self.app.repo_content_at(index, ui);
    }

    fn is_closeable(&self, _tab: &Self::Tab) -> bool {
        true
    }

    fn on_add(&mut self, _path: egui_dock::NodePath) {
        self.open_requested = true;
    }

    fn allowed_in_windows(&self, _tab: &mut Self::Tab) -> bool {
        false
    }

    fn scroll_bars(&self, _tab: &Self::Tab) -> [bool; 2] {
        [false, false]
    }
}
