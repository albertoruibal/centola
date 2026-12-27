use super::persist::restore_dock;
use super::style::add_terminal_panel;
use super::*;
use git_centola_types::RepoId;

fn repo(path: &str) -> RepoInfo {
    RepoInfo {
        id: RepoId(1),
        path: PathBuf::from(path),
        git_dir: PathBuf::from(path).join(".git"),
        name: "fixture".to_owned(),
    }
}

#[test]
fn the_commit_panel_is_labelled_detail() {
    assert_eq!(PanelKind::Commit.title(), "Detail");
}

#[test]
fn attaches_repo_to_matching_tab_without_activating_it() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/one"));
    workspace.open_path(PathBuf::from("/tmp/two"));
    workspace.set_active(0);
    let mut info = repo("/tmp/two");
    info.id = RepoId(2);

    assert!(workspace.attach_repo(&info));
    assert_eq!(workspace.active_index(), Some(0));
    assert_eq!(
        workspace.tabs()[1].repo.as_ref().map(|repo| repo.id),
        Some(RepoId(2))
    );
    assert!(workspace.tabs()[0].repo.is_none());
    assert!(!workspace.attach_repo(&repo("/tmp/missing")));
}

#[test]
fn default_layout_contains_the_history_and_sidebar_panels() {
    let dock = default_dock();
    for panel in PanelKind::MAIN_PANELS {
        assert!(
            dock.main_surface().find_tab(&panel).is_some(),
            "missing {panel:?}"
        );
    }
    for panel in PanelKind::SIDEBAR_PANELS {
        assert!(
            dock.main_surface().find_tab(&panel).is_some(),
            "missing {panel:?}"
        );
    }
    for panel in PanelKind::ALL {
        if !PanelKind::MAIN_PANELS.contains(&panel) && !PanelKind::SIDEBAR_PANELS.contains(&panel) {
            assert!(
                dock.main_surface().find_tab(&panel).is_none(),
                "unexpected {panel:?}"
            );
        }
    }
}

#[test]
fn the_worktree_explorer_is_not_a_sidebar_panel() {
    assert!(!PanelKind::SIDEBAR_PANELS.contains(&PanelKind::Explorer));
    assert!(!PanelKind::ALL.contains(&PanelKind::Explorer));
    assert!(
        default_dock()
            .main_surface()
            .find_tab(&PanelKind::Explorer)
            .is_none()
    );
}

