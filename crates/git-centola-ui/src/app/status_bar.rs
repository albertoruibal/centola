use super::*;

impl CentolaApp {
    pub(in crate::app) fn status_bar(&mut self, ui: &mut egui::Ui) {
        let palette = theme::active_palette(ui);
        let small = |text: String, color: egui::Color32| {
            egui::RichText::new(text)
                .font(egui::FontId::new(
                    theme::STATUS_FONT_SIZE,
                    theme::monospace_family(),
                ))
                .color(color)
        };
        let in_flight = self.in_flight_action();
        ui.horizontal(|ui| {
            if let Some(status) = &self.state.status {
                let branch = status.branch.as_deref().unwrap_or("detached");
                controls::chip_sized(ui, branch, palette.text_muted, theme::STATUS_FONT_SIZE);
                if status.behind > 0 {
                    controls::chip_sized(
                        ui,
                        &format!("↓{}", status.behind),
                        palette.warning,
                        theme::STATUS_FONT_SIZE,
                    );
                }
                if status.ahead > 0 {
                    controls::chip_sized(
                        ui,
                        &format!("↑{}", status.ahead),
                        palette.success,
                        theme::STATUS_FONT_SIZE,
                    );
                }
            }
            if let Some(action) = in_flight {
                ui.add(egui::Spinner::new().size(theme::STATUS_FONT_SIZE));
                ui.label(small(action, palette.text_muted));
                if ui
                    .small_button(egui::RichText::new("cancel").size(theme::STATUS_FONT_SIZE))
                    .clicked()
                {
                    self.send(Command::Cancel {
                        request_id: RequestId(0),
                    });
                }
            } else {
                let running = self
                    .state
                    .activity
                    .as_ref()
                    .and_then(|activity| activity.running.as_ref())
                    .map(|running| running.command.clone());
                if let Some(command) = running {
                    ui.add(egui::Spinner::new().size(theme::STATUS_FONT_SIZE));
                    ui.label(small(format!("running {command}"), palette.text_muted));
                    if ui
                        .small_button(egui::RichText::new("cancel").size(theme::STATUS_FONT_SIZE))
                        .clicked()
                    {
                        self.send(Command::Cancel {
                            request_id: RequestId(0),
                        });
                    }
                } else if let Some(activity) = &self.state.activity
                    && let Some(last) = &activity.last
                {
                    let ok = last.success == Some(true);
                    controls::chip_sized(
                        ui,
                        if ok { "Ready" } else { "Failed" },
                        if ok { palette.success } else { palette.danger },
                        theme::STATUS_FONT_SIZE,
                    );
                    if !ok {
                        ui.label(small(
                            format!("{} failed", last.command),
                            palette.text_muted,
                        ));
                    }
                }
            }
            if let Some(status) = &self.state.status {
                let (label, color) = if status.clean {
                    ("clean".to_owned(), palette.success)
                } else {
                    (format!("{} changed", status.files.len()), palette.warning)
                };
                controls::chip_sized(ui, &label, color, theme::STATUS_FONT_SIZE);
            }
            if let Some(notice) = &self.state.notice {
                ui.label(small(notice.clone(), palette.text_muted));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(repo) = &self.state.repo {
                    ui.label(small(repo.path.display().to_string(), palette.text_muted));
                }
            });
        });
    }
}
