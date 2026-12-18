use super::*;

pub(super) fn paint_reference_chip(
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
pub(super) fn paint_commit_row(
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

pub(super) fn paint_pseudo_row(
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

pub(super) fn paint_conflict_row(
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

pub(super) fn paint_pending_changes_row(
    ui: &mut egui::Ui,
    rect: Rect,
    row: &GraphRow,
    ref_width: f32,
    graph_width: f32,
    is_selected: bool,
) {
    let palette = theme::active_palette(ui);
    let color = palette.warning;
    let painter = ui.painter();
    if is_selected {
        painter.rect_filled(rect, 2.0, color.gamma_multiply(0.08));
    }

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

pub(super) fn paint_stash_row(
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
