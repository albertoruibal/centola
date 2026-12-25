use eframe::egui;
use git_centola_types::SkillRepositoryInfo;

use super::{DialogAction, header};

/// Choice between one of the known skill repositories and a custom one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SkillRepoChoice {
    #[default]
    Known,
    Custom,
}

/// Dialog that installs skill sets from a known repository or a custom URL.
#[derive(Debug, Default)]
pub struct SkillDownloadDialog {
    pub open: bool,
    pub repositories: Vec<SkillRepositoryInfo>,
    pub selected: usize,
    pub choice: SkillRepoChoice,
    pub custom: String,
    pub installing: Option<String>,
    pub status: String,
    pub error: String,
}

impl SkillDownloadDialog {
    pub fn start(&mut self) {
        self.open = true;
        self.selected = 0;
        self.choice = SkillRepoChoice::Known;
        self.status.clear();
        self.error.clear();
    }

    pub fn set_repositories(&mut self, repositories: Vec<SkillRepositoryInfo>) {
        self.repositories = repositories;
        if self.selected >= self.repositories.len() {
            self.selected = 0;
        }
    }

    pub fn set_installing(&mut self, repo: Option<String>) {
        self.installing = repo;
    }

    pub fn finish(&mut self, message: String) {
        self.installing = None;
        self.status = message;
        self.error.clear();
    }

    pub fn fail(&mut self, message: String) {
        self.installing = None;
        self.error = message;
    }

    fn confirm_enabled(&self) -> bool {
        self.installing.is_none() && self.reference().is_some()
    }

    fn reference(&self) -> Option<String> {
        match self.choice {
            SkillRepoChoice::Known => self
                .repositories
                .get(self.selected)
                .map(|repo| repo.id.clone()),
            SkillRepoChoice::Custom => {
                let custom = self.custom.trim();
                (!custom.is_empty()).then(|| custom.to_owned())
            }
        }
    }

    /// The GitHub URL the custom reference resolves to, when it is not
    /// already a full URL.
    fn custom_url(&self) -> Option<String> {
        let reference = self.custom.trim();
        if reference.is_empty() || reference.contains("://") {
            return None;
        }
        let repo = reference.split('@').next().unwrap_or(reference);
        let repo = repo.trim_matches('/');
        (!repo.is_empty()).then(|| format!("https://github.com/{repo}"))
    }

    fn show_known(&mut self, ui: &mut egui::Ui) {
        if self.repositories.is_empty() {
            ui.weak("No known repositories available.");
            return;
        }
        self.selected = self.selected.min(self.repositories.len() - 1);
        let selected = self.repositories[self.selected].clone();
        egui::ComboBox::from_id_salt("skill-download-repo")
            .selected_text(selected.name.clone())
            .width(320.0)
            .show_ui(ui, |ui| {
                for (index, repo) in self.repositories.iter().enumerate() {
                    ui.selectable_value(&mut self.selected, index, repo.name.clone());
                }
            });
        ui.add_space(4.0);
        let selected = self.repositories[self.selected].clone();
        if !selected.description.is_empty() {
            ui.weak(selected.description);
        }
        ui.weak(format!("{} ({} branch)", selected.url, selected.branch));
    }

    fn show_custom(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("GitHub URL");
            ui.add(
                egui::TextEdit::singleline(&mut self.custom)
                    .hint_text("https://github.com/owner/repo[@branch]")
                    .desired_width(360.0),
            );
        });
        match self.custom_url() {
            Some(url) => {
                ui.weak(format!("Installs from {url}"));
            }
            None => {
                ui.weak("Use a full GitHub URL, optionally followed by @branch.");
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("skill-download-dialog"), |ui| {
            ui.set_width(480.0);
            close = header(
                ui,
                "Download skill sets",
                "Install skills from a known repository or a custom one.",
            );
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.choice, SkillRepoChoice::Known, "Known");
                ui.selectable_value(&mut self.choice, SkillRepoChoice::Custom, "Custom");
            });
            ui.add_space(4.0);
            match self.choice {
                SkillRepoChoice::Known => self.show_known(ui),
                SkillRepoChoice::Custom => self.show_custom(ui),
            }
            ui.add_space(4.0);
            ui.weak(
                "Requires network access in Settings → Sandbox. Existing skills with the \
                     same id are overwritten.",
            );
            if !self.error.is_empty() {
                ui.colored_label(egui::Color32::from_rgb(220, 120, 40), self.error.clone());
            } else if !self.status.is_empty() {
                ui.weak(self.status.clone());
            }
            let status = self.status.clone();
            if let Some(confirmed) =
                super::footer_status(ui, &status, "Cancel", "Install", self.confirm_enabled())
            {
                if confirmed && let Some(repo) = self.reference() {
                    actions.push(DialogAction::InstallSkillRepository { repo });
                } else {
                    close = true;
                }
            }
        });
        if close || response.should_close() {
            self.open = false;
        }
        actions
    }
}
