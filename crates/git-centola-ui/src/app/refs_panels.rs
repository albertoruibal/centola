use super::*;

impl CentolaApp {
    pub(in crate::app) fn branches_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let palette = theme::active_palette(ui);
        egui::Frame::new()
            .fill(palette.elevated)
            .corner_radius(egui::CornerRadius::same(7))
            .inner_margin(egui::Margin {
                left: 8,
                right: 8,
                top: 3,
                bottom: 3,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                    icons::paint(ui.painter(), icon_rect, Icon::Search, palette.text_faint);
                    let width = (ui.available_width() - 32.0).max(40.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.state.branch_search)
                            .id_salt("branch-search")
                            .frame(egui::Frame::NONE)
                            .align(egui::Align2::LEFT_CENTER)
                            .font(theme::control_font())
                            .hint_text("Search branches")
                            .desired_width(width),
                    );
                    if !self.state.branch_search.is_empty()
                        && icons::small_button(ui, Icon::Close, "Clear branch search", true)
                            .clicked()
                    {
                        self.state.branch_search.clear();
                    }
                });
            });
        ui.add_space(4.0);

        let refs = self.state.refs.clone();
        let query = self.state.branch_search.trim().to_owned();
        let current = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.branch.clone());

        for reference in refs
            .iter()
            .filter(|item| item.kind == RefKind::Branch && branch_matches(&item.name, &query))
        {
            let is_current = current.as_deref() == Some(reference.name.as_str());
            let response = ref_row(ui, reference.kind, &reference.name, is_current);
            if response.double_clicked() {
                actions.push(UiAction::CheckoutBranch {
                    name: reference.name.clone(),
                    remote: false,
                    update: false,
                });
            }
            theme::context_menu(&response, |ui| {
                self.branch_menu(ui, &reference.name, false, &mut actions);
            });
        }
        for reference in refs
            .iter()
            .filter(|item| item.kind == RefKind::RemoteBranch && branch_matches(&item.name, &query))
        {
            let response = ref_row(ui, reference.kind, &reference.name, false);
            if response.double_clicked() {
                actions.push(UiAction::CheckoutBranch {
                    name: reference.name.clone(),
                    remote: true,
                    update: true,
                });
            }
            theme::context_menu(&response, |ui| {
                self.branch_menu(ui, &reference.name, true, &mut actions);
            });
        }
        let has_branches = refs
            .iter()
            .any(|item| matches!(item.kind, RefKind::Branch | RefKind::RemoteBranch));
        let has_visible = refs.iter().any(|item| {
            matches!(item.kind, RefKind::Branch | RefKind::RemoteBranch)
                && branch_matches(&item.name, &query)
        });
        if !has_branches {
            ui.label("No branches.");
        } else if !has_visible {
            ui.label("No branches match the search.");
        }
        self.apply_actions(actions, None);
    }

    pub(in crate::app) fn tags_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let palette = theme::active_palette(ui);
        egui::Frame::new()
            .fill(palette.elevated)
            .corner_radius(egui::CornerRadius::same(7))
            .inner_margin(egui::Margin {
                left: 8,
                right: 8,
                top: 3,
                bottom: 3,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                    icons::paint(ui.painter(), icon_rect, Icon::Search, palette.text_faint);
                    let width = (ui.available_width() - 32.0).max(40.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.state.tag_search)
                            .id_salt("tag-search")
                            .frame(egui::Frame::NONE)
                            .align(egui::Align2::LEFT_CENTER)
                            .font(theme::control_font())
                            .hint_text("Search tags")
                            .desired_width(width),
                    );
                    if !self.state.tag_search.is_empty()
                        && icons::small_button(ui, Icon::Close, "Clear tag search", true).clicked()
                    {
                        self.state.tag_search.clear();
                    }
                });
            });
        ui.add_space(4.0);

        let refs = self.state.refs.clone();
        let query = self.state.tag_search.trim().to_owned();

        for reference in refs
            .iter()
            .filter(|item| item.kind == RefKind::Tag && tag_matches(&item.name, &query))
        {
            let response = ref_row(ui, reference.kind, &reference.name, false);
            theme::context_menu(&response, |ui| {
                self.tag_menu(ui, &reference.name, &reference.target, &mut actions);
            });
        }
        let has_tags = refs.iter().any(|item| item.kind == RefKind::Tag);
        let has_visible = refs
            .iter()
            .any(|item| item.kind == RefKind::Tag && tag_matches(&item.name, &query));
        if !has_tags {
            ui.label("No tags.");
        } else if !has_visible {
            ui.label("No tags match the search.");
        }
        self.apply_actions(actions, None);
    }

    pub(in crate::app) fn remotes_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let remotes = self.state.remotes.clone();
        let remote_status = self.state.remote_status.clone();
        if let Some(status) = remote_status {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "upstream: {}",
                    status.upstream.as_deref().unwrap_or("none")
                ));
                ui.label(format!("ahead {} / behind {}", status.ahead, status.behind));
            });
            if let Some(helper) = &status.credential_helper {
                ui.weak(format!("credential helper: {helper}"));
            }
        }
        if !remotes
            .iter()
            .any(|remote| remote.name == self.state.selected_remote)
        {
            self.state.selected_remote = remotes
                .first()
                .map(|remote| remote.name.clone())
                .unwrap_or_default();
        }
        for remote in &remotes {
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut self.state.selected_remote,
                    remote.name.clone(),
                    &remote.name,
                );
                ui.weak(&remote.fetch_url);
                if ui.small_button("Test").clicked() {
                    actions.push(UiAction::TestRemote(remote.name.clone()));
                }
            });
        }
        if remotes.is_empty() {
            ui.label("No remotes configured.");
        }
        self.apply_actions(actions, None);
    }
}