#[test]
fn the_explorer_dock_panel_is_only_a_legacy_state_variant() {
    assert_eq!(PanelKind::Explorer.title(), "Explorer");
    let panels: Vec<PanelKind> = serde_json::from_str(r#"["worktrees", "explorer", "terminal"]"#)
        .expect("legacy panels deserialize");
    assert!(panels.contains(&PanelKind::Explorer));
    assert!(panels.contains(&PanelKind::Worktrees));
    assert!(panels.contains(&PanelKind::Terminal));
}

#[test]
fn merge_requests_is_the_last_sidebar_tab_by_default() {
    assert_eq!(
        PanelKind::SIDEBAR_PANELS.last(),
        Some(&PanelKind::MergeRequests)
    );
}

#[test]
fn the_repo_agent_panel_was_removed() {
    assert!(!PanelKind::SIDEBAR_PANELS.contains(&PanelKind::Agent));
    assert!(
        default_dock()
            .main_surface()
            .find_tab(&PanelKind::Agent)
            .is_none()
    );
}

#[test]
fn restoring_a_layout_drops_removed_side_panels() {
    let panels = PanelKind::ALL
        .into_iter()
        .filter(|panel| *panel != PanelKind::Terminal)
        .collect();
    let dock = restore_dock(panels, PanelKind::Status);
    for panel in PanelKind::MAIN_PANELS
        .into_iter()
        .chain(PanelKind::SIDEBAR_PANELS)
    {
        assert!(
            dock.main_surface().find_tab(&panel).is_some(),
            "missing {panel:?}"
        );
    }
    for panel in PanelKind::ALL {
        if !PanelKind::MAIN_PANELS.contains(&panel) && !PanelKind::SIDEBAR_PANELS.contains(&panel) {
            assert!(
                dock.main_surface().find_tab(&panel).is_none(),
                "unexpected {panel:?}"
            );
        }
    }
}

#[test]
fn commit_and_sidebar_tabs_are_panels_beside_history() {
    let dock = default_dock();
    let surface = dock.main_surface();
    let (history_node, _) = surface.find_tab(&PanelKind::History).expect("history");
    for panel in PanelKind::SIDEBAR_PANELS {
        let (sidebar_node, _) = surface.find_tab(&panel).expect("sidebar panel");
        assert_ne!(history_node, sidebar_node);
        let parent = sidebar_node.parent().expect("sidebar parent");
        assert!(surface[parent].is_horizontal());
        assert!(sidebar_node.is_right());
    }
}

#[test]
fn terminal_spans_the_full_bottom_width() {
    let mut dock = default_dock();
    add_terminal_panel(&mut dock);
    let surface = dock.main_surface();
    let (history_node, _) = surface.find_tab(&PanelKind::History).expect("history");
    let (terminal_node, _) = surface.find_tab(&PanelKind::Terminal).expect("terminal");
    assert_ne!(history_node, terminal_node);
    assert_eq!(terminal_node.parent(), Some(NodeIndex::root()));
    assert_eq!(terminal_node, NodeIndex::root().right());
    assert!(surface[NodeIndex::root()].is_vertical());
    assert_eq!(history_node.parent(), Some(NodeIndex::root().left()));
}

#[test]
fn terminal_has_no_tab_bar() {
    let mut dock = default_dock();
    add_terminal_panel(&mut dock);
    let (node, _) = dock
        .main_surface()
        .find_tab(&PanelKind::Terminal)
        .expect("terminal");
    let leaf = match &dock.main_surface()[node] {
        egui_dock::Node::Leaf(leaf) => leaf,
        _ => panic!("terminal lives in a leaf"),
    };
    assert!(leaf.tab_bar_hidden);
}

#[test]
fn reveal_terminal_adds_the_panel_once() {
    let mut workspace = Workspace::default();
    let index = workspace.open_repo(repo("/tmp/one"));
    assert!(
        workspace.tabs()[index]
            .dock
            .main_surface()
            .find_tab(&PanelKind::Terminal)
            .is_none()
    );
    workspace.reveal_terminal(index);
    workspace.reveal_terminal(index);
    let terminals = workspace.tabs()[index]
        .dock
        .main_surface()
        .tabs()
        .filter(|panel| **panel == PanelKind::Terminal)
        .count();
    assert_eq!(terminals, 1);
}

#[test]
fn restoring_a_reordered_layout_keeps_the_default_arrangement() {
    let dock = restore_dock(
        vec![PanelKind::History, PanelKind::Commit, PanelKind::Terminal],
        PanelKind::History,
    );
    let surface = dock.main_surface();
    let (terminal_node, _) = surface.find_tab(&PanelKind::Terminal).expect("terminal");
    let parent = terminal_node.parent().expect("terminal parent");
    assert!(surface[parent].is_vertical());
    assert!(terminal_node.is_right());
    let (commit_node, _) = surface.find_tab(&PanelKind::Commit).expect("commit");
    let parent = commit_node.parent().expect("commit parent");
    assert!(surface[parent].is_horizontal());
    assert!(commit_node.is_right());
}

#[test]
fn opening_a_repo_reuses_the_existing_tab() {
    let mut workspace = Workspace::default();
    let first = workspace.open_repo(repo("/tmp/one"));
    let second = workspace.open_repo(repo("/tmp/one"));
    assert_eq!(first, second);
    assert_eq!(workspace.tabs().len(), 1);
    assert_eq!(workspace.active_index(), Some(first));
}

#[test]
fn closing_adjusts_the_active_tab() {
    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one"));
    workspace.open_repo(repo("/tmp/two"));
    workspace.set_active(1);
    workspace.close(0);
    assert_eq!(workspace.tabs().len(), 1);
    assert_eq!(workspace.active_index(), Some(0));
    workspace.close(0);
    assert!(workspace.tabs().is_empty());
    assert_eq!(workspace.active_index(), None);
}

#[test]
fn opening_repos_appends_to_the_repo_dock() {
    let mut workspace = Workspace::default();
    let one = workspace.open_path(PathBuf::from("/tmp/one"));
    let two = workspace.open_path(PathBuf::from("/tmp/two"));
    let key_one = workspace.key_at(one).expect("one key");
    let key_two = workspace.key_at(two).expect("two key");

    assert_eq!(workspace.repo_order(), vec![key_one, key_two]);
}

#[test]
fn closing_active_tab_selects_the_next_display_tab() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/one"));
    workspace.open_path(PathBuf::from("/tmp/two"));
    workspace.open_path(PathBuf::from("/tmp/three"));
    workspace.set_active(1);
    workspace.close(1);

    let active = workspace.active_index().expect("active tab");
    assert_eq!(workspace.title_of(active), Some("three"));
    let keys = workspace.repo_order();
    assert_eq!(keys.len(), 2);
    assert_eq!(
        keys.iter()
            .filter_map(|key| workspace.title_of_key(*key))
            .collect::<Vec<_>>(),
        ["one", "three"]
    );
}

