use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Vec2, pos2, vec2};
use git_centola_types::RefKind;

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Open,
    Folder,
    Refresh,
    Push,
    Pull,
    Branch,
    Tag,
    Terminal,
    Close,
    Search,
    Settings,
    Commit,
    Stash,
    History,
    Detail,
    Document,
    Review,
    Compare,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Plus,
    Play,
    Pause,
    WindowMinimize,
    WindowMaximize,
    WindowRestore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefIcon {
    Local,
    Remote,
    Tag,
    Stash,
}

const REF_LOCAL_PATHS: &[&str] = &[
    "M4.9 4.4 V11.6",
    "M11.1 4.6 V6.1 A3.1 3.1 0 0 1 8 9.2 H4.9",
    "M3.6 3.2 a1.3 1.3 0 1 0 2.6 0 a1.3 1.3 0 1 0 -2.6 0",
    "M3.6 12.8 a1.3 1.3 0 1 0 2.6 0 a1.3 1.3 0 1 0 -2.6 0",
    "M9.8 3.2 a1.3 1.3 0 1 0 2.6 0 a1.3 1.3 0 1 0 -2.6 0",
];

const REF_REMOTE_PATHS: &[&str] = &[
    "M2.5 8 a5.5 5.5 0 1 0 11 0 a5.5 5.5 0 1 0 -11 0",
    "M8 2.5 c2.2 1.6 2.2 9.4 0 11 c-2.2-1.6-2.2-9.4 0-11",
    "M2.7 6 H13.3",
    "M2.7 10 H13.3",
];

const REF_TAG_PATHS: &[&str] = &[
    "M2.6 2.6 H7.9 L13.4 8.1 L8.1 13.4 L2.6 7.9 Z",
    "M5.1 4.5 a1.1 1.1 0 1 0 2.2 0 a1.1 1.1 0 1 0 -2.2 0",
];

const REF_STASH_PATHS: &[&str] = &[
    "M2.8 5.5 H13.2 V12.6 A0.9 0.9 0 0 1 12.3 13.5 H3.7 A0.9 0.9 0 0 1 2.8 12.6 Z",
    "M2.2 2.5 H13.8 V5.5 H2.2 Z",
    "M6.6 8.4 H9.4",
];

impl RefIcon {
    fn paths(self) -> &'static [&'static str] {
        match self {
            Self::Local => REF_LOCAL_PATHS,
            Self::Remote => REF_REMOTE_PATHS,
            Self::Tag => REF_TAG_PATHS,
            Self::Stash => REF_STASH_PATHS,
        }
    }

    pub fn from_ref_kind(kind: RefKind) -> Option<Self> {
        match kind {
            RefKind::Head | RefKind::Other => None,
            RefKind::Branch => Some(Self::Local),
            RefKind::RemoteBranch => Some(Self::Remote),
            RefKind::Tag => Some(Self::Tag),
        }
    }
}

pub fn ref_icon(reference: &str) -> Option<RefIcon> {
    let reference = reference.trim();
    if reference.is_empty() || reference == "HEAD" {
        return None;
    }
    if reference.starts_with("tag: ") {
        return Some(RefIcon::Tag);
    }
    if let Some((head, branch)) = reference.split_once(" -> ") {
        if head == "HEAD" && !branch.starts_with("refs/remotes/") {
            return Some(RefIcon::Local);
        }
        return Some(RefIcon::Remote);
    }
    if reference.starts_with("refs/tags/") {
        Some(RefIcon::Tag)
    } else if reference.starts_with("refs/remotes/") {
        Some(RefIcon::Remote)
    } else if reference.starts_with("refs/heads/") {
        Some(RefIcon::Local)
    } else if reference.starts_with("stash@{") {
        Some(RefIcon::Stash)
    } else if reference.contains('/') {
        Some(RefIcon::Remote)
    } else {
        Some(RefIcon::Local)
    }
}

pub fn ref_label(reference: &str) -> &str {
    let reference = reference.trim();
    let reference = reference
        .strip_prefix("HEAD -> ")
        .or_else(|| reference.strip_prefix("tag: "))
        .unwrap_or(reference);
    reference
        .strip_prefix("refs/heads/")
        .or_else(|| reference.strip_prefix("refs/remotes/"))
        .or_else(|| reference.strip_prefix("refs/tags/"))
        .unwrap_or(reference)
}

