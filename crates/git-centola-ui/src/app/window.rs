use super::*;

pub(super) const TITLE_BAR_CONTENT_HEIGHT: f32 = 30.0;
/// Vertical padding around the combined title bar / toolbar row.
pub(super) const TITLE_BAR_VERTICAL_MARGIN: i8 = 5;
/// Left inset reserved by macOS for the native traffic-light buttons.
pub(super) const MACOS_TRAFFIC_LIGHTS_INSET: f32 = 78.0;
/// Thickness of the invisible resize handles around an undecorated window.
pub(super) const WINDOW_RESIZE_BORDER: f32 = 5.0;
/// Thickness of the visible outline around the whole window.
pub(super) const WINDOW_BORDER_WIDTH: f32 = 1.0;

/// Frame styling for the combined title bar / toolbar row.
///
/// Uses the same `panel` background as the sidebar and status bars so the
/// whole window chrome reads as one surface.
pub(super) fn title_bar_frame(palette: &theme::Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.panel)
        .inner_margin(egui::Margin {
            left: 0,
            right: if cfg!(target_os = "macos") { 10 } else { 0 },
            top: TITLE_BAR_VERTICAL_MARGIN,
            bottom: TITLE_BAR_VERTICAL_MARGIN,
        })
}

/// Paint the separator between the title bar and the content below it.
pub(super) fn paint_title_bar_border(ui: &egui::Ui, rect: egui::Rect, palette: &theme::Palette) {
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(WINDOW_BORDER_WIDTH, palette.border),
    );
}

#[derive(Clone, Copy)]
pub(super) struct ResizeBand {
    pub(super) rect: egui::Rect,
    pub(super) direction: egui::ResizeDirection,
    pub(super) cursor: egui::CursorIcon,
}

/// Edge and corner hit regions for resizing an undecorated window.
///
/// The bands do not overlap, so a pointer near a corner only resolves to the
/// diagonal direction instead of both the edge and the corner.
pub(super) fn resize_bands(rect: egui::Rect, border: f32) -> Vec<ResizeBand> {
    let mut bands = Vec::with_capacity(8);
    if rect.width() <= border * 2.0 || rect.height() <= border * 2.0 {
        return bands;
    }
    let left = rect.left();
    let right = rect.right();
    let top = rect.top();
    let bottom = rect.bottom();
    let inner_left = left + border;
    let inner_right = right - border;
    let inner_top = top + border;
    let inner_bottom = bottom - border;

    let edge_rect = |min: egui::Pos2, max: egui::Pos2| egui::Rect::from_min_max(min, max);
    bands.extend([
        ResizeBand {
            rect: edge_rect(
                egui::pos2(inner_left, top),
                egui::pos2(inner_right, inner_top),
            ),
            direction: egui::ResizeDirection::North,
            cursor: egui::CursorIcon::ResizeVertical,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(inner_left, inner_bottom),
                egui::pos2(inner_right, bottom),
            ),
            direction: egui::ResizeDirection::South,
            cursor: egui::CursorIcon::ResizeVertical,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(left, inner_top),
                egui::pos2(inner_left, inner_bottom),
            ),
            direction: egui::ResizeDirection::West,
            cursor: egui::CursorIcon::ResizeHorizontal,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(inner_right, inner_top),
                egui::pos2(right, inner_bottom),
            ),
            direction: egui::ResizeDirection::East,
            cursor: egui::CursorIcon::ResizeHorizontal,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(right - border, top),
                egui::pos2(right, top + border),
            ),
            direction: egui::ResizeDirection::NorthEast,
            cursor: egui::CursorIcon::ResizeNeSw,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(left, top),
                egui::pos2(left + border, top + border),
            ),
            direction: egui::ResizeDirection::NorthWest,
            cursor: egui::CursorIcon::ResizeNwSe,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(right - border, bottom - border),
                egui::pos2(right, bottom),
            ),
            direction: egui::ResizeDirection::SouthEast,
            cursor: egui::CursorIcon::ResizeNwSe,
        },
        ResizeBand {
            rect: edge_rect(
                egui::pos2(left, bottom - border),
                egui::pos2(left + border, bottom),
            ),
            direction: egui::ResizeDirection::SouthWest,
            cursor: egui::CursorIcon::ResizeNeSw,
        },
    ]);
    bands
}

/// Paint a thin outline around the whole client area.
pub(super) fn paint_window_border(ui: &egui::Ui, color: egui::Color32) {
    ui.painter().rect_stroke(
        ui.ctx().content_rect(),
        egui::CornerRadius::ZERO,
        egui::Stroke::new(WINDOW_BORDER_WIDTH, color),
        egui::StrokeKind::Inside,
    );
}

/// Draw invisible resize handles over the outer few pixels of the window.
pub(super) fn show_resize_handles(ctx: &egui::Context, rect: egui::Rect, enabled: bool) {
    if !enabled {
        return;
    }
    for (index, band) in resize_bands(rect, WINDOW_RESIZE_BORDER)
        .into_iter()
        .enumerate()
    {
        let area_id = egui::Id::unique(("centola-window-resize-handle", index));
        egui::Area::new(area_id)
            .order(egui::Order::Foreground)
            .fixed_pos(band.rect.min)
            .movable(false)
            .constrain(false)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_min_size(band.rect.size());
                let response = ui.interact(band.rect, area_id.with("drag"), egui::Sense::drag());
                if response.hovered() {
                    ui.ctx().set_cursor_icon(band.cursor);
                }
                if response.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::BeginResize(band.direction));
                }
            });
    }
}
