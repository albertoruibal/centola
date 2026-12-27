use git_centola_types::SandboxContainerInfo;

use crate::status::StatusMessage;

use super::*;

/// State for the Sandboxes page in the sidebar.
#[derive(Debug, Default)]
pub(in crate::app) struct SandboxesPageState {
    pub containers: Vec<SandboxContainerInfo>,
    pub loaded: bool,
    pub loading: bool,
    pub stopping: Option<bool>,
    pub status: Option<String>,
    pub error: Option<String>,
}

impl SandboxesPageState {
    /// Message for the Sandboxes status bar. Errors take precedence over the
    /// last action notice, like the git and skills status bars.
    pub(in crate::app) fn status_message(&self) -> Option<StatusMessage> {
        if let Some(error) = &self.error {
            Some(StatusMessage::error(error.clone()))
        } else {
            self.status
                .as_ref()
                .map(|status| StatusMessage::info(status.clone()))
        }
    }

    pub(in crate::app) fn start_loading(&mut self) {
        self.loading = true;
        self.error = None;
        self.status = Some("Listing sandbox containers…".to_owned());
    }

    pub(in crate::app) fn set_containers(&mut self, containers: Vec<SandboxContainerInfo>) {
        self.loading = false;
        self.loaded = true;
        self.error = None;
        let running = containers.iter().filter(|item| item.running).count();
        self.containers = containers;
        self.status = Some(if self.containers.is_empty() {
            "No sandbox containers found.".to_owned()
        } else {
            format!(
                "{} sandbox container(s), {running} running.",
                self.containers.len()
            )
        });
    }

    pub(in crate::app) fn set_stopping(&mut self, remove: bool) {
        self.stopping = Some(remove);
        self.error = None;
        self.status = Some(if remove {
            "Removing inactive sandbox containers…".to_owned()
        } else {
            "Stopping inactive sandbox containers…".to_owned()
        });
    }

    pub(in crate::app) fn set_stopped(&mut self, stopped: Vec<String>, removed: Vec<String>) {
        self.stopping = None;
        self.error = None;
        let mut parts = Vec::new();
        if !stopped.is_empty() {
            parts.push(format!("stopped {}", stopped.len()));
        }
        if !removed.is_empty() {
            parts.push(format!("removed {}", removed.len()));
        }
        self.status = Some(if parts.is_empty() {
            "No inactive sandbox containers to stop.".to_owned()
        } else {
            format!("Sandbox containers: {}.", parts.join(", "))
        });
        self.containers.retain(|item| !removed.contains(&item.name));
        for item in &mut self.containers {
            if stopped.contains(&item.name) {
                item.running = false;
            }
        }
    }

    pub(in crate::app) fn fail(&mut self, error: String) {
        self.loading = false;
        self.stopping = None;
        self.error = Some(error);
    }
}

impl CentolaApp {
    pub(in crate::app) fn open_sandboxes_page(&mut self) {
        if !self.sandboxes.loaded && !self.sandboxes.loading {
            self.list_sandbox_containers();
        }
    }

    pub(in crate::app) fn list_sandbox_containers(&mut self) {
        self.sandboxes.start_loading();
        self.send(Command::ListSandboxContainers);
    }

    pub(in crate::app) fn stop_inactive_sandboxes(&mut self, remove: bool) {
        self.sandboxes.set_stopping(remove);
        self.send(Command::StopSandboxContainers { remove });
    }

    /// Apply sandbox container command results to the Sandboxes page state.
    pub(in crate::app) fn handle_sandboxes_event(&mut self, event: &Event) {
        match event {
            Event::CommandCompleted { result, .. } => match result {
                git_centola_types::CommandResult::SandboxContainers { containers } => {
                    self.sandboxes.set_containers(containers.clone());
                }
                git_centola_types::CommandResult::SandboxContainersStopped {
                    stopped,
                    removed,
                } => {
                    self.sandboxes.set_stopped(stopped.clone(), removed.clone());
                }
                _ => {}
            },
            Event::CommandFailed { command, error, .. } => {
                if matches!(
                    command,
                    git_centola_types::CommandKind::ListSandboxContainers
                        | git_centola_types::CommandKind::StopSandboxContainers
                ) {
                    self.sandboxes.fail(error.message.clone());
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn sandboxes_page(&mut self, ui: &mut egui::Ui) {
        let palette = *theme::active_palette(ui);
        controls::show_status_bar_panel(
            ui,
            egui::Panel::bottom(ui.scope_id().with("sandboxes-status-bar")).resizable(false),
            &palette,
            |ui| self.sandboxes_status_bar(ui),
        );

        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Centola sandbox containers from the runtime. Stop inactive containers \
                         preserves their writable layers; Remove inactive resets them.",
                    )
                    .color(palette.text_muted),
                );
                ui.add_space(8.0);
                self.sandboxes_table(ui, &palette);
            });
    }

