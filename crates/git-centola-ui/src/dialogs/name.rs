use eframe::egui;

use super::{DialogAction, header};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameMode {
    Branch,
    Tag,
}

impl NameMode {
    pub fn title(self) -> &'static str {
        match self {
            NameMode::Branch => "Create branch",
            NameMode::Tag => "Create tag",
        }
    }

    pub fn confirm(self) -> &'static str {
        match self {
            NameMode::Branch => "Create branch",
            NameMode::Tag => "Create tag",
        }
    }
}

#[derive(Debug)]
pub struct NameDialog {
    pub open: bool,
    pub mode: NameMode,
    pub reference: String,
    pub name: String,
    pub status: String,
    focus_on_open: bool,
}

impl Default for NameDialog {
    fn default() -> Self {
        Self {
            open: false,
            mode: NameMode::Branch,
            reference: String::new(),
            name: String::new(),
            status: String::new(),
            focus_on_open: false,
        }
    }
}

impl NameDialog {
    pub fn start(&mut self, mode: NameMode, reference: String) {
        self.open = true;
        self.mode = mode;
        self.reference = reference;
        self.name.clear();
        self.status.clear();
        self.focus_on_open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("name-dialog"), |ui| {
            ui.set_width(420.0);
            let short = super::short(&self.reference, 8);
            close = header(ui, self.mode.title(), &format!("At commit {short}"));
            ui.label("Name");
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .desired_width(f32::INFINITY)
                    .hint_text(match self.mode {
                        NameMode::Branch => "feature-branch",
                        NameMode::Tag => "v1.0.0",
                    }),
            );
            super::focus_on_open(&response, &mut self.focus_on_open);
            let enter =
                response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let enabled = !self.name.trim().is_empty();
            let footer_outcome =
                super::footer_status(ui, &self.status, "Cancel", self.mode.confirm(), enabled);
            if enter && enabled {
                let name = self.name.trim().to_owned();
                let target =
                    (!self.reference.trim().is_empty()).then(|| self.reference.trim().to_owned());
                actions.push(match self.mode {
                    NameMode::Branch => DialogAction::CreateBranch {
                        name,
                        start_point: target,
                    },
                    NameMode::Tag => DialogAction::CreateTag { name, target },
                });
                self.open = false;
            } else if let Some(confirmed) = footer_outcome {
                if confirmed {
                    let name = self.name.trim().to_owned();
                    let target = (!self.reference.trim().is_empty())
                        .then(|| self.reference.trim().to_owned());
                    actions.push(match self.mode {
                        NameMode::Branch => DialogAction::CreateBranch {
                            name,
                            start_point: target,
                        },
                        NameMode::Tag => DialogAction::CreateTag { name, target },
                    });
                    self.open = false;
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