pub fn ref_chip_label(reference: &str) -> &str {
    let label = ref_label(reference);
    label.strip_prefix("origin/").unwrap_or(label)
}

pub fn is_current_branch(reference: &str) -> bool {
    reference.trim().starts_with("HEAD -> ")
}

pub fn ref_icon_widget(ui: &mut egui::Ui, icon: RefIcon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_ref(ui.painter(), rect, icon, color);
}

pub fn paint_ref(painter: &egui::Painter, rect: Rect, icon: RefIcon, color: Color32) {
    let scale = rect.width().min(rect.height()) / 16.0;
    let origin = rect.center() - vec2(8.0 * scale, 8.0 * scale);
    let stroke = Stroke::new((1.4 * scale).max(1.0), color);
    for path in icon.paths() {
        paint_svg_path(painter, path, origin, scale, stroke);
    }
}

fn paint_svg_path(painter: &egui::Painter, path: &str, origin: Pos2, scale: f32, stroke: Stroke) {
    let tokens = tokenize_path(path);
    let map = |x: f32, y: f32| origin + vec2(x * scale, y * scale);
    let mut index = 0;
    let mut command = None;
    let mut current = (0.0_f32, 0.0_f32);
    let mut subpath_start = current;
    let mut points: Vec<Pos2> = Vec::new();

    while index < tokens.len() {
        if let PathToken::Command(letter) = tokens[index] {
            command = Some(letter);
            index += 1;
        }
        let Some(letter) = command else {
            break;
        };
        let relative = letter.is_ascii_lowercase();
        match letter.to_ascii_uppercase() {
            'M' => {
                let Some(values) = take_numbers(&tokens, &mut index, 2) else {
                    break;
                };
                let (x, y) = offset_point((values[0], values[1]), current, relative);
                flush_points(&mut points, painter, stroke);
                current = (x, y);
                subpath_start = current;
                points.push(map(x, y));
                command = Some(if relative { 'l' } else { 'L' });
            }
            'L' => {
                let Some(values) = take_numbers(&tokens, &mut index, 2) else {
                    break;
                };
                let (x, y) = offset_point((values[0], values[1]), current, relative);
                current = (x, y);
                points.push(map(x, y));
            }
            'H' => {
                let Some(values) = take_numbers(&tokens, &mut index, 1) else {
                    break;
                };
                let x = values[0] + if relative { current.0 } else { 0.0 };
                current = (x, current.1);
                points.push(map(current.0, current.1));
            }
            'V' => {
                let Some(values) = take_numbers(&tokens, &mut index, 1) else {
                    break;
                };
                let y = values[0] + if relative { current.1 } else { 0.0 };
                current = (current.0, y);
                points.push(map(current.0, current.1));
            }
            'C' => {
                let Some(values) = take_numbers(&tokens, &mut index, 6) else {
                    break;
                };
                let control1 = offset_point((values[0], values[1]), current, relative);
                let control2 = offset_point((values[2], values[3]), current, relative);
                let end = offset_point((values[4], values[5]), current, relative);
                points.extend(
                    cubic_points(current, control1, control2, end)
                        .into_iter()
                        .map(|(x, y)| map(x, y)),
                );
                current = end;
            }
            'A' => {
                let Some(values) = take_numbers(&tokens, &mut index, 7) else {
                    break;
                };
                let end = offset_point((values[5], values[6]), current, relative);
                points.extend(
                    arc_points(
                        current,
                        (values[0], values[1]),
                        values[2],
                        values[3] != 0.0,
                        values[4] != 0.0,
                        end,
                    )
                    .into_iter()
                    .map(|(x, y)| map(x, y)),
                );
                current = end;
            }
            'Z' => {
                if !points.is_empty() {
                    points.push(map(subpath_start.0, subpath_start.1));
                    flush_points(&mut points, painter, stroke);
                }
                current = subpath_start;
            }
            _ => break,
        }
    }
    flush_points(&mut points, painter, stroke);
}

fn offset_point(point: (f32, f32), origin: (f32, f32), relative: bool) -> (f32, f32) {
    if relative {
        (point.0 + origin.0, point.1 + origin.1)
    } else {
        point
    }
}

fn flush_points(points: &mut Vec<Pos2>, painter: &egui::Painter, stroke: Stroke) {
    if points.len() >= 2 {
        painter.add(Shape::line(std::mem::take(points), stroke));
    } else {
        points.clear();
    }
}

