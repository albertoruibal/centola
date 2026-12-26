use super::*;

impl CentolaApp {
    pub(in crate::app) fn detail_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let operation = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.operation);
        let conflicts = self.state.conflicts.clone();
        let pending_files = self
            .pending_files()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        let details = self.state.commit_details.clone();
        let stash = self.selected_stash();
        let diff_path = self.state.diff_path.clone();
        let show_pending = self.detail_view == DetailView::PendingChanges;
        let show_conflicts = self.detail_view == DetailView::Conflicts;
        let show_details = self.detail_view == DetailView::Commit;

        if let Some(operation) = operation {
            egui::Frame::new()
                .fill(theme::active_palette(ui).warning.gamma_multiply(0.12))
                .inner_margin(8)
                .corner_radius(4.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            theme::active_palette(ui).warning,
                            format!("{operation:?} in progress"),
                        );
                        if ui.small_button("Continue").clicked() {
                            actions.push(UiAction::ContinueOperation);
                        }
                        if ui.small_button("Skip").clicked() {
                            actions.push(UiAction::SkipOperation);
                        }
                        if ui.small_button("Abort").clicked() {
                            actions.push(UiAction::AbortOperation);
                        }
                    });
                    if self.ai_available && !conflicts.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new((
                                        icons::coder_icon(16.0),
                                        "Fix conflicts with AI",
                                    ))
                                    .gap(6.0),
                                )
                                .on_hover_text(
                                    "Start a coder session on this checkout to resolve every \
                                     conflicted file and continue the operation",
                                )
                                .clicked()
                            {
                                actions.push(UiAction::FixConflictsWithAi);
                            }
                        });
                    }
                });
        }

        if show_pending && !pending_files.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("Pending changes ({})", pending_files.len()))
                        .strong(),
                )
                .selectable(false),
            );
            let counts: Vec<ChangeCounts> = pending_files
                .iter()
                .map(|file| ChangeCounts {
                    additions: file.additions,
                    deletions: file.deletions,
                    binary: file.binary,
                })
                .collect();
            let widths = change_count_widths(&counts);
            let font = egui::FontId::new(
                egui::TextStyle::Body.resolve(ui.style()).size,
                egui::FontFamily::Monospace,
            );
            let palette = theme::active_palette(ui);
            let base = ui.visuals().text_color();
            for (file, counts) in pending_files.iter().zip(counts.iter().copied()) {
                let selected = diff_path.as_deref() == Some(file.path.as_str());
                let prefix = format!("{}{}  ", file.status.index, file.status.worktree);
                let job = change_count_job_fitted(
                    ui,
                    &file.path,
                    &prefix,
                    counts,
                    widths,
                    &font,
                    base,
                    palette.success,
                    palette.danger,
                );
                let response = ui
                    .add(egui::Button::selectable(selected, job).truncate())
                    .on_hover_text("Open the working tree diff");
                if response.clicked() {
                    actions.push(UiAction::LoadWorktreeDiff {
                        path: file.path.clone(),
                        old_path: file.old_path.clone(),
                    });
                }
                theme::context_menu(&response, |ui| {
                    theme::menu_title(ui, format!("File {}", file.path));
                    if ui.button("Open diff").clicked() {
                        actions.push(UiAction::LoadWorktreeDiff {
                            path: file.path.clone(),
                            old_path: file.old_path.clone(),
                        });
                        ui.close();
                    }
                    if ui.button("Open in editor").clicked() {
                        actions.push(UiAction::OpenWorktreeFile(file.path.clone()));
                        ui.close();
                    }
                    if can_stage(file.status) && ui.button("Stage").clicked() {
                        actions.push(UiAction::StagePaths(vec![file.path.clone()]));
                        ui.close();
                    }
                    if can_unstage(file.status) && ui.button("Unstage").clicked() {
                        actions.push(UiAction::UnstagePaths(vec![file.path.clone()]));
                        ui.close();
                    }
                    if ui.button("Revert").clicked() {
                        actions.push(UiAction::RevertPaths(status_paths(file)));
                        ui.close();
                    }
                    if ui.button("Add to .gitignore").clicked() {
                        actions.push(UiAction::AddToGitignore(status_paths(file)));
                        ui.close();
                    }
                    ui.add_space(8.0);
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(file.path.clone());
                        ui.close();
                    }
                });
            }
        }

        if show_conflicts && !conflicts.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("Conflicts ({})", conflicts.len())).strong(),
                )
                .selectable(false),
            );
            let font = egui::FontId::new(
                egui::TextStyle::Body.resolve(ui.style()).size,
                egui::FontFamily::Monospace,
            );
            let base = ui.visuals().text_color();
            for conflict in &conflicts {
                let mut open_from_file = false;
                let mut open_from_button = false;
                let (file_response, _) = egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| {
                        let prefix =
                            format!("{}{}  ", conflict.status.index, conflict.status.worktree);
                        let job = file_path_job_fitted(ui, &conflict.path, &prefix, &font, base);
                        let response = ui
                            .add(egui::Button::selectable(false, job).truncate())
                            .on_hover_text("Resolve this conflict in the merge conflict dialog");
                        if response.clicked() {
                            open_from_file = true;
                        }
                        response
                    },
                    |ui| {
                        if ui
                            .button("Resolve…")
                            .on_hover_text("Resolve this conflict in the merge conflict dialog")
                            .clicked()
                        {
                            open_from_button = true;
                        }
                    },
                );
                theme::context_menu(&file_response, |ui| {
                    self.conflict_menu(ui, &conflict.path, &mut actions);
                });
                if open_from_file || open_from_button {
                    actions.push(UiAction::LoadConflictSides(conflict.path.clone()));
                }
            }
        }

        if show_details && let Some(details) = &details {
            if let Some(stash) = &stash {
                let selector = ui.monospace(&stash.selector).on_hover_text(&stash.id);
                theme::context_menu(&selector, |ui| {
                    theme::menu_title(ui, format!("Stash {}", stash.selector));
                    if ui.button("Copy selector").clicked() {
                        ui.ctx().copy_text(stash.selector.clone());
                        ui.close();
                    }
                    if ui.button("Copy hash").clicked() {
                        ui.ctx().copy_text(stash.id.clone());
                        ui.close();
                    }
                    if ui.button("Copy comment").clicked() {
                        ui.ctx().copy_text(stash.message.clone());
                        ui.close();
                    }
                });
                let comment = ui.label(&stash.message);
                theme::context_menu(&comment, |ui| {
                    theme::menu_title(ui, format!("Stash {}", stash.selector));
                    if ui.button("Copy comment").clicked() {
                        ui.ctx().copy_text(stash.message.clone());
                        ui.close();
                    }
                });
                if !stash.base.is_empty() {
                    ui.weak(format!("from {}", crate::dialogs::short(&stash.base, 8)));
                }
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        actions.push(UiAction::StashApply(stash.selector.clone()));
                    }
                    if ui.button("Pop").clicked() {
                        actions.push(UiAction::StashPop(stash.selector.clone()));
                    }
                    if ui.button("Drop").clicked() {
                        actions.push(UiAction::StashDrop(stash.selector.clone()));
                    }
                });
            } else {
                let message = details.message.trim_end();
                let (subject, body) = match message.split_once('\n') {
                    Some((subject, body)) => (subject, body.trim_start_matches('\n')),
                    None => (message, ""),
                };
                let subject = if subject.is_empty() {
                    details.commit.summary.as_str()
                } else {
                    subject
                };
                let comment = ui
                    .add(egui::Label::new(egui::RichText::new(subject).strong().size(15.0)).wrap());
                theme::context_menu(&comment, |ui| {
                    theme::menu_title(ui, format!("Commit {}", details.commit.short_id));
                    if ui.button("Copy comment").clicked() {
                        ui.ctx().copy_text(details.message.clone());
                        ui.close();
                    }
                    if ui.button("Edit comment…").clicked() {
                        actions.push(UiAction::EditCommitMessage(details.commit.id.clone()));
                        ui.close();
                    }
                    if ui.button("Edit file…").clicked() {
                        actions.push(UiAction::PromptEditCommitFile(details.commit.id.clone()));
                        ui.close();
                    }
                });
                if !body.is_empty() {
                    let body = ui.add(egui::Label::new(egui::RichText::new(body)).wrap());
                    theme::context_menu(&body, |ui| {
                        theme::menu_title(ui, format!("Commit {}", details.commit.short_id));
                        if ui.button("Copy comment").clicked() {
                            ui.ctx().copy_text(details.message.clone());
                            ui.close();
                        }
                    });
                }

                egui::Sides::new().shrink_left().truncate().show(
                    ui,
                    |ui| {
                        ui.horizontal(|ui| {
                            let (avatar, _) = ui
                                .allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                            let center = avatar.center();
                            let color = icons::avatar_color(&details.commit.author_name);
                            ui.painter()
                                .circle_filled(center, 9.0, color.gamma_multiply(0.85));
                            ui.painter().text(
                                center,
                                egui::Align2::CENTER_CENTER,
                                icons::initials(&details.commit.author_name),
                                egui::FontId::proportional(9.0),
                                egui::Color32::from_rgb(16, 18, 22),
                            );
                            ui.add(
                                egui::Label::new(&details.commit.author_name)
                                    .truncate()
                                    .sense(egui::Sense::hover()),
                            )
                            .on_hover_text(format!(
                                "{} <{}>",
                                details.commit.author_name, details.commit.author_email
                            ));
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!(
                                        "<{}>",
                                        details.commit.author_email
                                    ))
                                    .color(theme::active_palette(ui).text_muted),
                                )
                                .truncate(),
                            );
                        });
                    },
                    |ui| {
                        let relative = dates::relative_authored_at(
                            &details.commit.authored_at,
                            dates::now_unix(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(relative)
                                    .color(theme::active_palette(ui).text_muted),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&details.commit.authored_at);
                    },
                );
                ui.add_space(2.0);

                ui.horizontal(|ui| {
                    let hash = ui
                        .monospace(&details.commit.short_id)
                        .on_hover_text(&details.commit.id);
                    theme::context_menu(&hash, |ui| {
                        theme::menu_title(ui, format!("Commit {}", details.commit.short_id));
                        if ui.button("Copy short hash").clicked() {
                            ui.ctx().copy_text(details.commit.short_id.clone());
                            ui.close();
                        }
                        if ui.button("Copy full hash").clicked() {
                            ui.ctx().copy_text(details.commit.id.clone());
                            ui.close();
                        }
                        if ui.button("Copy comment").clicked() {
                            ui.ctx().copy_text(details.message.clone());
                            ui.close();
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.ai_available
                            && ui
                                .add(
                                    egui::Button::new((
                                        icons::reviewer_icon(16.0),
                                        "Review with AI",
                                    ))
                                    .gap(6.0),
                                )
                                .clicked()
                        {
                            actions.push(UiAction::ReviewWithAi(details.commit.id.clone()));
                        }
                    });
                });
            }
            ui.add_space(8.0);
            if details.files.is_empty() {
                ui.weak("No changed files.");
            } else {
                let palette = theme::active_palette(ui);
                let total_additions: u32 = details
                    .files
                    .iter()
                    .filter(|file| !file.binary)
                    .map(|file| file.additions)
                    .sum();
                let total_deletions: u32 = details
                    .files
                    .iter()
                    .filter(|file| !file.binary)
                    .map(|file| file.deletions)
                    .sum();
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("Files changed ({})", details.files.len()))
                                .strong(),
                        )
                        .selectable(false),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("-{total_deletions}"))
                                .monospace()
                                .color(palette.danger),
                        );
                        ui.label(
                            egui::RichText::new(format!("+{total_additions}"))
                                .monospace()
                                .color(palette.success),
                        );
                    });
                });
                ui.separator();
                let counts: Vec<ChangeCounts> = details
                    .files
                    .iter()
                    .map(|file| ChangeCounts {
                        additions: file.additions,
                        deletions: file.deletions,
                        binary: file.binary,
                    })
                    .collect();
                let widths = change_count_widths(&counts);
                let font = egui::FontId::new(
                    egui::TextStyle::Body.resolve(ui.style()).size,
                    egui::FontFamily::Monospace,
                );
                for (file, counts) in details.files.iter().zip(counts.iter().copied()) {
                    let selected = diff_path.as_deref() == Some(file.path.as_str());
                    let base = ui.visuals().text_color();
                    let job = change_count_job_fitted(
                        ui,
                        &file.path,
                        "",
                        counts,
                        widths,
                        &font,
                        base,
                        palette.success,
                        palette.danger,
                    );
                    let width = ui.available_width();
                    let response = ui
                        .add(
                            egui::Button::selectable(selected, job)
                                .truncate()
                                .min_size(egui::vec2(width, 26.0)),
                        )
                        .on_hover_text("Open the file diff");
                    if response.clicked() {
                        actions.push(UiAction::LoadDiff {
                            id: details.commit.id.clone(),
                            path: file.path.clone(),
                        });
                    }
                    theme::context_menu(&response, |ui| {
                        theme::menu_title(ui, format!("File {}", file.path));
                        if ui.button("Open diff").clicked() {
                            actions.push(UiAction::LoadDiff {
                                id: details.commit.id.clone(),
                                path: file.path.clone(),
                            });
                            ui.close();
                        }
                        if ui.button("Edit file in commit…").clicked() {
                            actions.push(UiAction::EditCommitFile {
                                id: details.commit.id.clone(),
                                path: file.path.clone(),
                            });
                            ui.close();
                        }
                        if ui.button("Edit file in workspace").clicked() {
                            actions.push(UiAction::OpenWorktreeFile(file.path.clone()));
                            ui.close();
                        }
                        if ui.button("Copy path").clicked() {
                            ui.ctx().copy_text(file.path.clone());
                            ui.close();
                        }
                    });
                }
            }
        }

        match self.detail_view {
            DetailView::PendingChanges => {
                if pending_files.is_empty() {
                    ui.weak("No pending changes.");
                }
            }
            DetailView::Conflicts => {
                if conflicts.is_empty() {
                    ui.weak("No merge conflicts.");
                }
            }
            DetailView::Commit | DetailView::Empty => {
                if details.is_none() && operation.is_none() {
                    ui.weak("Select a commit or stash to see its details.");
                }
            }
        }

        self.apply_actions(actions, None);
    }
}
