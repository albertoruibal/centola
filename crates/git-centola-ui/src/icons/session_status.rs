use crate::agent::SessionTabStatus;
use crate::theme::{ConversationPalette, Palette};
use eframe::egui::{self, Rect, Stroke};

/// Paint the session tab status mark: a question badge while the session is
/// waiting for the user's answer, a running dot while it is working, a muted
/// hollow ring when it is paused or finished with nothing to merge, and an
/// amber ringed dot when it is paused or finished with changes still waiting to
/// merge. Every color comes from the active theme palette. The question badge
/// uses the same radius as the other marks so every tab icon keeps the same
/// size. Used in place of the crab mark on session tabs.
pub fn paint_session_status(
    painter: &egui::Painter,
    rect: Rect,
    status: SessionTabStatus,
    palette: &Palette,
) {
    let colors = palette.conversation();
    let center = rect.center();
    let radius = rect.width().min(rect.height()) * 0.3;
    paint_session_status_colored(painter, center, radius, status, &colors);
}

fn paint_session_status_colored(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    status: SessionTabStatus,
    colors: &ConversationPalette,
) {
    match status {
        SessionTabStatus::Question => {
            let badge = radius;
            painter.circle_filled(center, badge, colors.status_question);
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(badge * 1.5),
                colors.status_question_text,
            );
        }
        SessionTabStatus::Running => {
            painter.circle_filled(center, radius * 1.6, colors.status_running_halo);
            painter.circle_filled(center, radius, colors.status_running);
        }
        SessionTabStatus::Changes => {
            painter.circle_stroke(center, radius, Stroke::new(1.4, colors.status_changes));
            painter.circle_filled(center, radius * 0.45, colors.status_changes);
        }
        SessionTabStatus::Idle => {
            painter.circle_stroke(center, radius, Stroke::new(1.4, colors.status_idle));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::theme::{DARK, LIGHT};

    #[test]
    fn status_colors_come_from_the_theme() {
        let dark = DARK.conversation();
        let light = LIGHT.conversation();
        assert_eq!(dark.status_running, DARK.success);
        assert_eq!(dark.status_idle, DARK.text_muted);
        assert_eq!(light.status_question, LIGHT.accent);
        assert_eq!(light.status_changes, LIGHT.warning);
        assert_ne!(dark.status_running, light.status_running);
        assert_eq!(dark.status_running_halo.a(), 48);
    }
}
