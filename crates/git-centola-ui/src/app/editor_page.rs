use super::*;
use crate::editor::{EditorKey, EditorSource, short_id_for};
use crate::widgets::code_editor::{EditorView, show_editor};
use crate::workspace::same_path;

enum EditorStatusSource {
    Worktree { path: String },
    Commit { label: String, id: String },
}

impl CentolaApp {
    pub(in crate::app) fn open_worktree_file(&mut self, path: String) {
        let Some(repo) = self.repo_id() else {
            self.state.set_error("No repository is open.");
            return;
        };
        let Some(repo_path) = self.repo_path_for(repo) else {
            return;
        };
        let key = self.open_editor_tab(repo, repo_path, path, EditorSource::Worktree, true);
        if self
            .editor
            .tab(key)
            .is_some_and(|tab| !tab.loaded && !tab.loading)
        {
            self.reload_editor_tab(key);
        }
    }

    pub(in crate::app) fn open_commit_file(&mut self, id: String, path: String) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        let Some(repo_path) = self.repo_path_for(repo) else {
            return;
        };
        let short_id = self
            .state
            .commits
            .iter()
            .find(|commit| commit.id == id)
            .map(|commit| commit.short_id.clone())
            .unwrap_or_else(|| crate::editor::short_id_for(&id));
        let source = EditorSource::Commit {
            id: id.clone(),
            short_id,
        };
        let existing = self
            .editor
            .tabs
            .iter()
            .find(|tab| tab.repo_path == repo_path && tab.path == path && tab.source == source)
            .map(|tab| tab.key);
        if let Some(key) = existing {
            self.editor.focus(key);
            self.page = AppPage::Editor;
            if self
                .editor
                .tab(key)
                .is_some_and(|tab| !tab.loaded && !tab.loading)
            {
                self.reload_editor_tab(key);
            }
            return;
        }
        let key = self.editor.alloc_key();
        self.editor.open(key, repo, repo_path, path.clone(), source);
        self.page = AppPage::Editor;
        self.send_with_repo(
            Some(repo),
            Command::ReadCommitFileEdit { repo, id, path },
            Some(PendingTarget::EditorLoad { key }),
        );
    }

    fn open_editor_tab(
        &mut self,
        repo: RepoId,
        repo_path: PathBuf,
        path: String,
        source: EditorSource,
        navigate: bool,
    ) -> EditorKey {
        if let Some(key) = self
            .editor
            .tabs
            .iter()
            .find(|tab| tab.repo_path == repo_path && tab.path == path && tab.source == source)
            .map(|tab| tab.key)
        {
            if navigate {
                self.editor.focus(key);
                self.page = AppPage::Editor;
            }
            return key;
        }
        let key = self.editor.alloc_key();
        self.editor
            .open(key, repo, repo_path, path.clone(), source.clone());
        if navigate {
            self.page = AppPage::Editor;
        }
        match source {
            EditorSource::Worktree => {
                self.send_with_repo(
                    Some(repo),
                    Command::FileContents {
                        repo,
                        hash: None,
                        path,
                        old_path: None,
                    },
                    Some(PendingTarget::EditorLoad { key }),
                );
            }
            EditorSource::Commit { id, .. } => {
                self.send_with_repo(
                    Some(repo),
                    Command::ReadCommitFileEdit { repo, id, path },
                    Some(PendingTarget::EditorLoad { key }),
                );
            }
        }
        key
    }

    pub(in crate::app) fn restore_editor_tabs_for_repo(
        &mut self,
        repo: &git_centola_types::RepoInfo,
    ) {
        for tab in &mut self.editor.tabs {
            if same_path(&tab.repo_path, &repo.path) {
                tab.repo = repo.id;
            }
        }
        let previous_active = self.editor.active_tab().map(|tab| tab.key);
        let mut restored = Vec::new();
        let mut index = 0;
        while index < self.editor_restore.len() {
            if same_path(&self.editor_restore[index].repo_path, &repo.path) {
                restored.push(self.editor_restore.remove(index));
            } else {
                index += 1;
            }
        }
        let mut focus_key = None;
        for entry in restored {
            let source = if entry.source.kind == "commit" && !entry.source.id.is_empty() {
                let short_id = if entry.source.short_id.is_empty() {
                    short_id_for(&entry.source.id)
                } else {
                    entry.source.short_id.clone()
                };
                EditorSource::Commit {
                    id: entry.source.id.clone(),
                    short_id,
                }
            } else {
                EditorSource::Worktree
            };
            let key = self.open_editor_tab(
                repo.id,
                repo.path.clone(),
                entry.path.clone(),
                source,
                false,
            );
            if self.editor_restore_active.as_ref() == Some(&entry) {
                focus_key = Some(key);
                self.editor_restore_active = None;
            }
        }
        if let Some(key) = focus_key.or(previous_active) {
            self.editor.focus(key);
        }
    }

    pub(in crate::app) fn reload_editor_tab(&mut self, key: EditorKey) {
        let Some(tab) = self.editor.tab_mut(key) else {
            return;
        };
        let repo = tab.repo;
        let path = tab.path.clone();
        let source = tab.source.clone();
        tab.loading = true;
        tab.status.set_info("Loading file…");
        let command = match source {
            EditorSource::Worktree => Command::FileContents {
                repo,
                hash: None,
                path,
                old_path: None,
            },
            EditorSource::Commit { id, .. } => Command::ReadCommitFileEdit { repo, id, path },
        };
        self.send_with_repo(Some(repo), command, Some(PendingTarget::EditorLoad { key }));
    }

    pub(in crate::app) fn editor_save(&mut self, key: EditorKey) {
        let Some(tab) = self.editor.tab_mut(key) else {
            return;
        };
        if !tab.loaded || tab.binary || !tab.blocker.is_empty() || !tab.dirty() {
            return;
        }
        let repo = tab.repo;
        let path = tab.path.clone();
        let content = tab.content.clone();
        let source = tab.source.clone();
        tab.status.set_info("Saving…");
        let command = match source {
            EditorSource::Worktree => Command::WriteFile {
                repo,
                path,
                content,
            },
            EditorSource::Commit { id, .. } => Command::EditCommitFile {
                repo,
                id,
                path,
                content,
            },
        };
        self.send_with_repo(Some(repo), command, Some(PendingTarget::EditorSave { key }));
    }

    pub(in crate::app) fn open_commit_in_history(
        &mut self,
        repo: git_centola_types::RepoId,
        id: String,
    ) {
        self.state.selected_commit = Some(id.clone());
        self.state.commit_details = None;
        self.state.diff = None;
        self.state.diff_path = None;
        self.state.search.clear();
        self.detail_view = DetailView::Commit;
        self.reveal_detail = true;
        self.navigate_to(AppPage::History);
        self.send_with_repo(Some(repo), Command::CommitDetails { repo, id }, None);
    }

    pub(in crate::app) fn editor_toggle_blame(&mut self, key: EditorKey) {
        let Some(tab) = self.editor.tab_mut(key) else {
            return;
        };
        tab.show_blame = !tab.show_blame;
        tab.blame_error.clear();
        if !tab.show_blame {
            return;
        }
        if tab.binary {
            tab.blame_error = "Blame is not available for binary files.".to_owned();
            return;
        }
        if !tab.loaded {
            return;
        }
        if tab.dirty() {
            tab.blame_error = "Save the file to refresh blame for the modified buffer.".to_owned();
            return;
        }
        tab.blame_loading = true;
        tab.blame.clear();
        let repo = tab.repo;
        let path = tab.path.clone();
        let hash = tab.source.hash().map(str::to_owned);
        self.send_with_repo(
            Some(repo),
            Command::BlameFile { repo, hash, path },
            Some(PendingTarget::EditorBlame { key }),
        );
    }

    pub(in crate::app) fn close_editor_tab(&mut self, key: EditorKey) {
        self.editor.close(key);
    }

    pub(in crate::app) fn request_close_editor_tab(&mut self, key: EditorKey) {
        let Some(tab) = self.editor.tab(key) else {
            return;
        };
        if tab.dirty() {
            let path = tab.path.clone();
            self.dialogs.confirm.ask(
                "Discard unsaved changes?",
                format!("Close {path} without saving?"),
                "Discard",
                true,
                Some("Your unsaved changes to this file will be lost.".to_owned()),
                ConfirmIntent::CloseEditorTab { key },
            );
        } else {
            self.close_editor_tab(key);
        }
    }

    pub(in crate::app) fn handle_editor_event(
        &mut self,
        event: &Event,
        pending: Option<&PendingRequest>,
    ) {
        let Some(target) = pending.and_then(|request| request.target.as_ref()) else {
            return;
        };
        use git_centola_types::CommandResult as R;
        match (target, event) {
            (PendingTarget::EditorLoad { key }, Event::CommandFailed { error, .. }) => {
                self.editor.fail(*key, error.message.clone());
            }
            (PendingTarget::EditorSave { key }, Event::CommandFailed { error, .. }) => {
                self.editor.fail(*key, error.message.clone());
            }
            (PendingTarget::EditorBlame { key }, Event::CommandFailed { error, .. }) => {
                self.editor.fail_blame(*key, error.message.clone());
            }
            (PendingTarget::EditorLoad { key }, Event::CommandCompleted { result, .. }) => {
                match result {
                    R::FileContents { contents } => {
                        self.editor.load_worktree(*key, contents);
                        self.refresh_editor_blame(*key);
                    }
                    R::CommitFileEditLoaded {
                        id,
                        path,
                        content,
                        blocker,
                        warning,
                    } => {
                        self.editor.load_commit(
                            *key,
                            id,
                            path,
                            content.clone(),
                            blocker.clone(),
                            warning.clone(),
                        );
                        self.refresh_editor_blame(*key);
                    }
                    _ => {}
                }
            }
            (PendingTarget::EditorSave { key }, Event::CommandCompleted { result, .. }) => {
                match result {
                    R::FileSaved { path } => {
                        self.editor.saved(*key);
                        self.state.set_notice(format!("saved {path}"));
                        self.state.needs_refresh = true;
                        self.refresh_editor_blame(*key);
                    }
                    R::CommitFileEdited { id } => {
                        self.editor.saved_commit(*key, id);
                        self.state.needs_refresh = true;
                        self.refresh_editor_blame(*key);
                    }
                    _ => {}
                }
            }
            (
                PendingTarget::EditorBlame { key },
                Event::CommandCompleted {
                    result: R::FileBlame { lines, .. },
                    ..
                },
            ) => {
                self.editor.set_blame(*key, lines.clone());
            }
            _ => {}
        }
    }

    fn refresh_editor_blame(&mut self, key: EditorKey) {
        let should_reload = self
            .editor
            .tab(key)
            .is_some_and(|tab| tab.show_blame && tab.loaded && !tab.dirty() && !tab.binary);
        if !should_reload {
            return;
        }
        let Some(tab) = self.editor.tab_mut(key) else {
            return;
        };
        let repo = tab.repo;
        let path = tab.path.clone();
        let hash = tab.source.hash().map(str::to_owned);
        tab.blame_loading = true;
        tab.blame_error.clear();
        self.send_with_repo(
            Some(repo),
            Command::BlameFile { repo, hash, path },
            Some(PendingTarget::EditorBlame { key }),
        );
    }

    pub(in crate::app) fn editor_page(&mut self, ui: &mut egui::Ui) {
        let palette = *theme::active_palette(ui);
        let save_shortcut = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        let find_shortcut = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
        let replace_shortcut = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::H));
        let escape = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));

        let mut select_tab = None;
        let mut close_key = None;
        egui::Frame::new()
            .fill(palette.canvas)
            .inner_margin(egui::Margin {
                left: 8,
                right: 8,
                top: 2,
                bottom: 2,
            })
            .show(ui, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("editor-tabs")
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = crate::workspace::REPO_TAB_SPACING;
                            for (index, tab) in self.editor.tabs.iter().enumerate() {
                                let selected = self.editor.active == Some(index);
                                let name = tab
                                    .path
                                    .rsplit('/')
                                    .next()
                                    .filter(|name| !name.is_empty())
                                    .unwrap_or(tab.path.as_str());
                                let dirty = if tab.dirty() { " •" } else { "" };
                                let label = format!("{name}{dirty} ({})", tab.source.label());
                                let icon = match &tab.source {
                                    EditorSource::Worktree => {
                                        crate::workspace::TabIcon::Icon(Icon::Document)
                                    }
                                    EditorSource::Commit { .. } => {
                                        crate::workspace::TabIcon::Icon(Icon::Commit)
                                    }
                                };
                                let (response, close_clicked) =
                                    crate::workspace::closable_tab_button(
                                        ui, icon, &label, selected,
                                    );
                                let response = response.on_hover_text(format!(
                                    "{}\n{}",
                                    tab.path,
                                    tab.source.label()
                                ));
                                if close_clicked {
                                    close_key = Some(tab.key);
                                } else if response.clicked() {
                                    select_tab = Some(index);
                                }
                            }
                        });
                    });
            });

        if let Some(index) = select_tab {
            self.editor.active = Some(index);
        }
        if let Some(key) = close_key {
            self.request_close_editor_tab(key);
        }

        if self.editor.active_tab().is_none() {
            controls::centered_empty_state(
                ui,
                "editor-empty-state",
                "No files open",
                "Open a modified file from the changes list or edit a file in a commit.",
            );
            return;
        }

        let (source, status_text, status_error) = {
            let tab = self.editor.active_tab().expect("active editor tab");
            let source = match &tab.source {
                EditorSource::Worktree => EditorStatusSource::Worktree {
                    path: tab.repo_path.display().to_string(),
                },
                EditorSource::Commit { id, short_id } => EditorStatusSource::Commit {
                    label: format!("commit {short_id}"),
                    id: id.clone(),
                },
            };
            (source, tab.status.text().to_owned(), tab.status.is_error())
        };
        egui::Panel::bottom(ui.scope_id().with("editor-status-bar"))
            .resizable(false)
            .frame(controls::status_bar_frame(&palette))
            .show(ui, |ui| {
                controls::status_bar_row(ui, |ui| {
                    if !status_text.is_empty() {
                        let color = if status_error {
                            palette.danger
                        } else {
                            palette.text_muted
                        };
                        let font =
                            egui::FontId::new(theme::STATUS_FONT_SIZE, theme::monospace_family());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(status_text).font(font).color(color),
                            )
                            .truncate(),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match source {
                            EditorStatusSource::Worktree { path } => {
                                let font = egui::FontId::new(
                                    theme::STATUS_FONT_SIZE,
                                    theme::monospace_family(),
                                );
                                let char_width = ui
                                    .ctx()
                                    .fonts_mut(|fonts| fonts.glyph_width(&font, '0'))
                                    .max(1.0);
                                let cols =
                                    ((ui.available_width() / char_width).floor() as usize).max(8);
                                let shown = ellipsize_left(&path, cols);
                                let response = ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(shown)
                                                .font(font)
                                                .color(palette.text_muted),
                                        )
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text(format!("{path}\nClick to copy path"));
                                if response.clicked() {
                                    ui.ctx().copy_text(path);
                                }
                            }
                            EditorStatusSource::Commit { label, id } => {
                                controls::chip_button_sized(
                                    ui,
                                    &label,
                                    palette.text_muted,
                                    theme::STATUS_FONT_SIZE,
                                )
                                .on_hover_text(id);
                            }
                        }
                    });
                });
            });

        if escape && let Some(tab) = self.editor.active_tab_mut() {
            if tab.replace_open {
                tab.replace_open = false;
            } else {
                tab.search_open = false;
            }
        }
        if (find_shortcut || replace_shortcut)
            && let Some(tab) = self.editor.active_tab_mut()
        {
            tab.search_open = true;
            tab.focus_search = true;
            if replace_shortcut {
                tab.replace_open = true;
            }
        }
        if save_shortcut && let Some(key) = self.editor.active_tab().map(|tab| tab.key) {
            self.editor_save(key);
        }

        if let Some(tab) = self.editor.active_tab_mut() {
            if !tab.blocker.is_empty() {
                egui::Frame::new()
                    .fill(palette.danger.gamma_multiply(0.12))
                    .inner_margin(8)
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.colored_label(
                            palette.danger,
                            format!("This file cannot be edited in this commit: {}", tab.blocker),
                        );
                    });
            }
            if !tab.warning.is_empty() {
                egui::Frame::new()
                    .fill(palette.warning.gamma_multiply(0.12))
                    .inner_margin(8)
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.colored_label(palette.warning, &tab.warning);
                    });
            }
        }

        if let Some(tab) = self.editor.active_tab_mut()
            && tab.search_open
        {
            let mut query_changed = false;
            let mut case_changed = false;
            let mut find_prev = false;
            let mut find_next = false;
            let mut replace_one = false;
            let mut replace_all = false;
            ui.horizontal_wrapped(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut tab.query)
                        .id_salt(("editor-find", tab.key.0))
                        .hint_text("Find")
                        .desired_width(220.0),
                );
                if tab.focus_search {
                    response.request_focus();
                    tab.focus_search = false;
                }
                if response.changed() {
                    query_changed = true;
                }
                if ui
                    .checkbox(&mut tab.case_sensitive, "Aa")
                    .on_hover_text("Match case")
                    .changed()
                {
                    case_changed = true;
                }
                let matches = tab.matches();
                let position = tab
                    .current_match
                    .filter(|index| *index < matches.len())
                    .map(|index| format!("{} of {}", index + 1, matches.len()))
                    .unwrap_or_else(|| {
                        if matches.is_empty() {
                            "No matches".to_owned()
                        } else {
                            format!("{} matches", matches.len())
                        }
                    });
                ui.weak(position);
                if ui
                    .add_enabled(!matches.is_empty(), egui::Button::new("Prev"))
                    .clicked()
                {
                    find_prev = true;
                }
                if ui
                    .add_enabled(!matches.is_empty(), egui::Button::new("Next"))
                    .clicked()
                {
                    find_next = true;
                }
                if tab.replace_open {
                    ui.add(
                        egui::TextEdit::singleline(&mut tab.replacement)
                            .id_salt(("editor-replace", tab.key.0))
                            .hint_text("Replace")
                            .desired_width(180.0),
                    );
                    if ui
                        .add_enabled(!matches.is_empty(), egui::Button::new("Replace"))
                        .clicked()
                    {
                        replace_one = true;
                    }
                    if ui
                        .add_enabled(!matches.is_empty(), egui::Button::new("Replace all"))
                        .clicked()
                    {
                        replace_all = true;
                    }
                }
            });
            if query_changed || case_changed {
                tab.current_match = None;
                tab.scroll_to_line = None;
                let matches = tab.matches();
                if !matches.is_empty() && !tab.query.is_empty() {
                    tab.select_match(&matches, Some(0));
                }
            }
            if find_prev {
                tab.find_next(false);
            }
            if find_next {
                tab.find_next(true);
            }
            if replace_one {
                tab.replace_current();
            }
            if replace_all {
                tab.replace_all();
            }
        }

        let mut open_blame_commit = None;
        if let Some(tab) = self.editor.active_tab_mut() {
            if tab.binary {
                ui.add_space(12.0);
                ui.weak("Binary file — cannot display.");
            } else if !tab.loaded && tab.loading {
                ui.add_space(12.0);
                ui.weak("Loading file…");
            } else if !tab.loaded {
                ui.add_space(12.0);
                ui.weak("The file content is unavailable.");
            } else {
                let matches = tab.matches();
                let current_match = tab.current_match.filter(|index| *index < matches.len());
                if tab.show_blame && tab.blame_loading && tab.blame.is_empty() {
                    ui.weak("Loading blame…");
                } else if tab.show_blame && !tab.blame_error.is_empty() {
                    ui.weak(&tab.blame_error);
                }
                let scroll_line = tab.scroll_to_line.take();
                let rows = tab.content.split('\n').count().max(24);
                let blame = if tab.show_blame && !tab.blame.is_empty() {
                    Some(tab.blame.as_slice())
                } else {
                    None
                };
                let id_salt = format!("editor-code-{}", tab.key.0);
                egui::Frame::new()
                    .fill(palette.canvas)
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.set_min_height(400.0);
                        let output = show_editor(
                            ui,
                            EditorView {
                                id_salt: &id_salt,
                                path: &tab.path,
                                content: &mut tab.content,
                                rows,
                                matches: &matches,
                                current_match,
                                blame,
                                scroll_to_line: scroll_line,
                            },
                        );
                        if let Some(commit) = output.blame_commit_clicked {
                            open_blame_commit = Some((tab.repo, commit));
                        }
                    });
            }
        }
        if let Some((repo, commit)) = open_blame_commit {
            self.open_commit_in_history(repo, commit);
        }
    }
}
