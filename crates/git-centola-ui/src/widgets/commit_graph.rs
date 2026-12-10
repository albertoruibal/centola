use std::collections::HashMap;

use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, epaint::CubicBezierShape,
    pos2, vec2,
};
use git_centola_types::{Commit, OperationKind, StashEntry};

use crate::icons;
use crate::theme;

pub const ROW_HEIGHT: f32 = 32.0;
pub const LANE_WIDTH: f32 = 18.0;
const NODE_RADIUS: f32 = 4.8;
const GRAPH_PADDING: f32 = 10.0;
const MIN_ZOOM: f32 = 0.6;
const MAX_ZOOM: f32 = 2.5;
const REF_COLUMN_MAX: f32 = 360.0;
const REF_COLUMN_PADDING: f32 = 12.0;
const REF_CHIP_GAP: f32 = 6.0;
const REF_CHIP_HEIGHT: f32 = 20.0;
const REF_CHIP_MIN_WIDTH: f32 = 24.0;
const REF_CHIP_FONT_SIZE: f32 = 12.0;
const REF_ICON_SIZE: f32 = 12.0;
const REF_ICON_GAP: f32 = 4.0;

const LANE_COLORS: [Color32; 8] = [
    Color32::from_rgb(96, 158, 255),
    Color32::from_rgb(79, 193, 176),
    Color32::from_rgb(91, 208, 138),
    Color32::from_rgb(231, 184, 92),
    Color32::from_rgb(177, 140, 255),
    Color32::from_rgb(232, 125, 179),
    Color32::from_rgb(240, 138, 93),
    Color32::from_rgb(232, 99, 111),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphNodeKind {
    Commit,
    Operation,
    Conflict,
    PendingChanges,
    Stash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphRow {
    pub commit_id: String,
    pub lane: usize,
    pub lanes_above: Vec<Option<String>>,
    pub lanes_below: Vec<Option<String>>,
    pub parents: Vec<usize>,
    pub kind: GraphNodeKind,
    pub is_merge: bool,
    pub label: String,
    pub author: Option<String>,
    pub refs: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GraphLayout {
    pub rows: Vec<GraphRow>,
    pub lane_count: usize,
}

struct NodeSpec {
    id: String,
    parents: Vec<String>,
    kind: GraphNodeKind,
    is_merge: bool,
    label: String,
    author: Option<String>,
    refs: Vec<String>,
}

impl NodeSpec {
    fn commit(commit: &Commit) -> Self {
        Self {
            id: commit.id.clone(),
            parents: commit.parents.clone(),
            kind: GraphNodeKind::Commit,
            is_merge: commit.parents.len() > 1,
            label: commit.summary.clone(),
            author: Some(commit.author_name.clone()),
            refs: commit.refs.clone(),
        }
    }

    fn operation(operation: OperationKind) -> Self {
        Self {
            id: format!("operation:{operation:?}"),
            parents: Vec::new(),
            kind: GraphNodeKind::Operation,
            is_merge: false,
            label: format!("{operation:?} in progress"),
            author: None,
            refs: Vec::new(),
        }
    }

    fn conflict(count: usize, anchor: Option<&str>) -> Self {
        Self {
            id: "conflict".to_owned(),
            parents: anchor.map(|id| vec![id.to_owned()]).unwrap_or_default(),
            kind: GraphNodeKind::Conflict,
            is_merge: false,
            label: format!(
                "{count} merge conflict{}",
                if count == 1 { "" } else { "s" }
            ),
            author: None,
            refs: Vec::new(),
        }
    }

    fn pending_changes(count: usize, anchor: Option<&str>) -> Self {
        Self {
            id: "pending-changes".to_owned(),
            parents: anchor.map(|id| vec![id.to_owned()]).unwrap_or_default(),
            kind: GraphNodeKind::PendingChanges,
            is_merge: false,
            label: format!(
                "{count} pending change{}",
                if count == 1 { "" } else { "s" }
            ),
            author: None,
            refs: Vec::new(),
        }
    }

    fn stash(stash: &StashEntry) -> Self {
        Self {
            id: format!("stash:{}", stash.selector),
            parents: if stash.base.is_empty() {
                Vec::new()
            } else {
                vec![stash.base.clone()]
            },
            kind: GraphNodeKind::Stash,
            is_merge: false,
            label: format!("{}  {}", stash.selector, stash.message),
            author: None,
            refs: Vec::new(),
        }
    }
}

impl GraphLayout {
    #[cfg(test)]
    pub fn from_commits(commits: &[Commit]) -> Self {
        Self::from_view(commits, None, &[], 0, None, 0)
    }

    pub fn from_view(
        commits: &[Commit],
        operation: Option<OperationKind>,
        stashes: &[StashEntry],
        conflict_count: usize,
        conflict_anchor: Option<&str>,
        pending_changes: usize,
    ) -> Self {
        let displayed: HashMap<&str, ()> = commits
            .iter()
            .map(|commit| (commit.id.as_str(), ()))
            .collect();
        let mut anchored: HashMap<&str, Vec<&StashEntry>> = HashMap::new();
        for stash in stashes {
            if displayed.contains_key(stash.base.as_str()) {
                anchored.entry(stash.base.as_str()).or_default().push(stash);
            }
        }

        let mut nodes = Vec::with_capacity(commits.len() + stashes.len() + 3);
        if let Some(operation) = operation {
            nodes.push(NodeSpec::operation(operation));
        }
        if pending_changes > 0 {
            nodes.push(NodeSpec::pending_changes(pending_changes, conflict_anchor));
        }
        if conflict_count > 0 {
            nodes.push(NodeSpec::conflict(conflict_count, conflict_anchor));
        }
        for commit in commits {
            if let Some(stashes) = anchored.remove(commit.id.as_str()) {
                nodes.extend(stashes.into_iter().map(NodeSpec::stash));
            }
            nodes.push(NodeSpec::commit(commit));
        }

        let mut layout = Self::layout_nodes(&nodes);
        layout.lane_count = layout.lane_count.max(1);
        layout
    }

    fn layout_nodes(nodes: &[NodeSpec]) -> Self {
        let mut lanes: Vec<Option<String>> = Vec::new();
        let mut rows = Vec::with_capacity(nodes.len());
        let mut lane_count = 0;

        for node in nodes {
            let lane = if let Some(lane) = lanes
                .iter()
                .position(|expected| expected.as_deref() == Some(node.id.as_str()))
            {
                lane
            } else {
                let lane = lanes
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(lanes.len());
                if lane == lanes.len() {
                    lanes.push(None);
                }
                lane
            };

            let lanes_above = lanes.clone();
            lanes[lane] = None;

            let mut parents: Vec<usize> = Vec::with_capacity(node.parents.len());
            for (index, parent) in node.parents.iter().enumerate() {
                if parents
                    .iter()
                    .any(|parent_lane| lanes[*parent_lane].as_deref() == Some(parent.as_str()))
                {
                    continue;
                }

                let parent_lane = if let Some(existing) = lanes
                    .iter()
                    .position(|expected| expected.as_deref() == Some(parent.as_str()))
                {
                    existing
                } else if index == 0 {
                    lane
                } else {
                    let free = lanes
                        .iter()
                        .position(Option::is_none)
                        .unwrap_or(lanes.len());
                    if free == lanes.len() {
                        lanes.push(None);
                    }
                    free
                };

                if lanes[parent_lane].is_none() {
                    lanes[parent_lane] = Some(parent.clone());
                }
                parents.push(parent_lane);
            }

            while lanes.last().is_some_and(Option::is_none) {
                lanes.pop();
            }

            lane_count = lane_count
                .max(lanes_above.len())
                .max(lanes.len())
                .max(lane + 1)
                .max(parents.iter().map(|lane| lane + 1).max().unwrap_or(0));

            rows.push(GraphRow {
                commit_id: node.id.clone(),
                lane,
                lanes_above,
                lanes_below: lanes.clone(),
                parents,
                kind: node.kind,
                is_merge: node.is_merge,
                label: node.label.clone(),
                author: node.author.clone(),
                refs: node.refs.clone(),
            });
        }

        Self { rows, lane_count }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphInteraction {
    pub zoom: f32,
    pub pan_x: f32,
    pub ai_available: bool,
}

impl Default for GraphInteraction {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            ai_available: true,
        }
    }
}

impl GraphInteraction {
    pub fn lane_width(&self) -> f32 {
        LANE_WIDTH * self.zoom
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
    }

    pub fn pan_by(&mut self, delta: f32) {
        self.pan_x = (self.pan_x + delta).clamp(-400.0, 400.0);
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn zoom_percent(&self) -> u32 {
        (self.zoom * 100.0).round() as u32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphAction {
    ReviewWithAi(String),
    Checkout(String),
    CheckoutRemoteBranch { remote: String, branch: String },
    SyncRemoteBranch { remote: String, branch: String },
    CherryPick(String),
    Revert(String),
    ResetHard(String),
    Reset(String),
    RebaseNonInteractive(String),
    RebaseInteractive(String),
    CreateBranch(String),
    CreateTag(String),
    CreateWorktree(String),
    CopyHash(String),
    CopyName(String),
    DeleteTag(String),
    DeleteBranch { name: String, remote: bool },
    RenameBranch { name: String, remote: bool },
    MergeBranch(String),
    CompareWithBranch(String),
    OpenConflicts,
    OpenPendingChanges,
    ContinueOperation,
    SkipOperation,
    AbortOperation,
    StashApply(String),
    StashPop(String),
    StashDelete(String),
}

#[derive(Debug, Clone, Default)]
pub struct GraphResponse {
    pub selected_commit: Option<String>,
    pub ref_clicked: Option<String>,
    pub stash_clicked: Option<String>,
    pub action: Option<GraphAction>,
}

pub struct CommitGraph;

impl CommitGraph {
    #[allow(clippy::too_many_arguments)]
    pub fn show_rows(
        ui: &mut egui::Ui,
        layout: &GraphLayout,
        commits: &[Commit],
        selected: Option<&str>,
        selected_stash: Option<&str>,
        rows: std::ops::Range<usize>,
        interaction: &mut GraphInteraction,
    ) -> GraphResponse {
        let lane_width = interaction.lane_width();
        let ai_available = interaction.ai_available;
        let graph_width =
            (layout.lane_count.max(1) as f32 * lane_width + GRAPH_PADDING).max(GRAPH_PADDING);
        let ref_width = ref_column_width(ui.ctx(), layout);
        let by_id: HashMap<&str, &Commit> = commits
            .iter()
            .map(|commit| (commit.id.as_str(), commit))
            .collect();
        let mut result = GraphResponse::default();
        let palette = theme::active_palette(ui);

        let zoom_delta = ui.ctx().input(|input| input.zoom_delta());
        if (zoom_delta - 1.0).abs() > 0.001 && ui.rect_contains_pointer(ui.max_rect()) {
            interaction.zoom_by(zoom_delta);
        }

        ui.spacing_mut().item_spacing.y = 0.0;
        let row_start = rows.start;
        let row_end = rows.end;
        let mut base_rect: Option<Rect> = None;
        for index in rows {
            let Some(row) = layout.rows.get(index) else {
                continue;
            };
            let commit = by_id.get(row.commit_id.as_str()).copied();

            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
            if base_rect.is_none() {
                base_rect = Some(rect);
            }
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.dragged() {
                interaction.pan_by(response.drag_delta().x);
            }

            let is_selected = match row.kind {
                GraphNodeKind::Commit => {
                    commit.is_some_and(|commit| selected == Some(commit.id.as_str()))
                }
                GraphNodeKind::Stash => selected_stash
                    .is_some_and(|selector| row.commit_id.strip_prefix("stash:") == Some(selector)),
                GraphNodeKind::Operation => false,
                GraphNodeKind::Conflict | GraphNodeKind::PendingChanges => {
                    selected == Some(row.commit_id.as_str())
                }
            };
            if is_selected {
                let selected_rect = rect.shrink2(vec2(4.0, 1.0));
                ui.painter()
                    .rect_filled(selected_rect, 5.0, palette.accent_faint());
            } else if response.hovered() {
                ui.painter()
                    .rect_filled(rect.shrink2(vec2(4.0, 1.0)), 5.0, palette.hover);
            }

            match row.kind {
                GraphNodeKind::Commit => {
                    if let Some(commit) = commit {
                        let chips = paint_commit_row(ui, rect, row, commit, ref_width, graph_width);
                        for chip in &chips {
                            let sense = if chip.reference.is_some() {
                                Sense::click()
                            } else {
                                Sense::hover()
                            };
                            let chip_response = ui.interact(
                                chip.rect,
                                ui.scope_id().with(("ref-chip", index, &chip.reference)),
                                sense,
                            );
                            if let Some(reference) = &chip.reference {
                                let label = icons::ref_chip_label(reference).to_owned();
                                chip_response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        true,
                                        label.clone(),
                                    )
                                });
                            } else if !chip.hidden.is_empty() {
                                let label = format!("+{}", chip.hidden.len());
                                chip_response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        true,
                                        label.clone(),
                                    )
                                });
                            }
                            if let Some(reference) = &chip.reference {
                                let icon = icons::ref_icon(reference);
                                let label = icons::ref_label(reference);
                                if chip_response.double_clicked() {
                                    match icon {
                                        Some(icons::RefIcon::Local) => {
                                            result.action =
                                                Some(GraphAction::Checkout(label.to_owned()));
                                        }
                                        Some(icons::RefIcon::Remote) => {
                                            if let Some((remote, branch)) = label.split_once('/')
                                                && branch != "HEAD"
                                            {
                                                result.action =
                                                    Some(GraphAction::CheckoutRemoteBranch {
                                                        remote: remote.to_owned(),
                                                        branch: branch.to_owned(),
                                                    });
                                            }
                                        }
                                        _ => {}
                                    }
                                } else if chip_response.clicked() {
                                    if icon == Some(icons::RefIcon::Remote) {
                                        if let Some((remote, branch)) = label.split_once('/')
                                            && branch != "HEAD"
                                        {
                                            result.action = Some(GraphAction::SyncRemoteBranch {
                                                remote: remote.to_owned(),
                                                branch: branch.to_owned(),
                                            });
                                        } else {
                                            result.ref_clicked = Some(reference.clone());
                                        }
                                    } else {
                                        result.ref_clicked = Some(reference.clone());
                                    }
                                }
                                let mut chip_action = None;
                                match icons::ref_icon(reference) {
                                    Some(icons::RefIcon::Tag) => {
                                        theme::context_menu(&chip_response, |ui| {
                                            menu_tag(
                                                ui,
                                                icons::ref_label(reference),
                                                &commit.id,
                                                &mut chip_action,
                                            );
                                        });
                                    }
                                    Some(icons::RefIcon::Local) => {
                                        theme::context_menu(&chip_response, |ui| {
                                            menu_branch(
                                                ui,
                                                reference,
                                                &commit.id,
                                                false,
                                                &mut chip_action,
                                            );
                                        });
                                    }
                                    Some(icons::RefIcon::Remote) => {
                                        theme::context_menu(&chip_response, |ui| {
                                            menu_branch(
                                                ui,
                                                reference,
                                                &commit.id,
                                                true,
                                                &mut chip_action,
                                            );
                                        });
                                    }
                                    Some(icons::RefIcon::Stash) | None => {
                                        theme::context_menu(&chip_response, |ui| {
                                            menu_commit(ui, commit, &mut chip_action, ai_available);
                                        });
                                    }
                                }
                                if chip_action.is_some() {
                                    result.action = chip_action;
                                }
                            } else if !chip.hidden.is_empty() {
                                let menu_id = ui.scope_id().with(("ref-overflow-menu", index));
                                let target_id = menu_id.with("target");
                                let mut interaction = HiddenRefsInteraction::default();
                                let chip_response = chip_response.on_hover_ui(|ui| {
                                    interaction =
                                        hidden_refs_hover(ui, &chip.hidden, lane_color(row.lane));
                                });
                                if interaction.clicked.is_some() {
                                    result.ref_clicked = interaction.clicked;
                                }
                                let opening = interaction.menu.is_some();
                                if let Some(reference) = interaction.menu {
                                    ui.ctx().data_mut(|data| {
                                        data.insert_temp(target_id, reference);
                                    });
                                }
                                if let Some(reference) =
                                    ui.ctx().data(|data| data.get_temp::<String>(target_id))
                                {
                                    let mut overflow_action = None;
                                    let shown = egui::Popup::from_response(&chip_response)
                                        .id(menu_id)
                                        .kind(egui::PopupKind::Menu)
                                        .open_memory(
                                            opening.then_some(egui::SetOpenCommand::Bool(true)),
                                        )
                                        .at_pointer_fixed()
                                        .style(theme::menu_style)
                                        .show(|ui| {
                                            ui.set_min_width(theme::MENU_WIDTH);
                                            hidden_ref_menu(
                                                ui,
                                                &reference,
                                                commit,
                                                &mut overflow_action,
                                                ai_available,
                                            );
                                        })
                                        .is_some();
                                    if !shown {
                                        ui.ctx().data_mut(|data| {
                                            data.remove::<String>(target_id);
                                        });
                                    }
                                    if overflow_action.is_some() {
                                        result.action = overflow_action;
                                    }
                                }
                            }
                        }
                        if response.clicked()
                            && let Some(pointer) =
                                ui.ctx().input(|input| input.pointer.interact_pos())
                            && let Some(name) = chips
                                .iter()
                                .find(|chip| chip.rect.contains(pointer))
                                .and_then(|chip| chip.reference.as_ref())
                        {
                            result.ref_clicked = Some(name.clone());
                        } else if response.clicked() {
                            result.selected_commit = Some(commit.id.clone());
                        }
                        let mut menu_action = None;
                        theme::context_menu(&response, |ui| {
                            menu_commit(ui, commit, &mut menu_action, ai_available);
                        });
                        if menu_action.is_some() {
                            result.action = menu_action;
                        }
                        let pointer_over_chip = ui
                            .ctx()
                            .input(|input| input.pointer.hover_pos())
                            .is_some_and(|pointer| {
                                chips.iter().any(|chip| chip.rect.contains(pointer))
                            });
                        if !pointer_over_chip {
                            response.on_hover_text(format!(
                                "{} <{}>\n{}",
                                commit.author_name, commit.author_email, commit.summary
                            ));
                        }
                    }
                }
                GraphNodeKind::Conflict => {
                    paint_conflict_row(ui, rect, row, ref_width, graph_width);
                    let label = row.label.clone();
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                    });
                    if response.clicked() {
                        result.action = Some(GraphAction::OpenConflicts);
                    }
                    response.on_hover_text("Resolve merge conflicts");
                }
                GraphNodeKind::PendingChanges => {
                    paint_pending_changes_row(ui, rect, row, ref_width, graph_width);
                    let label = row.label.clone();
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone())
                    });
                    if response.clicked() {
                        result.action = Some(GraphAction::OpenPendingChanges);
                    }
                    response.on_hover_text("Review pending changes");
                }
                GraphNodeKind::Operation => {
                    paint_pseudo_row(ui, rect, row, ref_width, graph_width, palette.warning);
                    let mut menu_action = None;
                    theme::context_menu(&response, |ui| {
                        theme::menu_title(ui, format!("Operation {}", row.label));
                        if ui.button("Continue operation").clicked() {
                            menu_action = Some(GraphAction::ContinueOperation);
                            ui.close();
                        }
                        if ui.button("Skip operation").clicked() {
                            menu_action = Some(GraphAction::SkipOperation);
                            ui.close();
                        }
                        if ui.button("Abort operation").clicked() {
                            menu_action = Some(GraphAction::AbortOperation);
                            ui.close();
                        }
                    });
                    if menu_action.is_some() {
                        result.action = menu_action;
                    }
                }
                GraphNodeKind::Stash => {
                    paint_stash_row(ui, rect, row, ref_width, graph_width);
                    if response.clicked() {
                        result.stash_clicked = row
                            .commit_id
                            .strip_prefix("stash:")
                            .map(str::to_owned)
                            .or_else(|| Some(row.label.clone()));
                    }
                    if let Some(selector) = row.commit_id.strip_prefix("stash:") {
                        let mut menu_action = None;
                        theme::context_menu(&response, |ui| {
                            menu_stash(ui, selector, &mut menu_action);
                        });
                        if menu_action.is_some() {
                            result.action = menu_action;
                        }
                    }
                }
            }
        }

        if let Some(base) = base_rect {
            let graph_left = base.left() + ref_width;
            let clip = Rect::from_min_max(
                pos2(graph_left, ui.clip_rect().top()),
                pos2(graph_left + graph_width, ui.clip_rect().bottom()),
            )
            .intersect(ui.clip_rect());
            let painter = ui.painter().with_clip_rect(clip);
            let draw_start = row_start.saturating_sub(1);
            let draw_end = (row_end + 1).min(layout.rows.len());
            for index in draw_start..draw_end {
                let Some(row) = layout.rows.get(index) else {
                    continue;
                };
                if row.kind == GraphNodeKind::Operation {
                    continue;
                }
                let top = base.top() + (index as f32 - row_start as f32) * ROW_HEIGHT;
                let rect =
                    Rect::from_min_size(pos2(graph_left, top), vec2(graph_width, base.height()));
                let prev_row = index.checked_sub(1).and_then(|prev| layout.rows.get(prev));
                let has_next = index + 1 < layout.rows.len();
                draw_graph_row(
                    &painter,
                    rect,
                    row,
                    prev_row,
                    has_next,
                    lane_width,
                    interaction.pan_x,
                );
            }
        }

        result
    }
}