#[derive(Debug, Clone, Copy)]
enum PathToken {
    Command(char),
    Number(f32),
}

fn tokenize_path(path: &str) -> Vec<PathToken> {
    let bytes = path.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_alphabetic() {
            tokens.push(PathToken::Command(byte as char));
            index += 1;
        } else if byte == b',' || byte.is_ascii_whitespace() {
            index += 1;
        } else {
            let start = index;
            if matches!(byte, b'+' | b'-') {
                index += 1;
            }
            while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
                index += 1;
            }
            if let Ok(value) = path[start..index].parse::<f32>() {
                tokens.push(PathToken::Number(value));
            } else {
                index = start + 1;
            }
        }
    }
    tokens
}

fn take_numbers(tokens: &[PathToken], index: &mut usize, count: usize) -> Option<Vec<f32>> {
    let mut values = Vec::with_capacity(count);
    for _ in 0..count {
        match tokens.get(*index) {
            Some(PathToken::Number(value)) => {
                values.push(*value);
                *index += 1;
            }
            _ => return None,
        }
    }
    Some(values)
}

fn cubic_points(
    start: (f32, f32),
    control1: (f32, f32),
    control2: (f32, f32),
    end: (f32, f32),
) -> Vec<(f32, f32)> {
    let mut points = Vec::with_capacity(12);
    for step in 1..=12 {
        let t = step as f32 / 12.0;
        let complement = 1.0 - t;
        let x = complement * complement * complement * start.0
            + 3.0 * complement * complement * t * control1.0
            + 3.0 * complement * t * t * control2.0
            + t * t * t * end.0;
        let y = complement * complement * complement * start.1
            + 3.0 * complement * complement * t * control1.1
            + 3.0 * complement * t * t * control2.1
            + t * t * t * end.1;
        points.push((x, y));
    }
    points
}

fn arc_points(
    start: (f32, f32),
    radii: (f32, f32),
    rotation_degrees: f32,
    large_arc: bool,
    sweep: bool,
    end: (f32, f32),
) -> Vec<(f32, f32)> {
    let (mut rx, mut ry) = (radii.0.abs(), radii.1.abs());
    if rx < f32::EPSILON || ry < f32::EPSILON || start == end {
        return vec![end];
    }

    let phi = rotation_degrees.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx = (start.0 - end.0) / 2.0;
    let dy = (start.1 - end.1) / 2.0;
    let x1p = cos_phi * dx + sin_phi * dy;
    let y1p = -sin_phi * dx + cos_phi * dy;

    let lambda = x1p * x1p / (rx * rx) + y1p * y1p / (ry * ry);
    if lambda > 1.0 {
        let scale = lambda.sqrt();
        rx *= scale;
        ry *= scale;
    }

    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let numerator = (rx2 * ry2 - rx2 * y1p * y1p - ry2 * x1p * x1p).max(0.0);
    let denominator = rx2 * y1p * y1p + ry2 * x1p * x1p;
    let mut coefficient = if denominator > 0.0 {
        (numerator / denominator).sqrt()
    } else {
        0.0
    };
    if large_arc == sweep {
        coefficient = -coefficient;
    }

    let cxp = coefficient * rx * y1p / ry;
    let cyp = -coefficient * ry * x1p / rx;
    let cx = cos_phi * cxp - sin_phi * cyp + (start.0 + end.0) / 2.0;
    let cy = sin_phi * cxp + cos_phi * cyp + (start.1 + end.1) / 2.0;

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let start_angle = (uy).atan2(ux);
    let mut delta = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    }

    let steps = ((delta.abs() / (std::f32::consts::TAU / 32.0)).ceil() as usize).max(2);
    let mut points = Vec::with_capacity(steps);
    for step in 1..=steps {
        let theta = start_angle + delta * step as f32 / steps as f32;
        let (sin_theta, cos_theta) = theta.sin_cos();
        let x = cos_phi * rx * cos_theta - sin_phi * ry * sin_theta + cx;
        let y = sin_phi * rx * cos_theta + cos_phi * ry * sin_theta + cy;
        points.push((x, y));
    }
    if let Some(last) = points.last_mut() {
        *last = end;
    }
    points
}

