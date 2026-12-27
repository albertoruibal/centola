use super::*;

pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let stroke = Stroke::new(1.6, color);
    let side = rect.width().min(rect.height()) * 0.56;
    let area = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let left = area.left();
    let right = area.right();
    let top = area.top();
    let bottom = area.bottom();
    let center = area.center();
    let mid_x = center.x;
    let mid_y = center.y;

    match icon {
        Icon::Open | Icon::Folder => {
            let tab = Rect::from_min_max(
                pos2(left, top + area.height() * 0.22),
                pos2(left + area.width() * 0.45, top + area.height() * 0.38),
            );
            painter.rect_stroke(tab, 1.0, stroke, egui::StrokeKind::Inside);
            let body =
                Rect::from_min_max(pos2(left, top + area.height() * 0.33), pos2(right, bottom));
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Inside);
        }
        Icon::Refresh => {
            let radius = area.width() * 0.34;
            let mut points = Vec::new();
            for step in 0..20 {
                let angle = std::f32::consts::TAU * step as f32 / 20.0 - 0.5;
                points.push(center + Vec2::angled(angle) * radius);
            }
            painter.add(Shape::line(points, stroke));
            painter.add(Shape::line(
                vec![
                    pos2(center.x + radius * 0.4, center.y - radius * 0.95),
                    pos2(center.x + radius * 0.92, center.y - radius * 0.35),
                    pos2(center.x + radius * 0.2, center.y - radius * 0.05),
                ],
                stroke,
            ));
        }
        Icon::Push => {
            painter.add(Shape::line(
                vec![pos2(mid_x, bottom), pos2(mid_x, top + 2.0)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(mid_x - area.width() * 0.28, top + area.height() * 0.3),
                    pos2(mid_x, top + 2.0),
                    pos2(mid_x + area.width() * 0.28, top + area.height() * 0.3),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![pos2(left, bottom), pos2(right, bottom)],
                stroke,
            ));
        }
        Icon::Pull => {
            painter.add(Shape::line(
                vec![pos2(mid_x, top), pos2(mid_x, bottom - 2.0)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(mid_x - area.width() * 0.28, bottom - area.height() * 0.3),
                    pos2(mid_x, bottom - 2.0),
                    pos2(mid_x + area.width() * 0.28, bottom - area.height() * 0.3),
                ],
                stroke,
            ));
            painter.add(Shape::line(vec![pos2(left, top), pos2(right, top)], stroke));
        }
        Icon::Branch => {
            painter.circle_stroke(pos2(mid_x, top + area.height() * 0.18), 2.4, stroke);
            painter.circle_stroke(pos2(left + area.width() * 0.2, bottom - 2.0), 2.4, stroke);
            painter.circle_stroke(pos2(right - area.width() * 0.2, bottom - 2.0), 2.4, stroke);
            painter.add(Shape::line(
                vec![
                    pos2(mid_x, top + area.height() * 0.18 + 2.4),
                    pos2(mid_x, mid_y),
                    pos2(left + area.width() * 0.2, mid_y),
                    pos2(left + area.width() * 0.2, bottom - 2.0),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(mid_x, mid_y),
                    pos2(right - area.width() * 0.2, mid_y),
                    pos2(right - area.width() * 0.2, bottom - 2.0),
                ],
                stroke,
            ));
        }
        Icon::Tag => {
            painter.add(Shape::closed_line(
                vec![
                    pos2(left, top + area.height() * 0.1),
                    pos2(right - area.width() * 0.2, top + area.height() * 0.1),
                    pos2(right, top + area.height() * 0.35),
                    pos2(right - area.width() * 0.2, bottom),
                    pos2(left, bottom),
                ],
                stroke,
            ));
            painter.circle_filled(pos2(left + 3.0, top + area.height() * 0.25), 1.4, color);
        }
        Icon::Terminal => {
            painter.rect_stroke(area, 2.0, stroke, egui::StrokeKind::Inside);
            painter.add(Shape::line(
                vec![
                    pos2(left + area.width() * 0.18, top + area.height() * 0.25),
                    pos2(left + area.width() * 0.4, mid_y),
                    pos2(left + area.width() * 0.18, bottom - area.height() * 0.25),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(left + area.width() * 0.52, bottom - area.height() * 0.28),
                    pos2(right - area.width() * 0.15, bottom - area.height() * 0.28),
                ],
                stroke,
            ));
        }
        Icon::Close => {
            painter.add(Shape::line(
                vec![pos2(left + 2.0, top + 2.0), pos2(right - 2.0, bottom - 2.0)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![pos2(right - 2.0, top + 2.0), pos2(left + 2.0, bottom - 2.0)],
                stroke,
            ));
        }
        Icon::Search => {
            painter.circle_stroke(
                pos2(
                    center.x - area.width() * 0.1,
                    center.y - area.height() * 0.1,
                ),
                area.width() * 0.28,
                stroke,
            );
            painter.add(Shape::line(
                vec![
                    pos2(
                        center.x + area.width() * 0.12,
                        center.y + area.height() * 0.12,
                    ),
                    pos2(right, bottom),
                ],
                stroke,
            ));
        }
        Icon::Settings => {
            painter.circle_stroke(center, area.width() * 0.22, stroke);
            for step in 0..8 {
                let angle = std::f32::consts::TAU * step as f32 / 8.0;
                painter.add(Shape::line(
                    vec![
                        center + Vec2::angled(angle) * area.width() * 0.3,
                        center + Vec2::angled(angle) * area.width() * 0.45,
                    ],
                    stroke,
                ));
            }
        }
        Icon::Info => {
            painter.circle_stroke(center, area.width() * 0.42, stroke);
            painter.circle_filled(pos2(mid_x, center.y - area.height() * 0.2), 1.4, color);
            painter.add(Shape::line(
                vec![
                    pos2(mid_x, center.y - area.height() * 0.04),
                    pos2(mid_x, center.y + area.height() * 0.22),
                ],
                stroke,
            ));
        }
        Icon::Git => {
            // Monochrome Git mark: a diamond outline containing a branch.
            let diamond = vec![
                pos2(mid_x, top),
                pos2(right, mid_y),
                pos2(mid_x, bottom),
                pos2(left, mid_y),
            ];
            painter.add(Shape::closed_line(diamond, stroke));
            let branch_stroke = Stroke::new(stroke.width * 0.8, color);
            let upper = pos2(left + area.width() * 0.34, top + area.height() * 0.28);
            let lower = pos2(left + area.width() * 0.34, bottom - area.height() * 0.28);
            let branch = pos2(right - area.width() * 0.3, mid_y);
            painter.add(Shape::line(vec![upper, lower], branch_stroke));
            painter.add(Shape::line(
                vec![pos2(upper.x, mid_y), branch],
                branch_stroke,
            ));
            for node in [upper, lower, branch] {
                painter.circle_filled(node, 1.2, color);
            }
        }
        Icon::Commit => {
            painter.add(Shape::line(
                vec![pos2(left, mid_y), pos2(mid_x - 4.0, mid_y)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![pos2(mid_x + 4.0, mid_y), pos2(right, mid_y)],
                stroke,
            ));
            painter.circle_stroke(center, 4.2, stroke);
        }
        Icon::Stash => {
            painter.add(Shape::line(
                vec![
                    pos2(left, top + area.height() * 0.12),
                    pos2(right, top + area.height() * 0.12),
                ],
                stroke,
            ));
            painter.rect_stroke(
                Rect::from_min_max(pos2(left, top + area.height() * 0.24), pos2(right, bottom)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.add(Shape::line(
                vec![pos2(mid_x, bottom), pos2(mid_x, mid_y)],
                stroke,
            ));
        }
        Icon::History => {
            for (index, y) in [0.25, 0.5, 0.75].iter().enumerate() {
                let y = top + area.height() * y;
                painter.circle_filled(pos2(left + 2.0, y), 1.5, color);
                let end = if index == 1 {
                    mid_x + area.width() * 0.2
                } else {
                    right
                };
                painter.add(Shape::line(vec![pos2(left + 6.0, y), pos2(end, y)], stroke));
            }
        }
        Icon::Detail => {
            for y in [0.25, 0.5, 0.75] {
                let y = top + area.height() * y;
                painter.add(Shape::line(vec![pos2(left, y), pos2(right, y)], stroke));
            }
        }
        Icon::Document => {
            let fold = area.width() * 0.28;
            painter.add(Shape::line(
                vec![
                    pos2(left, top),
                    pos2(right - fold, top),
                    pos2(right, top + fold),
                    pos2(right, bottom),
                    pos2(left, bottom),
                    pos2(left, top),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(right - fold, top),
                    pos2(right - fold, top + fold),
                    pos2(right, top + fold),
                ],
                stroke,
            ));
            for (index, y) in [0.44, 0.6, 0.76].iter().enumerate() {
                let y = top + area.height() * y;
                let end = if index == 2 {
                    mid_x + area.width() * 0.08
                } else {
                    right - area.width() * 0.16
                };
                painter.add(Shape::line(
                    vec![pos2(left + area.width() * 0.18, y), pos2(end, y)],
                    stroke,
                ));
            }
        }
        Icon::Code => {
            let bracket = area.width() * 0.22;
            let top_y = top + area.height() * 0.12;
            let bottom_y = bottom - area.height() * 0.12;
            painter.add(Shape::line(
                vec![
                    pos2(left + bracket, top_y),
                    pos2(left, mid_y),
                    pos2(left + bracket, bottom_y),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(mid_x + area.width() * 0.09, top),
                    pos2(mid_x - area.width() * 0.09, bottom),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(right - bracket, top_y),
                    pos2(right, mid_y),
                    pos2(right - bracket, bottom_y),
                ],
                stroke,
            ));
        }
        Icon::Review => {
            let body = Rect::from_min_max(
                pos2(left, top + area.height() * 0.08),
                pos2(right, bottom - area.height() * 0.2),
            );
            painter.rect_stroke(body, 3.0, stroke, egui::StrokeKind::Inside);
            painter.add(Shape::line(
                vec![
                    pos2(left + area.width() * 0.22, bottom - area.height() * 0.2),
                    pos2(left + area.width() * 0.14, bottom),
                    pos2(left + area.width() * 0.42, bottom - area.height() * 0.2),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(left + area.width() * 0.24, mid_y - 1.0),
                    pos2(mid_x - area.width() * 0.02, mid_y + area.height() * 0.12),
                    pos2(right - area.width() * 0.2, mid_y - area.height() * 0.12),
                ],
                stroke,
            ));
        }
        Icon::Compare => {
            let back = Rect::from_min_max(
                pos2(left + area.width() * 0.18, top),
                pos2(right, bottom - area.height() * 0.22),
            );
            painter.rect_stroke(back, 2.0, stroke, egui::StrokeKind::Inside);
            let front = Rect::from_min_max(
                pos2(left, top + area.height() * 0.22),
                pos2(right - area.width() * 0.18, bottom),
            );
            painter.rect_stroke(front, 2.0, stroke, egui::StrokeKind::Inside);
        }
        Icon::Save => {
            painter.rect_stroke(area, 1.5, stroke, egui::StrokeKind::Inside);
            let notch = Rect::from_min_max(
                pos2(left + area.width() * 0.22, top),
                pos2(right - area.width() * 0.22, top + area.height() * 0.34),
            );
            painter.rect_stroke(notch, 1.0, stroke, egui::StrokeKind::Inside);
            let label = Rect::from_min_max(
                pos2(left + area.width() * 0.2, top + area.height() * 0.56),
                pos2(right - area.width() * 0.2, bottom),
            );
            painter.rect_stroke(label, 1.0, stroke, egui::StrokeKind::Inside);
        }
        Icon::Replace => {
            let y1 = top + area.height() * 0.32;
            let y2 = bottom - area.height() * 0.32;
            painter.add(Shape::line(vec![pos2(left, y1), pos2(right, y1)], stroke));
            painter.add(Shape::line(
                vec![
                    pos2(right - area.width() * 0.22, y1 - area.height() * 0.15),
                    pos2(right, y1),
                    pos2(right - area.width() * 0.22, y1 + area.height() * 0.15),
                ],
                stroke,
            ));
            painter.add(Shape::line(vec![pos2(left, y2), pos2(right, y2)], stroke));
            painter.add(Shape::line(
                vec![
                    pos2(left + area.width() * 0.22, y2 - area.height() * 0.15),
                    pos2(left, y2),
                    pos2(left + area.width() * 0.22, y2 + area.height() * 0.15),
                ],
                stroke,
            ));
        }
        Icon::Blame => {
            painter.circle_stroke(
                pos2(left + area.width() * 0.24, top + area.height() * 0.28),
                area.width() * 0.14,
                stroke,
            );
            painter.add(Shape::line(
                vec![
                    pos2(left + area.width() * 0.06, bottom - area.height() * 0.08),
                    pos2(left + area.width() * 0.06, bottom - area.height() * 0.3),
                    pos2(left + area.width() * 0.24, bottom - area.height() * 0.42),
                    pos2(left + area.width() * 0.42, bottom - area.height() * 0.3),
                    pos2(left + area.width() * 0.42, bottom - area.height() * 0.08),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(left + area.width() * 0.54, mid_y - area.height() * 0.12),
                    pos2(right, mid_y - area.height() * 0.12),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(left + area.width() * 0.54, mid_y + area.height() * 0.14),
                    pos2(right, mid_y + area.height() * 0.14),
                ],
                stroke,
            ));
        }
        Icon::Theme => {
            painter.circle_stroke(center, area.width() * 0.4, stroke);
            for (x, y) in [(-0.16, -0.12), (0.12, -0.17), (-0.08, 0.15), (0.18, 0.1)] {
                painter.circle_filled(
                    pos2(center.x + area.width() * x, center.y + area.height() * y),
                    1.4,
                    color,
                );
            }
        }
        Icon::Globe => {
            let radius = area.width() * 0.42;
            painter.circle_stroke(center, radius, stroke);
            painter.add(Shape::line(
                vec![pos2(left + 1.0, mid_y), pos2(right - 1.0, mid_y)],
                stroke,
            ));
            let half_width = radius * 0.5;
            let mut points = Vec::new();
            for step in 0..=16 {
                let angle = std::f32::consts::PI * step as f32 / 16.0;
                points.push(pos2(
                    center.x + half_width * angle.cos(),
                    center.y - radius * angle.sin(),
                ));
            }
            painter.add(Shape::line(points, stroke));
        }
        Icon::Sparkles => {
            let star = |cx: f32, cy: f32, radius: f32| {
                let inner = radius * 0.3;
                let mut points = Vec::with_capacity(8);
                for step in 0..8 {
                    let angle =
                        std::f32::consts::TAU * step as f32 / 8.0 - std::f32::consts::FRAC_PI_2;
                    let r = if step % 2 == 0 { radius } else { inner };
                    points.push(pos2(cx + r * angle.cos(), cy + r * angle.sin()));
                }
                Shape::closed_line(points, stroke)
            };
            painter.add(star(center.x - 2.0, center.y + 1.0, area.width() * 0.3));
            painter.add(star(right - 1.0, top + 2.0, area.width() * 0.15));
        }
        Icon::Puzzle => {
            // Rounded square with a tab on the right and a notch on top.
            let body = Rect::from_min_max(
                pos2(left, top + area.height() * 0.18),
                pos2(right - area.width() * 0.16, bottom),
            );
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Inside);
            let tab = Rect::from_center_size(
                pos2(right - area.width() * 0.1, mid_y),
                Vec2::new(area.width() * 0.2, area.height() * 0.28),
            );
            painter.rect_stroke(tab, 2.0, stroke, egui::StrokeKind::Inside);
            painter.circle_stroke(
                pos2(mid_x, top + area.height() * 0.18),
                area.width() * 0.12,
                stroke,
            );
        }
        Icon::Book => {
            // Open book: two pages meeting at the spine.
            let spine_top = pos2(mid_x, top + area.height() * 0.16);
            let spine_bottom = pos2(mid_x, bottom - area.height() * 0.12);
            painter.add(Shape::line(vec![spine_top, spine_bottom], stroke));
            painter.add(Shape::line(
                vec![
                    spine_top,
                    pos2(left, top + area.height() * 0.28),
                    pos2(left, bottom - area.height() * 0.02),
                    spine_bottom,
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![
                    spine_top,
                    pos2(right, top + area.height() * 0.28),
                    pos2(right, bottom - area.height() * 0.02),
                    spine_bottom,
                ],
                stroke,
            ));
            for step in 1..3 {
                let y = top + area.height() * (0.28 + 0.22 * step as f32);
                painter.add(Shape::line(
                    vec![
                        pos2(left + area.width() * 0.12, y),
                        pos2(mid_x - area.width() * 0.1, y + 3.0),
                    ],
                    stroke,
                ));
                painter.add(Shape::line(
                    vec![
                        pos2(right - area.width() * 0.12, y),
                        pos2(mid_x + area.width() * 0.1, y + 3.0),
                    ],
                    stroke,
                ));
            }
        }
        Icon::Box => {
            // Isometric crate: top diamond, two side faces, and the front seam.
            let depth = area.height() * 0.26;
            let top_peak = pos2(mid_x, top);
            let right_peak = pos2(right, top + depth);
            let left_peak = pos2(left, top + depth);
            let center = pos2(mid_x, top + depth * 2.0);
            painter.add(Shape::closed_line(
                vec![
                    top_peak,
                    right_peak,
                    pos2(right, bottom - depth),
                    pos2(mid_x, bottom),
                    pos2(left, bottom - depth),
                    left_peak,
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![left_peak, center, right_peak],
                stroke,
            ));
            painter.add(Shape::line(vec![center, pos2(mid_x, bottom)], stroke));
        }
        Icon::ChevronDown => {
            let arm_x = area.width() * 0.46;
            let arm_y = area.height() * 0.46;
            painter.add(Shape::line(
                vec![
                    pos2(mid_x - arm_x, mid_y - arm_y),
                    pos2(mid_x, mid_y + arm_y),
                    pos2(mid_x + arm_x, mid_y - arm_y),
                ],
                stroke,
            ));
        }
        Icon::ChevronLeft => {
            let arm_x = area.width() * 0.46;
            let arm_y = area.height() * 0.46;
            painter.add(Shape::line(
                vec![
                    pos2(mid_x + arm_x, mid_y - arm_y),
                    pos2(mid_x - arm_x, mid_y),
                    pos2(mid_x + arm_x, mid_y + arm_y),
                ],
                stroke,
            ));
        }
        Icon::ChevronRight => {
            let arm_x = area.width() * 0.46;
            let arm_y = area.height() * 0.46;
            painter.add(Shape::line(
                vec![
                    pos2(mid_x - arm_x, mid_y - arm_y),
                    pos2(mid_x + arm_x, mid_y),
                    pos2(mid_x - arm_x, mid_y + arm_y),
                ],
                stroke,
            ));
        }
        Icon::Plus => {
            // Keep the plus inside its own slot so it never looks like it
            // touches the neighbouring title bar icon.
            let inset = area.width() * 0.16;
            let (left, right) = (left + inset, right - inset);
            let (top, bottom) = (top + inset, bottom - inset);
            painter.add(Shape::line(
                vec![pos2(mid_x, top), pos2(mid_x, bottom)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![pos2(left, mid_y), pos2(right, mid_y)],
                stroke,
            ));
        }
        Icon::Play => {
            painter.add(Shape::closed_line(
                vec![
                    pos2(left + 2.0, top),
                    pos2(right, mid_y),
                    pos2(left + 2.0, bottom),
                ],
                stroke,
            ));
        }
        Icon::Pause => {
            let offset = area.width() * 0.2;
            painter.add(Shape::line(
                vec![pos2(mid_x - offset, top), pos2(mid_x - offset, bottom)],
                Stroke::new(stroke.width + 0.8, stroke.color),
            ));
            painter.add(Shape::line(
                vec![pos2(mid_x + offset, top), pos2(mid_x + offset, bottom)],
                Stroke::new(stroke.width + 0.8, stroke.color),
            ));
        }
        Icon::WindowMinimize => {
            painter.add(Shape::line(
                vec![pos2(left + 1.0, mid_y), pos2(right - 1.0, mid_y)],
                stroke,
            ));
        }
        Icon::WindowMaximize => {
            painter.rect_stroke(area, 1.5, stroke, egui::StrokeKind::Inside);
        }
        Icon::WindowRestore => {
            let back = Rect::from_min_max(
                pos2(left + area.width() * 0.18, top),
                pos2(right, bottom - area.height() * 0.18),
            );
            painter.rect_stroke(back, 1.5, stroke, egui::StrokeKind::Inside);
            let front = Rect::from_min_max(
                pos2(left, top + area.height() * 0.18),
                pos2(right - area.width() * 0.18, bottom),
            );
            painter.rect_stroke(front, 1.5, stroke, egui::StrokeKind::Inside);
        }
        Icon::Image => {
            painter.rect_stroke(area, 2.0, stroke, egui::StrokeKind::Inside);
            painter.add(Shape::closed_line(
                vec![
                    pos2(left + area.width() * 0.12, bottom - area.height() * 0.18),
                    pos2(left + area.width() * 0.38, mid_y - area.height() * 0.08),
                    pos2(left + area.width() * 0.58, bottom - area.height() * 0.32),
                    pos2(left + area.width() * 0.74, mid_y),
                    pos2(right - area.width() * 0.12, bottom - area.height() * 0.18),
                ],
                stroke,
            ));
            painter.circle_filled(
                pos2(left + area.width() * 0.32, top + area.height() * 0.3),
                1.6,
                color,
            );
        }
    }
}
