use super::*;

/// Paint the Git mark: an orange diamond containing the white branch symbol.
pub fn paint_git_icon(painter: &egui::Painter, rect: Rect) {
    let scale = rect.width().min(rect.height()) / 64.0;
    let center = rect.center() + vec2(-32.0 * scale, -32.0 * scale);
    let rotate = |u: f32, v: f32| {
        let dx = u - 32.0;
        let dy = v - 32.0;
        center
            + vec2(
                (32.0 + (dx + dy) * std::f32::consts::FRAC_1_SQRT_2) * scale,
                (32.0 + (dy - dx) * std::f32::consts::FRAC_1_SQRT_2) * scale,
            )
    };

    // Rounded square, rotated into the familiar diamond.
    let (min, max, radius) = (10.0_f32, 54.0_f32, 7.0_f32);
    let mut diamond = Vec::with_capacity(32);
    let corners = [
        (max - radius, min + radius, -90.0_f32),
        (max - radius, max - radius, 0.0),
        (min + radius, max - radius, 90.0),
        (min + radius, min + radius, 180.0),
    ];
    for (cx, cy, start) in corners {
        for step in 0..=8 {
            let angle = (start + 90.0 * step as f32 / 8.0).to_radians();
            diamond.push(rotate(
                cx + radius * angle.cos(),
                cy + radius * angle.sin(),
            ));
        }
    }
    painter.add(Shape::convex_polygon(
        diamond,
        Color32::from_rgb(240, 80, 50),
        Stroke::NONE,
    ));

    let white = Color32::from_rgb(255, 255, 255);
    let stroke = Stroke::new((4.2 * scale).max(1.0), white);
    let ring = |u: f32, v: f32| {
        painter.circle_stroke(rotate(u, v), 5.6 * scale, stroke);
    };
    let node_gap = 7.0;
    painter.add(Shape::line(
        vec![
            rotate(24.0, 18.0 + node_gap),
            rotate(24.0, 46.0 - node_gap),
        ],
        stroke,
    ));
    painter.add(Shape::line(
        vec![rotate(24.0, 32.0), rotate(42.0 - node_gap, 32.0)],
        stroke,
    ));
    ring(24.0, 18.0);
    ring(24.0, 46.0);
    ring(42.0, 32.0);
}

/// Paint the Centola mark: a Galician spider crab (*centola*) whose eyes are
/// commit nodes, tying the mascot to the git theme.
pub fn paint_logo(painter: &egui::Painter, rect: Rect) {
    paint_logo_colored(painter, rect, Color32::from_rgb(229, 72, 77));
}

pub(super) fn paint_logo_colored(painter: &egui::Painter, rect: Rect, accent: Color32) {
    paint_logo_body(painter, rect, accent);
    paint_logo_eyes(painter, rect);
}

fn paint_logo_body(painter: &egui::Painter, rect: Rect, accent: Color32) {
    let scale = rect.width().min(rect.height()) / 64.0;
    let point = |x: f32, y: f32| {
        pos2(
            rect.left() + rect.width() * x / 64.0,
            rect.top() + rect.height() * y / 64.0,
        )
    };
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
}

fn paint_logo_eyes(painter: &egui::Painter, rect: Rect) {
    let scale = rect.width().min(rect.height()) / 64.0;
    let point = |x: f32, y: f32| {
        pos2(
            rect.left() + rect.width() * x / 64.0,
            rect.top() + rect.height() * y / 64.0,
        )
    };
    let light = Color32::from_rgb(255, 236, 236);
    let dark = Color32::from_rgb(24, 27, 34);
    for eye in [(25.0, 24.0), (39.0, 24.0)] {
        painter.circle_filled(point(eye.0, eye.1), 3.0 * scale, light);
        painter.circle_filled(point(eye.0, eye.1), 1.3 * scale, dark);
    }
}