pub fn button(ui: &mut egui::Ui, icon: Icon, tooltip: &str, enabled: bool) -> Response {
    button_sized(ui, icon, tooltip, enabled, vec2(30.0, 28.0))
}

pub fn small_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str, enabled: bool) -> Response {
    button_sized(ui, icon, tooltip, enabled, vec2(16.0, 16.0))
}

pub fn compact_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str, enabled: bool) -> Response {
    button_sized(ui, icon, tooltip, enabled, vec2(24.0, 24.0))
}

fn button_sized(
    ui: &mut egui::Ui,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
    size: Vec2,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let visuals = ui.style().interact(&response);
    if enabled && (response.hovered() || response.has_focus()) {
        ui.painter()
            .rect_filled(rect.shrink(2.0), 4.0, visuals.bg_fill);
    }
    let color = if enabled {
        visuals.fg_stroke.color
    } else {
        ui.visuals().weak_text_color()
    };
    paint(ui.painter(), rect, icon, color);
    response.on_hover_text(tooltip)
}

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
        Icon::ChevronDown => {
            painter.add(Shape::line(
                vec![
                    pos2(left + 3.0, mid_y - 2.0),
                    pos2(mid_x, mid_y + 3.0),
                    pos2(right - 3.0, mid_y - 2.0),
                ],
                stroke,
            ));
        }
        Icon::ChevronLeft => {
            painter.add(Shape::line(
                vec![
                    pos2(mid_x + 2.0, top + 3.0),
                    pos2(mid_x - 3.0, mid_y),
                    pos2(mid_x + 2.0, bottom - 3.0),
                ],
                stroke,
            ));
        }
        Icon::ChevronRight => {
            painter.add(Shape::line(
                vec![
                    pos2(mid_x - 2.0, top + 3.0),
                    pos2(mid_x + 3.0, mid_y),
                    pos2(mid_x - 2.0, bottom - 3.0),
                ],
                stroke,
            ));
        }
        Icon::Plus => {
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
    }
}

/// Paint the Centola mark: a Galician spider crab (*centola*) whose eyes are
/// commit nodes, tying the mascot to the git theme.
pub fn paint_logo(painter: &egui::Painter, rect: Rect) {
    paint_logo_colored(painter, rect, Color32::from_rgb(229, 72, 77));
}

fn paint_logo_colored(painter: &egui::Painter, rect: Rect, accent: Color32) {
    let scale = rect.width().min(rect.height()) / 64.0;
    let point = |x: f32, y: f32| {
        pos2(
            rect.left() + rect.width() * x / 64.0,
            rect.top() + rect.height() * y / 64.0,
        )
    };
    let light = Color32::from_rgb(255, 236, 236);
    let dark = Color32::from_rgb(24, 27, 34);
    let leg_stroke = Stroke::new((2.6 * scale).max(1.0), accent);
    let claw_stroke = Stroke::new((2.8 * scale).max(1.0), accent);

    let polyline = |points: &[(f32, f32)]| {
        egui::Shape::line(
            points
                .iter()
                .map(|(x, y)| point(*x, *y))
                .collect::<Vec<_>>(),
            leg_stroke,
        )
    };
    for leg in [
        [(20.0, 32.0), (13.0, 25.0), (7.0, 22.0)],
        [(19.0, 36.0), (11.0, 31.0), (4.0, 29.0)],
        [(19.0, 40.0), (11.0, 44.0), (5.0, 47.0)],
        [(21.0, 44.0), (14.0, 51.0), (10.0, 56.0)],
        [(44.0, 32.0), (51.0, 25.0), (57.0, 22.0)],
        [(45.0, 36.0), (53.0, 31.0), (60.0, 29.0)],
        [(45.0, 40.0), (53.0, 44.0), (59.0, 47.0)],
        [(43.0, 44.0), (50.0, 51.0), (54.0, 56.0)],
    ] {
        painter.add(polyline(&leg));
    }

    painter.add(egui::Shape::line(
        vec![
            point(21.0, 31.0),
            point(15.0, 25.0),
            point(11.0, 20.0),
            point(6.0, 18.0),
        ],
        claw_stroke,
    ));
    painter.add(egui::Shape::line(
        vec![point(11.0, 20.0), point(9.0, 14.0)],
        claw_stroke,
    ));
    painter.add(egui::Shape::line(
        vec![
            point(43.0, 31.0),
            point(49.0, 25.0),
            point(53.0, 20.0),
            point(58.0, 18.0),
        ],
        claw_stroke,
    ));
    painter.add(egui::Shape::line(
        vec![point(53.0, 20.0), point(55.0, 14.0)],
        claw_stroke,
    ));

    painter.add(egui::Shape::ellipse_filled(
        point(32.0, 37.0),
        vec2(15.0 * scale, 10.5 * scale),
        accent,
    ));
    painter.add(egui::Shape::ellipse_filled(
        point(29.0, 33.0),
        vec2(7.5 * scale, 3.4 * scale),
        Color32::from_rgba_unmultiplied(255, 255, 255, 48),
    ));

    painter.add(egui::Shape::line(
        vec![point(27.0, 31.0), point(25.0, 25.0)],
        Stroke::new((2.0 * scale).max(1.0), accent),
    ));
    painter.add(egui::Shape::line(
        vec![point(37.0, 31.0), point(39.0, 25.0)],
        Stroke::new((2.0 * scale).max(1.0), accent),
    ));
    for eye in [(25.0, 24.0), (39.0, 24.0)] {
        painter.circle_filled(point(eye.0, eye.1), 3.0 * scale, light);
        painter.circle_filled(point(eye.0, eye.1), 1.3 * scale, dark);
    }
}

