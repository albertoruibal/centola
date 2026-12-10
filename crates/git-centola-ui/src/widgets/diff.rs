use eframe::egui::{self, Align, Color32, FontId};
use similar::{ChangeTag, TextDiff};

pub use git_centola_types::DiffView;

use crate::theme;
use crate::widgets::highlight::{
    HighlightPalette, Language, append_highlighted, append_highlighted_with_background,
    language_for_path,
};
use crate::widgets::line::{LineParts, ensure_content, show_line_parts};

const DIFF_VIEW_KEY: &str = "centola.diff-view";

#[cfg(test)]
const SPLIT_SCROLL_TEST_KEY: &str = "centola.diff-split-scroll-offsets";

/// The layout shared by every diff viewer in the running app, if one has been set.
pub fn shared_layout(ctx: &egui::Context) -> Option<DiffView> {
    ctx.data(|data| data.get_temp(egui::Id::unique(DIFF_VIEW_KEY)))
}

pub fn store_layout(ctx: &egui::Context, layout: DiffView) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(DIFF_VIEW_KEY), layout));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Meta,
    Hunk,
    Context,
    Add,
    Del,
    NoNewline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: String,
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffSection {
    pub meta: Vec<DiffLine>,
    pub hunks: Vec<DiffHunk>,
}

fn is_git_header(line: &str) -> bool {
    line.starts_with("diff --git ")
        || line.starts_with("index ")
        || line.starts_with("--- ")
        || line.starts_with("+++ ")
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let mut parts = rest.split(' ');
    let old = parts.next()?;
    let new = parts.next()?.strip_prefix('+')?;
    let old_start = old.split(',').next()?.parse().ok()?;
    let new_start = new.split(',').next()?.parse().ok()?;
    Some((old_start, new_start))
}

pub fn parse_patch(patch: &str) -> Vec<DiffSection> {
    let mut sections = Vec::new();
    let mut section = DiffSection::default();
    let mut hunk: Option<usize> = None;
    let mut old_no = 0u32;
    let mut new_no = 0u32;

    for raw in patch.split('\n') {
        if raw.is_empty() {
            continue;
        }

        if raw.starts_with("diff --git ") {
            if !section.meta.is_empty() || !section.hunks.is_empty() {
                sections.push(section);
            }
            section = DiffSection::default();
            hunk = None;
            continue;
        }

        if let Some((old_start, new_start)) = parse_hunk_header(raw) {
            old_no = old_start;
            new_no = new_start;
            let new_hunk = DiffHunk {
                header: raw.to_owned(),
                old_start,
                new_start,
                lines: Vec::new(),
            };
            section.hunks.push(new_hunk);
            hunk = Some(section.hunks.len() - 1);
            continue;
        }

        let Some(hunk_index) = hunk else {
            if !is_git_header(raw) {
                section.meta.push(DiffLine {
                    kind: LineKind::Meta,
                    old_no: None,
                    new_no: None,
                    text: raw.to_owned(),
                });
            }
            continue;
        };
        let current = &mut section.hunks[hunk_index];

        if raw.starts_with('\\') {
            current.lines.push(DiffLine {
                kind: LineKind::NoNewline,
                old_no: None,
                new_no: None,
                text: raw.to_owned(),
            });
        } else if let Some(text) = raw.strip_prefix('+') {
            current.lines.push(DiffLine {
                kind: LineKind::Add,
                old_no: None,
                new_no: Some(new_no),
                text: text.to_owned(),
            });
            new_no += 1;
        } else if let Some(text) = raw.strip_prefix('-') {
            current.lines.push(DiffLine {
                kind: LineKind::Del,
                old_no: Some(old_no),
                new_no: None,
                text: text.to_owned(),
            });
            old_no += 1;
        } else {
            let text = raw.strip_prefix(' ').unwrap_or(raw);
            current.lines.push(DiffLine {
                kind: LineKind::Context,
                old_no: Some(old_no),
                new_no: Some(new_no),
                text: text.to_owned(),
            });
            old_no += 1;
            new_no += 1;
        }
    }

    if !section.meta.is_empty() || !section.hunks.is_empty() {
        sections.push(section);
    }
    sections
}

/// Lines of context kept on each side of the line a comment targets.
pub const EXCERPT_CONTEXT: usize = 3;

fn excerpt_index(hunk: &DiffHunk, old_line: Option<u32>, new_line: Option<u32>) -> Option<usize> {
    new_line
        .and_then(|new| hunk.lines.iter().position(|line| line.new_no == Some(new)))
        .or_else(|| {
            old_line.and_then(|old| hunk.lines.iter().position(|line| line.old_no == Some(old)))
        })
}

/// Return the diff lines around the line a comment targets, clamped to its hunk.
pub fn excerpt_lines(
    patch: &str,
    old_line: Option<u32>,
    new_line: Option<u32>,
    context: usize,
) -> Vec<DiffLine> {
    for section in parse_patch(patch) {
        for hunk in section.hunks {
            if let Some(index) = excerpt_index(&hunk, old_line, new_line) {
                let start = index.saturating_sub(context);
                let end = (index + context + 1).min(hunk.lines.len());
                return hunk.lines[start..end].to_vec();
            }
        }
    }
    Vec::new()
}

/// Render the code around a comment's anchor line. Returns false when no line matches.
pub fn show_code_excerpt(
    ui: &mut egui::Ui,
    patch: &str,
    path: &str,
    old_line: Option<u32>,
    new_line: Option<u32>,
) -> bool {
    let lines = excerpt_lines(patch, old_line, new_line, EXCERPT_CONTEXT);
    if lines.is_empty() {
        return false;
    }
    let language = language_for_path(path);
    let palette = HighlightPalette::for_visuals(ui.visuals());
    let base = ui.visuals().text_color();
    let font = FontId::monospace(12.0);
    let code = ui.visuals().code;
    egui::Frame::new()
        .fill(code.bg_color)
        .stroke(code.stroke)
        .corner_radius(code.corner_radius)
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            for line in &lines {
                let parts = line_parts(line, Gutter::Both, language, &palette, base, &font);
                show_line_parts(ui, parts, egui::TextWrapMode::Truncate).on_hover_text(&line.text);
            }
        });
    true
}

pub fn hunk_count(sections: &[DiffSection]) -> usize {
    sections.iter().map(|section| section.hunks.len()).sum()
}

pub(crate) fn is_change_kind(kind: LineKind) -> bool {
    matches!(kind, LineKind::Add | LineKind::Del)
}

fn change_block_end(lines: &[DiffLine], start: usize) -> usize {
    let mut end = start + 1;
    while end < lines.len() {
        match lines[end].kind {
            LineKind::Add | LineKind::Del | LineKind::NoNewline => end += 1,
            _ => break,
        }
    }
    end
}

