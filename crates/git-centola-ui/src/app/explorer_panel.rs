use super::*;
use crate::state::ExplorerState;
use git_centola_types::FileNodeInfo;
use std::path::Path;

impl CentolaApp {
    pub(in crate::app) fn request_explorer_listing(&mut self, worktree: PathBuf, path: String) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        let key = (worktree.clone(), path.clone());
        if !self.state.explorer.loading.insert(key.clone()) {
            return;
        }
        self.send_with_repo(
            Some(repo),
            Command::ListDirectory {
                repo,
                worktree: worktree.clone(),
                path: path.clone(),
            },
            Some(PendingTarget::ExplorerListing { worktree, path }),
        );
    }

    /// Open a file picked in the explorer. Files in another worktree switch to
    /// that worktree's repository tab first so editor reads and saves address
    /// the right working tree.
    pub(in crate::app) fn open_explorer_file(&mut self, worktree: PathBuf, path: String) {
        let current = self
            .state
            .repo
            .as_ref()
            .map(|repo| repo.path.clone())
            .or_else(|| self.repo_path_for(self.repo_id()?));
        if current
            .as_ref()
            .is_some_and(|repo| same_path(repo, &worktree))
        {
            self.open_worktree_file(path);
            return;
        }
        if let Some(index) = self.workspace.tabs().iter().position(|tab| {
            tab.repo
                .as_ref()
                .is_some_and(|repo| same_path(&repo.path, &worktree))
        }) {
            self.activate_tab_inner(index);
            self.open_worktree_file(path);
            return;
        }
        self.pending_open_file = Some((worktree.clone(), path));
        self.send(Command::OpenRepo { path: worktree });
    }

    /// Worktrees that can be browsed: bare and prunable entries are skipped.
    pub(in crate::app) fn explorer_worktrees(&self) -> Vec<WorktreeInfo> {
        self.state
            .worktrees
            .iter()
            .filter(|worktree| !worktree.bare && worktree.prunable.is_none())
            .cloned()
            .collect()
    }

    /// The worktree whose tree the Editor sidebar shows: the one that holds
    /// the file open in the active editor tab. Files opened from a commit are
    /// not part of a worktree, so they show no sidebar at all.
    pub(in crate::app) fn active_editor_worktree(&self) -> Option<PathBuf> {
        let tab = self.editor.active_tab()?;
        if tab.source != crate::editor::EditorSource::Worktree {
            return None;
        }
        let path = tab.repo_path.clone();
        self.explorer_worktrees()
            .iter()
            .any(|worktree| same_path(&worktree.path, &path))
            .then_some(path)
    }

    /// Reveal `file_path` in the tree of `worktree` by expanding the folders
    /// leading to it. Listings are requested when the panel renders, not here,
    /// so opening a file does not queue speculative listings.
    pub(in crate::app) fn focus_worktree(&mut self, worktree: PathBuf, file_path: Option<&str>) {
        let Some(file_path) = file_path else {
            return;
        };
        let mut ancestors = Vec::new();
        let mut current = file_path;
        while let Some((parent, _)) = current.rsplit_once('/') {
            ancestors.push(parent.to_owned());
            current = parent;
        }
        for dir in ancestors {
            self.state.explorer.expanded.insert((worktree.clone(), dir));
        }
    }

    /// The left panel of the Editor page: the active file's worktree tree
    /// with an always-expanded root node that hosts the root create actions.
    pub(in crate::app) fn worktree_tree_panel(&mut self, ui: &mut egui::Ui) {
        let mut actions = Vec::new();
        let worktrees = self.explorer_worktrees();
        if worktrees.is_empty() {
            controls::panel_empty_state(
                ui,
                "No worktrees.",
                "Add a worktree to browse its files here.",
                None,
            );
            return;
        }
        let Some(active) = self.active_editor_worktree() else {
            return;
        };
        let active_file = self.editor.active_tab().map(|tab| tab.path.clone());
        if let Some(file) = active_file.as_deref() {
            let key = (active.clone(), file.to_owned());
            if self.state.explorer.revealed.as_ref() != Some(&key) {
                self.focus_worktree(active.clone(), Some(file));
                self.state.explorer.revealed = Some(key);
                self.state.explorer.scroll_to = Some((active.clone(), file.to_owned()));
            }
        }

        let root_key = (active.clone(), String::new());
        if !self.state.explorer.listings.contains_key(&root_key)
            && !self.state.explorer.loading.contains(&root_key)
            && !self.state.explorer.failed.contains(&root_key)
        {
            actions.push(UiAction::RefreshExplorerDir {
                worktree: active.clone(),
                path: String::new(),
            });
        }
        // Expanded directories (including the ancestors of an opened file)
        // whose listing is not cached yet are loaded lazily as they render.
        let mut missing: Vec<String> = self
            .state
            .explorer
            .expanded
            .iter()
            .filter(|(wt, dir)| {
                same_path(wt, &active)
                    && !dir.is_empty()
                    && !self
                        .state
                        .explorer
                        .listings
                        .contains_key(&(wt.clone(), dir.clone()))
                    && !self
                        .state
                        .explorer
                        .loading
                        .contains(&(wt.clone(), dir.clone()))
                    && !self
                        .state
                        .explorer
                        .failed
                        .contains(&(wt.clone(), dir.clone()))
            })
            .map(|(_, dir)| dir.clone())
            .collect();
        missing.sort();
        for dir in missing {
            actions.push(UiAction::RefreshExplorerDir {
                worktree: active.clone(),
                path: dir,
            });
        }

        let root_label = worktree_label(&worktrees, &active);
        let listing_ready = self.state.explorer.listings.contains_key(&root_key);
        let failed = self.state.explorer.failed.contains(&root_key);
        let selected_file = active_file.as_deref();
        let scroll_file = self
            .state
            .explorer
            .scroll_to
            .as_ref()
            .filter(|(worktree, _)| same_path(worktree, &active))
            .map(|(_, path)| path.as_str());
        let mut scrolled = false;
        egui::ScrollArea::vertical()
            .id_salt("explorer-tree")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let root_response = explorer_row(
                    ui,
                    &root_label,
                    &active.display().to_string(),
                    true,
                    Some(true),
                    false,
                    0.0,
                );
                theme::context_menu(&root_response, |ui| {
                    explorer_root_menu(ui, &active, &mut actions);
                });
                if listing_ready {
                    render_explorer_dir(
                        ui,
                        &self.state.explorer,
                        &active,
                        String::new(),
                        1.0,
                        selected_file,
                        scroll_file,
                        &mut scrolled,
                        &mut actions,
                    );
                } else if failed {
                    explorer_indented_note(ui, 1.0, "Unable to read this folder.");
                } else {
                    explorer_indented_note(ui, 1.0, "Loading…");
                }
            });
        if scrolled {
            self.state.explorer.scroll_to = None;
        }

        self.apply_actions(actions, None);
    }

    pub(in crate::app) fn handle_explorer_event(
        &mut self,
        event: &Event,
        pending: Option<&PendingRequest>,
    ) {
        let Some(target) = pending.and_then(|request| request.target.as_ref()) else {
            return;
        };
        use git_centola_types::CommandResult as R;
        match (target, event) {
            (
                PendingTarget::ExplorerListing { worktree, path },
                Event::CommandCompleted {
                    result:
                        R::DirectoryListing {
                            path: listed,
                            entries,
                        },
                    ..
                },
            ) => {
                let key = (worktree.clone(), path.clone());
                self.state.explorer.loading.remove(&key);
                self.state.explorer.failed.remove(&key);
                if listed == path {
                    self.state.explorer.listings.insert(key, entries.clone());
                }
            }
            (PendingTarget::ExplorerListing { worktree, path }, Event::CommandFailed { .. }) => {
                let key = (worktree.clone(), path.clone());
                self.state.explorer.loading.remove(&key);
                self.state.explorer.failed.insert(key);
            }
            (
                PendingTarget::ExplorerMutation {
                    worktree, parent, ..
                },
                Event::CommandCompleted { result, .. },
            ) => {
                let key = (worktree.clone(), parent.clone());
                self.state.explorer.listings.remove(&key);
                self.state.explorer.loading.remove(&key);
                self.state.explorer.failed.remove(&key);
                match result {
                    R::PathDeleted { path } => self.forget_explorer_path(worktree, path),
                    R::PathRenamed { path, to } => self.rename_explorer_path(worktree, path, to),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub(in crate::app) fn forget_explorer_path(&mut self, worktree: &Path, path: &str) {
        let matches = |candidate: &str| {
            candidate == path
                || candidate
                    .strip_prefix(path)
                    .is_some_and(|rest| rest.starts_with('/'))
        };
        self.state
            .explorer
            .listings
            .retain(|(wt, dir), _| wt != worktree || !matches(dir));
        self.state
            .explorer
            .expanded
            .retain(|(wt, dir)| wt != worktree || !matches(dir));
        self.state
            .explorer
            .loading
            .retain(|(wt, dir)| wt != worktree || !matches(dir));
        self.state
            .explorer
            .failed
            .retain(|(wt, dir)| wt != worktree || !matches(dir));
        let keys: Vec<_> = self
            .editor
            .tabs
            .iter()
            .filter(|tab| {
                tab.source == crate::editor::EditorSource::Worktree
                    && same_path(&tab.repo_path, worktree)
                    && matches(tab.path.as_str())
                    && !tab.dirty()
            })
            .map(|tab| tab.key)
            .collect();
        for key in keys {
            self.editor.close(key);
        }
    }

    pub(in crate::app) fn rename_explorer_path(&mut self, worktree: &Path, path: &str, to: &str) {
        let rewrite = |candidate: &str| -> Option<String> {
            if candidate == path {
                return Some(to.to_owned());
            }
            candidate
                .strip_prefix(path)
                .filter(|rest| rest.starts_with('/'))
                .map(|rest| format!("{to}{rest}"))
        };
        let listings = std::mem::take(&mut self.state.explorer.listings);
        self.state.explorer.listings = listings
            .into_iter()
            .map(|((wt, dir), entries)| {
                let dir = if wt == worktree {
                    rewrite(&dir).unwrap_or(dir)
                } else {
                    dir
                };
                ((wt, dir), entries)
            })
            .collect();
        let expanded = std::mem::take(&mut self.state.explorer.expanded);
        self.state.explorer.expanded = expanded
            .into_iter()
            .map(|(wt, dir)| {
                let dir = if wt == worktree {
                    rewrite(&dir).unwrap_or(dir)
                } else {
                    dir
                };
                (wt, dir)
            })
            .collect();
        for tab in &mut self.editor.tabs {
            if tab.source != crate::editor::EditorSource::Worktree {
                continue;
            }
            if same_path(&tab.repo_path, worktree)
                && let Some(updated) = rewrite(&tab.path)
            {
                tab.path = updated;
            }
        }
    }
}

pub(in crate::app) fn worktree_label(worktrees: &[WorktreeInfo], path: &Path) -> String {
    if let Some(worktree) = worktrees.iter().find(|wt| same_path(&wt.path, path)) {
        return explorer_tab_label(worktree);
    }
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

fn explorer_tab_label(worktree: &WorktreeInfo) -> String {
    if let Some(branch) = &worktree.branch {
        return branch.clone();
    }
    worktree
        .path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| worktree.path.display().to_string())
}

/// Context menu of the always-expanded root node: the only place root-level
/// files and folders are created from.
fn explorer_root_menu(ui: &mut egui::Ui, worktree: &Path, actions: &mut Vec<UiAction>) {
    theme::menu_title(ui, worktree.display().to_string());
    if ui.button("New file…").clicked() {
        actions.push(UiAction::NewExplorerEntry {
            worktree: worktree.to_path_buf(),
            parent: String::new(),
            is_dir: false,
        });
        ui.close();
    }
    if ui.button("New folder…").clicked() {
        actions.push(UiAction::NewExplorerEntry {
            worktree: worktree.to_path_buf(),
            parent: String::new(),
            is_dir: true,
        });
        ui.close();
    }
    ui.separator();
    if ui.button("Copy path").clicked() {
        ui.ctx().copy_text(worktree.display().to_string());
        ui.close();
    }
}

fn explorer_indented_note(ui: &mut egui::Ui, depth: f32, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(depth * 12.0 + 14.0);
        ui.weak(text);
    });
}

fn explorer_entry_menu(
    ui: &mut egui::Ui,
    entry: &FileNodeInfo,
    worktree: &Path,
    actions: &mut Vec<UiAction>,
) {
    theme::menu_title(ui, entry.name.clone());
    if entry.is_dir {
        if ui.button("New file…").clicked() {
            actions.push(UiAction::NewExplorerEntry {
                worktree: worktree.to_path_buf(),
                parent: entry.path.clone(),
                is_dir: false,
            });
            ui.close();
        }
        if ui.button("New folder…").clicked() {
            actions.push(UiAction::NewExplorerEntry {
                worktree: worktree.to_path_buf(),
                parent: entry.path.clone(),
                is_dir: true,
            });
            ui.close();
        }
    } else if ui.button("Open").clicked() {
        actions.push(UiAction::OpenExplorerFile {
            worktree: worktree.to_path_buf(),
            path: entry.path.clone(),
        });
        ui.close();
    }
    if ui.button("Rename…").clicked() {
        actions.push(UiAction::RenameExplorerEntry {
            worktree: worktree.to_path_buf(),
            path: entry.path.clone(),
        });
        ui.close();
    }
    if ui.button("Delete").clicked() {
        actions.push(UiAction::DeleteExplorerEntry {
            worktree: worktree.to_path_buf(),
            path: entry.path.clone(),
            is_dir: entry.is_dir,
        });
        ui.close();
    }
    ui.separator();
    if ui.button("Copy path").clicked() {
        ui.ctx().copy_text(entry.path.clone());
        ui.close();
    }
}

fn explorer_row(
    ui: &mut egui::Ui,
    name: &str,
    accessible_path: &str,
    is_dir: bool,
    expanded: Option<bool>,
    selected: bool,
    indent: f32,
) -> egui::Response {
    let palette = *theme::active_palette(ui);
    let height = 22.0;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            selected,
            format!(
                "{} {}",
                if is_dir { "folder" } else { "file" },
                accessible_path
            ),
        )
    });
    let response = response.on_hover_text(accessible_path.to_owned());
    if selected {
        ui.painter().rect_filled(rect, 4.0, palette.tab_selected());
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 4.0, palette.hover);
    }
    let mut x = rect.left() + indent + 2.0;
    if let Some(expanded) = expanded {
        let arrow_rect = egui::Rect::from_center_size(
            egui::pos2(x + 6.0, rect.center().y),
            egui::vec2(12.0, 12.0),
        );
        let icon = if expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        icons::paint(ui.painter(), arrow_rect, icon, palette.text_muted);
    }
    x += 16.0;
    let icon_rect =
        egui::Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), egui::vec2(14.0, 14.0));
    let icon = if is_dir { Icon::Folder } else { Icon::Document };
    let icon_color = if is_dir {
        palette.accent
    } else {
        palette.text_muted
    };
    icons::paint(ui.painter(), icon_rect, icon, icon_color);
    x += 18.0;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(name.to_owned(), font, palette.text);
    ui.painter().galley(
        egui::pos2(x, rect.center().y - galley.size().y / 2.0),
        galley,
        palette.text,
    );
    response
}