/// Paint the agent mark: the centola mascot wearing round glasses.
pub fn paint_agent_logo(painter: &egui::Painter, rect: Rect) {
    paint_logo_colored(painter, rect, Color32::from_rgb(74, 144, 255));
    let scale = rect.width().min(rect.height()) / 64.0;
    let point = |x: f32, y: f32| {
        pos2(
            rect.left() + rect.width() * x / 64.0,
            rect.top() + rect.height() * y / 64.0,
        )
    };
    let frame = Stroke::new((2.0 * scale).max(1.0), Color32::from_rgb(12, 13, 17));
    for (x, y) in [(24.0, 24.0), (40.0, 24.0)] {
        let center = point(x, y);
        let radius = 8.0 * scale;
        painter.circle_stroke(center, radius, frame);
    }
    painter.add(egui::Shape::line(
        vec![point(31.0, 24.0), point(33.0, 24.0)],
        frame,
    ));
    painter.add(egui::Shape::line(
        vec![point(16.0, 23.5), point(10.0, 21.0)],
        frame,
    ));
    painter.add(egui::Shape::line(
        vec![point(48.0, 23.5), point(54.0, 21.0)],
        frame,
    ));
}

/// Inline Axente Centola mark for buttons and menu items.
pub fn agent_icon(size: f32) -> egui::Atom<'static> {
    egui::Atom::paint(egui::vec2(size, size), |ui, args| {
        paint_agent_logo(ui.painter(), args.rect.shrink(1.0));
    })
}

const MARK_BUTTON_WIDTH: f32 = 30.0;
const MARK_BUTTON_HEIGHT: f32 = 28.0;
const MARK_SIZE: f32 = 24.0;
const AGENT_SPINNER_SIZE: f32 = 16.0;
const AGENT_ICON_GAP: f32 = 4.0;
const WORDMARK: &str = "Centola";
const WORDMARK_GAP: f32 = 6.0;
const LOGO_BUTTON_PADDING: f32 = 4.0;

/// Toolbar button for the Centola wordmark and plain mark. The text and mark
/// share one click target, so either opens About, and both highlight together.
pub fn logo_button(ui: &mut egui::Ui, tooltip: &str) -> Response {
    let font = egui::FontId::new(theme::CONTROL_FONT_SIZE, theme::semibold_family());
    let galley = ui
        .painter()
        .layout_no_wrap(WORDMARK.to_owned(), font, Color32::PLACEHOLDER);
    let width = LOGO_BUTTON_PADDING * 2.0 + galley.size().x + WORDMARK_GAP + MARK_SIZE;
    let (rect, response) = ui.allocate_exact_size(vec2(width, MARK_BUTTON_HEIGHT), Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect.shrink(2.0), 4.0, visuals.bg_fill);
    }
    let (text_rect, mark_rect) = logo_layout(rect, galley.size());
    ui.painter()
        .galley(text_rect.left_top(), galley, visuals.fg_stroke.color);
    paint_logo(ui.painter(), mark_rect);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, WORDMARK));
    response.on_hover_text(tooltip)
}