fn hunk_change_count(hunk: &DiffHunk) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < hunk.lines.len() {
        if is_change_kind(hunk.lines[index].kind) {
            count += 1;
            index = change_block_end(&hunk.lines, index);
        } else {
            index += 1;
        }
    }
    count
}

/// The number of contiguous added/removed blocks across every hunk.
pub fn change_count(sections: &[DiffSection]) -> usize {
    sections
        .iter()
        .flat_map(|section| &section.hunks)
        .map(hunk_change_count)
        .sum()
}

pub fn diff_line_counts(patch: &str) -> (u32, u32) {
    let mut additions = 0;
    let mut deletions = 0;
    for section in parse_patch(patch) {
        for hunk in &section.hunks {
            for line in &hunk.lines {
                match line.kind {
                    LineKind::Add => additions += 1,
                    LineKind::Del => deletions += 1,
                    _ => {}
                }
            }
        }
    }
    (additions, deletions)
}

pub fn diff_is_binary(patch: &str) -> bool {
    patch.contains("GIT binary patch")
        || patch.lines().any(|line| line.starts_with("Binary files "))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChangeCounts {
    pub additions: u32,
    pub deletions: u32,
    pub binary: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChangeCountWidths {
    pub additions: usize,
    pub numbers: usize,
}

pub fn change_count_widths(counts: &[ChangeCounts]) -> ChangeCountWidths {
    let additions = counts
        .iter()
        .filter(|counts| !counts.binary)
        .map(|counts| counts.additions.to_string().len())
        .max()
        .unwrap_or(0);
    let numbers = counts
        .iter()
        .map(|counts| {
            if counts.binary {
                "binary".len()
            } else {
                format!("+{:<additions$} -{}", counts.additions, counts.deletions).len()
            }
        })
        .max()
        .unwrap_or(0);
    ChangeCountWidths { additions, numbers }
}

pub fn change_count_job(
    label: &str,
    counts: ChangeCounts,
    widths: ChangeCountWidths,
    font: &egui::FontId,
    base: egui::Color32,
    additions_color: egui::Color32,
    deletions_color: egui::Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let push = |job: &mut egui::text::LayoutJob, text: &str, color: egui::Color32| {
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    };
    if counts.binary {
        let numbers = format!("{:<width$}", "binary", width = widths.numbers);
        push(&mut job, &numbers, base);
        push(&mut job, " ", base);
        push(&mut job, label, base);
        return job;
    }
    let added = format!("+{:<width$}", counts.additions, width = widths.additions);
    let deleted = format!("-{}", counts.deletions);
    let padding = widths
        .numbers
        .saturating_sub(added.len() + 1 + deleted.len());
    push(&mut job, &added, additions_color);
    push(&mut job, " ", base);
    push(&mut job, &deleted, deletions_color);
    for _ in 0..padding {
        push(&mut job, " ", base);
    }
    push(&mut job, " ", base);
    push(&mut job, label, base);
    job
}

/// Truncates text from the left, keeping the tail visible (such as the file
/// name) and prefixing an ellipsis.
pub fn ellipsize_left(text: &str, max_chars: usize) -> String {
    let len = text.chars().count();
    if len <= max_chars {
        return text.to_owned();
    }
    if max_chars == 0 {
        return String::new();
    }
    if max_chars == 1 {
        return "…".to_owned();
    }
    let tail: String = text.chars().skip(len - (max_chars - 1)).collect();
    format!("…{tail}")
}

/// Builds a change-count label whose path is left-ellipsized to fit the
/// available width. `prefix` is rendered before the path, such as a status
/// marker.
#[allow(clippy::too_many_arguments)]
pub fn change_count_job_fitted(
    ui: &mut egui::Ui,
    path: &str,
    prefix: &str,
    counts: ChangeCounts,
    widths: ChangeCountWidths,
    font: &egui::FontId,
    base: egui::Color32,
    additions_color: egui::Color32,
    deletions_color: egui::Color32,
) -> egui::text::LayoutJob {
    let char_width = ui
        .ctx()
        .fonts_mut(|fonts| fonts.glyph_width(font, '0'))
        .max(1.0);
    let padding = ui.spacing().button_padding.x * 2.0 + 4.0;
    let label_cols = ((ui.available_width() - padding).max(0.0) / char_width).floor() as usize;
    let name_cols = label_cols.saturating_sub(widths.numbers + 1 + prefix.chars().count());
    let name = ellipsize_left(path, name_cols);
    change_count_job(
        &format!("{prefix}{name}"),
        counts,
        widths,
        font,
        base,
        additions_color,
        deletions_color,
    )
}

/// Builds a status-and-path label whose path is left-ellipsized to fit the
/// available width. Matches [`change_count_job_fitted`] without the change
/// counts, for lists whose entries have no line statistics.
pub fn file_path_job_fitted(
    ui: &mut egui::Ui,
    path: &str,
    prefix: &str,
    font: &egui::FontId,
    base: egui::Color32,
) -> egui::text::LayoutJob {
    let char_width = ui
        .ctx()
        .fonts_mut(|fonts| fonts.glyph_width(font, '0'))
        .max(1.0);
    let padding = ui.spacing().button_padding.x * 2.0 + 4.0;
    let label_cols = ((ui.available_width() - padding).max(0.0) / char_width).floor() as usize;
    let name_cols = label_cols.saturating_sub(prefix.chars().count());
    let name = ellipsize_left(path, name_cols);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &format!("{prefix}{name}"),
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: base,
            ..Default::default()
        },
    );
    job
}

pub fn pair_hunk(hunk: &DiffHunk) -> Vec<(Option<DiffLine>, Option<DiffLine>)> {
    let mut rows = Vec::new();
    let lines = &hunk.lines;
    let mut index = 0;
    while index < lines.len() {
        let line = &lines[index];
        if line.kind == LineKind::Context {
            rows.push((Some(line.clone()), Some(line.clone())));
            index += 1;
            continue;
        }
        if line.kind == LineKind::NoNewline {
            index += 1;
            continue;
        }
        let mut deleted = Vec::new();
        let mut added = Vec::new();
        while index < lines.len() {
            let current = &lines[index];
            if current.kind == LineKind::NoNewline {
                index += 1;
                continue;
            }
            if current.kind != LineKind::Add && current.kind != LineKind::Del {
                break;
            }
            if current.kind == LineKind::Del {
                deleted.push(current.clone());
            } else {
                added.push(current.clone());
            }
            index += 1;
        }
        let count = deleted.len().max(added.len());
        for offset in 0..count {
            rows.push((deleted.get(offset).cloned(), added.get(offset).cloned()));
        }
    }
    rows
}

