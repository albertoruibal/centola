use super::*;

pub(super) fn menu_commit(
    ui: &mut egui::Ui,
    commit: &Commit,
    action: &mut Option<GraphAction>,
    ai_available: bool,
) {
    theme::menu_title(ui, format!("Commit {}", commit.short_id));
    if ai_available
        && ui
            .add(egui::Button::new((icons::reviewer_icon(16.0), "Review with AI")).gap(6.0))
            .clicked()
    {
        *action = Some(GraphAction::ReviewWithAi(commit.id.clone()));
        ui.close();
    }
    if ai_available
        && ui
            .add(egui::Button::new((icons::auditor_icon(16.0), "Audit with AI")).gap(6.0))
            .clicked()
    {
        *action = Some(GraphAction::AuditWithAi(commit.id.clone()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Checkout").clicked() {
        *action = Some(GraphAction::Checkout(commit.id.clone()));
        ui.close();
    }
    if ui.button("Cherry-pick…").clicked() {
        *action = Some(GraphAction::CherryPick(commit.id.clone()));
        ui.close();
    }
    if ui.button("Revert").clicked() {
        *action = Some(GraphAction::Revert(commit.id.clone()));
        ui.close();
    }
    if ui.button("Edit commit message…").clicked() {
        *action = Some(GraphAction::EditCommitMessage(commit.id.clone()));
        ui.close();
    }
    if ui.button("Edit file in commit…").clicked() {
        *action = Some(GraphAction::EditCommitFile(commit.id.clone()));
        ui.close();
    }
    if ui.button("Rebase onto this commit").clicked() {
        *action = Some(GraphAction::RebaseNonInteractive(commit.id.clone()));
        ui.close();
    }
    if ui.button("Interactive rebase…").clicked() {
        *action = Some(GraphAction::RebaseInteractive(commit.id.clone()));
        ui.close();
    }
    if ui.button("Reset…").clicked() {
        *action = Some(GraphAction::Reset(commit.id.clone()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Create branch here…").clicked() {
        *action = Some(GraphAction::CreateBranch(commit.id.clone()));
        ui.close();
    }
    if ui.button("Create tag here…").clicked() {
        *action = Some(GraphAction::CreateTag(commit.id.clone()));
        ui.close();
    }
    if ui.button("Create worktree here…").clicked() {
        *action = Some(GraphAction::CreateWorktree(commit.id.clone()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Copy hash").clicked() {
        *action = Some(GraphAction::CopyHash(commit.id.clone()));
        ui.close();
    }
    if ui.button("Copy comment").clicked() {
        *action = Some(GraphAction::CopyComment(commit.id.clone()));
        ui.close();
    }
    for reference in &commit.refs {
        let label = format!("Checkout {}", icons::ref_label(reference));
        let clicked = ui
            .scope(|ui| {
                ui.set_max_width(theme::MENU_WIDTH);
                ui.add(egui::Button::new(label).truncate())
            })
            .inner
            .on_hover_text_at_pointer(reference.as_str())
            .clicked();
        if clicked {
            *action = Some(GraphAction::Checkout(
                icons::ref_label(reference).to_owned(),
            ));
            ui.close();
        }
    }
}

pub(super) fn menu_tag(
    ui: &mut egui::Ui,
    name: &str,
    target: &str,
    action: &mut Option<GraphAction>,
) {
    theme::menu_title(ui, format!("Tag {name}"));
    if ui.button("Checkout").clicked() {
        *action = Some(GraphAction::Checkout(name.to_owned()));
        ui.close();
    }
    if ui.button("Create branch here…").clicked() {
        *action = Some(GraphAction::CreateBranch(target.to_owned()));
        ui.close();
    }
    if ui.button("Create tag here…").clicked() {
        *action = Some(GraphAction::CreateTag(target.to_owned()));
        ui.close();
    }
    if ui.button("Cherry-pick…").clicked() {
        *action = Some(GraphAction::CherryPick(target.to_owned()));
        ui.close();
    }
    if ui.button("Rebase onto this tag").clicked() {
        *action = Some(GraphAction::RebaseNonInteractive(target.to_owned()));
        ui.close();
    }
    if ui.button("Interactive rebase…").clicked() {
        *action = Some(GraphAction::RebaseInteractive(target.to_owned()));
        ui.close();
    }
    if ui.button("Reset…").clicked() {
        *action = Some(GraphAction::Reset(target.to_owned()));
        ui.close();
    }
    if ui.button("Create worktree here…").clicked() {
        *action = Some(GraphAction::CreateWorktree(target.to_owned()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Copy tag name").clicked() {
        *action = Some(GraphAction::CopyName(name.to_owned()));
        ui.close();
    }
    if ui.button("Delete tag").clicked() {
        *action = Some(GraphAction::DeleteTag(name.to_owned()));
        ui.close();
    }
}

pub(super) fn menu_stash(ui: &mut egui::Ui, selector: &str, action: &mut Option<GraphAction>) {
    theme::menu_title(ui, format!("Stash {selector}"));
    if ui.button("Apply").clicked() {
        *action = Some(GraphAction::StashApply(selector.to_owned()));
        ui.close();
    }
    if ui.button("Pop").clicked() {
        *action = Some(GraphAction::StashPop(selector.to_owned()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Delete stash…").clicked() {
        *action = Some(GraphAction::StashDelete(selector.to_owned()));
        ui.close();
    }
}

pub(super) fn menu_branch(
    ui: &mut egui::Ui,
    reference: &str,
    target: &str,
    remote: bool,
    action: &mut Option<GraphAction>,
) {
    let name = icons::ref_label(reference);
    theme::menu_title(ui, format!("Branch {name}"));
    if ui.button("Checkout").clicked() {
        *action = Some(GraphAction::Checkout(name.to_owned()));
        ui.close();
    }
    if ui.button("Merge into current branch").clicked() {
        *action = Some(GraphAction::MergeBranch(name.to_owned()));
        ui.close();
    }
    if ui.button("Rebase onto this branch").clicked() {
        *action = Some(GraphAction::RebaseNonInteractive(name.to_owned()));
        ui.close();
    }
    if ui.button("Interactive rebase…").clicked() {
        *action = Some(GraphAction::RebaseInteractive(name.to_owned()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Create branch here…").clicked() {
        *action = Some(GraphAction::CreateBranch(target.to_owned()));
        ui.close();
    }
    if ui.button("Create tag here…").clicked() {
        *action = Some(GraphAction::CreateTag(target.to_owned()));
        ui.close();
    }
    if ui.button("Cherry-pick…").clicked() {
        *action = Some(GraphAction::CherryPick(target.to_owned()));
        ui.close();
    }
    if ui.button("Reset…").clicked() {
        *action = Some(GraphAction::Reset(target.to_owned()));
        ui.close();
    }
    if ui.button("Create worktree…").clicked() {
        *action = Some(GraphAction::CreateWorktree(name.to_owned()));
        ui.close();
    }
    ui.add_space(8.0);
    if ui.button("Copy branch name").clicked() {
        *action = Some(GraphAction::CopyName(name.to_owned()));
        ui.close();
    }
    if ui.button("Compare with this branch").clicked() {
        *action = Some(GraphAction::CompareWithBranch(name.to_owned()));
        ui.close();
    }
    let rename_label = if remote {
        "Rename remote branch…"
    } else {
        "Rename branch…"
    };
    if ui.button(rename_label).clicked() {
        *action = Some(GraphAction::RenameBranch {
            name: name.to_owned(),
            remote,
        });
        ui.close();
    }
    let delete_label = if remote {
        "Delete remote branch"
    } else {
        "Delete branch"
    };
    if ui.button(delete_label).clicked() {
        *action = Some(GraphAction::DeleteBranch {
            name: name.to_owned(),
            remote,
        });
        ui.close();
    }
}
