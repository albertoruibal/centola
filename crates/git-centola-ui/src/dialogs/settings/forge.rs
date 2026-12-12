use super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_forge(
        &mut self,
        ui: &mut egui::Ui,
        actions: &mut Vec<DialogAction>,
    ) {
        hint(
            ui,
            "Git hosting connections link this repository to GitLab or GitHub. Tokens are stored \
             locally in a 0600 config file and never shown again once saved.",
        );
        ui.add_space(4.0);
        field_row(ui, "Forge", |ui| {
            egui::ComboBox::from_id_salt("forge-preference")
                .selected_text(match self.forge {
                    ForgePreference::Auto => "Auto (from origin)",
                    ForgePreference::GitLab => "GitLab",
                    ForgePreference::GitHub => "GitHub",
                })
                .show_ui(ui, |ui| {
                    for (preference, label) in [
                        (ForgePreference::Auto, "Auto (from origin)"),
                        (ForgePreference::GitLab, "GitLab"),
                        (ForgePreference::GitHub, "GitHub"),
                    ] {
                        ui.selectable_value(&mut self.forge, preference, label);
                    }
                });
        });
        hint(
            ui,
            "Auto detects the forge from the repository's origin, falling back to GitLab.",
        );

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("GitLab");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Test").clicked() {
                    self.testing_forge = Some(ForgeKind::GitLab);
                    self.status = "Testing GitLab…".to_owned();
                    actions.push(DialogAction::UpdateSettings {
                        patch: self.patch(),
                    });
                    actions.push(DialogAction::TestForge {
                        forge: ForgeKind::GitLab,
                    });
                }
            });
        });
        ui.spacing_mut().indent = 32.0;
        ui.indent("gitlab-fields", |ui| {
            field_row(ui, "GitLab base URL", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.gitlab_base_url)
                        .hint_text("https://gitlab.com")
                        .desired_width(FIELD_WIDTH),
                );
            });
            field_row(ui, "Personal access token (api scope)", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.gitlab_token)
                        .password(true)
                        .hint_text("Leave blank to keep the saved token")
                        .desired_width(FIELD_WIDTH),
                );
            });
            ui.weak(if self.gitlab_has_token {
                "A token is saved. Leave the field blank to keep it."
            } else {
                "No token saved yet."
            });
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("GitHub");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Test").clicked() {
                    self.testing_forge = Some(ForgeKind::GitHub);
                    self.status = "Testing GitHub…".to_owned();
                    actions.push(DialogAction::UpdateSettings {
                        patch: self.patch(),
                    });
                    actions.push(DialogAction::TestForge {
                        forge: ForgeKind::GitHub,
                    });
                }
            });
        });
        ui.spacing_mut().indent = 32.0;
        ui.indent("github-fields", |ui| {
            field_row(ui, "GitHub API base URL", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.github_base_url)
                        .hint_text("https://api.github.com")
                        .desired_width(FIELD_WIDTH),
                );
            });
            field_row(ui, "Personal access token", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.github_token)
                        .password(true)
                        .hint_text("Leave blank to keep the saved token")
                        .desired_width(FIELD_WIDTH),
                );
            });
            ui.weak(if self.github_has_token {
                "A token is saved. Leave the field blank to keep it."
            } else {
                "No token saved yet."
            });
        });
    }
}
