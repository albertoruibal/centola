use super::*;

pub(super) fn lanes_entered_from_above(
    prev_row: Option<&GraphRow>,
    lane_count: usize,
) -> Vec<bool> {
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

pub(super) fn lanes_continuing_from_above(
    prev_row: Option<&GraphRow>,
    lane_count: usize,
) -> Vec<bool> {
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

pub(super) fn draw_graph_row(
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

pub(super) fn lane_edge_points(from: Pos2, to: Pos2) -> Option<[Pos2; 4]> {
    if (from.x - to.x).abs() <= f32::EPSILON {
        return None;
    }
    let mid_y = (from.y + to.y) / 2.0;
    Some([from, pos2(from.x, mid_y), pos2(to.x, mid_y), to])
}

pub(super) fn paint_lane_edge(painter: &egui::Painter, from: Pos2, to: Pos2, stroke: Stroke) {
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

pub(super) fn lane_stroke(lane: usize) -> Stroke {
    Stroke::new(1.6, lane_color(lane))
}

pub(super) fn lane_color(lane: usize) -> Color32 {
    LANE_COLORS[lane % LANE_COLORS.len()]
}
