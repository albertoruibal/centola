use super::*;
use crate::workspace::{TITLE_TAB_HEIGHT, TabIcon, paint_title_tab_ghost, title_tab_width};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum TitleTabKey {
    Repo(RepoKey),
    Editor(crate::editor::EditorKey),
    Worktree(PathBuf),
    Agent(AgentWindowKind, AgentKey),
    SettingsTab(crate::dialogs::settings::SettingsTab),
}

pub(in crate::app) struct TitleTab {
    pub key: TitleTabKey,
    pub icon: TabIcon,
    pub label: String,
    pub selected: bool,
    pub busy: bool,
    pub closable: bool,
    pub draggable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum ClosableTitleTabKey {
    Repo(RepoKey),
    Editor(crate::editor::EditorKey),
    Worktree(PathBuf),
    Agent(AgentWindowKind, AgentKey),
}

impl ClosableTitleTabKey {
    fn from_title_tab_key(key: &TitleTabKey) -> Option<Self> {
        match key {
            TitleTabKey::Repo(key) => Some(Self::Repo(*key)),
            TitleTabKey::Editor(key) => Some(Self::Editor(*key)),
            TitleTabKey::Worktree(path) => Some(Self::Worktree(path.clone())),
            TitleTabKey::Agent(kind, key) => Some(Self::Agent(*kind, *key)),
            TitleTabKey::SettingsTab(_) => None,
        }
    }
}

pub(in crate::app) enum TitleTabAction {
    Activate(TitleTabKey),
    Close(ClosableTitleTabKey),
    Reorder {
        key: ClosableTitleTabKey,
        target: usize,
    },
}

pub(in crate::app) fn title_tab_strip(
    ui: &mut egui::Ui,
    id_salt: &str,
    tabs: &[TitleTab],
    dragging: &mut Option<TitleTabKey>,
    max_width: f32,
) -> Option<TitleTabAction> {
    if tabs.is_empty() {
        *dragging = None;
        return None;
    }
    let spacing = crate::workspace::REPO_TAB_SPACING;
    let content_width: f32 = tabs
        .iter()
        .map(|tab| title_tab_width(ui, &tab.label, tab.busy, tab.closable))
        .sum::<f32>()
        + spacing * tabs.len().saturating_sub(1) as f32;
    let available_width = ui.available_width().min(max_width);
    let arrow_width = 16.0;
    let arrow_total = arrow_width + ui.spacing().item_spacing.x;
    let show_arrows =
        content_width > available_width + 0.5 && available_width > 2.0 * arrow_total + 24.0;
    let scroll_width = if show_arrows {
        (available_width - 2.0 * arrow_total).max(0.0)
    } else {
        available_width
    };
    let max_offset = (content_width - scroll_width).max(0.0);
    let offset_id = ui.make_persistent_id(("title-tab-offset", id_salt));
    let mut offset = ui
        .data_mut(|data| data.get_temp::<f32>(offset_id))
        .unwrap_or(0.0)
        .clamp(0.0, max_offset);
    let step = (scroll_width * 0.8).max(arrow_width);
    if show_arrows {
        let (_, left_rect) = ui.allocate_space(egui::vec2(arrow_width, TITLE_TAB_HEIGHT));
        if title_scroll_arrow(
            ui,
            offset_id.with("left"),
            left_rect,
            Icon::ChevronLeft,
            "Scroll tabs left",
            offset > 0.5,
        )
        .clicked()
        {
            offset = (offset - step).max(0.0);
        }
    }

    let pointer_released = ui.input(|input| input.pointer.any_released());
    let pointer_pos = ui.input(|input| input.pointer.hover_pos());
    let mut action = None;
    let mut rects: Vec<(TitleTabKey, egui::Rect)> = Vec::with_capacity(tabs.len());
    let output = egui::ScrollArea::horizontal()
        .id_salt(id_salt)
        .max_width(scroll_width)
        .auto_shrink([true, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .horizontal_scroll_offset(offset)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                for tab in tabs {
                    let (response, close_clicked) = crate::workspace::title_tab_button(
                        ui,
                        tab.icon,
                        &tab.label,
                        tab.selected,
                        tab.busy,
                        tab.closable,
                        tab.draggable,
                    );
                    let response = response.on_hover_text(&tab.label);
                    if tab.draggable && (response.drag_started() || response.dragged()) {
                        *dragging = Some(tab.key.clone());
                    }
                    if close_clicked {
                        action = ClosableTitleTabKey::from_title_tab_key(&tab.key)
                            .map(TitleTabAction::Close);
                    } else if response.clicked() {
                        action = Some(TitleTabAction::Activate(tab.key.clone()));
                    }
                    rects.push((tab.key.clone(), response.rect));
                }
            });
        });
    offset = output.state.clamped_offset().x.clamp(0.0, max_offset);
    if show_arrows {
        let (_, right_rect) = ui.allocate_space(egui::vec2(arrow_width, TITLE_TAB_HEIGHT));
        if title_scroll_arrow(
            ui,
            offset_id.with("right"),
            right_rect,
            Icon::ChevronRight,
            "Scroll tabs right",
            offset < max_offset - 0.5,
        )
        .clicked()
        {
            offset = (offset + step).min(max_offset);
        }
    }
    ui.data_mut(|data| data.insert_temp(offset_id, offset));

    if let Some(dragged) = dragging.clone() {
        if !rects.iter().any(|(key, _)| *key == dragged) {
            *dragging = None;
        } else if pointer_released {
            *dragging = None;
            if let Some(pos) = pointer_pos {
                let (from, target) = drop_target(&rects, &dragged, pos);
                if target != from
                    && let Some(key) = ClosableTitleTabKey::from_title_tab_key(&dragged)
                {
                    action = Some(TitleTabAction::Reorder { key, target });
                }
            }
        } else if let Some(pos) = pointer_pos {
            let palette = *theme::active_palette(ui);
            let (from, target) = drop_target(&rects, &dragged, pos);
            let layer = egui::LayerId::new(
                egui::Order::Tooltip,
                ui.scope_id().with(("title-tab-drag", id_salt)),
            );
            let painter = ui.ctx().layer_painter(layer);
            if target != from
                && let Some(marker_x) = insertion_x(&rects, target, &dragged)
                && let Some(row_rect) = rects
                    .iter()
                    .map(|(_, rect)| *rect)
                    .reduce(|a, b| a.union(b))
            {
                painter.line_segment(
                    [
                        egui::pos2(marker_x, row_rect.top() + 1.0),
                        egui::pos2(marker_x, row_rect.bottom() - 1.0),
                    ],
                    egui::Stroke::new(2.0, palette.accent),
                );
            }
            if let Some(tab) = tabs.iter().find(|tab| tab.key == dragged)
                && let Some((_, rect)) = rects.iter().find(|(key, _)| *key == dragged)
            {
                let ghost_rect = egui::Rect::from_center_size(pos, rect.size());
                paint_title_tab_ghost(&painter, ghost_rect, tab.icon, &tab.label, &palette);
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            ui.ctx().request_repaint();
        }
    }
    action
}

