use eframe::egui;

use super::{DialogAction, header};

#[derive(Debug, Default)]
pub struct RemoteDialog {
    pub open: bool,
    pub original_name: Option<String>,
    pub name: String,
    pub fetch_url: String,
    pub push_url: String,
    pub status: String,
    focus_on_open: bool,
}

impl RemoteDialog {
    pub fn start_add(&mut self) {
        self.open = true;
        self.original_name = None;
        self.name.clear();
        self.fetch_url.clear();
        self.push_url.clear();
        self.status.clear();
        self.focus_on_open = true;
    }

    pub fn start_edit(&mut self, name: &str, fetch_url: &str, push_url: &str) {
        self.open = true;
        self.original_name = Some(name.to_owned());
        self.name = name.to_owned();
        self.fetch_url = fetch_url.to_owned();
        self.push_url = if push_url == fetch_url {
            String::new()
        } else {
            push_url.to_owned()
        };
        self.status.clear();
        self.focus_on_open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let mut close = false;
        let mut submit = false;
        let response = super::show_modal(ctx, egui::Id::unique("remote-dialog"), |ui| {
            ui.set_width(520.0);
            let editing = self.original_name.is_some();
            let title = if editing { "Edit remote" } else { "Add remote" };
            let subtitle = self
                .original_name
                .as_deref()
                .map(|name| format!("Editing {name}"))
                .unwrap_or_else(|| "Configure a fetch URL and optional push URL".to_owned());
            close = header(ui, title, &subtitle);
            let mut name_response = None;
            egui::Grid::new("remote-fields")
                .num_columns(2)
                .spacing([10.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Name");
                    name_response = Some(
                        ui.add(
                            egui::TextEdit::singleline(&mut self.name)
                                .desired_width(f32::INFINITY)
                                .hint_text("origin"),
                        ),
                    );
                    ui.end_row();
                    ui.label("Fetch URL");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.fetch_url)
                            .desired_width(f32::INFINITY)
                            .hint_text("https://example.com/repo.git"),
                    );
                    ui.end_row();
                    ui.label("Push URL");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.push_url)
                            .desired_width(f32::INFINITY)
                            .hint_text("Optional — defaults to fetch URL"),
                    );
                    ui.end_row();
                });
            if let Some(response) = name_response.as_ref() {
                super::focus_on_open(response, &mut self.focus_on_open);
            }
            let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
            let enabled = !self.name.trim().is_empty() && !self.fetch_url.trim().is_empty();
            let confirm = if editing {
                "Save changes"
            } else {
                "Add remote"
            };
            let outcome = super::footer_status(ui, &self.status, "Cancel", confirm, enabled);
            if (enter && enabled) || outcome == Some(true) {
                submit = true;
            } else if outcome == Some(false) {
                close = true;
            }
        });
        if close || response.should_close() {
            self.open = false;
        }
        if submit {
            let name = self.name.trim().to_owned();
            let fetch_url = self.fetch_url.trim().to_owned();
            let push_url =
                (!self.push_url.trim().is_empty()).then(|| self.push_url.trim().to_owned());
            if let Some(original_name) = self.original_name.clone() {
                actions.push(DialogAction::UpdateRemote {
                    name: original_name,
                    new_name: name,
                    fetch_url,
                    push_url,
                });
            } else {
                actions.push(DialogAction::AddRemote {
                    name,
                    fetch_url,
                    push_url,
                });
            }
            self.open = false;
        }
        actions
    }
}
