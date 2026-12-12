use super::*;

pub(super) fn reference_icon_width(reference: &str) -> f32 {
    if icons::ref_icon(reference).is_some() {
        REF_ICON_SIZE + REF_ICON_GAP
    } else {
        0.0
    }
}

pub(super) fn reference_chip_width(ctx: &egui::Context, reference: &str) -> f32 {
    let galley = ctx.fonts_mut(|fonts| {
        fonts.layout_no_wrap(
            icons::ref_chip_label(reference).to_owned(),
            FontId::proportional(REF_CHIP_FONT_SIZE),
            Color32::WHITE,
        )
    });
    galley.size().x + 16.0 + reference_icon_width(reference)
}

pub(super) fn overflow_chip_width(ctx: &egui::Context, hidden: usize) -> f32 {
    let galley = ctx.fonts_mut(|fonts| {
        fonts.layout_no_wrap(
            format!("+{hidden}"),
            FontId::proportional(REF_CHIP_FONT_SIZE),
            Color32::WHITE,
        )
    });
    galley.size().x + 16.0
}

pub(super) fn reference_galley(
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
pub(super) struct ChipPlan {
    pub(super) full: usize,
    pub(super) ellipsized_width: Option<f32>,
    pub(super) hidden: usize,
}

pub(super) fn plan_chips(widths: &[f32], content_width: f32, overflow_width: f32) -> ChipPlan {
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
pub(super) struct HiddenRefsInteraction {
    pub(super) clicked: Option<String>,
    pub(super) menu: Option<String>,
}

pub(super) fn hidden_refs_hover(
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

pub(super) fn hidden_ref_menu(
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

pub(super) fn ref_column_width(ctx: &egui::Context, layout: &GraphLayout) -> f32 {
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

pub(super) struct PaintedChip {
    pub(super) rect: Rect,
    pub(super) reference: Option<String>,
    pub(super) hidden: Vec<String>,
}