#[test]
fn closing_a_reordered_active_tab_uses_the_display_neighbor() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/one"));
    workspace.open_path(PathBuf::from("/tmp/two"));
    workspace.open_path(PathBuf::from("/tmp/three"));
    workspace.set_active(0);

    let key_two = workspace.key_at(1).expect("two key");
    let (node, tab) = workspace
        .repo_dock
        .main_surface()
        .find_tab(&key_two)
        .expect("two tab");
    let _ = workspace
        .repo_dock
        .main_surface_mut()
        .remove_tab((node, tab));
    workspace
        .repo_dock
        .main_surface_mut()
        .push_to_first_leaf(key_two);
    assert_eq!(
        workspace
            .repo_order()
            .iter()
            .filter_map(|key| workspace.title_of_key(*key))
            .collect::<Vec<_>>(),
        ["one", "three", "two"]
    );

    workspace.close_at(0, Some(0));
    let active = workspace.active_index().expect("active tab");
    assert_eq!(workspace.title_of(active), Some("three"));
}

#[test]
fn persists_reordered_repo_tabs_and_active_selection() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/one"));
    workspace.open_path(PathBuf::from("/tmp/two"));
    workspace.open_path(PathBuf::from("/tmp/three"));
    workspace.set_active(0);

    let key_one = workspace.key_at(0).expect("one key");
    let (node, tab) = workspace
        .repo_dock
        .main_surface()
        .find_tab(&key_one)
        .expect("one tab");
    let _ = workspace
        .repo_dock
        .main_surface_mut()
        .remove_tab((node, tab));
    workspace
        .repo_dock
        .main_surface_mut()
        .push_to_first_leaf(key_one);
    workspace.save(&path).expect("save");

    let loaded = Workspace::load(&path);
    assert_eq!(
        loaded
            .repo_order()
            .iter()
            .filter_map(|key| loaded.title_of_key(*key))
            .collect::<Vec<_>>(),
        ["two", "three", "one"]
    );
    let active = loaded.active_index().expect("active tab");
    assert_eq!(loaded.title_of(active), Some("one"));
    assert_eq!(
        loaded
            .tabs()
            .iter()
            .map(|tab| tab.title.as_str())
            .collect::<Vec<_>>(),
        ["two", "three", "one"]
    );
}

#[test]
fn persists_tabs_selection_and_layout() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    let index = workspace.open_repo(repo("/tmp/one"));
    workspace.tabs_mut()[index].selection.selected_commit = Some("abc".to_owned());
    workspace.tabs_mut()[index].selection.search = "review".to_owned();
    workspace.tabs_mut()[index].selection.branch_search = "feat".to_owned();
    workspace.tabs_mut()[index].selection.tag_search = "v1".to_owned();
    workspace.save(&path).expect("save");

    let loaded = Workspace::load(&path);
    assert_eq!(loaded.tabs().len(), 1);
    assert_eq!(loaded.active_index(), Some(index));
    let tab = loaded.active_tab().expect("tab");
    assert_eq!(tab.selection.selected_commit.as_deref(), Some("abc"));
    assert_eq!(tab.selection.search, "review");
    assert_eq!(tab.selection.branch_search, "feat");
    assert_eq!(tab.selection.tag_search, "v1");
    assert!(
        tab.dock
            .main_surface()
            .find_tab(&PanelKind::History)
            .is_some()
    );
}

#[test]
fn persists_the_active_sidebar_panel() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    let index = workspace.open_repo(repo("/tmp/one"));
    workspace.tabs_mut()[index].selection.active_panel = PanelKind::MergeRequests;
    workspace.save(&path).expect("save");

    let loaded = Workspace::load(&path);
    let tab = loaded.active_tab().expect("tab");
    assert_eq!(tab.selection.active_panel, PanelKind::MergeRequests);
}

#[test]
fn ignores_missing_or_corrupt_state() {
    let directory = tempfile::tempdir().expect("tempdir");
    let missing = Workspace::load(&directory.path().join("missing.json"));
    assert!(missing.tabs().is_empty());

    let corrupt_path = directory.path().join("corrupt.json");
    fs::write(&corrupt_path, b"{not json").expect("write");
    let corrupt = Workspace::load(&corrupt_path);
    assert!(corrupt.tabs().is_empty());
}