#[allow(clippy::too_many_arguments)]
fn render_explorer_dir(
    ui: &mut egui::Ui,
    explorer: &ExplorerState,
    worktree: &Path,
    dir: String,
    depth: f32,
    selected_file: Option<&str>,
    scroll_file: Option<&str>,
    scrolled: &mut bool,
    actions: &mut Vec<UiAction>,
) {
    let key = (worktree.to_path_buf(), dir.clone());
    let Some(entries) = explorer.listings.get(&key) else {
        return;
    };
    let entries = entries.clone();
    if entries.is_empty() {
        explorer_indented_note(ui, depth, "Empty");
        return;
    }
    for entry in entries {
        let expanded = explorer
            .expanded
            .contains(&(worktree.to_path_buf(), entry.path.clone()));
        let selected = !entry.is_dir && selected_file == Some(entry.path.as_str());
        let response = explorer_row(
            ui,
            &entry.name,
            &entry.path,
            entry.is_dir,
            entry.is_dir.then_some(expanded),
            selected,
            depth * 12.0,
        );
        if selected && scroll_file == Some(entry.path.as_str()) {
            response.scroll_to_me(Some(egui::Align::Center));
            *scrolled = true;
        }
        if response.clicked() {
            if entry.is_dir {
                actions.push(UiAction::ToggleExplorerDir {
                    worktree: worktree.to_path_buf(),
                    path: entry.path.clone(),
                });
            } else {
                actions.push(UiAction::OpenExplorerFile {
                    worktree: worktree.to_path_buf(),
                    path: entry.path.clone(),
                });
            }
        }
        theme::context_menu(&response, |ui| {
            explorer_entry_menu(ui, &entry, worktree, actions);
        });
        if entry.is_dir && expanded {
            let child_key = (worktree.to_path_buf(), entry.path.clone());
            if explorer.listings.contains_key(&child_key) {
                render_explorer_dir(
                    ui,
                    explorer,
                    worktree,
                    entry.path.clone(),
                    depth + 1.0,
                    selected_file,
                    scroll_file,
                    scrolled,
                    actions,
                );
            } else {
                if !explorer.loading.contains(&child_key) {
                    actions.push(UiAction::RefreshExplorerDir {
                        worktree: worktree.to_path_buf(),
                        path: entry.path.clone(),
                    });
                }
                explorer_indented_note(ui, depth + 1.0, "Loading…");
            }
        }
    }
}