fn title_scroll_arrow(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: egui::Rect,
    icon: Icon,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let palette = *theme::active_palette(ui);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    let hovered = enabled && response.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect.shrink(2.0), egui::CornerRadius::same(5), palette.hover);
    }
    let color = if !enabled {
        palette.text_faint
    } else if hovered {
        palette.text
    } else {
        palette.text_muted
    };
    let icon_rect = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(11.0));
    icons::paint(ui.painter(), icon_rect, icon, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn drop_target(
    rects: &[(TitleTabKey, egui::Rect)],
    dragged: &TitleTabKey,
    pointer: egui::Pos2,
) -> (usize, usize) {
    let from = rects
        .iter()
        .position(|(key, _)| key == dragged)
        .unwrap_or(0);
    let insertion = rects
        .iter()
        .position(|(_, rect)| pointer.x < rect.center().x)
        .unwrap_or(rects.len());
    let target = if insertion > from {
        insertion - 1
    } else {
        insertion
    };
    (from, target.min(rects.len().saturating_sub(1)))
}

fn insertion_x(
    rects: &[(TitleTabKey, egui::Rect)],
    target: usize,
    dragged: &TitleTabKey,
) -> Option<f32> {
    let from = rects.iter().position(|(key, _)| key == dragged)?;
    let insertion = if target >= from { target + 1 } else { target };
    let spacing = crate::workspace::REPO_TAB_SPACING;
    if insertion == 0 {
        rects.first().map(|(_, rect)| rect.left() - spacing / 2.0)
    } else if insertion >= rects.len() {
        rects.last().map(|(_, rect)| rect.right() + spacing / 2.0)
    } else {
        rects
            .get(insertion)
            .map(|(_, rect)| rect.left() - spacing / 2.0)
    }
}

impl CentolaApp {
    pub(in crate::app) fn title_tabs_width(&self, ui: &egui::Ui) -> f32 {
        let tabs = self.title_tab_items();
        if tabs.is_empty() {
            return 0.0;
        }
        let spacing = crate::workspace::REPO_TAB_SPACING;
        tabs.iter()
            .map(|tab| title_tab_width(ui, &tab.label, tab.busy, tab.closable))
            .sum::<f32>()
            + spacing * tabs.len().saturating_sub(1) as f32
    }

    pub(in crate::app) fn title_tabs(&mut self, ui: &mut egui::Ui, max_width: f32) {
        if matches!(self.page, AppPage::About | AppPage::Skills) {
            self.title_tab_drag = None;
            return;
        }
        let id_salt = match self.page {
            AppPage::History => "title-repo-tabs",
            AppPage::Editor => "title-editor-tabs",
            AppPage::Coder => "title-coder-tabs",
            AppPage::Reviewer => "title-reviewer-tabs",
            AppPage::Auditor => "title-auditor-tabs",
            AppPage::Settings => "title-settings-tabs",
            AppPage::Skills => "title-skills-tabs",
            AppPage::About => unreachable!(),
        };
        let tabs = self.title_tab_items();
        let action = title_tab_strip(ui, id_salt, &tabs, &mut self.title_tab_drag, max_width);
        if let Some(action) = action {
            self.handle_title_tab_action(action);
        }
    }

    fn title_tab_items(&self) -> Vec<TitleTab> {
        match self.page {
            AppPage::History => {
                let active = self.workspace.active_index();
                self.workspace
                    .repo_order()
                    .into_iter()
                    .filter_map(|key| {
                        let index = self.workspace.index_of_key(key)?;
                        Some(TitleTab {
                            key: TitleTabKey::Repo(key),
                            icon: TabIcon::Icon(Icon::Folder),
                            label: self
                                .workspace
                                .title_of_key(key)
                                .unwrap_or("Repository")
                                .to_owned(),
                            selected: active == Some(index),
                            busy: false,
                            closable: true,
                            draggable: true,
                        })
                    })
                    .collect()
            }
            AppPage::Editor => {
                let worktrees = self.explorer_worktrees();
                let mut tabs: Vec<TitleTab> = self
                    .open_worktree_paths()
                    .iter()
                    .map(|path| TitleTab {
                        key: TitleTabKey::Worktree(path.clone()),
                        icon: TabIcon::Icon(Icon::Folder),
                        label: explorer_panel::worktree_label(&worktrees, path),
                        selected: self
                            .state
                            .explorer
                            .active_worktree
                            .as_ref()
                            .is_some_and(|active| same_path(active, path)),
                        busy: false,
                        closable: true,
                        draggable: true,
                    })
                    .collect();
                tabs.extend(
                    self.editor
                        .tabs
                        .iter()
                        .enumerate()
                        .map(|(index, tab)| TitleTab {
                            key: TitleTabKey::Editor(tab.key),
                            icon: match &tab.source {
                                crate::editor::EditorSource::Worktree => {
                                    TabIcon::Icon(Icon::Document)
                                }
                                crate::editor::EditorSource::Commit { .. } => {
                                    TabIcon::Icon(Icon::Commit)
                                }
                            },
                            label: super::navigation::editor_tab_label(tab),
                            selected: self.editor.active == Some(index),
                            busy: false,
                            closable: true,
                            draggable: true,
                        }),
                );
                tabs
            }
            AppPage::Coder => self.agent_title_tabs(AgentWindowKind::Coder),
            AppPage::Reviewer => self.agent_title_tabs(AgentWindowKind::Reviewer),
            AppPage::Auditor => self.agent_title_tabs(AgentWindowKind::Auditor),
            AppPage::Settings => {
                let active = self
                    .dialogs
                    .settings
                    .tab
                    .unwrap_or(crate::dialogs::settings::SettingsTab::General);
                self.dialogs
                    .settings
                    .visible_tabs()
                    .into_iter()
                    .map(|(tab, icon, label)| TitleTab {
                        key: TitleTabKey::SettingsTab(tab),
                        icon,
                        label: label.to_owned(),
                        selected: active == tab,
                        busy: false,
                        closable: false,
                        draggable: false,
                    })
                    .collect()
            }
            AppPage::About | AppPage::Skills => Vec::new(),
        }
    }

    fn agent_title_tabs(&self, kind: AgentWindowKind) -> Vec<TitleTab> {
        let window = match kind {
            AgentWindowKind::Coder => &self.coder,
            AgentWindowKind::Reviewer => &self.reviewer,
            AgentWindowKind::Auditor => &self.auditor,
        };
        let icon = match kind {
            AgentWindowKind::Coder => TabIcon::Paint(icons::paint_coder_logo),
            AgentWindowKind::Reviewer => TabIcon::Paint(icons::paint_reviewer_logo),
            AgentWindowKind::Auditor => TabIcon::Paint(icons::paint_auditor_logo),
        };
        window
            .session_order()
            .into_iter()
            .filter_map(|key| {
                let index = window.index_of_key(key)?;
                let session = window.sessions.get(index)?;
                Some(TitleTab {
                    key: TitleTabKey::Agent(kind, key),
                    icon,
                    label: session.tab_label(),
                    selected: window.active == Some(index),
                    busy: session.is_busy(),
                    closable: true,
                    draggable: true,
                })
            })
            .collect()
    }

    fn handle_title_tab_action(&mut self, action: TitleTabAction) {
        match action {
            TitleTabAction::Activate(TitleTabKey::Repo(key)) => {
                if let Some(index) = self.workspace.index_of_key(key)
                    && self.activate_tab_inner(index)
                {
                    self.persist_workspace();
                }
            }
            TitleTabAction::Close(ClosableTitleTabKey::Repo(key)) => {
                let position = self
                    .workspace
                    .repo_order()
                    .iter()
                    .position(|candidate| *candidate == key);
                if let Some(index) = self.workspace.index_of_key(key) {
                    self.close_tab(index, position);
                }
            }
            TitleTabAction::Reorder {
                key: ClosableTitleTabKey::Repo(key),
                target,
            } => {
                if self.workspace.move_repo_to(key, target) {
                    self.persist_workspace();
                }
            }
            TitleTabAction::Activate(TitleTabKey::Editor(key)) => {
                self.editor.focus(key);
                self.persist_workspace();
            }
            TitleTabAction::Activate(TitleTabKey::Worktree(path)) => {
                self.state.explorer.active_worktree = Some(path);
            }
            TitleTabAction::Close(ClosableTitleTabKey::Worktree(path)) => {
                self.close_worktree_tab(&path);
            }
            TitleTabAction::Reorder {
                key: ClosableTitleTabKey::Worktree(path),
                target,
            } => {
                if let Some(from) = self
                    .state
                    .explorer
                    .open_worktrees
                    .iter()
                    .position(|open| same_path(open, &path))
                {
                    let last = self.state.explorer.open_worktrees.len() - 1;
                    // Worktree tabs come first in the Editor strip; the editor
                    // file tabs that follow are not part of this list.
                    let target = target.min(last);
                    if from != target {
                        let path = self.state.explorer.open_worktrees.remove(from);
                        self.state.explorer.open_worktrees.insert(target, path);
                    }
                }
            }
            TitleTabAction::Close(ClosableTitleTabKey::Editor(key)) => {
                self.request_close_editor_tab(key);
            }
            TitleTabAction::Reorder {
                key: ClosableTitleTabKey::Editor(key),
                target,
            } => {
                // Worktree tabs come first in the Editor strip.
                let offset = self.open_worktree_paths().len();
                let target = target.saturating_sub(offset);
                if self.editor.move_tab_to(key, target) {
                    self.persist_workspace();
                }
            }
            TitleTabAction::Activate(TitleTabKey::Agent(kind, key)) => {
                self.agent_window_mut(kind).set_active_key(key);
                if kind == AgentWindowKind::Coder {
                    self.coder.request_prompt_focus();
                }
                self.persist_workspace();
            }
            TitleTabAction::Close(ClosableTitleTabKey::Agent(kind, key)) => {
                let index = self.agent_window(kind).index_of_key(key);
                if let Some(index) = index {
                    match kind {
                        AgentWindowKind::Coder => self.close_coder_session(index),
                        AgentWindowKind::Reviewer => self.close_reviewer_session(index),
                        AgentWindowKind::Auditor => self.close_auditor_session(index),
                    }
                }
            }
            TitleTabAction::Reorder {
                key: ClosableTitleTabKey::Agent(kind, key),
                target,
            } => {
                if self.agent_window_mut(kind).move_session_to(key, target) {
                    self.persist_workspace();
                }
            }
            TitleTabAction::Activate(TitleTabKey::SettingsTab(tab)) => {
                self.dialogs.settings.tab = Some(tab);
            }
        }
    }

    /// Close a worktree tab, activating its right neighbor (or the left one
    /// at the end of the strip) so the panel never loses its worktree while
    /// other tabs remain.
    pub(in crate::app) fn close_worktree_tab(&mut self, path: &Path) {
        let Some(index) = self
            .state
            .explorer
            .open_worktrees
            .iter()
            .position(|open| same_path(open, path))
        else {
            return;
        };
        self.state.explorer.open_worktrees.remove(index);
        let was_active = self
            .state
            .explorer
            .active_worktree
            .as_ref()
            .is_some_and(|active| same_path(active, path));
        if was_active {
            let next = self
                .state
                .explorer
                .open_worktrees
                .get(index)
                .or_else(|| {
                    index
                        .checked_sub(1)
                        .and_then(|prev| self.state.explorer.open_worktrees.get(prev))
                })
                .cloned();
            self.state.explorer.active_worktree = next;
        }
        self.select_active_explorer_worktree();
    }

    fn agent_window(&self, kind: AgentWindowKind) -> &AgentWindowState {
        match kind {
            AgentWindowKind::Coder => &self.coder,
            AgentWindowKind::Reviewer => &self.reviewer,
            AgentWindowKind::Auditor => &self.auditor,
        }
    }

    fn agent_window_mut(&mut self, kind: AgentWindowKind) -> &mut AgentWindowState {
        match kind {
            AgentWindowKind::Coder => &mut self.coder,
            AgentWindowKind::Reviewer => &mut self.reviewer,
            AgentWindowKind::Auditor => &mut self.auditor,
        }
    }
}