fn viewer_signature(path: &str, patch: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    patch.hash(&mut hasher);
    hasher.finish()
}

/// Persistent layout and navigation state shared by the inline and modal viewers.
#[derive(Debug, Clone)]
pub struct DiffViewer {
    pub layout: DiffView,
    pub change_index: usize,
    pending_scroll: Option<usize>,
    pending_scroll_instant: bool,
    last_signature: Option<u64>,
    split_scroll_y: f32,
}

impl Default for DiffViewer {
    fn default() -> Self {
        Self {
            layout: DiffView::Unified,
            change_index: 0,
            pending_scroll: None,
            pending_scroll_instant: false,
            last_signature: None,
            split_scroll_y: 0.0,
        }
    }
}

impl DiffViewer {
    pub fn with_layout(layout: DiffView) -> Self {
        Self {
            layout,
            ..Self::default()
        }
    }

    /// Forget the current file so the next show starts at its first diff.
    pub fn reset(&mut self) {
        self.change_index = 0;
        self.pending_scroll = None;
        self.pending_scroll_instant = false;
        self.last_signature = None;
        self.split_scroll_y = 0.0;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, patch: &str, path: &str) -> egui::Response {
        let sections = parse_patch(patch);
        let total = change_count(&sections);
        let signature = viewer_signature(path, patch);
        if self.last_signature != Some(signature) {
            self.last_signature = Some(signature);
            self.change_index = 0;
            self.pending_scroll = (total > 0).then_some(0);
            self.pending_scroll_instant = true;
            self.split_scroll_y = 0.0;
        }
        self.clamp(total);
        self.layout = match shared_layout(ui.ctx()) {
            Some(layout) => layout,
            None => {
                store_layout(ui.ctx(), self.layout);
                self.layout
            }
        };

        let mut response = ui
            .horizontal(|ui| {
                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(path).monospace()).truncate());
                    },
                    |ui| {
                        if ui
                            .selectable_label(
                                self.layout == DiffView::Split,
                                DiffView::Split.label(),
                            )
                            .clicked()
                        {
                            self.layout = DiffView::Split;
                            store_layout(ui.ctx(), self.layout);
                        }
                        if ui
                            .selectable_label(
                                self.layout == DiffView::Unified,
                                DiffView::Unified.label(),
                            )
                            .clicked()
                        {
                            self.layout = DiffView::Unified;
                            store_layout(ui.ctx(), self.layout);
                        }
                        ui.add_space(8.0);
                        let next = ui
                            .add_enabled(
                                total > 0 && self.change_index + 1 < total,
                                egui::Button::new("↓").small(),
                            )
                            .on_hover_text("Next diff");
                        if next.clicked() {
                            self.change_index =
                                (self.change_index + 1).min(total.saturating_sub(1));
                            self.pending_scroll = Some(self.change_index);
                            self.pending_scroll_instant = false;
                        }
                        ui.label(if total == 0 {
                            "diff — / 0".to_owned()
                        } else {
                            format!("diff {} / {total}", self.change_index + 1)
                        });
                        let previous = ui
                            .add_enabled(
                                total > 0 && self.change_index > 0,
                                egui::Button::new("↑").small(),
                            )
                            .on_hover_text("Previous diff");
                        if previous.clicked() {
                            self.change_index = self.change_index.saturating_sub(1);
                            self.pending_scroll = Some(self.change_index);
                            self.pending_scroll_instant = false;
                        }
                        ui.add_space(8.0);
                    },
                );
            })
            .response;

        response |= match self.layout {
            DiffView::Unified => self.show_unified(ui, &sections, path),
            DiffView::Split => self.show_split(ui, &sections, path),
        };
        response
    }

    fn clamp(&mut self, total: usize) {
        if total == 0 {
            self.change_index = 0;
        } else if self.change_index >= total {
            self.change_index = total - 1;
        }
        if self.pending_scroll.is_some_and(|index| index >= total) {
            self.pending_scroll = None;
        }
    }

    fn show_unified(
        &mut self,
        ui: &mut egui::Ui,
        sections: &[DiffSection],
        path: &str,
    ) -> egui::Response {
        let language = language_for_path(path);
        let palette = HighlightPalette::for_visuals(ui.visuals());
        let base = ui.visuals().text_color();
        let font = FontId::monospace(12.0);
        let mut change_index = 0usize;
        egui::ScrollArea::both()
            .id_salt("diff-unified")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for section in sections {
                    for line in &section.meta {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&line.text)
                                    .monospace()
                                    .color(base.gamma_multiply(0.55)),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    }
                    for hunk in &section.hunks {
                        show_unified_hunk(
                            ui,
                            hunk,
                            language,
                            &palette,
                            base,
                            &font,
                            &mut change_index,
                            &mut self.pending_scroll,
                            self.pending_scroll_instant,
                        );
                    }
                }
            });
        if self.pending_scroll.is_some() {
            self.pending_scroll = None;
        }
        ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover())
    }

    fn show_split(
        &mut self,
        ui: &mut egui::Ui,
        sections: &[DiffSection],
        path: &str,
    ) -> egui::Response {
        let language = language_for_path(path);
        let palette = HighlightPalette::for_visuals(ui.visuals());
        let base = ui.visuals().text_color();
        let font = FontId::monospace(12.0);
        let mut change_index = 0usize;
        let mut shared_scroll = self.split_scroll_y;
        let mut response = ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
        let height = ui.available_height();
        response |= ui
            .horizontal(|ui| {
                let width = (ui.available_width() - 12.0) / 2.0;
                let old = ui.allocate_ui_with_layout(
                    egui::vec2(width, height),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::both()
                            .id_salt("diff-split-old")
                            .auto_shrink([false, false])
                            .vertical_scroll_offset(shared_scroll)
                            .show(ui, |ui| {
                                change_index = 0;
                                show_split_side(
                                    ui,
                                    sections,
                                    Side::Old,
                                    language,
                                    &palette,
                                    base,
                                    &font,
                                    &mut change_index,
                                    &mut self.pending_scroll,
                                    self.pending_scroll_instant,
                                );
                            })
                    },
                );
                let old_scroll = old.inner.state.clamped_offset().y;
                if (old_scroll - shared_scroll).abs() > 0.5 {
                    shared_scroll = old_scroll;
                }
                let new = ui.allocate_ui_with_layout(
                    egui::vec2(width, height),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        egui::ScrollArea::both()
                            .id_salt("diff-split-new")
                            .auto_shrink([false, false])
                            .vertical_scroll_offset(shared_scroll)
                            .show(ui, |ui| {
                                let mut ignored_index = 0;
                                let mut ignored_scroll = None;
                                show_split_side(
                                    ui,
                                    sections,
                                    Side::New,
                                    language,
                                    &palette,
                                    base,
                                    &font,
                                    &mut ignored_index,
                                    &mut ignored_scroll,
                                    false,
                                );
                            })
                    },
                );
                let new_scroll = new.inner.state.clamped_offset().y;
                #[cfg(test)]
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        egui::Id::unique(SPLIT_SCROLL_TEST_KEY),
                        (old_scroll, new_scroll),
                    );
                });
                if (new_scroll - shared_scroll).abs() > 0.5 {
                    shared_scroll = new_scroll;
                    ui.ctx().request_repaint();
                }
            })
            .response;
        self.split_scroll_y = shared_scroll;
        if self.pending_scroll.is_some() {
            self.pending_scroll = None;
        }
        response
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Side {
    Old,
    New,
}

