use eframe::egui::{self, Align2, RichText, vec2};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub kind: ToastKind,
    pub created_at: f64,
    pub ttl: f64,
}

#[derive(Debug, Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

impl Toasts {
    pub fn push(&mut self, message: impl Into<String>, kind: ToastKind, now: f64) {
        let message = message.into();
        if message.is_empty() {
            return;
        }
        if let Some(existing) = self
            .items
            .iter_mut()
            .find(|toast| toast.message == message && toast.kind == kind)
        {
            existing.created_at = now;
            return;
        }
        self.items.push(Toast {
            message,
            kind,
            created_at: now,
            ttl: if kind == ToastKind::Error { 8.0 } else { 5.0 },
        });
        if self.items.len() > 5 {
            self.items.remove(0);
        }
    }

    pub fn expire(&mut self, now: f64) {
        self.items
            .retain(|toast| now - toast.created_at < toast.ttl);
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        if self.items.is_empty() {
            return;
        }
        let now = ui.input(|input| input.time);
        self.expire(now);
        let palette = theme::active_palette(ui);

        egui::Area::new(egui::Id::unique("centola-toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -44.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                ui.set_max_width(380.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                for toast in self.items.iter().rev() {
                    let color = match toast.kind {
                        ToastKind::Info => palette.accent,
                        ToastKind::Success => palette.success,
                        ToastKind::Error => palette.danger,
                    };
                    let age = (now - toast.created_at).max(0.0);
                    let reveal = ((age / 0.16).clamp(0.0, 1.0)) as f32;
                    egui::Frame::new()
                        .fill(palette.overlay.gamma_multiply(reveal))
                        .corner_radius(9)
                        .inner_margin(egui::Margin {
                            left: 10,
                            right: 14,
                            top: 9,
                            bottom: 9,
                        })
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 2,
                            color: palette.shadow().gamma_multiply(reveal),
                        })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (badge, _) =
                                    ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
                                ui.painter().circle_filled(
                                    badge.center(),
                                    10.0,
                                    color.gamma_multiply(0.18 * reveal),
                                );
                                ui.painter().circle_stroke(
                                    badge.center(),
                                    10.0,
                                    egui::Stroke::new(1.0, color.gamma_multiply(0.5 * reveal)),
                                );
                                let glyph = match toast.kind {
                                    ToastKind::Info => "i",
                                    ToastKind::Success => "\u{2713}",
                                    ToastKind::Error => "!",
                                };
                                ui.painter().text(
                                    badge.center(),
                                    Align2::CENTER_CENTER,
                                    glyph,
                                    egui::FontId::new(11.0, theme::semibold_family()),
                                    color.gamma_multiply(reveal),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(&toast.message)
                                        .font(egui::FontId::proportional(12.5))
                                        .color(palette.text.gamma_multiply(reveal)),
                                );
                            });
                        });
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expires_after_ttl() {
        let mut toasts = Toasts::default();
        toasts.push("saved", ToastKind::Success, 10.0);
        toasts.expire(12.0);
        assert_eq!(toasts.len(), 1);
        toasts.expire(16.0);
        assert!(toasts.is_empty());
    }

    #[test]
    fn refreshes_duplicate_messages_instead_of_stacking() {
        let mut toasts = Toasts::default();
        toasts.push("pushed", ToastKind::Info, 1.0);
        toasts.push("pushed", ToastKind::Info, 3.0);
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts.items[0].created_at, 3.0);
    }

    #[test]
    fn caps_the_queue() {
        let mut toasts = Toasts::default();
        for index in 0..8 {
            toasts.push(format!("message {index}"), ToastKind::Info, index as f64);
        }
        assert_eq!(toasts.len(), 5);
        assert_eq!(toasts.items.last().unwrap().message, "message 7");
    }
}
