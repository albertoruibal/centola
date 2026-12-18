use super::*;

impl CentolaApp {
    pub(in crate::app) fn history_panel(&mut self, ui: &mut egui::Ui) {
        if self.repo_id().is_none() {
            ui.label("Open a repository to view history.");
            return;
        }
        let commits = filter_commits(&self.state.commits, &self.state.search);
        let pending_changes = self.pending_changes();
        let conflict_count = self.state.conflicts.len();
        if commits.is_empty() && pending_changes == 0 && conflict_count == 0 {
            ui.label(if self.state.search.is_empty() {
                "No commits."
            } else {
                "No commits match the search."
            });
            return;
        }
        let operation = self.state.history_operation.or_else(|| {
            self.state
                .status
                .as_ref()
                .and_then(|status| status.operation)
        });
        let head_anchor = self
            .state
            .commits
            .iter()
            .find(|commit| {
                commit
                    .refs
                    .iter()
                    .any(|reference| reference == "HEAD" || reference.starts_with("HEAD -> "))
            })
            .map(|commit| commit.id.clone());
        let repo_id = self.repo_id();
        let mut cached = self.history_layout.take();
        let cache_valid = self.history_layout_revision == self.state.history_revision
            && cached
                .as_ref()
                .is_some_and(|cache| cache.search == self.state.search);
        if !cache_valid {
            cached = Some(CachedHistoryLayout {
                search: self.state.search.clone(),
                layout: GraphLayout::from_view(
                    commits.as_ref(),
                    operation,
                    &self.state.stashes,
                    conflict_count,
                    head_anchor.as_deref(),
                    pending_changes,
                ),
            });
        }
        let layout = &cached.as_ref().expect("history layout").layout;
        let total_rows = layout.rows.len();

        let selected = match self.detail_view {
            DetailView::PendingChanges => Some("pending-changes".to_owned()),
            DetailView::Conflicts => Some("conflict".to_owned()),
            DetailView::Commit | DetailView::Empty => self.state.selected_commit.clone(),
        };
        let selected_stash = self.selected_stash().map(|stash| stash.selector);
        let loading = self.state.history_loading;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut last_visible_row = 0;
        let scroll_output = egui::ScrollArea::vertical()
            .id_salt(("history", repo_id))
            .auto_shrink([false, false])
            .show_rows(ui, ROW_HEIGHT, total_rows, |ui, rows| {
                last_visible_row = rows.end;
                CommitGraph::show_rows(
                    ui,
                    layout,
                    commits.as_ref(),
                    selected.as_deref(),
                    selected_stash.as_deref(),
                    rows,
                    &mut self.graph,
                )
            });
        let inner_rect = scroll_output.inner_rect;
        let response = scroll_output.inner;
        self.history_layout_revision = self.state.history_revision;
        let context = ui.ctx().clone();
        if loading {
            let palette = theme::active_palette(ui);
            egui::Area::new(egui::Id::unique(("history-loading", repo_id)))
                .order(egui::Order::Foreground)
                .interactable(false)
                .pivot(egui::Align2::RIGHT_BOTTOM)
                .fixed_pos(inner_rect.right_bottom() + egui::vec2(-10.0, -10.0))
                .show(&context, |ui| {
                    egui::Frame::new()
                        .fill(palette.overlay)
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(12.0));
                                ui.weak("Loading more history…");
                            });
                        });
                });
        }

        if let Some(id) = response.selected_commit {
            if let Some(repo) = self.repo_id() {
                self.send(Command::CommitDetails {
                    repo,
                    id: id.clone(),
                });
            }
            self.state.selected_commit = Some(id);
            self.detail_view = DetailView::Commit;
            self.reveal_detail = true;
        }
        if response.action.is_none()
            && let Some(reference) = response.ref_clicked
        {
            self.state.notice = Some(format!("selected ref {reference}"));
        }
        if let Some(selector) = response.stash_clicked {
            self.select_stash(&selector);
        }
        let keyboard_active = response.action.is_none()
            && ui.rect_contains_pointer(inner_rect)
            && !ui.ctx().egui_wants_keyboard_input();
        if keyboard_active {
            let selected_row = |row: &GraphRow| match row.kind {
                GraphNodeKind::Commit => {
                    self.detail_view == DetailView::Commit
                        && selected.as_deref() == Some(row.commit_id.as_str())
                }
                GraphNodeKind::Stash => selected_stash
                    .as_deref()
                    .is_some_and(|selector| row.commit_id.strip_prefix("stash:") == Some(selector)),
                GraphNodeKind::Conflict => self.detail_view == DetailView::Conflicts,
                GraphNodeKind::PendingChanges => self.detail_view == DetailView::PendingChanges,
                GraphNodeKind::Operation => false,
            };
            let selectable = |row: &GraphRow| !matches!(row.kind, GraphNodeKind::Operation);
            let current = layout.rows.iter().position(selected_row);
            let next = if ui
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
            {
                match current {
                    Some(index) => (index + 1..layout.rows.len())
                        .find(|index| selectable(&layout.rows[*index])),
                    None => (0..layout.rows.len()).find(|index| selectable(&layout.rows[*index])),
                }
            } else if ui
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp))
            {
                match current {
                    Some(index) => (0..index)
                        .rev()
                        .find(|index| selectable(&layout.rows[*index])),
                    None => (0..layout.rows.len())
                        .rev()
                        .find(|index| selectable(&layout.rows[*index])),
                }
            } else if ui
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Home))
            {
                (0..layout.rows.len()).find(|index| selectable(&layout.rows[*index]))
            } else if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::End))
            {
                (0..layout.rows.len())
                    .rev()
                    .find(|index| selectable(&layout.rows[*index]))
            } else {
                None
            };
            if let Some(index) = next
                && let Some(row) = layout.rows.get(index)
            {
                match row.kind {
                    GraphNodeKind::Commit => {
                        let id = row.commit_id.clone();
                        if let Some(repo) = self.repo_id() {
                            self.send(Command::CommitDetails {
                                repo,
                                id: id.clone(),
                            });
                        }
                        self.state.selected_commit = Some(id);
                        self.detail_view = DetailView::Commit;
                        self.reveal_detail = true;
                    }
                    GraphNodeKind::Conflict => {
                        self.detail_view = DetailView::Conflicts;
                        self.clear_commit_selection();
                        self.reveal_detail = true;
                    }
                    GraphNodeKind::PendingChanges => {
                        self.detail_view = DetailView::PendingChanges;
                        self.clear_commit_selection();
                        self.reveal_detail = true;
                    }
                    GraphNodeKind::Stash => {
                        if let Some(selector) = row.commit_id.strip_prefix("stash:") {
                            self.select_stash(selector);
                        }
                    }
                    GraphNodeKind::Operation => {}
                }
            }
        }
        self.history_layout = cached;
        if let Some(action) = response.action {
            self.handle_graph_action(action, &context);
        }

        let was_loading = self.state.history_loading;
        self.maybe_load_more_history(last_visible_row, total_rows);
        if !was_loading && self.state.history_loading {
            context.request_repaint();
        }
    }

    pub(in crate::app) fn maybe_load_more_history(
        &mut self,
        last_visible_row: usize,
        total_rows: usize,
    ) {
        const PREFETCH_ROWS: usize = 20;

        if !self.state.search.is_empty()
            || self.state.history_loading
            || self.state.history_exhausted
            || last_visible_row + PREFETCH_ROWS < total_rows
        {
            return;
        }
        let Some(repo) = self.repo_id() else {
            return;
        };
        let skip = self.state.commits.len();
        if skip == 0 {
            return;
        }
        self.state.history_loading = true;
        self.send(Command::LogPage {
            repo,
            skip: skip as u32,
            limit: HISTORY_PAGE_SIZE as u32,
        });
    }

    pub(in crate::app) fn review_commit(&mut self, repo: RepoId, id: String) {
        if !self.ai_available {
            return;
        }
        self.open_review_prompt(
            repo,
            ReviewStartTarget::Commit { hash: id },
            self.review_rule.instructions.clone(),
        );
    }

    pub(in crate::app) fn handle_graph_action(
        &mut self,
        action: GraphAction,
        context: &egui::Context,
    ) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        match action {
            GraphAction::ReviewWithAi(id) => {
                self.review_commit(repo, id);
            }
            GraphAction::CompareWithBranch(name) => {
                self.compare_with_branch(name);
            }
            GraphAction::Checkout(name) => {
                let remote = self
                    .state
                    .refs
                    .iter()
                    .find(|reference| reference.name == name)
                    .map(|reference| reference.kind == RefKind::RemoteBranch)
                    .unwrap_or_else(|| name.contains('/'));
                self.send(Command::CheckoutBranch {
                    repo,
                    name,
                    remote,
                    update: false,
                });
            }
            GraphAction::CheckoutRemoteBranch { remote, branch } => {
                self.send(Command::CheckoutBranch {
                    repo,
                    name: format!("{remote}/{branch}"),
                    remote: true,
                    update: true,
                });
            }
            GraphAction::SyncRemoteBranch { remote, branch } => {
                self.send(Command::FastForwardBranch {
                    repo,
                    name: branch.clone(),
                    target: format!("{remote}/{branch}"),
                });
            }
            GraphAction::CherryPick(id) => {
                self.open_cherry_pick(id);
            }
            GraphAction::CreateBranch(target) => {
                self.open_name(NameMode::Branch, target);
            }
            GraphAction::CreateTag(target) => {
                self.open_name(NameMode::Tag, target);
            }
            GraphAction::CreateWorktree(target) => {
                self.open_worktree(target);
            }
            GraphAction::RebaseNonInteractive(target) => {
                self.rebase_onto(target);
            }
            GraphAction::RebaseInteractive(target) => {
                self.open_rebase(target);
            }
            GraphAction::Reset(target) => {
                self.open_reset(target);
            }
            GraphAction::Revert(id) => {
                self.send(Command::Revert {
                    repo,
                    id,
                    mainline: None,
                });
            }
            GraphAction::EditCommitMessage(id) => {
                self.open_edit_commit_message(id);
            }
            GraphAction::ResetHard(target) => {
                self.send(Command::Reset {
                    repo,
                    target,
                    mode: ResetMode::Hard,
                });
            }
            GraphAction::CopyHash(id) => {
                context.copy_text(id.clone());
                self.state.notice = Some(format!("copied {id}"));
            }
            GraphAction::CopyName(name) => {
                context.copy_text(name.clone());
                self.state.notice = Some(format!("copied {name}"));
            }
            GraphAction::CopyComment(id) => {
                self.send_with(
                    Command::ReadCommitMessage { repo, id },
                    Some(PendingTarget::CopyComment),
                );
            }
            GraphAction::DeleteTag(name) => {
                self.dialogs.confirm.ask(
                    "Delete tag?",
                    format!("Delete tag {name}?"),
                    "Delete",
                    true,
                    None,
                    ConfirmIntent::DeleteTag { name },
                );
            }
            GraphAction::DeleteBranch { name, remote } => {
                let noun = if remote {
                    format!("remote branch {name}")
                } else {
                    format!("branch {name}")
                };
                self.dialogs.confirm.ask(
                    "Delete branch?",
                    format!("Delete {noun}?"),
                    "Delete",
                    true,
                    None,
                    ConfirmIntent::DeleteBranch {
                        name,
                        force: false,
                        remote,
                    },
                );
            }
            GraphAction::ForceDeleteBranch(name) => {
                self.dialogs.confirm.ask(
                    "Force delete branch?",
                    format!("Force-delete branch {name}?"),
                    "Force delete",
                    true,
                    Some(
                        "Unmerged commits on this branch will be removed from the branch. They remain in the reflog until they expire."
                            .to_owned(),
                    ),
                    ConfirmIntent::DeleteBranch {
                        name,
                        force: true,
                        remote: false,
                    },
                );
            }
            GraphAction::RenameBranch { name, remote } => {
                if remote {
                    let (remote_name, branch) = name
                        .split_once('/')
                        .map(|(remote, branch)| (remote.to_owned(), branch.to_owned()))
                        .unwrap_or_else(|| ("origin".to_owned(), name.clone()));
                    self.dialogs.prompt.start(
                        format!("Rename {name}"),
                        "New name",
                        branch,
                        PromptIntent::RenameRemoteBranch {
                            remote: remote_name,
                            name,
                        },
                    );
                } else {
                    self.dialogs.prompt.start(
                        "Rename branch",
                        "New name",
                        name.clone(),
                        PromptIntent::RenameBranch { name },
                    );
                }
            }
            GraphAction::MergeBranch(name) => {
                self.send(Command::MergeBranch {
                    repo,
                    branch: name,
                    no_ff: true,
                });
            }
            GraphAction::OpenConflicts => {
                self.detail_view = DetailView::Conflicts;
                self.clear_commit_selection();
                self.reveal_detail = true;
            }
            GraphAction::OpenPendingChanges => {
                self.detail_view = DetailView::PendingChanges;
                self.clear_commit_selection();
                self.reveal_detail = true;
            }
            GraphAction::ContinueOperation => {
                self.send(Command::ContinueOperation { repo });
            }
            GraphAction::SkipOperation => {
                self.send(Command::SkipOperation { repo });
            }
            GraphAction::AbortOperation => {
                self.send(Command::AbortOperation { repo });
            }
            GraphAction::StashApply(selector) => {
                self.send(Command::StashApply { repo, selector });
            }
            GraphAction::StashPop(selector) => {
                self.send(Command::StashPop { repo, selector });
            }
            GraphAction::StashDelete(selector) => {
                self.dialogs.confirm.ask(
                    "Delete stash?",
                    format!("Delete {selector}?"),
                    "Delete",
                    true,
                    None,
                    ConfirmIntent::DeleteStash { selector },
                );
            }
        }
    }
}