#[allow(clippy::too_many_arguments)]
fn show_unified_hunk(
    ui: &mut egui::Ui,
    hunk: &DiffHunk,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
    change_index: &mut usize,
    pending_scroll: &mut Option<usize>,
    instant: bool,
) {
    let mut index = 0;
    while index < hunk.lines.len() {
        let line = &hunk.lines[index];
        if is_change_kind(line.kind) {
            let start = index;
            index = change_block_end(&hunk.lines, index);
            let anchor = ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
            if *pending_scroll == Some(*change_index) {
                if instant {
                    anchor.scroll_to_me_animation(
                        Some(Align::Center),
                        egui::style::ScrollAnimation::none(),
                    );
                } else {
                    anchor.scroll_to_me(Some(Align::Center));
                }
            }
            show_change_block(ui, &hunk.lines[start..index], language, palette, base, font);
            *change_index += 1;
            continue;
        }
        let parts = line_parts(line, Gutter::Unified, language, palette, base, font);
        show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        index += 1;
    }
}

fn show_change_block(
    ui: &mut egui::Ui,
    block: &[DiffLine],
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) {
    let removed: Vec<&DiffLine> = block
        .iter()
        .filter(|line| line.kind == LineKind::Del)
        .collect();
    let added: Vec<&DiffLine> = block
        .iter()
        .filter(|line| line.kind == LineKind::Add)
        .collect();

    if removed.is_empty() || added.is_empty() {
        for line in block {
            let parts = line_parts(line, Gutter::Unified, language, palette, base, font);
            show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        }
        return;
    }

    for offset in 0..removed.len().max(added.len()) {
        if let (Some(old), Some(new)) = (removed.get(offset), added.get(offset)) {
            let old_parts = word_parts(
                old,
                old.text.as_str(),
                new.text.as_str(),
                WordSide::Removed,
                Gutter::Unified,
                language,
                palette,
                base,
                font,
            );
            show_line_parts(ui, old_parts, egui::TextWrapMode::Extend);
            let new_parts = word_parts(
                new,
                old.text.as_str(),
                new.text.as_str(),
                WordSide::Added,
                Gutter::Unified,
                language,
                palette,
                base,
                font,
            );
            show_line_parts(ui, new_parts, egui::TextWrapMode::Extend);
        } else if let Some(old) = removed.get(offset) {
            let parts = line_parts(old, Gutter::Unified, language, palette, base, font);
            show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        } else if let Some(new) = added.get(offset) {
            let parts = line_parts(new, Gutter::Unified, language, palette, base, font);
            show_line_parts(ui, parts, egui::TextWrapMode::Extend);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn show_split_side(
    ui: &mut egui::Ui,
    sections: &[DiffSection],
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
    change_index: &mut usize,
    pending_scroll: &mut Option<usize>,
    instant: bool,
) {
    for section in sections {
        for line in &section.meta {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&line.text)
                        .monospace()
                        .color(base.gamma_multiply(0.55)),
                )
                .wrap_mode(egui::TextWrapMode::Extend),
            );
        }
        for hunk in &section.hunks {
            let rows = pair_hunk(hunk);
            let mut index = 0;
            while index < rows.len() {
                if split_row_changed(&rows[index]) {
                    let anchor = ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
                    if side_is_old(side) && *pending_scroll == Some(*change_index) {
                        if instant {
                            anchor.scroll_to_me_animation(
                                Some(Align::Center),
                                egui::style::ScrollAnimation::none(),
                            );
                        } else {
                            anchor.scroll_to_me(Some(Align::Center));
                        }
                    }
                    while index < rows.len() && split_row_changed(&rows[index]) {
                        show_split_row(ui, &rows[index], side, language, palette, base, font);
                        index += 1;
                    }
                    *change_index += 1;
                } else {
                    show_split_row(ui, &rows[index], side, language, palette, base, font);
                    index += 1;
                }
            }
        }
    }
}

fn split_row_changed(row: &(Option<DiffLine>, Option<DiffLine>)) -> bool {
    row.0.as_ref().is_some_and(|line| is_change_kind(line.kind))
        || row.1.as_ref().is_some_and(|line| is_change_kind(line.kind))
}