#[test]
fn persists_open_agent_sessions_and_order() {
    use crate::agent::{PersistedAgentSession, ReviewerPanelTab};

    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/one"));
    workspace.set_agent_state(PersistedAgentWindow {
        active: Some(1),
        sessions: vec![
            PersistedAgentSession {
                repo_path: PathBuf::from("/tmp/one"),
                session_id: "one".to_owned(),
                selected_file: 2,
                panel: ReviewerPanelTab::Comments,
                show_hidden_comments: true,
            },
            PersistedAgentSession {
                repo_path: PathBuf::from("/tmp/two"),
                session_id: "two".to_owned(),
                selected_file: 0,
                panel: ReviewerPanelTab::Diff,
                show_hidden_comments: false,
            },
        ],
    });
    workspace.save(&path).expect("save");

    let mut loaded = Workspace::load(&path);
    let agent = loaded.take_reviewer_restore();
    assert_eq!(agent.active, Some(1));
    assert_eq!(agent.sessions.len(), 2);
    assert_eq!(agent.sessions[0].session_id, "one");
    assert_eq!(agent.sessions[0].selected_file, 2);
    assert_eq!(agent.sessions[0].panel, ReviewerPanelTab::Comments);
    assert!(agent.sessions[0].show_hidden_comments);
    assert_eq!(agent.sessions[1].session_id, "two");
    assert!(loaded.take_reviewer_restore().sessions.is_empty());
}

#[test]
fn loads_a_workspace_without_agent_state() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    fs::write(&path, br#"{"version":6,"active":null,"tabs":[]}"#).expect("write");

    let mut loaded = Workspace::load(&path);
    assert!(loaded.tabs().is_empty());
    assert!(!loaded.sidebar_collapsed());
    assert!(loaded.take_reviewer_restore().sessions.is_empty());
}

#[test]
fn persists_resized_sidebar_width() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    assert_eq!(workspace.sidebar_width(), DEFAULT_SIDEBAR_WIDTH);
    workspace.set_sidebar_width(312.0);
    workspace.save(&path).expect("save");

    let loaded = Workspace::load(&path);
    assert_eq!(loaded.sidebar_width(), 312.0);
}

#[test]
fn clamps_restored_sidebar_width() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    workspace.set_sidebar_width(10_000.0);
    assert_eq!(workspace.sidebar_width(), MAX_SIDEBAR_WIDTH);
    workspace.save(&path).expect("save");

    let loaded = Workspace::load(&path);
    assert_eq!(loaded.sidebar_width(), MAX_SIDEBAR_WIDTH);
}

#[test]
fn persists_collapsed_sidebar() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    assert!(!workspace.sidebar_collapsed());
    workspace.set_sidebar_collapsed(true);
    workspace.save(&path).expect("save");

    let loaded = Workspace::load(&path);
    assert!(loaded.sidebar_collapsed());
}

#[test]
fn persists_closed_coder_jobs_so_closed_tabs_stay_closed() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    workspace.close_coder_job("agent-2");
    workspace.close_coder_job("agent-1");
    workspace.save(&path).expect("save");

    let mut loaded = Workspace::load(&path);
    assert!(loaded.coder_job_closed("agent-1"));
    assert!(loaded.coder_job_closed("agent-2"));
    assert!(!loaded.coder_job_closed("agent-3"));

    loaded.reopen_coder_job("agent-1");
    loaded.save(&path).expect("save");

    let loaded = Workspace::load(&path);
    assert!(!loaded.coder_job_closed("agent-1"));
    assert!(loaded.coder_job_closed("agent-2"));
}

#[test]
fn persists_editor_tabs_and_active_selection() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    workspace.set_editor_state(PersistedEditor {
        tabs: vec![
            PersistedEditorTab {
                repo_path: PathBuf::from("/tmp/repo"),
                path: "src/main.rs".to_owned(),
                source: PersistedEditorSource {
                    kind: "worktree".to_owned(),
                    id: String::new(),
                    short_id: String::new(),
                },
            },
            PersistedEditorTab {
                repo_path: PathBuf::from("/tmp/repo"),
                path: "README.md".to_owned(),
                source: PersistedEditorSource {
                    kind: "commit".to_owned(),
                    id: "abc".repeat(14),
                    short_id: "abc".to_owned(),
                },
            },
        ],
        active: Some(1),
    });
    workspace.save(&path).expect("save");

    let mut loaded = Workspace::load(&path);
    let editor = loaded.take_editor_restore();
    assert_eq!(editor.tabs.len(), 2);
    assert_eq!(editor.active, Some(1));
    assert_eq!(editor.tabs[0].path, "src/main.rs");
    assert_eq!(editor.tabs[1].source.kind, "commit");
    assert!(loaded.take_editor_restore().tabs.is_empty());
}

#[test]
fn persists_the_last_folder_picked_in_a_system_dialog() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("ui-state.json");
    let mut workspace = Workspace::default();
    assert_eq!(workspace.last_open_dir(), None);
    let picked = directory.path().join("projects");
    workspace.set_last_open_dir(Some(picked.clone()));
    workspace.save(&path).expect("save");

    let loaded = Workspace::load(&path);
    assert_eq!(loaded.last_open_dir(), Some(picked.as_path()));
}