fn menu_commit(
    ui: &mut egui::Ui,
    commit: &Commit,
    action: &mut Option<GraphAction>,
    ai_available: bool,
) {
    theme::menu_title(ui, format!("Commit {}", commit.short_id));
    if ai_available
        && ui
            .add(egui::Button::new((icons::agent_icon(16.0), "Review with AI")).gap(6.0))
            .clicked()
    {
        *action = Some(GraphAction::ReviewWithAi(commit.id.clone()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Checkout").clicked() {
        *action = Some(GraphAction::Checkout(commit.id.clone()));
        ui.close();
    }
    if ui.button("Cherry-pick…").clicked() {
        *action = Some(GraphAction::CherryPick(commit.id.clone()));
        ui.close();
    }
    if ui.button("Revert").clicked() {
        *action = Some(GraphAction::Revert(commit.id.clone()));
        ui.close();
    }
    if ui.button("Rebase onto this commit").clicked() {
        *action = Some(GraphAction::RebaseNonInteractive(commit.id.clone()));
        ui.close();
    }
    if ui.button("Interactive rebase…").clicked() {
        *action = Some(GraphAction::RebaseInteractive(commit.id.clone()));
        ui.close();
    }
    if ui.button("Reset…").clicked() {
        *action = Some(GraphAction::Reset(commit.id.clone()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Create branch here…").clicked() {
        *action = Some(GraphAction::CreateBranch(commit.id.clone()));
        ui.close();
    }
    if ui.button("Create tag here…").clicked() {
        *action = Some(GraphAction::CreateTag(commit.id.clone()));
        ui.close();
    }
    if ui.button("Create worktree here…").clicked() {
        *action = Some(GraphAction::CreateWorktree(commit.id.clone()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Copy hash").clicked() {
        *action = Some(GraphAction::CopyHash(commit.id.clone()));
        ui.close();
    }
    for reference in &commit.refs {
        if ui.button(format!("Checkout {reference}")).clicked() {
            *action = Some(GraphAction::Checkout(reference.clone()));
            ui.close();
        }
    }
}

fn menu_tag(ui: &mut egui::Ui, name: &str, target: &str, action: &mut Option<GraphAction>) {
    theme::menu_title(ui, format!("Tag {name}"));
    if ui.button("Checkout").clicked() {
        *action = Some(GraphAction::Checkout(name.to_owned()));
        ui.close();
    }
    if ui.button("Create branch here…").clicked() {
        *action = Some(GraphAction::CreateBranch(target.to_owned()));
        ui.close();
    }
    if ui.button("Create tag here…").clicked() {
        *action = Some(GraphAction::CreateTag(target.to_owned()));
        ui.close();
    }
    if ui.button("Cherry-pick…").clicked() {
        *action = Some(GraphAction::CherryPick(target.to_owned()));
        ui.close();
    }
    if ui.button("Rebase onto this tag").clicked() {
        *action = Some(GraphAction::RebaseNonInteractive(target.to_owned()));
        ui.close();
    }
    if ui.button("Interactive rebase…").clicked() {
        *action = Some(GraphAction::RebaseInteractive(target.to_owned()));
        ui.close();
    }
    if ui.button("Reset…").clicked() {
        *action = Some(GraphAction::Reset(target.to_owned()));
        ui.close();
    }
    if ui.button("Create worktree here…").clicked() {
        *action = Some(GraphAction::CreateWorktree(target.to_owned()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Copy tag name").clicked() {
        *action = Some(GraphAction::CopyName(name.to_owned()));
        ui.close();
    }
    if ui.button("Delete tag").clicked() {
        *action = Some(GraphAction::DeleteTag(name.to_owned()));
        ui.close();
    }
}

fn menu_stash(ui: &mut egui::Ui, selector: &str, action: &mut Option<GraphAction>) {
    theme::menu_title(ui, format!("Stash {selector}"));
    if ui.button("Apply").clicked() {
        *action = Some(GraphAction::StashApply(selector.to_owned()));
        ui.close();
    }
    if ui.button("Pop").clicked() {
        *action = Some(GraphAction::StashPop(selector.to_owned()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Delete stash…").clicked() {
        *action = Some(GraphAction::StashDelete(selector.to_owned()));
        ui.close();
    }
}

fn menu_branch(
    ui: &mut egui::Ui,
    reference: &str,
    target: &str,
    remote: bool,
    action: &mut Option<GraphAction>,
) {
    let name = icons::ref_label(reference);
    theme::menu_title(ui, format!("Branch {name}"));
    if ui.button("Checkout").clicked() {
        *action = Some(GraphAction::Checkout(name.to_owned()));
        ui.close();
    }
    if ui.button("Merge into current branch").clicked() {
        *action = Some(GraphAction::MergeBranch(name.to_owned()));
        ui.close();
    }
    if ui.button("Rebase onto this branch").clicked() {
        *action = Some(GraphAction::RebaseNonInteractive(name.to_owned()));
        ui.close();
    }
    if ui.button("Interactive rebase…").clicked() {
        *action = Some(GraphAction::RebaseInteractive(name.to_owned()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Create branch here…").clicked() {
        *action = Some(GraphAction::CreateBranch(target.to_owned()));
        ui.close();
    }
    if ui.button("Create tag here…").clicked() {
        *action = Some(GraphAction::CreateTag(target.to_owned()));
        ui.close();
    }
    if ui.button("Cherry-pick…").clicked() {
        *action = Some(GraphAction::CherryPick(target.to_owned()));
        ui.close();
    }
    if ui.button("Reset…").clicked() {
        *action = Some(GraphAction::Reset(target.to_owned()));
        ui.close();
    }
    if ui.button("Create worktree…").clicked() {
        *action = Some(GraphAction::CreateWorktree(name.to_owned()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Copy branch name").clicked() {
        *action = Some(GraphAction::CopyName(name.to_owned()));
        ui.close();
    }
    if ui.button("Compare with this branch").clicked() {
        *action = Some(GraphAction::CompareWithBranch(name.to_owned()));
        ui.close();
    }
    let rename_label = if remote {
        "Rename remote branch…"
    } else {
        "Rename branch…"
    };
    if ui.button(rename_label).clicked() {
        *action = Some(GraphAction::RenameBranch {
            name: name.to_owned(),
            remote,
        });
        ui.close();
    }
    let delete_label = if remote {
        "Delete remote branch"
    } else {
        "Delete branch"
    };
    if ui.button(delete_label).clicked() {
        *action = Some(GraphAction::DeleteBranch {
            name: name.to_owned(),
            remote,
        });
        ui.close();
    }
}

fn reference_icon_width(reference: &str) -> f32 {
    if icons::ref_icon(reference).is_some() {
        REF_ICON_SIZE + REF_ICON_GAP
    } else {
        0.0
    }
}

fn reference_chip_width(ctx: &egui::Context, reference: &str) -> f32 {
    let galley = ctx.fonts_mut(|fonts| {
        fonts.layout_no_wrap(
            icons::ref_chip_label(reference).to_owned(),
            FontId::proportional(REF_CHIP_FONT_SIZE),
            Color32::WHITE,
        )
    });
    galley.size().x + 16.0 + reference_icon_width(reference)
}

fn overflow_chip_width(ctx: &egui::Context, hidden: usize) -> f32 {
    let galley = ctx.fonts_mut(|fonts| {
        fonts.layout_no_wrap(
            format!("+{hidden}"),
            FontId::proportional(REF_CHIP_FONT_SIZE),
            Color32::WHITE,
        )
    });
    galley.size().x + 16.0
}

fn reference_galley(
    ctx: &egui::Context,
    reference: &str,
    color: Color32,
    max_text_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        icons::ref_chip_label(reference),
        0.0,
        egui::TextFormat {
            font_id: FontId::proportional(REF_CHIP_FONT_SIZE),
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_text_width);
    ctx.fonts_mut(|fonts| fonts.layout_job(job))
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ChipPlan {
    full: usize,
    ellipsized_width: Option<f32>,
    hidden: usize,
}

fn plan_chips(widths: &[f32], content_width: f32, overflow_width: f32) -> ChipPlan {
    let mut prefix = Vec::with_capacity(widths.len() + 1);
    prefix.push(0.0);
    for (index, width) in widths.iter().enumerate() {
        let gap = if index == 0 { 0.0 } else { REF_CHIP_GAP };
        prefix.push(prefix[index] + gap + width);
    }

    let max_full = (0..widths.len())
        .take_while(|index| prefix[index + 1] <= content_width)
        .count();

    for full in (0..=max_full).rev() {
        let used = prefix[full];
        let remaining = widths.len() - full;
        if remaining == 0 {
            return ChipPlan {
                full,
                ellipsized_width: None,
                hidden: 0,
            };
        }

        let gap = if full == 0 { 0.0 } else { REF_CHIP_GAP };
        let space = content_width - used - gap;
        if remaining == 1 {
            if space >= REF_CHIP_MIN_WIDTH {
                return ChipPlan {
                    full,
                    ellipsized_width: Some(space),
                    hidden: 0,
                };
            }
            if space >= overflow_width {
                return ChipPlan {
                    full,
                    ellipsized_width: None,
                    hidden: 1,
                };
            }
            continue;
        }

        let ellipsized_space = space - REF_CHIP_GAP - overflow_width;
        if ellipsized_space >= REF_CHIP_MIN_WIDTH {
            return ChipPlan {
                full,
                ellipsized_width: Some(ellipsized_space),
                hidden: remaining - 1,
            };
        }
        if space >= overflow_width {
            return ChipPlan {
                full,
                ellipsized_width: None,
                hidden: remaining,
            };
        }
    }

    ChipPlan {
        full: max_full,
        ellipsized_width: None,
        hidden: widths.len() - max_full,
    }
}

#[derive(Default)]
struct HiddenRefsInteraction {
    clicked: Option<String>,
    menu: Option<String>,
}

fn hidden_refs_hover(
    ui: &mut egui::Ui,
    hidden: &[String],
    color: Color32,
) -> HiddenRefsInteraction {
    let mut interaction = HiddenRefsInteraction::default();
    ui.spacing_mut().item_spacing.y = 4.0;
    for reference in hidden {
        let width = reference_chip_width(ui.ctx(), reference);
        let (rect, response) = ui.allocate_exact_size(vec2(width, REF_CHIP_HEIGHT), Sense::click());
        let label = icons::ref_chip_label(reference).to_owned();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
        paint_reference_chip(
            ui.ctx(),
            ui.painter(),
            reference,
            rect,
            color,
            icons::is_current_branch(reference),
            false,
        );
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            interaction.clicked = Some(reference.clone());
        }
        if response.secondary_clicked() {
            interaction.menu = Some(reference.clone());
        }
    }
    interaction
}

fn hidden_ref_menu(
    ui: &mut egui::Ui,
    reference: &str,
    commit: &Commit,
    action: &mut Option<GraphAction>,
    ai_available: bool,
) {
    match icons::ref_icon(reference) {
        Some(icons::RefIcon::Tag) => {
            menu_tag(ui, icons::ref_label(reference), &commit.id, action);
        }
        Some(icons::RefIcon::Local) => {
            menu_branch(ui, reference, &commit.id, false, action);
        }
        Some(icons::RefIcon::Remote) => {
            menu_branch(ui, reference, &commit.id, true, action);
        }
        Some(icons::RefIcon::Stash) | None => {
            menu_commit(ui, commit, action, ai_available);
        }
    }
}

fn ref_column_width(ctx: &egui::Context, layout: &GraphLayout) -> f32 {
    layout
        .rows
        .iter()
        .map(|row| {
            let mut width = 0.0;
            for (index, reference) in row.refs.iter().enumerate() {
                if index > 0 {
                    width += REF_CHIP_GAP;
                }
                width += reference_chip_width(ctx, reference);
            }
            if width > 0.0 {
                width + REF_COLUMN_PADDING * 2.0
            } else {
                0.0
            }
        })
        .fold(0.0_f32, f32::max)
        .min(REF_COLUMN_MAX)
}

struct PaintedChip {
    rect: Rect,
    reference: Option<String>,
    hidden: Vec<String>,
}

fn paint_reference_chip(
    ctx: &egui::Context,
    painter: &egui::Painter,
    reference: &str,
    chip_rect: Rect,
    color: Color32,
    is_current: bool,
    elide: bool,
) {
    let fill = if is_current { 0.28 } else { 0.16 };
    painter.rect_filled(chip_rect, 8.0, color.gamma_multiply(fill));
    if is_current {
        painter.rect_stroke(
            chip_rect,
            8.0,
            Stroke::new(1.0, color),
            egui::StrokeKind::Inside,
        );
    }
    let mut text_left = chip_rect.min.x + 8.0;
    if let Some(kind) = icons::ref_icon(reference) {
        let icon_rect = Rect::from_center_size(
            pos2(text_left + REF_ICON_SIZE / 2.0, chip_rect.center().y),
            vec2(REF_ICON_SIZE, REF_ICON_SIZE),
        );
        icons::paint_ref(painter, icon_rect, kind, color);
        text_left += REF_ICON_SIZE + REF_ICON_GAP;
    }
    let galley = if elide {
        let max_text_width = (chip_rect.right() - 8.0 - text_left).max(0.0);
        reference_galley(ctx, reference, color, max_text_width)
    } else {
        ctx.fonts_mut(|fonts| {
            fonts.layout_no_wrap(
                icons::ref_chip_label(reference).to_owned(),
                FontId::proportional(REF_CHIP_FONT_SIZE),
                color,
            )
        })
    };
    painter.galley(
        pos2(text_left, chip_rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_commit_row(
    ui: &mut egui::Ui,
    rect: Rect,
    row: &GraphRow,
    commit: &Commit,
    ref_width: f32,
    graph_width: f32,
) -> Vec<PaintedChip> {
    let painter = ui.painter();
    let palette = theme::active_palette(ui);
    let chip_color = lane_color(row.lane);

    let mut chips = Vec::new();
    let content_right = rect.left() + ref_width - REF_COLUMN_PADDING;
    let mut chip_left = rect.left() + REF_COLUMN_PADDING;
    let chip_top = rect.center().y - REF_CHIP_HEIGHT / 2.0;

    if !row.refs.is_empty() {
        let widths: Vec<f32> = row
            .refs
            .iter()
            .map(|reference| reference_chip_width(ui.ctx(), reference))
            .collect();
        let overflow_width = overflow_chip_width(ui.ctx(), row.refs.len());
        let plan = plan_chips(&widths, content_right - chip_left, overflow_width);

        for (index, reference) in row.refs.iter().take(plan.full).enumerate() {
            let chip_rect = Rect::from_min_size(
                pos2(chip_left, chip_top),
                vec2(widths[index], REF_CHIP_HEIGHT),
            );
            paint_reference_chip(
                ui.ctx(),
                painter,
                reference,
                chip_rect,
                chip_color,
                icons::is_current_branch(reference),
                false,
            );
            chips.push(PaintedChip {
                rect: chip_rect,
                reference: Some(reference.clone()),
                hidden: Vec::new(),
            });
            chip_left = chip_rect.right() + REF_CHIP_GAP;
        }

        if let Some(width) = plan.ellipsized_width {
            let reference = &row.refs[plan.full];
            let chip_rect =
                Rect::from_min_size(pos2(chip_left, chip_top), vec2(width, REF_CHIP_HEIGHT));
            paint_reference_chip(
                ui.ctx(),
                painter,
                reference,
                chip_rect,
                chip_color,
                icons::is_current_branch(reference),
                true,
            );
            chips.push(PaintedChip {
                rect: chip_rect,
                reference: Some(reference.clone()),
                hidden: Vec::new(),
            });
            chip_left = chip_rect.right() + REF_CHIP_GAP;
        }

        if plan.hidden > 0 {
            let hidden_start = plan.full + usize::from(plan.ellipsized_width.is_some());
            let hidden = &row.refs[hidden_start..];
            let width = overflow_chip_width(ui.ctx(), plan.hidden);
            let chip_rect =
                Rect::from_min_size(pos2(chip_left, chip_top), vec2(width, REF_CHIP_HEIGHT));
            if chip_rect.right() <= content_right {
                painter.rect_filled(chip_rect, 8.0, palette.hover);
                painter.text(
                    chip_rect.center(),
                    Align2::CENTER_CENTER,
                    format!("+{}", plan.hidden),
                    FontId::proportional(REF_CHIP_FONT_SIZE),
                    palette.text_muted,
                );
                chips.push(PaintedChip {
                    rect: chip_rect,
                    reference: None,
                    hidden: hidden.to_vec(),
                });
            }
        }
    }

    let graph_left = rect.left() + ref_width;
    let content_left = graph_left + graph_width + 4.0;
    let avatar_center = pos2(content_left + 9.0, rect.center().y);
    let avatar_color = icons::avatar_color(&commit.author_name);
    painter.circle_filled(avatar_center, 8.5, avatar_color.gamma_multiply(0.85));
    painter.text(
        avatar_center,
        Align2::CENTER_CENTER,
        icons::initials(&commit.author_name),
        FontId::proportional(8.5),
        Color32::from_rgb(16, 18, 22),
    );

    let summary_left = content_left + 24.0;
    let summary_clip = Rect::from_min_max(
        pos2(summary_left, rect.top()),
        pos2(rect.right() - 4.0, rect.bottom()),
    );
    let painter = painter.with_clip_rect(summary_clip);
    painter.text(
        pos2(summary_left, rect.center().y),
        Align2::LEFT_CENTER,
        &commit.summary,
        FontId::proportional(12.5),
        palette.text,
    );

    chips
}

fn paint_pseudo_row(
    ui: &mut egui::Ui,
    rect: Rect,
    row: &GraphRow,
    ref_width: f32,
    graph_width: f32,
    color: Color32,
) {
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, color.gamma_multiply(0.08));

    let graph_left = rect.left() + ref_width;
    let content_left = graph_left + graph_width + 4.0;
    let icon_center = pos2(content_left + 9.0, rect.center().y);
    painter.circle_stroke(icon_center, 6.0, Stroke::new(2.0, color));
    painter.circle_filled(icon_center, 2.0, color);
    let text_clip = Rect::from_min_max(
        pos2(content_left + 24.0, rect.top()),
        pos2(rect.right() - 4.0, rect.bottom()),
    );
    painter.with_clip_rect(text_clip).text(
        pos2(content_left + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        &row.label,
        FontId::monospace(12.0),
        color,
    );
}

fn paint_conflict_row(
    ui: &mut egui::Ui,
    rect: Rect,
    row: &GraphRow,
    ref_width: f32,
    graph_width: f32,
) {
    let palette = theme::active_palette(ui);
    let color = palette.danger;
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, color.gamma_multiply(0.08));

    let graph_left = rect.left() + ref_width;
    let content_left = graph_left + graph_width + 4.0;
    let icon_center = pos2(content_left + 9.0, rect.center().y);
    painter.circle_stroke(icon_center, 7.0, Stroke::new(1.6, color));
    painter.text(
        icon_center,
        Align2::CENTER_CENTER,
        "!",
        FontId::proportional(10.0),
        color,
    );
    let text_clip = Rect::from_min_max(
        pos2(content_left + 24.0, rect.top()),
        pos2(rect.right() - 4.0, rect.bottom()),
    );
    painter.with_clip_rect(text_clip).text(
        pos2(content_left + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        &row.label,
        FontId::monospace(12.0),
        color,
    );
}

fn paint_pending_changes_row(
    ui: &mut egui::Ui,
    rect: Rect,
    row: &GraphRow,
    ref_width: f32,
    graph_width: f32,
) {
    let palette = theme::active_palette(ui);
    let color = palette.warning;
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, color.gamma_multiply(0.08));

    let graph_left = rect.left() + ref_width;
    let content_left = graph_left + graph_width + 4.0;
    let icon_center = pos2(content_left + 9.0, rect.center().y);
    painter.circle_stroke(icon_center, 7.0, Stroke::new(1.6, color));
    painter.circle_filled(icon_center, 2.4, color);
    let text_clip = Rect::from_min_max(
        pos2(content_left + 24.0, rect.top()),
        pos2(rect.right() - 4.0, rect.bottom()),
    );
    painter.with_clip_rect(text_clip).text(
        pos2(content_left + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        &row.label,
        FontId::monospace(12.0),
        color,
    );
}

fn paint_stash_row(
    ui: &mut egui::Ui,
    rect: Rect,
    row: &GraphRow,
    ref_width: f32,
    graph_width: f32,
) {
    let painter = ui.painter();
    let palette = theme::active_palette(ui);
    let color = palette.danger;
    painter.rect_filled(rect, 2.0, color.gamma_multiply(0.08));

    let graph_left = rect.left() + ref_width;
    let content_left = graph_left + graph_width + 4.0;
    let icon_center = pos2(content_left + 9.0, rect.center().y);
    painter.rect_stroke(
        Rect::from_center_size(icon_center, vec2(10.0, 10.0)),
        2.0,
        Stroke::new(1.6, color),
        egui::StrokeKind::Inside,
    );
    let text_clip = Rect::from_min_max(
        pos2(content_left + 24.0, rect.top()),
        pos2(rect.right() - 4.0, rect.bottom()),
    );
    painter.with_clip_rect(text_clip).text(
        pos2(content_left + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        &row.label,
        FontId::monospace(12.0),
        color,
    );
}

fn lanes_entered_from_above(prev_row: Option<&GraphRow>, lane_count: usize) -> Vec<bool> {
    let mut entered = vec![false; lane_count];
    if let Some(prev) = prev_row {
        for &parent_lane in &prev.parents {
            if parent_lane != prev.lane
                && let Some(slot) = entered.get_mut(parent_lane)
            {
                *slot = true;
            }
        }
    }
    entered
}

fn lanes_continuing_from_above(prev_row: Option<&GraphRow>, lane_count: usize) -> Vec<bool> {
    let mut continuing = vec![false; lane_count];
    if let Some(prev) = prev_row {
        for (lane, flag) in continuing.iter_mut().enumerate() {
            if lane == prev.lane {
                if prev.parents.contains(&lane) {
                    *flag = true;
                }
            } else if prev
                .lanes_above
                .get(lane)
                .and_then(Option::as_ref)
                .is_some()
            {
                *flag = true;
            }
        }
    }
    continuing
}

fn draw_graph_row(
    painter: &egui::Painter,
    rect: Rect,
    row: &GraphRow,
    prev_row: Option<&GraphRow>,
    has_next: bool,
    lane_width: f32,
    pan_x: f32,
) {
    let lane_x = |lane: usize| rect.left() + pan_x + lane_width * (lane as f32 + 0.5);
    let center = rect.center();
    let node = pos2(lane_x(row.lane), center.y);
    let top = rect.top();
    let bottom = rect.bottom();
    let next_center_y = center.y + ROW_HEIGHT;
    let entered = lanes_entered_from_above(prev_row, row.lanes_above.len());
    let continuing = lanes_continuing_from_above(prev_row, row.lanes_above.len());
    let spline_only = |lane: usize| {
        entered.get(lane).copied().unwrap_or(false)
            && !continuing.get(lane).copied().unwrap_or(false)
    };

    for (lane, expected) in row.lanes_above.iter().enumerate() {
        if lane == row.lane || expected.is_none() {
            continue;
        }
        let start_y = if spline_only(lane) { center.y } else { top };
        painter.line_segment(
            [pos2(lane_x(lane), start_y), pos2(lane_x(lane), bottom)],
            lane_stroke(lane),
        );
    }

    if !spline_only(row.lane)
        && row
            .lanes_above
            .get(row.lane)
            .and_then(Option::as_ref)
            .is_some()
    {
        painter.line_segment([pos2(lane_x(row.lane), top), node], lane_stroke(row.lane));
    }

    for parent_lane in &row.parents {
        let end_y = if *parent_lane != row.lane && has_next {
            next_center_y
        } else {
            bottom
        };
        paint_lane_edge(
            painter,
            node,
            pos2(lane_x(*parent_lane), end_y),
            lane_stroke(*parent_lane),
        );
    }

    if row.is_merge {
        painter.circle_stroke(
            node,
            NODE_RADIUS + 1.5,
            Stroke::new(2.2, lane_color(row.lane)),
        );
        painter.circle_filled(node, NODE_RADIUS * 0.55, lane_color(row.lane));
    } else {
        painter.circle_filled(node, NODE_RADIUS, lane_color(row.lane));
        painter.add(Shape::circle_stroke(
            node,
            NODE_RADIUS,
            Stroke::new(1.0, Color32::from_black_alpha(90)),
        ));
    }
}

fn lane_edge_points(from: Pos2, to: Pos2) -> Option<[Pos2; 4]> {
    if (from.x - to.x).abs() <= f32::EPSILON {
        return None;
    }
    let mid_y = (from.y + to.y) / 2.0;
    Some([from, pos2(from.x, mid_y), pos2(to.x, mid_y), to])
}

fn paint_lane_edge(painter: &egui::Painter, from: Pos2, to: Pos2, stroke: Stroke) {
    match lane_edge_points(from, to) {
        Some(points) => {
            painter.add(Shape::CubicBezier(CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                stroke,
            )));
        }
        None => {
            painter.line_segment([from, to], stroke);
        }
    }
}

fn lane_stroke(lane: usize) -> Stroke {
    Stroke::new(1.6, lane_color(lane))
}

fn lane_color(lane: usize) -> Color32 {
    LANE_COLORS[lane % LANE_COLORS.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    fn commit(id: &str, parents: &[&str]) -> Commit {
        Commit {
            id: id.to_owned(),
            short_id: id.chars().take(7).collect(),
            summary: id.to_owned(),
            author_name: "Test".to_owned(),
            author_email: "test@example.com".to_owned(),
            authored_at: "2026-01-01T00:00:00+00:00".to_owned(),
            parents: parents.iter().map(|parent| (*parent).to_owned()).collect(),
            refs: Vec::new(),
        }
    }

    fn stash(selector: &str, base: &str, message: &str) -> StashEntry {
        StashEntry {
            selector: selector.to_owned(),
            id: format!("id-{selector}"),
            base: base.to_owned(),
            message: message.to_owned(),
        }
    }

    #[test]
    fn lays_out_linear_history_in_one_lane() {
        let commits = vec![commit("c", &["b"]), commit("b", &["a"]), commit("a", &[])];
        let layout = GraphLayout::from_commits(&commits);

        assert_eq!(layout.lane_count, 1);
        assert_eq!(layout.rows.len(), 3);
        assert!(layout.rows.iter().all(|row| row.lane == 0));
        assert_eq!(layout.rows[0].parents, vec![0]);
        assert!(layout.rows[2].parents.is_empty());
    }

    #[test]
    fn splits_and_rejoins_on_a_merge() {
        let commits = vec![
            commit("merge", &["left", "right"]),
            commit("left", &["root"]),
            commit("right", &["root"]),
            commit("root", &[]),
        ];
        let layout = GraphLayout::from_commits(&commits);

        assert_eq!(layout.lane_count, 2);
        assert_eq!(layout.rows[0].lane, 0);
        assert_eq!(layout.rows[0].parents, vec![0, 1]);
        assert!(layout.rows[0].is_merge);
        assert_eq!(layout.rows[1].lane, 0);
        assert_eq!(layout.rows[2].lane, 1);
        assert_eq!(layout.rows[2].parents, vec![0]);
        assert_eq!(layout.rows[3].lane, 0);
        assert!(layout.rows[3].lanes_below.is_empty());
    }

    #[test]
    fn gives_disconnected_roots_independent_rows() {
        let commits = vec![commit("a", &[]), commit("b", &[])];
        let layout = GraphLayout::from_commits(&commits);

        assert_eq!(layout.lane_count, 1);
        assert!(layout.rows.iter().all(|row| row.lane == 0));
        assert!(layout.rows[0].lanes_below.is_empty());
        assert!(layout.rows[1].lanes_below.is_empty());
    }

    #[test]
    fn prefixes_the_operation_and_omits_stashes_without_a_loaded_base() {
        let commits = vec![commit("head", &[]), commit("root", &[])];
        let stashes = vec![stash("stash@{0}", "missing", "WIP fixture")];
        let layout =
            GraphLayout::from_view(&commits, Some(OperationKind::Rebase), &stashes, 0, None, 0);

        assert_eq!(layout.rows.len(), 3);
        assert_eq!(layout.rows[0].kind, GraphNodeKind::Operation);
        assert_eq!(layout.rows[0].label, "Rebase in progress");
        assert!(
            layout
                .rows
                .iter()
                .all(|row| row.kind != GraphNodeKind::Stash)
        );
        assert_eq!(layout.rows[1].kind, GraphNodeKind::Commit);
        assert_eq!(layout.rows[1].commit_id, "head");
        assert_eq!(layout.lane_count, 1);
    }

    #[test]
    fn places_the_conflict_status_directly_above_its_head() {
        let commits = vec![commit("head", &[])];
        let layout = GraphLayout::from_view(
            &commits,
            Some(OperationKind::Merge),
            &[],
            2,
            Some("head"),
            0,
        );

        assert_eq!(layout.rows.len(), 3);
        assert_eq!(layout.rows[0].kind, GraphNodeKind::Operation);
        assert_eq!(layout.rows[1].kind, GraphNodeKind::Conflict);
        assert_eq!(layout.rows[1].label, "2 merge conflicts");
        assert_eq!(layout.rows[1].lane, layout.rows[2].lane);
        assert_eq!(layout.rows[1].parents, vec![layout.rows[2].lane]);
        assert_eq!(layout.rows[2].kind, GraphNodeKind::Commit);
    }

    #[test]
    fn places_pending_changes_directly_above_their_head() {
        let commits = vec![commit("head", &[])];
        let layout = GraphLayout::from_view(&commits, None, &[], 0, Some("head"), 2);

        assert_eq!(layout.rows.len(), 2);
        assert_eq!(layout.rows[0].kind, GraphNodeKind::PendingChanges);
        assert_eq!(layout.rows[0].label, "2 pending changes");
        assert_eq!(layout.rows[0].lane, layout.rows[1].lane);
        assert_eq!(layout.rows[0].parents, vec![layout.rows[1].lane]);
        assert_eq!(layout.rows[1].kind, GraphNodeKind::Commit);
    }

    #[test]
    fn omits_pending_changes_when_the_worktree_is_clean() {
        let commits = vec![commit("head", &[])];
        let layout = GraphLayout::from_view(&commits, None, &[], 0, Some("head"), 0);

        assert_eq!(layout.rows.len(), 1);
        assert_eq!(layout.rows[0].kind, GraphNodeKind::Commit);
    }

    #[test]
    fn places_pending_changes_above_conflicts() {
        let commits = vec![commit("head", &[])];
        let layout = GraphLayout::from_view(
            &commits,
            Some(OperationKind::Merge),
            &[],
            1,
            Some("head"),
            1,
        );

        assert_eq!(layout.rows.len(), 4);
        assert_eq!(layout.rows[0].kind, GraphNodeKind::Operation);
        assert_eq!(layout.rows[1].kind, GraphNodeKind::PendingChanges);
        assert_eq!(layout.rows[1].label, "1 pending change");
        assert_eq!(layout.rows[2].kind, GraphNodeKind::Conflict);
        assert_eq!(layout.rows[3].kind, GraphNodeKind::Commit);
    }

    #[test]
    fn clicking_the_pending_changes_row_opens_the_detail_panel() {
        use egui_kittest::{Harness, kittest::Queryable};

        let commits = vec![commit("head", &[])];
        let layout = GraphLayout::from_view(&commits, None, &[], 0, Some("head"), 1);
        let mut harness = Harness::builder()
            .with_size([800.0, 300.0])
            .with_step_dt(0.05)
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                    let response = CommitGraph::show_rows(
                        ui,
                        &layout,
                        &commits,
                        None,
                        None,
                        0..layout.rows.len(),
                        &mut state.0,
                    );
                    if response.action.is_some() {
                        state.1 = response.action;
                    }
                },
                (GraphInteraction::default(), None),
            );
        harness.run();

        harness.get_by_label("1 pending change").click();
        harness.run();

        assert_eq!(harness.state().1, Some(GraphAction::OpenPendingChanges));
    }

    #[test]
    fn clicking_the_conflict_row_opens_the_resolver() {
        use egui_kittest::{Harness, kittest::Queryable};

        let commits = vec![commit("head", &[])];
        let layout = GraphLayout::from_view(
            &commits,
            Some(OperationKind::Merge),
            &[],
            1,
            Some("head"),
            0,
        );
        let mut harness = Harness::builder()
            .with_size([800.0, 300.0])
            .with_step_dt(0.05)
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                    let response = CommitGraph::show_rows(
                        ui,
                        &layout,
                        &commits,
                        None,
                        None,
                        0..layout.rows.len(),
                        &mut state.0,
                    );
                    if response.action.is_some() {
                        state.1 = response.action;
                    }
                },
                (GraphInteraction::default(), None),
            );
        harness.run();

        harness.get_by_label("1 merge conflict").click();
        harness.run();

        assert_eq!(harness.state().1, Some(GraphAction::OpenConflicts));
    }

    #[test]
    fn joins_a_stash_to_its_originating_commit() {
        let commits = vec![
            commit("head", &["base"]),
            commit("base", &["root"]),
            commit("root", &[]),
        ];
        let stashes = vec![stash("stash@{0}", "base", "WIP fixture")];
        let layout = GraphLayout::from_view(&commits, None, &stashes, 0, None, 0);

        assert_eq!(layout.rows.len(), 4);
        assert_eq!(layout.rows[0].kind, GraphNodeKind::Commit);
        assert_eq!(layout.rows[1].kind, GraphNodeKind::Stash);
        assert_eq!(layout.rows[1].commit_id, "stash:stash@{0}");
        assert_eq!(layout.rows[1].parents, vec![0]);
        assert_eq!(layout.rows[2].kind, GraphNodeKind::Commit);
        assert_eq!(layout.rows[2].commit_id, "base");
        assert_eq!(layout.lane_count, 2);
    }

    #[test]
    fn places_a_stash_directly_above_its_base_when_nothing_else_uses_the_lane() {
        let commits = vec![commit("head", &[])];
        let stashes = vec![stash("stash@{0}", "head", "WIP fixture")];
        let layout = GraphLayout::from_view(&commits, None, &stashes, 0, None, 0);

        assert_eq!(layout.rows.len(), 2);
        assert_eq!(layout.rows[0].kind, GraphNodeKind::Stash);
        assert_eq!(layout.rows[0].lane, 0);
        assert_eq!(layout.rows[0].parents, vec![0]);
        assert_eq!(layout.rows[1].kind, GraphNodeKind::Commit);
        assert_eq!(layout.rows[1].lane, 0);
        assert_eq!(layout.lane_count, 1);
    }

    #[test]
    fn branch_chip_opens_a_context_menu_on_right_click() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut head = commit("head", &[]);
        head.refs = vec!["HEAD -> main".to_owned()];
        let commits = vec![head];
        let layout = GraphLayout::from_commits(&commits);
        let mut harness = Harness::builder()
            .with_size([800.0, 300.0])
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>)| {
                    state.1 = Some(ui.cursor().min);
                    let _ = CommitGraph::show_rows(
                        ui,
                        &layout,
                        &commits,
                        None,
                        None,
                        0..layout.rows.len(),
                        &mut state.0,
                    );
                },
                (GraphInteraction::default(), None),
            );
        harness.run();

        let start = harness.state().1.expect("row start");
        let pos = start + vec2(12.0, ROW_HEIGHT / 2.0);
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
        harness.run();

        assert!(harness.query_by_label("Copy branch name").is_some());
        assert!(harness.query_by_label("Rebase onto this branch").is_some());
        assert!(harness.query_by_label("Interactive rebase…").is_some());
    }

    #[test]
    fn stash_row_opens_a_context_menu_on_right_click() {
        use egui_kittest::{Harness, kittest::Queryable};

        let commits = vec![commit("head", &[])];
        let stashes = vec![stash("stash@{0}", "head", "WIP fixture")];
        let layout = GraphLayout::from_view(&commits, None, &stashes, 0, None, 0);
        let mut harness = Harness::builder()
            .with_size([800.0, 300.0])
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (GraphInteraction, Option<egui::Pos2>)| {
                    state.1 = Some(ui.cursor().min);
                    let _ = CommitGraph::show_rows(
                        ui,
                        &layout,
                        &commits,
                        None,
                        None,
                        0..layout.rows.len(),
                        &mut state.0,
                    );
                },
                (GraphInteraction::default(), None),
            );
        harness.run();

        let start = harness.state().1.expect("row start");
        let pos = start + vec2(12.0, ROW_HEIGHT / 2.0);
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
        harness.run();

        assert!(harness.query_by_label("Apply").is_some());
        assert!(harness.query_by_label("Pop").is_some());
        assert!(harness.query_by_label("Delete stash…").is_some());
    }

    #[test]
    fn stash_context_menu_applies_the_stash() {
        use egui_kittest::{Harness, kittest::Queryable};

        let commits = vec![commit("head", &[])];
        let stashes = vec![stash("stash@{0}", "head", "WIP fixture")];
        let layout = GraphLayout::from_view(&commits, None, &stashes, 0, None, 0);
        let mut harness =
            Harness::builder()
                .with_size([800.0, 300.0])
                .with_step_dt(0.05)
                .allow_missing_glyphs()
                .build_ui_state(
                    move |ui,
                          state: &mut (
                        GraphInteraction,
                        Option<egui::Pos2>,
                        Option<GraphAction>,
                    )| {
                        state.1 = Some(ui.cursor().min);
                        let response = CommitGraph::show_rows(
                            ui,
                            &layout,
                            &commits,
                            None,
                            None,
                            0..layout.rows.len(),
                            &mut state.0,
                        );
                        if response.action.is_some() {
                            state.2 = response.action;
                        }
                    },
                    (GraphInteraction::default(), None, None),
                );
        harness.run();

        let start = harness.state().1.expect("row start");
        let pos = start + vec2(12.0, ROW_HEIGHT / 2.0);
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
        harness.run();

        harness.get_by_label("Apply").click();
        harness.run();

        assert_eq!(
            harness.state().2,
            Some(GraphAction::StashApply("stash@{0}".to_owned()))
        );
    }

    #[test]
    fn double_clicking_a_local_branch_chip_checks_it_out() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut head = commit("head", &[]);
        head.refs = vec!["HEAD -> main".to_owned()];
        let commits = vec![head];
        let layout = GraphLayout::from_commits(&commits);
        let mut harness = Harness::builder()
            .with_size([800.0, 300.0])
            .with_step_dt(0.05)
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                    let response = CommitGraph::show_rows(
                        ui,
                        &layout,
                        &commits,
                        None,
                        None,
                        0..layout.rows.len(),
                        &mut state.0,
                    );
                    if response.action.is_some() {
                        state.1 = response.action;
                    }
                },
                (GraphInteraction::default(), None),
            );
        harness.run();

        let chip = harness.get_by_label("main");
        chip.click();
        chip.click();
        harness.run();

        assert_eq!(
            harness.state().1,
            Some(GraphAction::Checkout("main".to_owned()))
        );
    }

    #[test]
    fn double_clicking_a_remote_branch_chip_checks_out_and_updates_it() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut head = commit("head", &[]);
        head.refs = vec!["origin/main".to_owned()];
        let commits = vec![head];
        let layout = GraphLayout::from_commits(&commits);
        let mut harness = Harness::builder()
            .with_size([800.0, 300.0])
            .with_step_dt(0.05)
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                    let response = CommitGraph::show_rows(
                        ui,
                        &layout,
                        &commits,
                        None,
                        None,
                        0..layout.rows.len(),
                        &mut state.0,
                    );
                    if response.action.is_some() {
                        state.1 = response.action;
                    }
                },
                (GraphInteraction::default(), None),
            );
        harness.run();

        let chip = harness.get_by_label("main");
        chip.click();
        chip.click();
        harness.run();

        assert_eq!(
            harness.state().1,
            Some(GraphAction::CheckoutRemoteBranch {
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
            })
        );
    }

    #[test]
    fn clicking_a_remote_branch_chip_syncs_its_local_branch() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut head = commit("head", &[]);
        head.refs = vec!["origin/main".to_owned()];
        let commits = vec![head];
        let layout = GraphLayout::from_commits(&commits);
        let mut harness = Harness::builder()
            .with_size([800.0, 300.0])
            .with_step_dt(0.05)
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                    let response = CommitGraph::show_rows(
                        ui,
                        &layout,
                        &commits,
                        None,
                        None,
                        0..layout.rows.len(),
                        &mut state.0,
                    );
                    if response.action.is_some() {
                        state.1 = response.action;
                    }
                },
                (GraphInteraction::default(), None),
            );
        harness.run();

        harness.get_by_label("main").click();
        harness.run();

        assert_eq!(
            harness.state().1,
            Some(GraphAction::SyncRemoteBranch {
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
            })
        );
    }

    #[test]
    fn double_clicking_a_tag_chip_does_not_check_it_out() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut head = commit("head", &[]);
        head.refs = vec!["tag: v1.0.0".to_owned()];
        let commits = vec![head];
        let layout = GraphLayout::from_commits(&commits);
        let mut harness = Harness::builder()
            .with_size([800.0, 300.0])
            .with_step_dt(0.05)
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut (GraphInteraction, Option<GraphAction>)| {
                    let response = CommitGraph::show_rows(
                        ui,
                        &layout,
                        &commits,
                        None,
                        None,
                        0..layout.rows.len(),
                        &mut state.0,
                    );
                    if response.action.is_some() {
                        state.1 = response.action;
                    }
                },
                (GraphInteraction::default(), None),
            );
        harness.run();

        let chip = harness.get_by_label("v1.0.0");
        chip.click();
        chip.click();
        harness.run();

        assert_eq!(harness.state().1, None);
    }

    #[test]
    fn commit_context_menu_starts_an_ai_review() {
        use egui_kittest::{Harness, kittest::Queryable};

        let commits = vec![commit("head", &[])];
        let layout = GraphLayout::from_commits(&commits);
        let mut harness =
            Harness::builder()
                .with_size([800.0, 300.0])
                .allow_missing_glyphs()
                .build_ui_state(
                    move |ui,
                          state: &mut (
                        GraphInteraction,
                        Option<egui::Pos2>,
                        Option<GraphAction>,
                    )| {
                        state.1 = Some(ui.cursor().min);
                        let response = CommitGraph::show_rows(
                            ui,
                            &layout,
                            &commits,
                            None,
                            None,
                            0..layout.rows.len(),
                            &mut state.0,
                        );
                        if response.action.is_some() {
                            state.2 = response.action;
                        }
                    },
                    (GraphInteraction::default(), None, None),
                );
        harness.run();

        let start = harness.state().1.expect("row start");
        let pos = start + vec2(700.0, ROW_HEIGHT / 2.0);
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
        harness.run();

        harness.get_by_label("Review with AI").click();
        harness.run();

        assert_eq!(
            harness.state().2,
            Some(GraphAction::ReviewWithAi("head".to_owned()))
        );
    }

    #[test]
    fn commit_context_menu_offers_both_rebase_modes() {
        use egui_kittest::{Harness, kittest::Queryable};

        let commits = vec![commit("head", &[])];
        let layout = GraphLayout::from_commits(&commits);
        let mut harness =
            Harness::builder()
                .with_size([800.0, 300.0])
                .allow_missing_glyphs()
                .build_ui_state(
                    move |ui,
                          state: &mut (
                        GraphInteraction,
                        Option<egui::Pos2>,
                        Option<GraphAction>,
                    )| {
                        state.1 = Some(ui.cursor().min);
                        let response = CommitGraph::show_rows(
                            ui,
                            &layout,
                            &commits,
                            None,
                            None,
                            0..layout.rows.len(),
                            &mut state.0,
                        );
                        if response.action.is_some() {
                            state.2 = response.action;
                        }
                    },
                    (GraphInteraction::default(), None, None),
                );
        harness.run();

        let start = harness.state().1.expect("row start");
        let pos = start + vec2(700.0, ROW_HEIGHT / 2.0);
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
        harness.run();

        assert!(harness.query_by_label("Rebase onto this commit").is_some());
        assert!(harness.query_by_label("Interactive rebase…").is_some());
        harness.get_by_label("Rebase onto this commit").click();
        harness.run();

        assert_eq!(
            harness.state().2,
            Some(GraphAction::RebaseNonInteractive("head".to_owned()))
        );
    }

    #[test]
    fn commit_context_menu_hides_the_ai_review_when_disabled() {
        use egui_kittest::{Harness, kittest::Queryable};

        let commits = vec![commit("head", &[])];
        let layout = GraphLayout::from_commits(&commits);
        let mut harness =
            Harness::builder()
                .with_size([800.0, 300.0])
                .allow_missing_glyphs()
                .build_ui_state(
                    move |ui,
                          state: &mut (
                        GraphInteraction,
                        Option<egui::Pos2>,
                        Option<GraphAction>,
                    )| {
                        state.1 = Some(ui.cursor().min);
                        let response = CommitGraph::show_rows(
                            ui,
                            &layout,
                            &commits,
                            None,
                            None,
                            0..layout.rows.len(),
                            &mut state.0,
                        );
                        if response.action.is_some() {
                            state.2 = response.action;
                        }
                    },
                    (
                        GraphInteraction {
                            ai_available: false,
                            ..GraphInteraction::default()
                        },
                        None,
                        None,
                    ),
                );
        harness.run();

        let start = harness.state().1.expect("row start");
        let pos = start + vec2(700.0, ROW_HEIGHT / 2.0);
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
        harness.run();

        assert!(harness.query_by_label("Checkout").is_some());
        assert!(harness.query_by_label("Review with AI").is_none());
    }

    #[test]
    fn plan_chips_ellipsizes_the_last_partial_chip_and_counts_the_rest() {
        let widths = [50.0, 120.0, 200.0, 80.0];
        let plan = plan_chips(&widths, 240.0, 22.0);

        assert_eq!(plan.full, 2);
        assert_eq!(plan.hidden, 1);
        let ellipsized = plan.ellipsized_width.expect("ellipsized chip");
        assert!(ellipsized >= REF_CHIP_MIN_WIDTH);
        assert!(ellipsized < widths[2]);
    }

    #[test]
    fn plan_chips_ellipsizes_a_single_overlong_reference() {
        let plan = plan_chips(&[500.0], 224.0, 22.0);

        assert_eq!(
            plan,
            ChipPlan {
                full: 0,
                ellipsized_width: Some(224.0),
                hidden: 0,
            }
        );
    }

    #[test]
    fn plan_chips_collapses_into_an_overflow_indicator_when_nothing_fits() {
        let plan = plan_chips(&[30.0, 30.0], 30.0, 22.0);

        assert_eq!(
            plan,
            ChipPlan {
                full: 0,
                ellipsized_width: None,
                hidden: 2,
            }
        );
    }

    #[test]
    fn overflow_hover_lists_hidden_refs_and_opens_their_context_menu() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut head = commit("head", &[]);
        head.refs = vec![
            "feature/a-very-long-branch-name-that-does-not-fit-in-the-column".to_owned(),
            "feature".to_owned(),
            "tag: v1.0.0".to_owned(),
        ];
        let commits = vec![head];
        let layout = GraphLayout::from_commits(&commits);
        let mut harness = Harness::builder()
            .with_size([800.0, 300.0])
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, state: &mut GraphInteraction| {
                    ui.style_mut().interaction.tooltip_delay = 0.0;
                    let _ = CommitGraph::show_rows(
                        ui,
                        &layout,
                        &commits,
                        None,
                        None,
                        0..layout.rows.len(),
                        state,
                    );
                },
                GraphInteraction::default(),
            );
        harness.run();

        let overflow = harness.get_by_label("+2");
        harness.hover_at(overflow.rect().center());
        harness.run();

        let pill = harness.get_by_label("feature");
        assert!(
            harness.query_by_label("v1.0.0").is_some(),
            "hidden tags should be shown as pills too"
        );

        let pos = pill.rect().center();
        harness.hover_at(pos);
        harness.run();
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
        harness.run();

        let item = harness.get_by_label("Copy branch name");
        harness.hover_at(item.rect().center());
        harness.run();
        assert!(
            harness.query_by_label("Copy branch name").is_some(),
            "the context menu should stay open while the pointer is over it"
        );
    }

    #[test]
    fn lane_edges_use_a_spline_between_lanes() {
        let from = pos2(10.0, 48.0);
        let to = pos2(46.0, 64.0);
        let points = lane_edge_points(from, to).expect("cross-lane edge");
        assert_eq!(points[0], from);
        assert_eq!(points[3], to);
        assert_eq!(points[1], pos2(10.0, 56.0));
        assert_eq!(points[2], pos2(46.0, 56.0));
        assert!(lane_edge_points(from, pos2(10.0, 64.0)).is_none());
    }

    #[test]
    fn marks_lanes_entered_by_a_cross_lane_parent() {
        let commits = vec![
            commit("merge", &["left", "right"]),
            commit("left", &["root"]),
            commit("right", &["root"]),
            commit("root", &[]),
        ];
        let layout = GraphLayout::from_commits(&commits);
        let lane_count = layout.rows[1].lanes_above.len();

        let entered = lanes_entered_from_above(Some(&layout.rows[0]), lane_count);
        assert!(!entered[0], "the first parent stays in the same lane");
        assert!(entered[1], "the second parent opens a new lane");

        let continuing = lanes_continuing_from_above(Some(&layout.rows[0]), lane_count);
        assert!(continuing[0], "the first parent continues straight down");
        assert!(!continuing[1], "the new lane only arrives as a spline");

        assert!(
            lanes_entered_from_above(None, lane_count)
                .iter()
                .all(|lane| !lane)
        );
        assert!(
            lanes_continuing_from_above(None, lane_count)
                .iter()
                .all(|lane| !lane)
        );
    }

    #[test]
    fn paints_cross_lane_splines_inside_the_graph_column() {
        let mut head = commit("merge", &["left", "right"]);
        head.refs = vec!["HEAD -> main".to_owned()];
        let commits = vec![
            head,
            commit("left", &["root"]),
            commit("right", &["root"]),
            commit("root", &[]),
        ];
        let layout = GraphLayout::from_commits(&commits);
        let ctx = egui::Context::default();
        let mut interaction = GraphInteraction::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let _ = CommitGraph::show_rows(
                ui,
                &layout,
                &commits,
                None,
                None,
                0..layout.rows.len(),
                &mut interaction,
            );
        });
        output.textures_delta.clear();

        let mut splines = 0;
        for clipped in &output.shapes {
            if let Shape::CubicBezier(bezier) = &clipped.shape {
                splines += 1;
                for point in bezier.points {
                    assert!(
                        point.x >= clipped.clip_rect.left() - 0.5,
                        "spline point {point:?} falls outside the graph clip {:?}",
                        clipped.clip_rect
                    );
                }
            }
        }
        assert!(splines > 0, "expected at least one cross-lane spline");
    }

    #[test]
    fn zoom_and_pan_are_clamped() {
        let mut interaction = GraphInteraction::default();
        for _ in 0..100 {
            interaction.zoom_by(2.0);
        }
        assert_eq!(interaction.zoom, MAX_ZOOM);
        for _ in 0..100 {
            interaction.zoom_by(0.5);
        }
        assert_eq!(interaction.zoom, MIN_ZOOM);
        interaction.pan_by(10_000.0);
        assert_eq!(interaction.pan_x, 400.0);
        interaction.reset();
        assert_eq!(interaction, GraphInteraction::default());
    }
}
