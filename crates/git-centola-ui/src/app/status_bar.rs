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
        controls::status_bar_row(ui, |ui| {
            if let Some(status) = &self.state.status {
                let branch = status.branch.as_deref().unwrap_or("detached");
                let branch_chip = controls::chip_button_sized(
                    ui,
                    branch,
                    palette.text_muted,
                    theme::STATUS_FONT_SIZE,
                )
                .on_hover_text(format!("Branch {branch} · Click to copy"));
                if branch_chip.clicked() {
                    ui.ctx().copy_text(branch.to_owned());
                }
                if status.behind > 0 {
                    controls::chip_sized(
                        ui,
                        &format!("↓{}", status.behind),
                        palette.warning,
                        theme::STATUS_FONT_SIZE,
                    )
                    .on_hover_text(format!("{} commits behind upstream", status.behind));
                }
                if status.ahead > 0 {
                    controls::chip_sized(
                        ui,
                        &format!("↑{}", status.ahead),
                        palette.success,
                        theme::STATUS_FONT_SIZE,
                    )
                    .on_hover_text(format!("{} commits ahead of upstream", status.ahead));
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
                let (label, color, tooltip) = if status.clean {
                    (
                        "clean".to_owned(),
                        palette.success,
                        "Working tree clean".to_owned(),
                    )
                } else {
                    (
                        format!("{} changed", status.files.len()),
                        palette.warning,
                        format!(
                            "{} uncommitted {}",
                            status.files.len(),
                            if status.files.len() == 1 {
                                "change"
                            } else {
                                "changes"
                            }
                        ),
                    )
                };
                controls::chip_sized(ui, &label, color, theme::STATUS_FONT_SIZE)
                    .on_hover_text(tooltip);
            }
            if let Some(notice) = &self.state.notice {
                ui.add(egui::Label::new(small(notice.clone(), palette.text_muted)).truncate());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(repo) = &self.state.repo {
                    let full = repo.path.display().to_string();
                    let font =
                        egui::FontId::new(theme::STATUS_FONT_SIZE, theme::monospace_family());
                    let char_width = ui
                        .ctx()
                        .fonts_mut(|fonts| fonts.glyph_width(&font, '0'))
                        .max(1.0);
                    let cols = ((ui.available_width() / char_width).floor() as usize).max(8);
                    let shown = ellipsize_left(&full, cols);
                    let path = ui
                        .add(
                            egui::Label::new(small(shown, palette.text_muted))
                                .truncate()
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_text(format!("{full}\nClick to copy path"));
                    if path.clicked() {
                        ui.ctx().copy_text(full);
                    }
                }
            });
        });
    }
}