/// Paint the coder mark: a green centola mascot with a moustache, tying it to
/// build/run work.
pub fn paint_coder_logo(painter: &egui::Painter, rect: Rect) {
    paint_logo_colored(painter, rect, Color32::from_rgb(76, 195, 138));
    let scale = rect.width().min(rect.height()) / 64.0;
    let point = |x: f32, y: f32| {
        pos2(
            rect.left() + rect.width() * x / 64.0,
            rect.top() + rect.height() * y / 64.0,
        )
    };
    let moustache = Stroke::new((2.4 * scale).max(1.0), Color32::from_rgb(24, 27, 34));
    painter.add(egui::Shape::line(
        vec![
            point(32.0, 35.0),
            point(28.0, 36.5),
            point(24.0, 36.0),
            point(21.0, 33.0),
        ],
        moustache,
    ));
    painter.add(egui::Shape::line(
        vec![
            point(32.0, 35.0),
            point(36.0, 36.5),
            point(40.0, 36.0),
            point(43.0, 33.0),
        ],
        moustache,
    ));
}

/// Paint the reviewer mark: the centola mascot wearing round glasses.
pub fn paint_reviewer_logo(painter: &egui::Painter, rect: Rect) {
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

/// Paint the auditor mark: an amber centola mascot wearing a snow hat,
/// representing security inspection.
pub fn paint_auditor_logo(painter: &egui::Painter, rect: Rect) {
    paint_logo_body(painter, rect, Color32::from_rgb(245, 166, 35));
    let scale = rect.width().min(rect.height()) / 64.0;
    let point = |x: f32, y: f32| {
        pos2(
            rect.left() + rect.width() * x / 64.0,
            rect.top() + rect.height() * y / 64.0,
        )
    };
    let frame_color = Color32::from_rgb(24, 27, 34);
    let snow = Color32::from_rgb(244, 249, 255);
    let icy = Color32::from_rgb(36, 74, 128);
    let outline = Stroke::new((1.8 * scale).max(1.0), frame_color);
    let hat_scale = 1.18;
    let hat_point =
        |x: f32, y: f32| point(32.0 + (x - 32.0) * hat_scale, 24.0 + (y - 24.0) * hat_scale);

    painter.add(egui::Shape::convex_polygon(
        vec![
            hat_point(27.0, 28.5),
            hat_point(29.0, 19.0),
            hat_point(30.5, 16.5),
            hat_point(33.5, 16.5),
            hat_point(35.0, 19.0),
            hat_point(37.0, 28.5),
        ],
        icy,
        outline,
    ));
    for (top, bottom) in [(29.6, 27.0), (32.0, 32.0), (34.4, 27.0)] {
        painter.add(egui::Shape::line(
            vec![hat_point(top, 17.5), hat_point(bottom, 27.5)],
            Stroke::new((1.1 * scale).max(1.0), snow.gamma_multiply(0.7)),
        ));
    }
    let brim = Rect::from_min_max(hat_point(22.5, 27.5), hat_point(41.5, 31.5));
    let brim_rounding = egui::CornerRadius::same((2.2 * scale) as u8);
    painter.rect_filled(brim, brim_rounding, snow);
    painter.rect_stroke(brim, brim_rounding, outline, egui::StrokeKind::Inside);
    let pom = hat_point(32.0, 13.5);
    painter.circle_filled(pom, 3.9 * scale, snow);
    painter.circle_stroke(pom, 3.9 * scale, outline);
    paint_logo_eyes(painter, rect);
}

/// Backwards-compatible alias for the reviewer mark.
pub fn paint_agent_logo(painter: &egui::Painter, rect: Rect) {
    paint_reviewer_logo(painter, rect);
}

fn logo_icon(size: f32, paint: fn(&egui::Painter, Rect)) -> egui::Atom<'static> {
    egui::Atom::paint(egui::vec2(size, size), move |ui, args| {
        paint(ui.painter(), args.rect.shrink(1.0));
    })
}

/// Inline coder mark for buttons and menu items.
pub fn coder_icon(size: f32) -> egui::Atom<'static> {
    logo_icon(size, paint_coder_logo)
}

/// Inline reviewer mark for buttons and menu items.
pub fn reviewer_icon(size: f32) -> egui::Atom<'static> {
    logo_icon(size, paint_reviewer_logo)
}

/// Inline auditor mark for buttons and menu items.
pub fn auditor_icon(size: f32) -> egui::Atom<'static> {
    logo_icon(size, paint_auditor_logo)
}

/// Backwards-compatible alias for the reviewer mark.
pub fn agent_icon(size: f32) -> egui::Atom<'static> {
    reviewer_icon(size)
}
