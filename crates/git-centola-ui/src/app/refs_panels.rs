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
            if controls::panel_empty_state(
                ui,
                "No branches.",
                "Create a branch to work on a new line of development.",
                Some("New branch…"),
            ) {
                self.open_name(NameMode::Branch, "HEAD".to_owned());
            }
        } else if !has_visible
            && controls::panel_empty_state(
                ui,
                "No branches match the search.",
                "Try a different name or clear the search.",
                Some("Clear search"),
            )
        {
            self.state.branch_search.clear();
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
            if controls::panel_empty_state(
                ui,
                "No tags.",
                "Create a tag to mark a release or important commit.",
                Some("New tag…"),
            ) {
                self.open_name(NameMode::Tag, "HEAD".to_owned());
            }
        } else if !has_visible
            && controls::panel_empty_state(
                ui,
                "No tags match the search.",
                "Try a different name or clear the search.",
                Some("Clear search"),
            )
        {
            self.state.tag_search.clear();
        }
        self.apply_actions(actions, None);
    }

    pub(in crate::app) fn remotes_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let remotes = self.state.remotes.clone();
        let remote_status = self.state.remote_status.clone();
        let has_repo = self.repo_id().is_some();
        let mut add_remote = false;
        let mut edit_remote: Option<(String, String, String)> = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(has_repo, egui::Button::new("Add remote…"))
                .clicked()
            {
                add_remote = true;
            }
        });
        ui.add_space(4.0);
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
            let row = ui.horizontal(|ui| {
                ui.radio_value(
                    &mut self.state.selected_remote,
                    remote.name.clone(),
                    &remote.name,
                );
                ui.weak(&remote.fetch_url);
                if ui.small_button("Edit…").clicked() {
                    edit_remote = Some((
                        remote.name.clone(),
                        remote.fetch_url.clone(),
                        remote.push_url.clone(),
                    ));
                }
                if ui.small_button("Remove…").clicked() {
                    actions.push(UiAction::RemoveRemote(remote.name.clone()));
                }
                if ui.small_button("Test").clicked() {
                    actions.push(UiAction::TestRemote(remote.name.clone()));
                }
            });
            theme::context_menu(&row.response, |ui| {
                if has_repo && ui.button("Edit remote…").clicked() {
                    edit_remote = Some((
                        remote.name.clone(),
                        remote.fetch_url.clone(),
                        remote.push_url.clone(),
                    ));
                    ui.close();
                }
                if ui.button("Test remote").clicked() {
                    actions.push(UiAction::TestRemote(remote.name.clone()));
                    ui.close();
                }
                if ui.button("Remove remote…").clicked() {
                    actions.push(UiAction::RemoveRemote(remote.name.clone()));
                    ui.close();
                }
                if has_repo {
                    ui.separator();
                    if ui.button("Add remote…").clicked() {
                        add_remote = true;
                        ui.close();
                    }
                }
            });
        }
        if remotes.is_empty() {
            let action = has_repo.then_some("Add remote…");
            if controls::panel_empty_state(
                ui,
                "No remotes configured.",
                "Add a remote to fetch, pull, and push branches.",
                action,
            ) {
                add_remote = true;
            }
        }
        if add_remote {
            self.open_add_remote();
        }
        if let Some((name, fetch_url, push_url)) = edit_remote {
            self.open_edit_remote(&name, &fetch_url, &push_url);
        }
        self.apply_actions(actions, None);
    }
}