#[allow(clippy::too_many_arguments)]
fn show_split_row(
    ui: &mut egui::Ui,
    row: &(Option<DiffLine>, Option<DiffLine>),
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) {
    let parts = split_row_parts(row, side, language, palette, base, font);
    show_line_parts(ui, parts, egui::TextWrapMode::Extend);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn split_row_parts(
    row: &(Option<DiffLine>, Option<DiffLine>),
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> LineParts {
    let (line, paired) = match side {
        Side::Old => (&row.0, &row.1),
        Side::New => (&row.1, &row.0),
    };
    let columns = match side {
        Side::Old => Gutter::Old,
        Side::New => Gutter::New,
    };
    match (line, paired) {
        (Some(line), Some(paired)) if is_change_kind(line.kind) => {
            let (old_text, new_text) = match side {
                Side::Old => (line.text.as_str(), paired.text.as_str()),
                Side::New => (paired.text.as_str(), line.text.as_str()),
            };
            word_parts(
                line,
                old_text,
                new_text,
                match side {
                    Side::Old => WordSide::Removed,
                    Side::New => WordSide::Added,
                },
                columns,
                language,
                palette,
                base,
                font,
            )
        }
        (Some(line), _) => line_parts(line, columns, language, palette, base, font),
        (None, _) => split_filler_parts(columns, font),
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn split_row_job(
    row: &(Option<DiffLine>, Option<DiffLine>),
    side: Side,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> egui::text::LayoutJob {
    split_row_parts(row, side, language, palette, base, font).combined()
}

fn split_filler_parts(columns: Gutter, font: &FontId) -> LineParts {
    let mut gutter = egui::text::LayoutJob::default();
    let line = DiffLine {
        kind: LineKind::Context,
        old_no: None,
        new_no: None,
        text: String::new(),
    };
    append_gutter(
        &mut gutter,
        &line,
        columns,
        font,
        Color32::TRANSPARENT,
        Color32::TRANSPARENT,
    );
    let mut content = egui::text::LayoutJob::default();
    ensure_content(
        &mut content,
        font,
        Color32::TRANSPARENT,
        Color32::TRANSPARENT,
    );
    LineParts { gutter, content }
}

fn side_is_old(side: Side) -> bool {
    matches!(side, Side::Old)
}

pub(crate) fn split_filler(font: &FontId) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        " ",
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            ..Default::default()
        },
    );
    job
}

fn gutter(no: Option<u32>) -> String {
    match no {
        Some(no) => format!("{no:>5} "),
        None => "      ".to_owned(),
    }
}

/// Which line-number columns a diff line renders.
#[derive(Clone, Copy)]
enum Gutter {
    Both,
    Old,
    New,
    Unified,
}

fn append_gutter(
    job: &mut egui::text::LayoutJob,
    line: &DiffLine,
    columns: Gutter,
    font: &FontId,
    color: Color32,
    background: Color32,
) {
    let mut push = |no: Option<u32>| {
        job.append(
            &gutter(no),
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                background,
                ..Default::default()
            },
        );
    };
    match columns {
        Gutter::Both => {
            push(line.old_no);
            push(line.new_no);
        }
        Gutter::Old => push(line.old_no),
        Gutter::New => push(line.new_no),
        Gutter::Unified => push(line.new_no.or(line.old_no)),
    }
}

fn line_background(dark: bool, kind: LineKind) -> Color32 {
    match kind {
        LineKind::Add => {
            if dark {
                Color32::from_rgba_unmultiplied(76, 195, 138, 34)
            } else {
                Color32::from_rgba_unmultiplied(31, 157, 99, 28)
            }
        }
        LineKind::Del => {
            if dark {
                Color32::from_rgba_unmultiplied(242, 109, 120, 38)
            } else {
                Color32::from_rgba_unmultiplied(214, 69, 80, 28)
            }
        }
        _ => Color32::TRANSPARENT,
    }
}

fn line_parts(
    line: &DiffLine,
    columns: Gutter,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> LineParts {
    let mut gutter = egui::text::LayoutJob::default();
    let mut content = egui::text::LayoutJob::default();
    if line.kind == LineKind::Hunk || line.kind == LineKind::Meta {
        content.append(
            &line.text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: if line.kind == LineKind::Hunk {
                    base.gamma_multiply(0.9)
                } else {
                    base.gamma_multiply(0.55)
                },
                ..Default::default()
            },
        );
        ensure_content(&mut content, font, base, Color32::TRANSPARENT);
        return LineParts { gutter, content };
    }
    let dark = u32::from(base.r()) + u32::from(base.g()) + u32::from(base.b()) > 380;
    let (prefix, color) = match line.kind {
        LineKind::Add => (
            "+",
            if dark {
                theme::SUCCESS
            } else {
                Color32::from_rgb(24, 138, 84)
            },
        ),
        LineKind::Del => (
            "-",
            if dark {
                theme::DANGER
            } else {
                Color32::from_rgb(196, 52, 63)
            },
        ),
        _ => (" ", base),
    };
    let gutter_color = base.gamma_multiply(0.5);
    let background = line_background(dark, line.kind);
    append_gutter(&mut gutter, line, columns, font, gutter_color, background);
    gutter.append(
        prefix,
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color,
            background,
            ..Default::default()
        },
    );
    if line.kind == LineKind::Add || line.kind == LineKind::Del {
        append_highlighted_with_background(
            &mut content,
            &line.text,
            language,
            font,
            *palette,
            base,
            background,
        );
    } else {
        append_highlighted(&mut content, &line.text, language, font, *palette, base);
    }
    ensure_content(&mut content, font, base, background);
    LineParts { gutter, content }
}

