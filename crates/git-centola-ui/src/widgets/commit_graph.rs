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
    pub commit_index: Option<usize>,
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GraphLayout {
    pub rows: Vec<GraphRow>,
    pub lane_count: usize,
    pub ref_width: Option<f32>,
}

impl GraphLayout {
    pub fn measure_ref_width(&mut self, ctx: &egui::Context) {
        self.ref_width = Some(ref_column_width(ctx, self));
    }
}

mod graph;
mod interaction;
mod lanes;
mod layout;
mod menu;
mod paint;
mod refs;
#[cfg(test)]
mod tests;

pub use graph::CommitGraph;
pub use interaction::{GraphAction, GraphInteraction, GraphResponse};

use lanes::*;
use menu::*;
use paint::*;
use refs::*;
