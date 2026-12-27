use eframe::egui::{self, Align, Color32, FontId};
use similar::{ChangeTag, TextDiff};

pub use git_centola_types::DiffView;

use crate::theme;
use crate::widgets::highlight::{
    HighlightPalette, Language, append_highlighted, append_highlighted_with_background,
    language_for_path,
};
use crate::widgets::line::{LineParts, display_line, ensure_content, show_line_parts};

const DIFF_VIEW_KEY: &str = "centola.diff-view";

#[cfg(test)]
const SPLIT_SCROLL_TEST_KEY: &str = "centola.diff-split-scroll-offsets";

#[cfg(test)]
pub(crate) const UNIFIED_SCROLL_TEST_KEY: &str = "centola.diff-unified-scroll-offset";

/// The layout shared by every diff viewer in the running app, if one has been set.
pub fn shared_layout(ctx: &egui::Context) -> Option<DiffView> {
    ctx.data(|data| data.get_temp(egui::Id::unique(DIFF_VIEW_KEY)))
}

pub fn store_layout(ctx: &egui::Context, layout: DiffView) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(DIFF_VIEW_KEY), layout));
}

/// Background fill used for added lines in the active theme.
pub fn line_background_for(ui: &egui::Ui, kind: LineKind) -> Color32 {
    let base = ui.visuals().text_color();
    let dark = u32::from(base.r()) + u32::from(base.g()) + u32::from(base.b()) > 380;
    line_background(dark, kind)
}

mod counts;
mod excerpt;
mod parsing;
mod render;
#[cfg(test)]
mod tests;
mod viewer;

pub use counts::{
    ChangeCountWidths, ChangeCounts, change_count, change_count_job, change_count_job_fitted,
    change_count_widths, diff_is_binary, diff_line_counts, ellipsize_left, file_path_job_fitted,
    hunk_count, pair_hunk,
};
pub use excerpt::{
    EXCERPT_CONTEXT, excerpt_lines, new_side_line_bounds, show_code_excerpt,
    show_suggestion_targets, suggestion_target_lines,
};
pub use parsing::{DiffHunk, DiffLine, DiffSection, LineKind, parse_patch};
pub use viewer::DiffViewer;

pub(crate) use counts::is_change_kind;
pub(crate) use render::split_filler;
pub(crate) use viewer::{Side, split_row_parts};

use counts::*;
use render::*;