#[cfg(test)]
fn line_job(
    line: &DiffLine,
    columns: Gutter,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> egui::text::LayoutJob {
    line_parts(line, columns, language, palette, base, font).combined()
}

#[derive(Clone, Copy)]
enum WordSide {
    Removed,
    Added,
}

#[allow(clippy::too_many_arguments)]
fn word_parts(
    line: &DiffLine,
    old_text: &str,
    new_text: &str,
    side: WordSide,
    columns: Gutter,
    language: Language,
    palette: &HighlightPalette,
    base: Color32,
    font: &FontId,
) -> LineParts {
    let mut gutter = egui::text::LayoutJob::default();
    let mut content = egui::text::LayoutJob::default();
    let dark = u32::from(base.r()) + u32::from(base.g()) + u32::from(base.b()) > 380;
    let gutter_color = base.gamma_multiply(0.5);
    let (prefix, line_color, highlight, background) = match side {
        WordSide::Removed => (
            "-",
            if dark {
                theme::DANGER
            } else {
                Color32::from_rgb(196, 52, 63)
            },
            if dark {
                Color32::from_rgba_unmultiplied(242, 109, 120, 54)
            } else {
                Color32::from_rgba_unmultiplied(214, 69, 80, 38)
            },
            line_background(dark, LineKind::Del),
        ),
        WordSide::Added => (
            "+",
            if dark {
                theme::SUCCESS
            } else {
                Color32::from_rgb(24, 138, 84)
            },
            if dark {
                Color32::from_rgba_unmultiplied(76, 195, 138, 48)
            } else {
                Color32::from_rgba_unmultiplied(31, 157, 99, 34)
            },
            line_background(dark, LineKind::Add),
        ),
    };
    append_gutter(&mut gutter, line, columns, font, gutter_color, background);
    gutter.append(
        prefix,
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: line_color,
            background,
            ..Default::default()
        },
    );

    let diff = TextDiff::from_words(old_text, new_text);
    for change in diff.iter_all_changes() {
        let include = match side {
            WordSide::Removed => change.tag() != ChangeTag::Insert,
            WordSide::Added => change.tag() != ChangeTag::Delete,
        };
        if include {
            let changed = change.tag() != ChangeTag::Equal;
            append_highlighted_with_background(
                &mut content,
                change.value(),
                language,
                font,
                *palette,
                base,
                if changed { highlight } else { background },
            );
        }
    }
    ensure_content(&mut content, font, base, background);
    LineParts { gutter, content }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-    let x = 1;\n+    let x = 2;\n     println!(\"{x}\");\n";

    #[test]
    fn parses_sections_hunks_and_line_numbers() {
        let sections = parse_patch(PATCH);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].hunks.len(), 1);
        let hunk = &sections[0].hunks[0];
        assert_eq!((hunk.old_start, hunk.new_start), (1, 1));
        assert_eq!(hunk.lines.len(), 4);
        assert_eq!(hunk.lines[0].kind, LineKind::Context);
        assert_eq!(hunk.lines[0].old_no, Some(1));
        assert_eq!(hunk.lines[1].kind, LineKind::Del);
        assert_eq!(hunk.lines[1].old_no, Some(2));
        assert_eq!(hunk.lines[2].kind, LineKind::Add);
        assert_eq!(hunk.lines[2].new_no, Some(2));
        assert_eq!(hunk.lines[3].new_no, Some(3));
    }

    #[test]
    fn excerpts_lines_around_a_new_side_anchor() {
        let lines = excerpt_lines(PATCH, None, Some(2), 1);
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(
            texts,
            ["    let x = 1;", "    let x = 2;", "    println!(\"{x}\");"]
        );
        assert_eq!(lines[1].kind, LineKind::Add);
    }

    #[test]
    fn excerpts_lines_around_an_old_side_anchor() {
        let lines = excerpt_lines(PATCH, Some(2), None, 0);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].kind, LineKind::Del);
        assert_eq!(lines[0].text, "    let x = 1;");
    }

    #[test]
    fn excerpt_context_is_clamped_to_the_hunk() {
        let lines = excerpt_lines(PATCH, None, Some(1), 8);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines.first().unwrap().new_no, Some(1));
        assert_eq!(lines.last().unwrap().new_no, Some(3));
    }

    #[test]
    fn excerpt_is_empty_without_a_matching_line() {
        assert!(excerpt_lines(PATCH, None, Some(99), 3).is_empty());
        assert!(excerpt_lines(PATCH, None, None, 3).is_empty());
    }

    #[test]
    fn hides_git_header_lines() {
        let sections = parse_patch(PATCH);
        assert_eq!(sections.len(), 1);
        assert!(sections[0].meta.is_empty());
        assert!(
            sections[0]
                .meta
                .iter()
                .all(|line| !is_git_header(&line.text))
        );
    }

    #[test]
    fn pairs_deleted_and_added_lines() {
        let sections = parse_patch(PATCH);
        let rows = pair_hunk(&sections[0].hunks[0]);
        assert_eq!(rows.len(), 3);
        assert!(rows[0].0.is_some() && rows[0].1.is_some());
        assert_eq!(rows[1].0.as_ref().unwrap().kind, LineKind::Del);
        assert_eq!(rows[1].1.as_ref().unwrap().kind, LineKind::Add);
    }

    #[test]
    fn counts_hunks_for_navigation() {
        assert_eq!(hunk_count(&parse_patch(PATCH)), 1);
        assert_eq!(hunk_count(&parse_patch("")), 0);
    }

    #[test]
    fn counts_added_and_deleted_lines() {
        assert_eq!(diff_line_counts(PATCH), (1, 1));
        assert_eq!(diff_line_counts(""), (0, 0));
    }

    #[test]
    fn detects_binary_patches() {
        assert!(diff_is_binary("GIT binary patch\nliteral 12"));
        assert!(diff_is_binary(
            "Binary files a/logo.png and b/logo.png differ"
        ));
        assert!(!diff_is_binary(PATCH));
    }

    #[test]
    fn aligns_change_count_columns() {
        let counts = [
            ChangeCounts {
                additions: 3,
                deletions: 1,
                binary: false,
            },
            ChangeCounts {
                additions: 12,
                deletions: 4,
                binary: false,
            },
            ChangeCounts {
                additions: 0,
                deletions: 0,
                binary: true,
            },
        ];
        let widths = change_count_widths(&counts);
        assert_eq!(widths.additions, 2);
        assert_eq!(widths.numbers, "binary".len());
    }

    #[test]
    fn uses_the_layout_shared_by_every_viewer() {
        let mut split = DiffViewer::with_layout(DiffView::Split);
        let mut unified = DiffViewer::default();
        egui::__run_test_ui(|ui| {
            split.show(ui, PATCH, "src/main.rs");
            assert_eq!(shared_layout(ui.ctx()), Some(DiffView::Split));
            unified.show(ui, PATCH, "src/main.rs");
        });
        assert_eq!(split.layout, DiffView::Split);
        assert_eq!(unified.layout, DiffView::Split);
    }

    #[test]
    fn split_view_fills_the_available_height() {
        let mut viewer = DiffViewer::with_layout(DiffView::Split);
        egui::__run_test_ui(|ui| {
            let available = ui.available_height();
            let response = viewer.show(ui, PATCH, "src/main.rs");
            assert!(
                response.rect.height() > available * 0.5,
                "split view used {} of {available} points",
                response.rect.height()
            );
        });
    }

    #[test]
    fn handles_multiple_files_and_no_newline_markers() {
        let patch = format!(
            "{PATCH}diff --git a/b.rs b/b.rs\n@@ -1 +1 @@\n-old\n\\ No newline at end of file\n+new\n\\ No newline at end of file\n"
        );
        let sections = parse_patch(&patch);
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[1].hunks[0].lines.len(), 4);
        assert_eq!(sections[1].hunks[0].lines[1].kind, LineKind::NoNewline);
    }

    #[test]
    fn diff_view_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&DiffView::Split).unwrap(),
            "\"split\""
        );
    }

    #[test]
    fn counts_change_blocks_for_navigation() {
        let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,7 +1,7 @@\n one\n-two\n+TWO\n three\n four\n-five\n+FIVE\n six\n";
        let sections = parse_patch(patch);
        assert_eq!(hunk_count(&sections), 1);
        assert_eq!(change_count(&sections), 2);
        assert_eq!(change_count(&parse_patch("")), 0);
    }

    #[test]
    fn resets_to_the_first_diff_when_the_file_changes() {
        let mut viewer = DiffViewer::default();
        egui::__run_test_ui(|ui| {
            viewer.show(ui, PATCH, "src/main.rs");
            viewer.change_index = 1;
            viewer.show(ui, PATCH, "src/other.rs");
        });
        assert_eq!(viewer.change_index, 0);
    }

    #[test]
    fn changed_lines_use_a_background_fill() {
        let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(12.0);
        let base = Color32::from_rgb(232, 236, 242);
        let line = |kind, text: &str| DiffLine {
            kind,
            old_no: None,
            new_no: None,
            text: text.to_owned(),
        };

        for kind in [LineKind::Add, LineKind::Del] {
            let job = line_job(
                &line(kind, "let answer = 42;"),
                Gutter::Both,
                Language::Rust,
                &palette,
                base,
                &font,
            );
            let background = line_background(true, kind);
            assert_ne!(background, Color32::TRANSPARENT);
            assert!(
                job.sections
                    .iter()
                    .all(|section| section.format.background == background)
            );
        }

        let context = line_job(
            &line(LineKind::Context, "let answer = 42;"),
            Gutter::Both,
            Language::Rust,
            &palette,
            base,
            &font,
        );
        assert!(
            context
                .sections
                .iter()
                .all(|section| section.format.background == Color32::TRANSPARENT)
        );
    }

    #[test]
    fn added_and_removed_lines_keep_syntax_highlight() {
        let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(12.0);
        let base = Color32::from_rgb(232, 236, 242);
        let line = |kind, text: &str| DiffLine {
            kind,
            old_no: None,
            new_no: None,
            text: text.to_owned(),
        };

        for kind in [LineKind::Add, LineKind::Del] {
            let job = line_job(
                &line(kind, "let answer = 42; // note"),
                Gutter::Both,
                Language::Rust,
                &palette,
                base,
                &font,
            );
            let background = line_background(true, kind);
            assert_ne!(background, Color32::TRANSPARENT);
            assert!(
                job.sections
                    .iter()
                    .all(|section| section.format.background == background),
                "every part of an added or removed line should carry the tinted background"
            );
            let colors: Vec<_> = job
                .sections
                .iter()
                .map(|section| section.format.color)
                .collect();
            assert!(
                colors.contains(&palette.keyword),
                "keywords should keep their syntax color"
            );
            assert!(
                colors.contains(&palette.number),
                "numbers should keep their syntax color"
            );
            assert!(
                colors.contains(&palette.comment),
                "comments should keep their syntax color"
            );
        }
    }

    #[test]
    fn next_diff_button_scrolls_to_the_next_change() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let mut patch =
            String::from("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,200 +1,200 @@\n");
        for line in 0..200 {
            match line {
                0 => patch.push_str("-old first\n+new first\n"),
                150 => patch.push_str("-old second\n+new second\n"),
                _ => patch.push_str(&format!(" line {line}\n")),
            }
        }

        let mut harness = Harness::builder()
            .with_size([600.0, 300.0])
            .with_max_steps(64)
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, viewer: &mut DiffViewer| {
                    viewer.show(ui, &patch, "src/main.rs");
                },
                DiffViewer::with_layout(DiffView::Split),
            );
        harness.run();

        let before = harness
            .ctx
            .data(|data| data.get_temp::<(f32, f32)>(egui::Id::unique(SPLIT_SCROLL_TEST_KEY)))
            .expect("split scroll offsets were recorded");
        harness.get_by_label("↓").click();
        harness.run();
        let after = harness
            .ctx
            .data(|data| data.get_temp::<(f32, f32)>(egui::Id::unique(SPLIT_SCROLL_TEST_KEY)))
            .expect("split scroll offsets were recorded");

        assert!(
            after.0 > before.0 + 1.0,
            "next diff did not scroll: {before:?} -> {after:?}"
        );
        assert!(
            (after.0 - after.1).abs() < 0.5,
            "panes are not aligned after navigating: {after:?}"
        );
    }

    #[test]
    fn split_view_scrolls_both_sides_together() {
        use egui_kittest::Harness;

        let mut patch =
            String::from("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,200 +1,200 @@\n");
        for line in 0..200 {
            patch.push_str(&format!(" line {line}\n"));
        }

        let mut harness = Harness::builder()
            .with_size([600.0, 300.0])
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, viewer: &mut DiffViewer| {
                    viewer.show(ui, &patch, "src/main.rs");
                },
                DiffViewer::with_layout(DiffView::Split),
            );
        harness.run();

        harness.hover_at(egui::pos2(450.0, 180.0));
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -300.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::default(),
        });
        harness.run();

        let (old, new) = harness
            .ctx
            .data(|data| data.get_temp::<(f32, f32)>(egui::Id::unique(SPLIT_SCROLL_TEST_KEY)))
            .expect("split scroll offsets were recorded");
        assert!(new > 0.0, "the right side did not scroll");
        assert!(
            (old - new).abs() < 0.5,
            "left side scrolled to {old}, right side to {new}"
        );
    }

    #[test]
    fn split_view_only_highlights_changed_rows() {
        let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(12.0);
        let base = Color32::from_rgb(232, 236, 242);
        let line = |kind, text: &str| DiffLine {
            kind,
            old_no: Some(1),
            new_no: Some(1),
            text: text.to_owned(),
        };

        let context = (
            Some(line(LineKind::Context, "let answer = 42;")),
            Some(line(LineKind::Context, "let answer = 42;")),
        );
        for side in [Side::Old, Side::New] {
            let job = split_row_job(&context, side, Language::Rust, &palette, base, &font);
            assert!(
                job.sections
                    .iter()
                    .all(|section| section.format.background == Color32::TRANSPARENT),
                "unchanged code should not be tinted"
            );
            assert!(
                job.sections
                    .iter()
                    .any(|section| section.format.color == palette.keyword),
                "unchanged code should still be syntax highlighted"
            );
        }

        let changed = (
            Some(line(LineKind::Del, "let answer = 41;")),
            Some(line(LineKind::Add, "let answer = 42;")),
        );
        for side in [Side::Old, Side::New] {
            let job = split_row_job(&changed, side, Language::Rust, &palette, base, &font);
            assert!(
                job.sections
                    .iter()
                    .any(|section| section.format.background != Color32::TRANSPARENT),
                "changed rows should be highlighted"
            );
        }
    }

    #[test]
    fn unified_view_shows_one_line_number_column() {
        let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(12.0);
        let base = Color32::from_rgb(232, 236, 242);
        let line = |kind, old_no, new_no, text: &str| DiffLine {
            kind,
            old_no,
            new_no,
            text: text.to_owned(),
        };

        let context = line(LineKind::Context, Some(7), Some(7), "same");
        let job = line_job(
            &context,
            Gutter::Unified,
            Language::Plain,
            &palette,
            base,
            &font,
        );
        assert_eq!(job.text.matches("    7").count(), 1);

        let removed = line(LineKind::Del, Some(8), None, "old");
        let job = line_job(
            &removed,
            Gutter::Unified,
            Language::Plain,
            &palette,
            base,
            &font,
        );
        assert_eq!(job.text.matches("    8").count(), 1);

        let added = line(LineKind::Add, None, Some(9), "new");
        let job = line_job(
            &added,
            Gutter::Unified,
            Language::Plain,
            &palette,
            base,
            &font,
        );
        assert_eq!(job.text.matches("    9").count(), 1);
    }

    #[test]
    fn header_path_does_not_overlap_the_change_arrows() {
        use egui_kittest::{Harness, kittest::Queryable as _};

        let path =
            "src/a/very/long/path/that/keeps/going/until/it/cannot/fit/in/the/header/file.rs";
        let mut harness = Harness::builder()
            .with_size([360.0, 240.0])
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, viewer: &mut DiffViewer| {
                    viewer.show(ui, PATCH, path);
                },
                DiffViewer::default(),
            );
        harness.run();

        let path_rect = harness
            .query_by_label(path)
            .expect("file name label")
            .rect();
        let next = harness
            .query_by_label("↓")
            .expect("next diff button")
            .rect();
        assert!(
            path_rect.right() <= next.left(),
            "file name overlaps the change arrows: name={path_rect:?} next={next:?}"
        );
    }

    #[test]
    fn ellipsizes_long_paths_on_the_left() {
        assert_eq!(ellipsize_left("src/lib.rs", 20), "src/lib.rs");
        assert_eq!(
            ellipsize_left("src/deeply/nested/file.rs", 12),
            "…ted/file.rs"
        );
        assert_eq!(ellipsize_left("src/lib.rs", 1), "…");
        assert_eq!(ellipsize_left("src/lib.rs", 0), "");
    }

    #[test]
    fn split_view_shows_one_line_number_column_per_side() {
        let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(12.0);
        let base = Color32::from_rgb(232, 236, 242);
        let row = (
            Some(DiffLine {
                kind: LineKind::Del,
                old_no: Some(7),
                new_no: None,
                text: "old".to_owned(),
            }),
            Some(DiffLine {
                kind: LineKind::Add,
                old_no: None,
                new_no: Some(9),
                text: "new".to_owned(),
            }),
        );

        let old = split_row_job(&row, Side::Old, Language::Plain, &palette, base, &font);
        assert_eq!(old.text.matches("    7").count(), 1);
        assert!(!old.text.contains("    9"));

        let new = split_row_job(&row, Side::New, Language::Plain, &palette, base, &font);
        assert_eq!(new.text.matches("    9").count(), 1);
        assert!(!new.text.contains("    7"));
    }

    fn line(kind: LineKind, old_no: Option<u32>, new_no: Option<u32>, text: &str) -> DiffLine {
        DiffLine {
            kind,
            old_no,
            new_no,
            text: text.to_owned(),
        }
    }

    #[test]
    fn selectable_content_excludes_line_numbers_and_markers() {
        let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(12.0);
        let base = Color32::from_rgb(232, 236, 242);

        let context = line(LineKind::Context, Some(7), Some(7), "same");
        let parts = line_parts(
            &context,
            Gutter::Both,
            Language::Plain,
            &palette,
            base,
            &font,
        );
        assert!(parts.gutter.text.contains('7'));
        assert_eq!(parts.content.text, "same");
        assert!(!parts.content.text.contains('7'));

        let removed = line(LineKind::Del, Some(8), None, "old");
        let parts = line_parts(
            &removed,
            Gutter::Unified,
            Language::Plain,
            &palette,
            base,
            &font,
        );
        assert!(parts.gutter.text.trim_end().ends_with('-'));
        assert_eq!(parts.content.text, "old");
        assert!(!parts.content.text.contains('8'));

        let added = line(LineKind::Add, None, Some(9), "new");
        let parts = line_parts(
            &added,
            Gutter::Unified,
            Language::Plain,
            &palette,
            base,
            &font,
        );
        assert!(parts.gutter.text.trim_end().ends_with('+'));
        assert_eq!(parts.content.text, "new");
        assert!(!parts.content.text.contains('9'));
    }

    #[test]
    fn word_highlighting_keeps_syntax_colors_and_markers() {
        let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(12.0);
        let base = Color32::from_rgb(232, 236, 242);
        let removed = line(LineKind::Del, Some(4), None, "let x = 1;");

        let parts = word_parts(
            &removed,
            "let x = 1;",
            "let x = 2;",
            WordSide::Removed,
            Gutter::Unified,
            Language::Rust,
            &palette,
            base,
            &font,
        );
        assert!(parts.gutter.text.trim_end().ends_with('-'));
        assert_eq!(parts.content.text, "let x = 1;");
        assert!(!parts.content.text.contains('4'));
        assert!(
            parts
                .content
                .sections
                .iter()
                .any(|section| section.format.color == palette.keyword),
            "the removed line should still be syntax highlighted"
        );
        assert!(
            parts
                .content
                .sections
                .iter()
                .all(|section| section.format.background != Color32::TRANSPARENT),
            "the removed line should keep its tinted background"
        );
        assert!(
            parts
                .content
                .sections
                .iter()
                .any(|section| section.format.background == line_background(true, LineKind::Del)),
            "unchanged words should use the line background"
        );
        assert!(
            parts
                .content
                .sections
                .iter()
                .any(|section| section.format.background != line_background(true, LineKind::Del)),
            "changed words should keep the stronger word highlight"
        );
    }

    #[test]
    fn split_row_parts_separate_numbers_from_code() {
        let palette = HighlightPalette::for_visuals(&egui::Visuals::dark());
        let font = FontId::monospace(12.0);
        let base = Color32::from_rgb(232, 236, 242);
        let row = (
            Some(line(LineKind::Del, Some(7), None, "old")),
            Some(line(LineKind::Add, None, Some(9), "new")),
        );

        let old = split_row_parts(&row, Side::Old, Language::Plain, &palette, base, &font);
        assert!(old.gutter.text.contains('7'));
        assert_eq!(old.content.text, "old");
        assert!(!old.content.text.contains('7'));

        let new = split_row_parts(&row, Side::New, Language::Plain, &palette, base, &font);
        assert!(new.gutter.text.contains('9'));
        assert_eq!(new.content.text, "new");
        assert!(!new.content.text.contains('9'));
    }

    #[test]
    fn selecting_lines_copies_only_code() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable as _;

        let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,3 @@\n alpha\n beta\n gamma\n";
        let mut harness = Harness::builder()
            .with_size([640.0, 240.0])
            .allow_missing_glyphs()
            .build_ui_state(
                move |ui, viewer: &mut DiffViewer| {
                    viewer.show(ui, patch, "src/main.rs");
                },
                DiffViewer::default(),
            );
        harness.run();

        let start = harness
            .query_by_label("alpha")
            .expect("first context line")
            .rect()
            .left_center();
        let end = harness
            .query_by_label("gamma")
            .expect("last context line")
            .rect()
            .right_center();

        harness.hover_at(start);
        harness.step();
        harness.drag_at(start);
        harness.step();
        harness.hover_at(end);
        harness.step();
        harness.event(egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();

        let copied = harness
            .output()
            .platform_output
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                egui::OutputCommand::TextSelectionSettled(text) => Some(text.clone()),
                _ => None,
            });

        assert_eq!(
            copied.as_deref(),
            Some("alpha\nbeta\ngamma"),
            "selection should copy only the code, without line numbers or markers"
        );
    }
}