    /// Status bar for the Sandboxes page: the same frame, height, font, and
    /// message position as the git, agent, editor, and skills status bars.
    fn sandboxes_status_bar(&mut self, ui: &mut egui::Ui) {
        controls::status_bar_row(ui, |ui| {
            if self.sandboxes.loading || self.sandboxes.stopping.is_some() {
                ui.add(egui::Spinner::new().size(theme::STATUS_FONT_SIZE));
            }
            if let Some(message) = self.sandboxes.status_message() {
                controls::status_message(ui, &message);
            }
        });
    }

    fn sandboxes_table(&mut self, ui: &mut egui::Ui, palette: &theme::Palette) {
        let row_height = ui.spacing().interact_size.y.max(28.0);
        let height = ui.available_height();
        let containers = self.sandboxes.containers.clone();
        let loaded = self.sandboxes.loaded;
        egui::ScrollArea::vertical()
            .id_salt("sandboxes-table")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                let columns = SandboxColumns::for_width(width);
                sandboxes_header(ui, &columns, row_height, palette);
                if containers.is_empty() {
                    ui.add_space(8.0);
                    ui.colored_label(
                        palette.text_muted,
                        if loaded {
                            "No Centola sandbox containers found."
                        } else {
                            "List containers to see Centola sandbox containers."
                        },
                    );
                    return;
                }
                for (index, container) in containers.iter().enumerate() {
                    let (state_text, state_color) = if container.in_use {
                        ("in use", palette.accent)
                    } else if container.running {
                        ("running", palette.success)
                    } else {
                        ("stopped", palette.text_muted)
                    };
                    let (persistence_text, persistence_color) = if container.persistent {
                        ("persistent", palette.text_muted)
                    } else {
                        ("orphan", palette.warning)
                    };
                    let repo_text = if container.repo.is_empty() {
                        "—"
                    } else {
                        container.repo.as_str()
                    };
                    let _ = table_row(
                        ui,
                        row_height,
                        index % 2 == 1,
                        false,
                        egui::Sense::hover(),
                        |row| {
                            table_cell_with_tooltip(
                                row,
                                columns.name,
                                row_height,
                                egui::RichText::new(&container.name).monospace(),
                                container.name.as_str(),
                            );
                            table_cell_with_tooltip(
                                row,
                                columns.repo,
                                row_height,
                                egui::RichText::new(repo_text),
                                repo_text,
                            );
                            table_cell(
                                row,
                                columns.state,
                                row_height,
                                egui::RichText::new(state_text).color(state_color),
                            );
                            table_cell(
                                row,
                                columns.persistence,
                                row_height,
                                egui::RichText::new(persistence_text).color(persistence_color),
                            );
                        },
                    );
                }
            });
    }
}

struct SandboxColumns {
    name: f32,
    repo: f32,
    state: f32,
    persistence: f32,
}

impl SandboxColumns {
    fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 3.0;
        let usable = (width - spacing).max(0.0);
        let repo = 160.0_f32.min(usable * 0.22);
        let state = 120.0_f32.min(usable * 0.18);
        let persistence = 120.0_f32.min(usable * 0.18);
        let name = (usable - repo - state - persistence).max(0.0);
        Self {
            name,
            repo,
            state,
            persistence,
        }
    }
}

fn sandboxes_header(
    ui: &mut egui::Ui,
    columns: &SandboxColumns,
    height: f32,
    palette: &theme::Palette,
) {
    let response = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width) in [
            ("Name", columns.name),
            ("Repo", columns.repo),
            ("State", columns.state),
            ("Persistence", columns.persistence),
        ] {
            table_cell(row, width, height, egui::RichText::new(label).strong());
        }
    });
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom(),
        egui::Stroke::new(1.0, palette.border),
    );
}
