use super::*;

pub(super) fn paint_svg_path(
    painter: &egui::Painter,
    path: &str,
    origin: Pos2,
    scale: f32,
    stroke: Stroke,
) {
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

pub(super) fn offset_point(point: (f32, f32), origin: (f32, f32), relative: bool) -> (f32, f32) {
    if relative {
        (point.0 + origin.0, point.1 + origin.1)
    } else {
        point
    }
}

pub(super) fn flush_points(points: &mut Vec<Pos2>, painter: &egui::Painter, stroke: Stroke) {
    if points.len() >= 2 {
        painter.add(Shape::line(std::mem::take(points), stroke));
    } else {
        points.clear();
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum PathToken {
    Command(char),
    Number(f32),
}

pub(super) fn tokenize_path(path: &str) -> Vec<PathToken> {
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

pub(super) fn take_numbers(
    tokens: &[PathToken],
    index: &mut usize,
    count: usize,
) -> Option<Vec<f32>> {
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

pub(super) fn cubic_points(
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

pub(super) fn arc_points(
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