/// Splits the wordmark button into its text and mark rectangles.
fn logo_layout(rect: Rect, text_size: Vec2) -> (Rect, Rect) {
    let text_rect = Rect::from_min_size(
        pos2(
            rect.left() + LOGO_BUTTON_PADDING,
            rect.center().y - text_size.y / 2.0,
        ),
        text_size,
    );
    let mark_rect = Rect::from_center_size(
        pos2(
            rect.right() - LOGO_BUTTON_PADDING - MARK_SIZE / 2.0,
            rect.center().y,
        ),
        Vec2::splat(MARK_SIZE),
    );
    (text_rect, mark_rect)
}

/// Toolbar button for the agent window. Reserves room for the spinner next to
/// the agent mark so a running review never replaces or shifts the mark. Hover
/// and click feedback stays on the mark, matching the other toolbar buttons.
pub fn agent_button(ui: &mut egui::Ui, busy: bool, tooltip: &str) -> Response {
    let width = MARK_BUTTON_WIDTH + AGENT_ICON_GAP + AGENT_SPINNER_SIZE;
    let (rect, allocated) = ui.allocate_exact_size(vec2(width, MARK_BUTTON_HEIGHT), Sense::hover());
    let button_rect = agent_button_rect(rect);
    let response = ui.interact(button_rect, allocated.id.with("button"), Sense::click());
    let (_, spinner_rect) = agent_button_layout(rect, busy);
    let visuals = paint_mark_button(ui, button_rect, &response, paint_agent_logo);
    if let Some(spinner_rect) = spinner_rect {
        ui.place(
            spinner_rect,
            egui::Spinner::new()
                .size(AGENT_SPINNER_SIZE)
                .color(visuals.fg_stroke.color),
        );
    }
    response.on_hover_text(tooltip)
}

/// Paints the shared mark button chrome (hover fill, centered mark, hover
/// cursor) used by both the plain and agent marks.
fn paint_mark_button(
    ui: &mut egui::Ui,
    button_rect: Rect,
    response: &Response,
    paint: impl FnOnce(&egui::Painter, Rect),
) -> egui::style::WidgetVisuals {
    let visuals = ui.style().interact(response);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(button_rect.shrink(2.0), 4.0, visuals.bg_fill);
    }
    paint(
        ui.painter(),
        Rect::from_center_size(button_rect.center(), Vec2::splat(MARK_SIZE)),
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    *visuals
}

fn agent_button_rect(rect: Rect) -> Rect {
    Rect::from_min_size(rect.min, vec2(MARK_BUTTON_WIDTH, rect.height()))
}

fn agent_button_layout(rect: Rect, busy: bool) -> (Rect, Option<Rect>) {
    let button_rect = agent_button_rect(rect);
    let logo_rect = Rect::from_center_size(button_rect.center(), Vec2::splat(MARK_SIZE));
    let spinner_rect = busy.then(|| {
        Rect::from_center_size(
            pos2(
                button_rect.right() + AGENT_ICON_GAP + AGENT_SPINNER_SIZE / 2.0,
                rect.center().y,
            ),
            Vec2::splat(AGENT_SPINNER_SIZE),
        )
    });
    (logo_rect, spinner_rect)
}

pub fn initials(name: &str) -> String {
    let mut parts = name.split_whitespace();
    let first = parts.next().unwrap_or("");
    let last = parts.next_back().unwrap_or("");
    match (first.chars().next(), last.chars().next()) {
        (Some(a), Some(b)) if !last.is_empty() && first != last => {
            format!("{}{}", a.to_uppercase(), b.to_uppercase())
        }
        (Some(a), _) => a.to_uppercase().to_string(),
        _ => "?".to_owned(),
    }
}

