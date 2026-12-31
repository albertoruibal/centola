use super::*;
use crate::agent::SessionTabStatus;

/// Paint the session tab status mark: a green dot while the session is
/// running, a muted hollow ring when it is paused or finished with nothing to
/// merge, and an amber ringed dot when it is paused or finished with changes
/// still waiting to merge. Used in place of the crab mark on session tabs.
pub fn paint_session_status(painter: &egui::Painter, rect: Rect, status: SessionTabStatus) {
    let center = rect.center();
    let radius = rect.width().min(rect.height()) * 0.3;
    match status {
        SessionTabStatus::Running => {
            let green = Color32::from_rgb(74, 222, 128);
            painter.circle_filled(
                center,
                radius * 1.6,
                Color32::from_rgba_unmultiplied(74, 222, 128, 48),
            );
            painter.circle_filled(center, radius, green);
        }
        SessionTabStatus::Changes => {
            let amber = Color32::from_rgb(251, 191, 36);
            painter.circle_stroke(center, radius, Stroke::new(1.4, amber));
            painter.circle_filled(center, radius * 0.45, amber);
        }
        SessionTabStatus::Idle => {
            let muted = Color32::from_rgb(113, 113, 122);
            painter.circle_stroke(center, radius, Stroke::new(1.4, muted));
        }
    }
}