pub fn avatar_color(name: &str) -> Color32 {
    let mut hash = 0u32;
    for byte in name.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(byte as u32);
    }
    let hue = (hash % 360) as f32;
    let (r, g, b) = hsl_to_rgb(hue / 360.0, 0.55, 0.55);
    Color32::from_rgb(r, g, b)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h * 6.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        ((r + m) * 255.0).clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).clamp(0.0, 255.0) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_initials_from_names() {
        assert_eq!(initials("Ada Lovelace"), "AL");
        assert_eq!(initials("Grace"), "G");
        assert_eq!(initials(""), "?");
    }

    #[test]
    fn avatar_colors_are_deterministic() {
        assert_eq!(avatar_color("Ada Lovelace"), avatar_color("Ada Lovelace"));
        assert_ne!(avatar_color("Ada Lovelace"), avatar_color("Grace Hopper"));
    }

    #[test]
    fn classifies_and_shortens_ref_decorations() {
        assert_eq!(ref_icon("HEAD"), None);
        assert_eq!(ref_icon("main"), Some(RefIcon::Local));
        assert_eq!(ref_icon("HEAD -> main"), Some(RefIcon::Local));
        assert_eq!(ref_icon("origin/main"), Some(RefIcon::Remote));
        assert_eq!(
            ref_icon("origin/HEAD -> origin/main"),
            Some(RefIcon::Remote)
        );
        assert_eq!(ref_icon("tag: v1"), Some(RefIcon::Tag));
        assert_eq!(ref_icon("refs/heads/main"), Some(RefIcon::Local));
        assert_eq!(ref_icon("stash@{0}"), Some(RefIcon::Stash));

        assert_eq!(ref_label("HEAD -> main"), "main");
        assert_eq!(ref_label("tag: v1"), "v1");
        assert_eq!(ref_label("refs/remotes/origin/main"), "origin/main");

        assert_eq!(ref_chip_label("origin/main"), "main");
        assert_eq!(ref_chip_label("refs/remotes/origin/main"), "main");
        assert_eq!(ref_chip_label("HEAD -> main"), "main");
        assert_eq!(ref_chip_label("upstream/main"), "upstream/main");

        assert!(is_current_branch("HEAD -> main"));
        assert!(is_current_branch(" HEAD -> feature/x "));
        assert!(!is_current_branch("main"));
        assert!(!is_current_branch("origin/main"));
        assert!(!is_current_branch("origin/HEAD -> origin/main"));
    }

    #[test]
    fn agent_button_keeps_the_mark_beside_the_spinner() {
        let rect = Rect::from_min_size(
            pos2(0.0, 0.0),
            vec2(
                MARK_BUTTON_WIDTH + AGENT_ICON_GAP + AGENT_SPINNER_SIZE,
                MARK_BUTTON_HEIGHT,
            ),
        );

        let button = agent_button_rect(rect);
        assert_eq!(button.width(), MARK_BUTTON_WIDTH);

        let (logo, spinner) = agent_button_layout(rect, true);
        let spinner = spinner.expect("spinner while busy");
        assert!(logo.left() >= button.left() && logo.right() <= button.right());
        assert!(spinner.left() >= button.right());
        assert!(spinner.right() <= rect.right());
        assert!(logo.right() <= spinner.left());

        let (idle_logo, idle_spinner) = agent_button_layout(rect, false);
        assert_eq!(idle_logo, logo);
        assert!(idle_spinner.is_none());
    }

    #[test]
    fn logo_button_places_wordmark_before_the_mark() {
        let text = vec2(56.0, 16.0);
        let width = LOGO_BUTTON_PADDING * 2.0 + text.x + WORDMARK_GAP + MARK_SIZE;
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, MARK_BUTTON_HEIGHT));

        let (text_rect, mark_rect) = logo_layout(rect, text);
        assert!(text_rect.left() >= rect.left());
        assert!((text_rect.right() + WORDMARK_GAP - mark_rect.left()).abs() < 0.01);
        assert!((mark_rect.width() - MARK_SIZE).abs() < 0.01);
        assert!(mark_rect.right() <= rect.right());
        assert!((text_rect.center().y - rect.center().y).abs() < 0.01);
        assert!((mark_rect.center().y - rect.center().y).abs() < 0.01);
    }

    #[test]
    fn path_tokens_cover_svg_commands_and_numbers() {
        let tokens = tokenize_path("M4.9 4.4 V11.6 A3.1 3.1 0 0 1 8 9.2");
        assert!(matches!(tokens[0], PathToken::Command('M')));
        assert!(matches!(tokens[1], PathToken::Number(value) if (value - 4.9).abs() < 0.001));
        assert!(matches!(tokens[3], PathToken::Command('V')));
        assert!(
            matches!(tokens.last(), Some(PathToken::Number(value)) if (*value - 9.2).abs() < 0.001)
        );
    }
}
