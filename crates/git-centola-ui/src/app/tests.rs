use super::*;
use crate::widgets::diff::change_count_job;

#[test]
fn resize_bands_cover_each_edge_and_corner() {
    let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(800.0, 600.0));
    let bands = resize_bands(rect, 5.0);

    let direction_at = |pos| {
        bands
            .iter()
            .find(|band| band.rect.contains(pos))
            .map(|band| band.direction)
    };

    assert_eq!(
        direction_at(egui::pos2(400.0, 22.0)),
        Some(egui::ResizeDirection::North)
    );
    assert_eq!(
        direction_at(egui::pos2(400.0, 618.0)),
        Some(egui::ResizeDirection::South)
    );
    assert_eq!(
        direction_at(egui::pos2(12.0, 300.0)),
        Some(egui::ResizeDirection::West)
    );
    assert_eq!(
        direction_at(egui::pos2(808.0, 300.0)),
        Some(egui::ResizeDirection::East)
    );
    assert_eq!(
        direction_at(egui::pos2(12.0, 22.0)),
        Some(egui::ResizeDirection::NorthWest)
    );
    assert_eq!(
        direction_at(egui::pos2(808.0, 22.0)),
        Some(egui::ResizeDirection::NorthEast)
    );
    assert_eq!(
        direction_at(egui::pos2(12.0, 618.0)),
        Some(egui::ResizeDirection::SouthWest)
    );
    assert_eq!(
        direction_at(egui::pos2(808.0, 618.0)),
        Some(egui::ResizeDirection::SouthEast)
    );
    assert_eq!(direction_at(egui::pos2(400.0, 300.0)), None);
}

fn app_with_workspace(workspace: Workspace) -> (CentolaApp, mpsc::Receiver<CommandEnvelope>) {
    let (commands, command_rx) = mpsc::channel(64);
    let (event_tx, event_rx) = mpsc::channel(8);
    let state_dir = tempfile::tempdir().expect("state dir");
    let app = CentolaApp {
        state: AppState::default(),
        workspace,
        editor: EditorState::default(),
        commands,
        event_tx: EventChannel::new(event_tx),
        event_rx,
        cancel: CancellationToken::new(),
        runtime: Some(Runtime::new().expect("runtime")),
        watcher: None,
        watcher_repo: None,
        watcher_stop_deadline: None,
        next_request: 1,
        graph: GraphInteraction::default(),
        diff_viewer: DiffViewer::default(),
        diff_view: DiffView::default(),
        dialogs: Dialogs::default(),
        skills: SkillsPageState::default(),
        sandboxes: SandboxesPageState::default(),
        page: AppPage::History,
        coder: AgentWindowState::coder(),
        reviewer: AgentWindowState::reviewer(),
        auditor: AgentWindowState::auditor(),
        theme: Theme::default(),
        ai_available: true,
        ai_settings: PublicAiSettings::default(),
        agent_finish_sound: false,
        agent_completion: AgentCompletionWatcher::default(),
        review_rule: ReviewRule::default(),
        audit_rule: git_centola_types::AuditRule::default(),
        ignore_globs: Vec::new(),
        pending_theme: None,
        ui_state_path: state_dir.path().join("ui-state.json"),
        last_activity_poll: 0.0,
        last_review_poll: 0.0,
        refresh_pending: false,
        last_refresh: None,
        reveal_detail: false,
        pending_open_file: None,
        detail_view: DetailView::default(),
        editor_restore: Vec::new(),
        editor_restore_active: None,
        history_layout: None,
        history_layout_revision: 0,
        pending: HashMap::new(),
        sidebar_resized: false,
        title_tab_drag: None,
        reviewer_restore: Vec::new(),
        reviewer_restore_active: None,
        coder_restore: Vec::new(),
        coder_restore_active: None,
        auditor_restore: Vec::new(),
        auditor_restore_active: None,
        open_session_repos: Vec::new(),
        open_session_holds: Vec::new(),
        web: web::WebInterface::default(),
    };
    (app, command_rx)
}

fn sample_changes(iid: u64) -> git_centola_types::ReviewChanges {
    use git_centola_types as T;
    T::ReviewChanges {
        forge: T::ForgeKind::GitLab,
        mr: T::ReviewRequest {
            iid,
            title: "Fix the thing".to_owned(),
            author: "Ada".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        files: Vec::new(),
        diff_refs: T::DiffRefs {
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            start_sha: "a".repeat(40),
        },
        commit: None,
        compare: None,
    }
}

fn sample_job(id: &str) -> git_centola_types::ReviewJob {
    git_centola_types::ReviewJob {
        id: id.to_owned(),
        instructions: String::new(),
        state: git_centola_types::ReviewJobState::Running,
        batch_index: 0,
        batch_total: 1,
        batch_step: 0,
        trace: Vec::new(),
        prompts: Vec::new(),
        llm_duration_ms: 0,
        comments: Vec::new(),
        error: None,
        stalled_batch: None,
        context_usage: None,
    }
}

fn sample_agent_job(
    id: &str,
    state: git_centola_types::AgentJobState,
) -> git_centola_types::AgentJob {
    git_centola_types::AgentJob {
        id: id.to_owned(),
        title: String::new(),
        mode: git_centola_types::AgentTaskMode::Build,
        state,
        todos: Vec::new(),
        commits: Vec::new(),
        resumable: false,
        prompt_count: 0,
        history_count: 0,
        llm_duration_ms: 0,
        trace: Vec::new(),
        diff_bytes: 0,
        diff_preview: String::new(),
        error: None,
        context_usage: None,
        merged: false,
        live: false,
        main_worktree: false,
        merge_on_finish: false,
        merge_in_progress: false,
        vnc_port: None,
    }
}

#[test]
fn activating_a_restored_tab_opens_its_repository() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/one"));
    workspace.open_path(PathBuf::from("/tmp/two"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);

    app.activate_tab(1);

    let envelope = commands.try_recv().expect("open repo command");
    assert_eq!(
        envelope.command,
        Command::OpenRepo {
            path: PathBuf::from("/tmp/two")
        }
    );
}

fn repo(path: &str, id: u64) -> git_centola_types::RepoInfo {
    git_centola_types::RepoInfo {
        id: RepoId(id),
        path: PathBuf::from(path),
        git_dir: PathBuf::from(path).join(".git"),
        name: path.to_owned(),
    }
}

fn commit(id: &str) -> git_centola_types::Commit {
    git_centola_types::Commit {
        id: id.to_owned(),
        short_id: id.chars().take(7).collect(),
        summary: format!("commit {id}"),
        author_name: "Ada".to_owned(),
        author_email: "ada@example.com".to_owned(),
        authored_at: "2026-01-01T00:00:00+00:00".to_owned(),
        parents: Vec::new(),
        refs: Vec::new(),
    }
}

#[test]
fn switching_back_restores_the_tabs_history() {
    let mut workspace = Workspace::default();
    let one = repo("/tmp/one", 1);
    let two = repo("/tmp/two", 2);
    workspace.open_repo(one.clone());
    workspace.open_repo(two);
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(one);
    app.state.commits = vec![commit("aaaaaaa")];
    app.state.history_loaded = true;
    app.state.history_exhausted = true;

    app.activate_tab(1);
    assert!(app.state.commits.is_empty());

    app.activate_tab(0);
    assert_eq!(app.state.commits, vec![commit("aaaaaaa")]);
    assert!(app.state.history_loaded);
    assert!(!app.state.history_loading);
    assert!(app.state.history_exhausted);
}

#[test]
fn switching_repos_clears_the_commit_dialog_message() {
    let mut workspace = Workspace::default();
    let one = repo("/tmp/one", 1);
    let two = repo("/tmp/two", 2);
    workspace.open_repo(one.clone());
    workspace.open_repo(two);
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(one);
    app.state.status = Some(pending_status());

    app.open_commit();
    app.dialogs.commit.message = "message for the first repo".to_owned();

    app.activate_tab(1);
    app.state.status = Some(pending_status());
    app.open_commit();
    assert!(
        app.dialogs.commit.message.is_empty(),
        "the previous repository's message leaked into the new one: {:?}",
        app.dialogs.commit.message
    );

    app.dialogs.commit.message = "message for the second repo".to_owned();
    app.activate_tab(0);
    app.state.status = Some(pending_status());
    app.open_commit();
    assert!(app.dialogs.commit.message.is_empty());
}

fn pending_status() -> git_centola_types::RepoStatus {
    git_centola_types::RepoStatus {
        clean: false,
        files: vec![git_centola_types::StatusFile {
            path: "src/a.rs".to_owned(),
            old_path: None,
            status: git_centola_types::StatusEntry {
                index: ' ',
                worktree: 'M',
            },
            additions: 1,
            deletions: 0,
            binary: false,
        }],
        ..git_centola_types::RepoStatus::default()
    }
}

#[test]
fn history_panel_marks_the_layout_cache_current() {
    use crate::widgets::commit_graph::GraphNodeKind;
    use egui_kittest::Harness;

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.state.commits = vec![commit("aaaaaaa")];
    app.state.history_loaded = true;
    app.state.history_exhausted = true;
    app.state.status = Some(pending_status());
    app.state.history_revision = app.state.history_revision.wrapping_add(1);

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.history_panel(ui), app);
    harness.run();

    let app = harness.state();
    assert_eq!(app.history_layout_revision, app.state.history_revision);
    let layout = app.history_layout.as_ref().expect("history layout");
    assert!(
        layout
            .layout
            .rows
            .iter()
            .any(|row| row.kind == GraphNodeKind::PendingChanges)
    );
}

#[test]
fn history_stops_loading_after_the_final_empty_page() {
    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.state.commits = (0..HISTORY_PAGE_SIZE)
        .map(|index| commit(&format!("{index:07x}")))
        .collect();
    app.state.history_loaded = true;
    app.state.history_exhausted = false;

    app.maybe_load_more_history(HISTORY_PAGE_SIZE, HISTORY_PAGE_SIZE);
    let envelope = commands.try_recv().expect("requests the next page");
    assert!(matches!(
        envelope.command,
        Command::LogPage { skip, .. } if skip as usize == HISTORY_PAGE_SIZE
    ));
    assert!(app.state.history_loading);

    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: envelope.request_id,
            result: git_centola_types::CommandResult::LogPage {
                commits: Vec::new(),
                skip: HISTORY_PAGE_SIZE as u32,
                done: true,
            },
        })
        .expect("queue final empty page");
    app.drain_events(&egui::Context::default());

    assert!(!app.state.history_loading);
    assert!(app.state.history_exhausted);
    app.maybe_load_more_history(HISTORY_PAGE_SIZE, HISTORY_PAGE_SIZE);
    assert!(
        commands.try_recv().is_err(),
        "no further page is requested after the final empty page"
    );
}

#[test]
fn history_loading_indicator_does_not_shift_the_graph() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    let mut head = commit("aaaaaaa");
    head.refs = vec!["HEAD -> main".to_owned()];
    app.state.commits = vec![head];
    app.state.history_loaded = true;
    app.state.history_exhausted = true;

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.history_panel(ui), app);
    harness.run();

    let before = harness.get_by_label("main").rect();
    harness.state_mut().state.history_loading = true;
    harness.run_steps(2);

    harness.get_by_label("Loading more history…");
    let after = harness.get_by_label("main").rect();
    assert_eq!(before, after);
}

#[test]
fn switching_to_an_unloaded_repo_shows_centered_loading_state() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    let one = repo("/tmp/one", 1);
    let two = repo("/tmp/two", 2);
    workspace.open_repo(one.clone());
    workspace.open_repo(two);
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(one);
    app.state.commits = vec![commit("aaaaaaa")];
    app.state.history_loaded = true;
    app.state.history_exhausted = true;

    app.activate_tab(1);
    assert!(!app.state.history_loaded);
    assert!(app.state.history_loading);

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.history_panel(ui), app);
    harness.run_steps(2);

    assert!(harness.query_by_label("No commits.").is_none());
    let loading = harness.get_by_label("Loading history…").rect();
    let center = harness.ctx.content_rect().center();
    assert!(
        (loading.center().x - center.x).abs() < 1.5,
        "loading state should be horizontally centered: loading={loading:?} center={center:?}"
    );
    assert!(
        (loading.center().y - center.y).abs() < 16.0,
        "loading state should be vertically centered: loading={loading:?} center={center:?}"
    );
}

#[test]
fn empty_history_shows_centered_no_commits() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.state.history_loaded = true;
    app.state.history_exhausted = true;

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.history_panel(ui), app);
    harness.run();

    assert!(harness.query_by_label("Loading history…").is_none());
    let empty = harness.get_by_label("No commits.").rect();
    let center = harness.ctx.content_rect().center();
    assert!(
        (empty.center().x - center.x).abs() < 1.5,
        "empty state should be horizontally centered: empty={empty:?} center={center:?}"
    );
    assert!(
        (empty.center().y - center.y).abs() < 1.5,
        "empty state should be vertically centered: empty={empty:?} center={center:?}"
    );
}

#[test]
fn failed_initial_history_load_clears_loading_state() {
    let mut workspace = Workspace::default();
    let one = repo("/tmp/one", 1);
    let two = repo("/tmp/two", 2);
    workspace.open_repo(one.clone());
    workspace.open_repo(two);
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(one);

    app.activate_tab(1);
    assert!(app.state.history_loading);

    app.event_tx
        .try_send(Event::CommandFailed {
            request_id: RequestId(99),
            command: CommandKind::LogPage,
            error: git_centola_types::ErrorPayload::new(
                "log_failed",
                "could not read history",
                "git log failed",
            ),
        })
        .expect("queue history failure");
    app.drain_events(&egui::Context::default());

    assert!(!app.state.history_loading);
}

#[test]
fn conflicted_files_are_not_counted_as_pending_changes() {
    use crate::widgets::commit_graph::GraphNodeKind;
    use egui_kittest::Harness;

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.state.commits = vec![commit("aaaaaaa")];
    app.state.history_loaded = true;
    app.state.history_exhausted = true;
    app.state.conflicts = vec![git_centola_types::ConflictEntry {
        path: "src/a.rs".to_owned(),
        status: git_centola_types::StatusEntry {
            index: 'U',
            worktree: 'U',
        },
    }];
    app.state.status = Some(git_centola_types::RepoStatus {
        clean: false,
        files: vec![
            git_centola_types::StatusFile {
                path: "src/a.rs".to_owned(),
                old_path: None,
                status: git_centola_types::StatusEntry {
                    index: 'U',
                    worktree: 'U',
                },
                additions: 0,
                deletions: 0,
                binary: false,
            },
            git_centola_types::StatusFile {
                path: "src/b.rs".to_owned(),
                old_path: None,
                status: git_centola_types::StatusEntry {
                    index: 'A',
                    worktree: ' ',
                },
                additions: 1,
                deletions: 0,
                binary: false,
            },
        ],
        ..git_centola_types::RepoStatus::default()
    });
    app.state.history_revision = app.state.history_revision.wrapping_add(1);

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.history_panel(ui), app);
    harness.run();

    let rows = &harness
        .state()
        .history_layout
        .as_ref()
        .expect("history layout")
        .layout
        .rows;
    assert!(rows.iter().any(|row| row.kind == GraphNodeKind::Conflict));
    assert!(
        !rows
            .iter()
            .any(|row| row.kind == GraphNodeKind::PendingChanges),
        "pending changes are part of the merge conflict being resolved"
    );

    harness.state_mut().state.status = Some(git_centola_types::RepoStatus {
        clean: false,
        files: vec![git_centola_types::StatusFile {
            path: "src/b.rs".to_owned(),
            old_path: None,
            status: git_centola_types::StatusEntry {
                index: 'A',
                worktree: ' ',
            },
            additions: 1,
            deletions: 0,
            binary: false,
        }],
        ..git_centola_types::RepoStatus::default()
    });
    harness.state_mut().state.conflicts.clear();
    harness.state_mut().state.history_revision =
        harness.state().state.history_revision.wrapping_add(1);
    harness.run();

    let rows = &harness
        .state()
        .history_layout
        .as_ref()
        .expect("history layout")
        .layout
        .rows;
    assert!(!rows.iter().any(|row| row.kind == GraphNodeKind::Conflict));
    let pending = rows
        .iter()
        .find(|row| row.kind == GraphNodeKind::PendingChanges)
        .expect("pending changes return once the conflict is resolved");
    assert_eq!(pending.label, "1 pending change");
}

#[test]
fn switching_tabs_restores_pending_changes_without_waiting_for_status() {
    use crate::widgets::commit_graph::GraphNodeKind;
    use egui_kittest::Harness;

    let mut workspace = Workspace::default();
    let one = repo("/tmp/one", 1);
    let two = repo("/tmp/two", 2);
    workspace.open_repo(one.clone());
    workspace.open_repo(two);
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(one);
    app.state.commits = vec![commit("aaaaaaa")];
    app.state.history_loaded = true;
    app.state.history_exhausted = true;
    app.state.status = Some(pending_status());
    app.state.history_revision = app.state.history_revision.wrapping_add(1);

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.history_panel(ui), app);
    harness.run();
    assert!(
        harness
            .state()
            .history_layout
            .as_ref()
            .expect("history layout")
            .layout
            .rows
            .iter()
            .any(|row| row.kind == GraphNodeKind::PendingChanges)
    );

    harness.state_mut().activate_tab(1);
    harness.state_mut().activate_tab(0);
    assert!(
        harness.state().state.status.is_some(),
        "tab status is restored immediately"
    );
    harness.run();

    let app = harness.state();
    let layout = app
        .history_layout
        .as_ref()
        .expect("restored history layout");
    assert!(
        layout
            .layout
            .rows
            .iter()
            .any(|row| row.kind == GraphNodeKind::PendingChanges)
    );
}

#[test]
fn ignores_stale_results_from_an_inactive_repository() {
    let mut workspace = Workspace::default();
    let one = repo("/tmp/one", 1);
    let two = repo("/tmp/two", 2);
    workspace.open_repo(one.clone());
    workspace.open_repo(two.clone());
    workspace.set_active(1);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(two);

    let request_id = RequestId(7);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: None,
            repo: Some(one.id),
            kind: CommandKind::LogPage,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::LogPage {
                commits: vec![commit("aaaaaaa")],
                skip: 0,
                done: true,
            },
        })
        .expect("queue stale event");
    app.drain_events(&egui::Context::default());

    assert!(app.state.commits.is_empty());
}

#[test]
fn background_repo_open_attaches_without_switching_the_active_repository() {
    let mut workspace = Workspace::default();
    let one = repo("/tmp/one", 1);
    let two = repo("/tmp/two", 2);
    workspace.open_path(one.path.clone());
    workspace.open_path(two.path.clone());
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(one.clone());

    let request_id = RequestId(7);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::WorkspaceRepo),
            repo: Some(one.id),
            kind: CommandKind::OpenRepo,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::RepoOpened { repo: two.clone() },
        })
        .expect("queue repo opened event");
    app.drain_events(&egui::Context::default());

    assert_eq!(app.workspace.active_index(), Some(0));
    assert_eq!(app.state.repo.as_ref().map(|repo| repo.id), Some(one.id));
    assert_eq!(
        app.workspace.tabs()[1].repo.as_ref().map(|repo| repo.id),
        Some(two.id)
    );
}

#[test]
fn review_with_ai_opens_a_reviewer_conversation_draft() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    let repo = git_centola_types::RepoInfo {
        id: RepoId(7),
        path: PathBuf::from("/tmp/repo"),
        git_dir: PathBuf::from("/tmp/repo/.git"),
        name: "repo".to_owned(),
    };
    app.state.repo = Some(repo.clone());

    app.handle_graph_action(
        GraphAction::ReviewWithAi("abc123".to_owned()),
        &egui::Context::default(),
    );

    assert_eq!(app.page, AppPage::Reviewer);
    assert!(app.reviewer.open);
    assert!(!app.coder.open);
    assert_eq!(app.reviewer.sessions.len(), 1);
    let session = &app.reviewer.sessions[0];
    assert_eq!(session.panel, ReviewerPanelTab::Conversation);
    assert_eq!(session.repo, repo.id);
    assert_eq!(session.review_prompt, app.review_rule.instructions);
    assert_eq!(
        session.pending_review,
        Some(ReviewStartTarget::Commit {
            hash: "abc123".to_owned()
        })
    );
    assert!(app.state.selected_commit.is_none());
    assert!(commands.try_recv().is_err(), "nothing starts before send");

    app.handle_reviewer_action(
        &egui::Context::default(),
        0,
        ReviewerAction::Start {
            prompt: "Review only security issues".to_owned(),
            model: None,
        },
    );

    assert_eq!(app.state.selected_commit.as_deref(), Some("abc123"));
    assert!(app.reviewer.open);
    assert!(app.reviewer.sessions[0].review_starting);
    let envelope = commands.try_recv().expect("review command");
    let Command::StartCommitReview {
        repo: command_repo,
        hash,
        provider_id,
        model,
        rule,
    } = envelope.command
    else {
        panic!("expected a start commit review command");
    };
    assert_eq!(command_repo, repo.id);
    assert_eq!(hash, "abc123");
    assert_eq!(provider_id, None);
    assert_eq!(model, None);
    let rule = rule.expect("the edited rule should be sent");
    assert_eq!(rule.instructions, "Review only security issues");
    assert_eq!(
        rule.severity_threshold, app.review_rule.severity_threshold,
        "editing the prompt must preserve the other review settings"
    );

    let key = app.reviewer.sessions[0].id;
    let pending = app.pending.remove(&envelope.request_id);
    app.route_review_event(
        &Event::CommandCompleted {
            request_id: envelope.request_id,
            result: git_centola_types::CommandResult::ReviewStartedWithChanges {
                job: sample_job("rev-1"),
                changes: sample_changes(7),
            },
        },
        pending,
    );

    assert_eq!(app.reviewer.sessions.len(), 1);
    assert_eq!(app.reviewer.sessions[0].id, key);
    assert_eq!(app.reviewer.sessions[0].job_id(), Some("rev-1"));
    assert!(app.reviewer.sessions[0].pending_review.is_none());
    assert!(!app.reviewer.sessions[0].review_starting);
    assert_eq!(
        app.reviewer.sessions[0].review_prompt,
        "Review only security issues"
    );
}

#[test]
fn failed_review_start_keeps_the_conversation_draft_editable() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    app.open_review_prompt(
        repo,
        ReviewStartTarget::Commit {
            hash: "abc123".to_owned(),
        },
        "original rule".to_owned(),
    );

    app.handle_reviewer_action(
        &egui::Context::default(),
        0,
        ReviewerAction::Start {
            prompt: "edited rule".to_owned(),
            model: None,
        },
    );
    let envelope = commands.try_recv().expect("review command");
    let pending = app.pending.remove(&envelope.request_id);
    app.route_review_failure("no provider configured", pending);

    let session = &app.reviewer.sessions[0];
    assert_eq!(session.review_prompt, "edited rule");
    assert!(!session.review_starting);
    assert_eq!(session.status, "no provider configured");
    assert!(session.pending_review.is_some());
    assert!(session.job.is_none());
}

#[test]
fn session_toggles_navigate_between_agent_pages() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());

    assert_eq!(app.page, AppPage::History);
    app.toggle_coder();
    assert_eq!(app.page, AppPage::Coder);
    assert!(app.coder.open);
    app.toggle_reviewer();
    assert_eq!(app.page, AppPage::Reviewer);
    assert!(app.reviewer.open);
    app.toggle_auditor();
    assert_eq!(app.page, AppPage::Auditor);
    assert!(app.auditor.open);
    app.toggle_auditor();
    assert_eq!(app.page, AppPage::History);
}

#[test]
fn toolbar_shows_logo_and_repo_controls_on_history() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    assert!(harness.query_by_label("repo").is_some());
    assert!(harness.query_by_label("Commit").is_some());
    assert!(harness.query_by_label("Terminal").is_some());
    assert!(harness.query_by_label("Coder").is_none());
    assert!(harness.query_by_label("Reviewer").is_none());
    assert!(harness.query_by_label("Auditor").is_none());
    assert!(harness.query_by_label("Settings").is_none());
}

#[test]
fn title_bar_shows_skills_page_actions() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut app = app_with_workspace(Workspace::default()).0;
    app.page = AppPage::Skills;
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    for label in ["New skill", "Download skill sets", "Reload"] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    let reload = harness.get_by_label("Reload").rect();
    let download = harness.get_by_label("Download skill sets").rect();
    assert!(
        reload.right() <= download.left() + 1.0,
        "Reload should be the leftmost skill action: reload={reload:?} download={download:?}"
    );
    harness.get_by_label("New skill").click();
    harness.run();
    assert!(harness.state().dialogs.skill_editor.open);
    harness.get_by_label("Download skill sets").click();
    harness.run();
    assert!(harness.state().dialogs.skill_download.open);
}

#[test]
fn skills_page_lists_installed_skills_in_a_full_height_table() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.skills.loaded = true;
    app.skills.repositories_loaded = true;
    app.skills.skills_enabled = true;
    app.skills.skills = vec![git_centola_types::PublicSkill {
        id: "review".to_owned(),
        name: "Code review".to_owned(),
        description: "Review changes".to_owned(),
        enabled: true,
        source: "local".to_owned(),
        bytes: 12,
    }];
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(18, 14))
                    .show(ui, |ui| app.skills_page(ui));
            },
            app,
        );
    harness.run();

    for label in [
        "Name",
        "Id",
        "Description",
        "Source",
        "Enabled",
        "Code review",
        "review",
    ] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    // No settings toggles or download form left in the page body.
    for label in [
        "Enable skills for the agents",
        "Download skill sets",
        "Install",
    ] {
        assert!(
            harness.query_by_label(label).is_none(),
            "unexpected page control: {label}"
        );
    }

    // The select checkbox sits on the left and the enable checkbox in its own
    // column on the right, clear of the name and description columns.
    let name = harness.get_by_label("Code review").rect();
    let source = harness.get_by_label("Source").rect();
    let enabled_header = harness.get_by_label("Enabled").rect();
    let checkboxes: Vec<_> = harness
        .query_all_by_role(egui::accesskit::Role::CheckBox)
        .collect();
    assert_eq!(checkboxes.len(), 3, "select-all plus row select and enable");
    let row_boxes: Vec<_> = checkboxes
        .iter()
        .filter(|checkbox| {
            (checkbox.rect().top()..checkbox.rect().bottom()).contains(&name.center().y)
        })
        .collect();
    assert_eq!(row_boxes.len(), 2, "select and enable for the single row");
    assert!(
        row_boxes
            .iter()
            .any(|checkbox| checkbox.rect().right() < name.left()),
        "the row select checkbox must stay left of the name column"
    );
    assert!(
        row_boxes
            .iter()
            .any(|checkbox| checkbox.rect().left() > source.right()),
        "the enable checkbox must sit in its own column to the right"
    );
    assert!(
        enabled_header.left() > source.right(),
        "the Enabled header must sit to the right of the Source (URL) column"
    );
    assert!(harness.query_by_label("Remove").is_none());
}

#[test]
fn title_bar_shows_open_repo_tabs_and_hides_page_title() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.open_repo(repo("/tmp/two", 2));
    workspace.set_active(1);
    let (app, _commands) = app_with_workspace(workspace);
    let mut harness = Harness::builder()
        .with_size([1000.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    assert!(harness.query_by_label("one").is_some());
    assert!(harness.query_by_label("two").is_some());
    harness.get_by_label("one").click();
    harness.run();
    assert_eq!(harness.state().workspace.active_index(), Some(0));
}

#[test]
fn title_bar_shows_settings_tabs() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut app = app_with_workspace(Workspace::default()).0;
    app.page = AppPage::Settings;
    app.dialogs.settings.open = true;
    app.dialogs.settings.ai_enabled = true;
    app.dialogs.settings.tab = Some(crate::dialogs::settings::SettingsTab::General);
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    assert!(harness.query_by_label("Settings").is_none());
    for label in ["General", "Theme", "Git hosting", "AI providers"] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    harness.get_by_label("AI providers").click();
    harness.run();
    assert_eq!(
        harness.state().dialogs.settings.tab,
        Some(crate::dialogs::settings::SettingsTab::Ai)
    );
}

#[test]
fn title_bar_shows_editor_tabs() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.page = AppPage::Editor;
    for path in ["src/main.rs", "src/lib.rs"] {
        let key = app.editor.alloc_key();
        app.editor.open(
            key,
            RepoId(1),
            PathBuf::from("/tmp/one"),
            path.to_owned(),
            crate::editor::EditorSource::Worktree,
        );
    }
    app.editor.active = Some(0);
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    assert!(harness.query_by_label("main.rs").is_some());
    assert!(harness.query_by_label("lib.rs").is_some());
    assert!(harness.query_by_label("Editor").is_none());
    harness.get_by_label("lib.rs").click();
    harness.run();
    assert_eq!(harness.state().editor.active, Some(1));
}

#[test]
fn title_bar_shows_agent_session_tabs() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.page = AppPage::Coder;
    for task in ["implement one", "implement two"] {
        let mut session = AgentSession::new_coder(RepoId(1));
        session.coder.as_mut().expect("coder session").task = task.to_owned();
        app.coder.add_session(session);
    }
    app.coder.set_active_index(1);
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    assert!(harness.query_by_label("implement one").is_some());
    assert!(harness.query_by_label("implement two").is_some());
    assert!(harness.query_by_label("Coder").is_none());
    harness.get_by_label("implement one").click();
    harness.run();
    assert_eq!(harness.state().coder.active, Some(0));
}

#[test]
fn title_bar_repo_tabs_can_be_dragged_to_reorder() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/one"));
    workspace.open_path(PathBuf::from("/tmp/two"));
    workspace.open_path(PathBuf::from("/tmp/three"));
    let (app, _commands) = app_with_workspace(workspace);
    let mut harness = Harness::builder()
        .with_size([1000.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    let start = harness.get_by_label("one").rect().center();
    let third = harness.get_by_label("three").rect();
    let end = egui::pos2(third.center().x, third.center().y);
    harness.hover_at(start);
    harness.step();
    harness.drag_at(start);
    harness.step();
    harness.hover_at(start + egui::vec2(20.0, 0.0));
    harness.step();
    harness.hover_at(end);
    harness.step();
    harness.drop_at(end);
    harness.run();

    let state = harness.state();
    let titles: Vec<&str> = state
        .workspace
        .repo_order()
        .into_iter()
        .filter_map(|key| state.workspace.title_of_key(key))
        .collect();
    assert_eq!(titles, ["two", "three", "one"]);
}

#[test]
fn title_bar_editor_tabs_can_be_dragged_to_reorder() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.page = AppPage::Editor;
    for path in ["src/one.rs", "src/two.rs", "src/three.rs"] {
        let key = app.editor.alloc_key();
        app.editor.open(
            key,
            RepoId(1),
            PathBuf::from("/tmp/one"),
            path.to_owned(),
            crate::editor::EditorSource::Worktree,
        );
    }
    app.editor.active = Some(1);
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    let start = harness.get_by_label("one.rs").rect().center();
    let third = harness.get_by_label("three.rs").rect();
    let end = egui::pos2(third.center().x, third.center().y);
    harness.hover_at(start);
    harness.step();
    harness.drag_at(start);
    harness.step();
    harness.hover_at(start + egui::vec2(20.0, 0.0));
    harness.step();
    harness.hover_at(end);
    harness.step();
    harness.drop_at(end);
    harness.run();

    let state = harness.state();
    let labels: Vec<String> = state
        .editor
        .tabs
        .iter()
        .map(|tab| {
            tab.path
                .rsplit('/')
                .next()
                .unwrap_or(tab.path.as_str())
                .to_owned()
        })
        .collect();
    assert_eq!(labels, ["two.rs", "three.rs", "one.rs"]);
    assert_eq!(state.editor.active, Some(0));
}

#[test]
fn title_bar_buttons_switch_to_icons_when_tabs_need_room() {
    use egui_kittest::{Harness, kittest::Queryable};

    fn commit_width(width: f32) -> f32 {
        let mut workspace = Workspace::default();
        workspace.open_repo(repo("/tmp/one", 1));
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/one", 1));
        let mut harness = Harness::builder()
            .with_size([width, 120.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
        harness.run();
        assert!(harness.query_by_label("one").is_some());
        harness.get_by_label("Commit").rect().width()
    }

    let wide = commit_width(1400.0);
    let narrow = commit_width(640.0);
    assert!(
        narrow < wide - 8.0,
        "title bar buttons should become icon-only when tabs need room: wide={wide} narrow={narrow}"
    );
}

#[test]
fn title_bar_tabs_scroll_when_they_do_not_fit() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    for index in 0..8 {
        workspace.open_path(PathBuf::from(format!("/tmp/repository-{index:02}")));
    }
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repository-00", 1));
    let mut harness = Harness::builder()
        .with_size([800.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);

    assert!(harness.query_by_label("Scroll tabs right").is_some());
    let before = harness.get_by_label("repository-04").rect();
    harness.get_by_label("Scroll tabs right").click();
    harness.run_steps(2);
    let after = harness.get_by_label("repository-04").rect();
    assert!(
        after.left() < before.left() - 1.0,
        "tab strip did not scroll: before={before:?} after={after:?}"
    );
}

#[test]
fn title_bar_agent_tabs_can_be_dragged_to_reorder() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.page = AppPage::Coder;
    for task in ["implement one", "implement two", "implement three"] {
        let mut session = AgentSession::new_coder(RepoId(1));
        session.coder.as_mut().expect("coder session").task = task.to_owned();
        app.coder.add_session(session);
    }
    app.coder.set_active_index(1);
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    let start = harness.get_by_label("implement one").rect().center();
    let third = harness.get_by_label("implement three").rect();
    let end = egui::pos2(third.center().x, third.center().y);
    harness.hover_at(start);
    harness.step();
    harness.drag_at(start);
    harness.step();
    harness.hover_at(start + egui::vec2(20.0, 0.0));
    harness.step();
    harness.hover_at(end);
    harness.step();
    harness.drop_at(end);
    harness.run();

    let state = harness.state();
    let labels: Vec<String> = state
        .coder
        .session_order()
        .into_iter()
        .filter_map(|key| {
            let index = state.coder.index_of_key(key)?;
            Some(state.coder.sessions[index].tab_label())
        })
        .collect();
    assert_eq!(
        labels,
        ["implement two", "implement three", "implement one"]
    );
    assert_eq!(
        state
            .coder
            .active
            .and_then(|index| state.coder.sessions.get(index))
            .map(|session| session.tab_label()),
        Some("implement two".to_owned())
    );
}

#[test]
fn double_clicking_the_top_bar_title_maximizes_the_window() {
    use egui_kittest::Harness;

    let (app, _commands) = app_with_workspace(Workspace::default());
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    // Empty title bar strip, clear of the + management button on the left.
    let title = egui::pos2(200.0, 15.0);
    for _ in 0..2 {
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(title));
        for pressed in [true, false] {
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos: title,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
    }
    harness.step();

    let commands = &harness.output().viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::Maximized(true))),
        "expected maximize command, got {commands:?}"
    );
}

#[test]
fn agent_actions_render_and_dispatch_from_the_top_bar() {
    use egui_kittest::{Harness, kittest::Queryable};

    // Reviewer
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.page = AppPage::Reviewer;
    let repo = RepoId(7);
    app.reviewer.add_session(AgentSession::with_job(
        repo,
        sample_changes(7),
        sample_job("rev-1"),
    ));
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    harness.get_by_label("Pause").click();
    harness.run_steps(2);
    assert!(matches!(
        commands.try_recv().expect("pause review command").command,
        Command::PauseReview { repo: r, job_id } if r == repo && job_id == "rev-1"
    ));

    // Coder
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.page = AppPage::Coder;
    app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Running,
        )),
    );
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    harness.get_by_label("Pause").click();
    harness.run_steps(2);
    assert!(matches!(
        commands.try_recv().expect("pause agent command").command,
        Command::PauseAgent { repo: r, job_id } if r == repo && job_id == "agent-1"
    ));

    // Auditor
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.page = AppPage::Auditor;
    let job = git_centola_types::AuditJob {
        id: "audit-1".to_owned(),
        instructions: String::new(),
        scope: git_centola_types::AuditScope::Repository {
            rev: "HEAD".to_owned(),
        },
        state: git_centola_types::AuditJobState::Running,
        batch_index: 1,
        batch_total: 1,
        batch_step: 0,
        trace: Vec::new(),
        prompts: Vec::new(),
        findings: Vec::new(),
        llm_duration_ms: 0,
        error: None,
        stalled_batch: None,
        context_usage: None,
    };
    app.auditor.add_auditor_session(repo, Some(job));
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    harness.get_by_label("Pause").click();
    harness.run_steps(2);
    assert!(matches!(
        commands.try_recv().expect("pause audit command").command,
        Command::PauseAudit { repo: r, job_id } if r == repo && job_id == "audit-1"
    ));
}

#[test]
fn sidebar_git_item_aligns_with_the_editor_row() {
    use egui_kittest::{Harness, kittest::Queryable};

    for collapsed in [false, true] {
        let mut workspace = Workspace::default();
        workspace.set_sidebar_collapsed(collapsed);
        let (app, _commands) = app_with_workspace(workspace);
        let mut harness = Harness::builder()
            .with_size([SIDEBAR_WIDTH + 16.0, 640.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, app: &mut CentolaApp| {
                    let margin = app.sidebar_margin();
                    egui::Frame::new()
                        .inner_margin(margin)
                        .show(ui, |ui| app.sidebar(ui));
                },
                app,
            );
        harness.run();

        let git = harness.get_by_label("Git").rect();
        let editor = harness.get_by_label("Editor").rect();
        let coder = harness.get_by_label("Coder").rect();
        let reviewer = harness.get_by_label("Reviewer").rect();
        assert!(
            git.bottom() <= editor.top(),
            "the Git row should sit above the Editor row (collapsed={collapsed}): {git:?} vs {editor:?}"
        );
        assert!(
            harness.query_by_label("Worktrees").is_none(),
            "the Editor row hosts the worktrees now"
        );
        assert!(
            (git.height() - editor.height()).abs() < 0.5,
            "the Git row should match the Editor row height (collapsed={collapsed}): {git:?} vs {editor:?}"
        );
        assert!(
            (git.center().x - editor.center().x).abs() < 0.5,
            "the Git row should be aligned with the Editor row (collapsed={collapsed}): {git:?} vs {editor:?}"
        );
        let git_editor_gap = editor.top() - git.bottom();
        let agent_gap = reviewer.top() - coder.bottom();
        assert!(
            (git_editor_gap - agent_gap).abs() < 0.5,
            "the Git/Editor distance should match the distance between agent rows \
             (collapsed={collapsed}): {git_editor_gap} vs {agent_gap}"
        );
    }
}

#[test]
fn coder_top_bar_swaps_pause_for_pending_state_until_paused() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.page = AppPage::Coder;
    let repo = RepoId(7);
    let key = app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Running,
        )),
    );
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    harness.get_by_label("Pause").click();
    harness.run_steps(2);

    let job = sample_agent_job("agent-1", git_centola_types::AgentJobState::Running);
    let paused = sample_agent_job(
        "agent-1",
        git_centola_types::AgentJobState::Paused {
            reason: "paused by user".to_owned(),
            commits: Vec::new(),
        },
    );
    // Until the job reports itself paused, the top bar must not offer Pause
    // again even though the job still reads as running.
    harness.state_mut().route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentPaused { paused: true },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(repo),
            kind: CommandKind::PauseAgent,
            label: None,
        }),
    );
    harness.state_mut().route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(2),
            result: git_centola_types::CommandResult::AgentStatus { job },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(repo),
            kind: CommandKind::AgentStatus,
            label: None,
        }),
    );
    harness.run_steps(2);
    assert!(
        harness.query_by_label("Pause").is_none(),
        "top bar should not keep offering Pause while the job still reports Running"
    );

    harness.state_mut().route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(3),
            result: git_centola_types::CommandResult::AgentStatus { job: paused },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(repo),
            kind: CommandKind::AgentStatus,
            label: None,
        }),
    );
    harness.run_steps(2);
    assert!(
        harness.query_by_label("Resume").is_some(),
        "a paused job should show Resume in the top bar"
    );
    while commands.try_recv().is_ok() {}
}

#[test]
fn sidebar_switches_pages_and_opens_about_from_footer() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (app, _commands) = app_with_workspace(Workspace::default());
    let mut harness = Harness::builder()
        .with_size([240.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    for label in [
        "Git", "Editor", "Coder", "Reviewer", "Auditor", "Settings", "About",
    ] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    let settings = harness.get_by_label("Settings").rect();
    let about = harness.get_by_label("About").rect();
    assert!(
        about.top() > settings.top(),
        "About should sit in the bottom footer below Settings: {about:?} vs {settings:?}"
    );

    harness.get_by_label("Coder").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::Coder);

    harness.get_by_label("Git").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::History);

    harness.get_by_label("Coder").click();
    harness.run();
    harness.get_by_label("About").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::About);

    harness.get_by_label("Settings").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::Settings);
    assert!(harness.state().dialogs.settings.open);

    harness.get_by_label("Git").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::History);
    assert!(!harness.state().dialogs.settings.open);
}

#[test]
fn sidebar_navigates_modes_without_open_item_tabs() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.open_repo(repo("/tmp/two", 2));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.page = AppPage::About;
    let key = app.editor.alloc_key();
    app.editor.open(
        key,
        RepoId(1),
        PathBuf::from("/tmp/one"),
        "src/main.rs".to_owned(),
        crate::editor::EditorSource::Worktree,
    );
    let mut session = AgentSession::new_coder(RepoId(1));
    session.coder.as_mut().expect("coder session").task = "implement one".to_owned();
    app.coder.add_session(session);
    let mut review = AgentSession::with_job(RepoId(1), sample_changes(7), sample_job("review-1"));
    review.repo_path = PathBuf::from("/tmp/one");
    app.reviewer.add_session(review);
    let mut harness = Harness::builder()
        .with_size([SIDEBAR_WIDTH + 16.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let margin = app.sidebar_margin();
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    for label in ["Git", "Editor", "Coder", "Reviewer", "Auditor"] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    for hidden in [
        "one",
        "two",
        "main.rs",
        "implement one",
        "Fix the thing",
        "New session",
        "Restore previous session",
        "Open repository",
    ] {
        assert!(
            harness.query_by_label(hidden).is_none(),
            "open items and session actions should live in the title bar, not the sidebar: {hidden}"
        );
    }

    harness.get_by_label("Editor").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::Editor);
    harness.get_by_label("Git").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::History);
}

#[test]
fn title_bar_git_add_button_opens_the_folder_picker() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    let (app, _commands) = app_with_workspace(workspace);
    let mut harness = Harness::builder()
        .with_size([1000.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    let tab = harness.get_by_label("one").rect();
    let add = harness.get_by_label("Open repository").rect();
    assert!(
        add.left() >= tab.right() - 0.5,
        "add button should sit just after the tab: tab={tab:?} add={add:?}"
    );
    assert!(
        harness.query_by_label("Open repository…").is_none()
            && harness.query_by_label("Initialize repository…").is_none()
            && harness.query_by_label("Session actions").is_none(),
        "the + button must not open a contextual menu"
    );
}

#[test]
fn title_bar_agent_actions_manage_sessions() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.page = AppPage::Coder;
    let mut first = AgentSession::new_coder(RepoId(1));
    first.coder.as_mut().expect("coder session").task = "implement one".to_owned();
    app.coder.add_session(first);
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    harness.get_by_label("New session").click();
    harness.run();
    assert_eq!(harness.state().coder.sessions.len(), 2);
    assert_eq!(harness.state().page, AppPage::Coder);

    harness.get_by_label("Restore previous session").click();
    harness.run();
    assert!(harness.state().coder.saved_open);
    assert!(matches!(
        commands.try_recv().map(|envelope| envelope.command),
        Ok(Command::ListSavedSessions { repo }) if repo == RepoId(1)
    ));
}

#[test]
fn new_coder_session_defaults_to_the_active_coder_tab_repository() {
    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.open_repo(repo("/tmp/two", 2));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.page = AppPage::Coder;
    app.coder.add_session(AgentSession::new_coder(RepoId(1)));
    app.coder.add_session(AgentSession::new_coder(RepoId(2)));
    app.coder.set_active_index(1);

    assert!(app.new_sidebar_agent_session(AgentWindowKind::Coder));

    let created = app.coder.sessions.last().expect("new coder session");
    assert_eq!(created.repo, RepoId(2));
    assert_eq!(created.repo_path, PathBuf::from("/tmp/two"));
}

#[test]
fn title_bar_plus_button_is_title_bar_sized() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.page = AppPage::Coder;
    let mut session = AgentSession::new_coder(RepoId(1));
    session.coder.as_mut().expect("coder session").task = "implement one".to_owned();
    app.coder.add_session(session);
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);

    let plus = harness.get_by_label("New session").rect();
    let restore = harness.get_by_label("Restore previous session").rect();
    let tab = harness.get_by_label("implement one").rect();
    for (label, rect) in [("New session", plus), ("Restore previous session", restore)] {
        assert!(
            rect.width() >= crate::icons::TITLE_BAR_BUTTON_SIZE.x - 0.5
                && rect.height() >= crate::icons::TITLE_BAR_BUTTON_SIZE.y - 0.5,
            "the {label} button should be a full title bar button: {rect:?}"
        );
        assert!(
            rect.height() >= tab.height() - 0.5,
            "the {label} button should be as tall as a title bar tab: {rect:?} tab={tab:?}"
        );
    }
}

#[test]
fn title_bar_plus_button_does_not_overlap_the_next_icon() {
    use egui_kittest::{Harness, kittest::Queryable};

    let assert_clear = |open: egui::Rect, next: egui::Rect, context: &str| {
        assert!(
            open.right() + 2.0 <= next.left(),
            "{context}: the + button overlaps the next title bar icon: +={open:?} next={next:?}"
        );
    };

    // History with enough tabs to show the tab strip scroll arrows.
    let mut workspace = Workspace::default();
    for index in 0..10 {
        workspace.open_path(PathBuf::from(format!("/tmp/repository-{index:02}")));
    }
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repository-00", 1));
    let mut harness = Harness::builder()
        .with_size([800.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    let add = harness.get_by_label("Open repository").rect();
    let scroll = harness.get_by_label("Scroll tabs right").rect();
    let commit = harness.get_by_label("Commit").rect();
    assert!(
        scroll.right() + 2.0 <= add.left(),
        "history: the + button overlaps the tab scroll arrow: arrow={scroll:?} add={add:?}"
    );
    assert_clear(add, commit, "history actions");

    // Editor: the toolbar buttons must not run into the tab strip.
    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.page = AppPage::Editor;
    let key = app.editor.alloc_key();
    app.editor.open(
        key,
        RepoId(1),
        PathBuf::from("/tmp/one"),
        "main.rs".to_owned(),
        crate::editor::EditorSource::Worktree,
    );
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    assert_clear(
        harness.get_by_label("main.rs").rect(),
        harness.get_by_label("Blame").rect(),
        "editor",
    );

    // Reviewer: the + button sits left of the review actions.
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.page = AppPage::Reviewer;
    let repo = RepoId(7);
    app.reviewer.add_session(AgentSession::with_job(
        repo,
        sample_changes(7),
        sample_job("rev-1"),
    ));
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    assert_clear(
        harness.get_by_label("Restore previous session").rect(),
        harness.get_by_label("Pause").rect(),
        "reviewer",
    );

    // Coder: the + button sits left of the coder actions.
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.page = AppPage::Coder;
    app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Running,
        )),
    );
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    assert_clear(
        harness.get_by_label("Restore previous session").rect(),
        harness.get_by_label("Pause").rect(),
        "coder",
    );

    // Auditor: the + button sits left of the auditor actions.
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.page = AppPage::Auditor;
    let job = git_centola_types::AuditJob {
        id: "audit-1".to_owned(),
        instructions: String::new(),
        scope: git_centola_types::AuditScope::Repository {
            rev: "HEAD".to_owned(),
        },
        state: git_centola_types::AuditJobState::Running,
        batch_index: 1,
        batch_total: 1,
        batch_step: 0,
        trace: Vec::new(),
        prompts: Vec::new(),
        findings: Vec::new(),
        llm_duration_ms: 0,
        error: None,
        stalled_batch: None,
        context_usage: None,
    };
    app.auditor.add_auditor_session(repo, Some(job));
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    assert_clear(
        harness.get_by_label("Restore previous session").rect(),
        harness.get_by_label("Pause").rect(),
        "auditor",
    );
}

#[test]
fn collapsed_sidebar_shows_agent_progress_dot() {
    use egui_kittest::{Harness, kittest::Queryable};

    fn dot_near(harness: &Harness<'_, CentolaApp>, label: &str, accent: egui::Color32) -> bool {
        let rect = harness.get_by_label(label).rect();
        harness.output().shapes.iter().any(|clipped| {
            matches!(
                clipped.shape,
                egui::Shape::Circle(ref circle)
                    if circle.fill == accent
                        && rect.expand(2.0).contains(circle.center)
                        && (circle.radius - 3.0).abs() < 0.1
                        && circle.center.x > rect.center().x
            )
        })
    }

    let mut workspace = Workspace::default();
    workspace.set_sidebar_collapsed(true);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.ai_available = true;
    app.coder.add_coder_session(
        RepoId(1),
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Running,
        )),
    );
    app.state.repo = Some(repo("/tmp/one", 1));

    let mut harness = Harness::builder()
        .with_size([SIDEBAR_COLLAPSED_WIDTH + 16.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let margin = app.sidebar_margin();
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    let palette = theme::palette(
        theme::active_theme(&harness.ctx),
        harness.ctx.global_style().visuals.dark_mode,
    );
    assert!(
        harness.state().coder.has_running_coder(),
        "coder session should be running"
    );
    assert!(
        dot_near(&harness, "Coder", palette.accent),
        "collapsed coder row should paint the progress dot"
    );
    assert!(
        !dot_near(&harness, "Reviewer", palette.accent),
        "idle reviewer row should not paint a progress dot"
    );
}

#[test]
fn expanded_sidebar_progress_dot_sits_clear_of_the_margin() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.ai_available = true;
    app.coder.add_coder_session(
        RepoId(1),
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Running,
        )),
    );
    app.state.repo = Some(repo("/tmp/one", 1));

    let mut harness = Harness::builder()
        .with_size([SIDEBAR_WIDTH + 16.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let margin = app.sidebar_margin();
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    let palette = theme::palette(
        theme::active_theme(&harness.ctx),
        harness.ctx.global_style().visuals.dark_mode,
    );
    let row = harness.get_by_label("Coder").rect();
    let dot = harness
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match clipped.shape {
            egui::Shape::Circle(ref circle)
                if circle.fill == palette.accent
                    && row.expand(2.0).contains(circle.center)
                    && (circle.radius - 3.0).abs() < 0.1
                    && circle.center.x > row.center().x =>
            {
                Some(circle.center)
            }
            _ => None,
        })
        .expect("expanded coder row should paint the progress dot");
    let margin = harness.state().sidebar_margin();
    let right_inset = row.right() - dot.x;
    assert!(
        right_inset >= i32::from(margin.right) as f32 + 8.0,
        "the progress dot should be inset from the row edge by more than the sidebar margin: {right_inset}px (margin {}px)",
        margin.right
    );
    assert!(
        (dot.y - row.center().y).abs() < 0.1,
        "the progress dot should stay vertically centered on the row"
    );
}

#[test]
fn collapsed_sidebar_hides_nested_tabs_and_actions() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.set_sidebar_collapsed(true);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.page = AppPage::Coder;
    app.coder.add_session(AgentSession::new_coder(RepoId(1)));
    let mut harness = Harness::builder()
        .with_size([SIDEBAR_COLLAPSED_WIDTH + 16.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let margin = app.sidebar_margin();
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    assert!(harness.query_by_label("one").is_none());
    assert!(harness.query_by_label("Open repository").is_none());
    assert!(harness.query_by_label("New session").is_none());
    assert!(harness.query_by_label("Restore previous session").is_none());

    let git = harness.get_by_label("Git").rect();
    let editor = harness.get_by_label("Editor").rect();
    assert!(
        git.bottom() <= editor.top(),
        "the Git item should sit above the navigation: {git:?} vs {editor:?}"
    );
    assert!(
        (git.width() - editor.width()).abs() < 1.0,
        "the Git item should span the same compact row as the navigation: {git:?} vs {editor:?}"
    );
    assert!(
        (git.center().x - editor.center().x).abs() < 1.0,
        "the Git item should be centered above the navigation: {git:?} vs {editor:?}"
    );

    harness.get_by_label("Git").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::History);

    harness.get_by_label("About").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::About);
}

#[test]
fn title_bar_repo_tabs_stay_visible_when_sidebar_is_collapsed() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/one"));
    workspace.open_path(PathBuf::from("/tmp/two"));
    workspace.set_active(0);
    workspace.set_sidebar_collapsed(true);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.page = AppPage::History;
    let mut harness = Harness::builder()
        .with_size([1000.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);

    harness.get_by_label("two").click();
    harness.run_steps(2);
    assert_eq!(harness.state().workspace.active_index(), Some(1));
}

#[test]
fn title_bar_editor_tabs_stay_visible_when_sidebar_is_collapsed() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.set_sidebar_collapsed(true);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.page = AppPage::Editor;
    for path in ["src/main.rs", "src/lib.rs"] {
        let key = app.editor.alloc_key();
        app.editor.open(
            key,
            RepoId(1),
            PathBuf::from("/tmp/one"),
            path.to_owned(),
            crate::editor::EditorSource::Worktree,
        );
    }
    app.editor.active = Some(0);
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);

    harness.get_by_label("lib.rs").click();
    harness.run_steps(2);
    assert_eq!(harness.state().editor.active, Some(1));
}

#[test]
fn collapsed_agent_page_shows_session_tabs_and_actions() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/one", 1));
    workspace.set_sidebar_collapsed(true);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/one", 1));
    app.page = AppPage::Coder;
    for task in ["implement one", "implement two"] {
        let mut session = AgentSession::new_coder(RepoId(1));
        session.coder.as_mut().expect("coder session").task = task.to_owned();
        app.coder.add_session(session);
    }
    app.coder.set_active_index(1);
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let palette = *theme::active_palette(ui);
                egui::Panel::top("test-toolbar")
                    .exact_size(40.0)
                    .show(ui, |ui| app.toolbar(ui));
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(palette.canvas))
                    .show(ui, |ui| app.page_content(ui));
            },
            app,
        );
    harness.run_steps(2);

    harness.get_by_label("implement one").click();
    harness.run_steps(2);
    assert_eq!(harness.state().coder.active, Some(0));

    harness.get_by_label("New session").click();
    harness.run_steps(2);
    assert_eq!(harness.state().coder.sessions.len(), 3);

    harness.get_by_label("Restore previous session").click();
    harness.run_steps(2);
    assert!(harness.state().coder.saved_open);
    let mut requested = false;
    while let Ok(envelope) = commands.try_recv() {
        if matches!(envelope.command, Command::ListSavedSessions { repo } if repo == RepoId(1)) {
            requested = true;
        }
    }
    assert!(requested);
}

#[test]
fn expanded_sidebar_is_wide_enough_for_tab_items() {
    assert_eq!(SIDEBAR_WIDTH, 200.0);
}

#[test]
fn toolbar_buttons_show_ahead_behind_and_changed_counts() {
    use egui_kittest::{Harness, kittest::Queryable};

    fn capture(
        status: Option<git_centola_types::RepoStatus>,
    ) -> (egui::Rect, egui::Rect, egui::Rect) {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/repo"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.state.repo = Some(repo("/tmp/repo", 7));
        app.state.status = status;
        let mut harness = Harness::builder()
            .with_size([1400.0, 120.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
        harness.run();
        (
            harness.get_by_label("Pull").rect(),
            harness.get_by_label("Push").rect(),
            harness.get_by_label("Commit").rect(),
        )
    }

    let (pull_base, push_base, commit_base) = capture(None);
    let mut status = pending_status();
    status.behind = 2;
    status.ahead = 3;
    let (pull, push, commit) = capture(Some(status));

    assert!(
        pull.width() > pull_base.width() + 8.0,
        "pull button should include the incoming badge: {pull:?} vs {pull_base:?}"
    );
    assert!(
        push.width() > push_base.width() + 8.0,
        "push button should include the outgoing badge: {push:?} vs {push_base:?}"
    );
    assert!(
        commit.width() > commit_base.width() + 8.0,
        "commit button should include the pending badge: {commit:?} vs {commit_base:?}"
    );
}

#[test]
fn sidebar_bottom_controls_stay_put_across_pages() {
    use egui_kittest::{Harness, kittest::Queryable};

    for collapsed in [false, true] {
        let mut workspace = Workspace::default();
        workspace.set_sidebar_collapsed(collapsed);
        let (mut app, _commands) = app_with_workspace(workspace);
        let mut status = pending_status();
        status.ahead = 3;
        status.behind = 2;
        app.state.status = Some(status);

        let size = if collapsed {
            [SIDEBAR_COLLAPSED_WIDTH, 640.0]
        } else {
            [240.0, 640.0]
        };
        let mut harness = Harness::builder()
            .with_size(size)
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, app: &mut CentolaApp| {
                    let margin = app.sidebar_margin();
                    egui::Frame::new()
                        .inner_margin(margin)
                        .show(ui, |ui| app.sidebar(ui));
                },
                app,
            );
        harness.run();

        let settings = harness.get_by_label("Settings").rect();
        let about = harness.get_by_label("About").rect();
        let toggle_label = if collapsed {
            "Expand sidebar"
        } else {
            "Collapse sidebar"
        };
        let toggle = harness.get_by_label(toggle_label).rect();

        harness.get_by_label("Coder").click();
        harness.run();
        assert_eq!(harness.state().page, AppPage::Coder);

        assert_eq!(
            harness.get_by_label("Settings").rect().top(),
            settings.top(),
            "settings moved after switching pages (collapsed={collapsed})"
        );
        assert_eq!(
            harness.get_by_label("About").rect().top(),
            about.top(),
            "about moved after switching pages (collapsed={collapsed})"
        );
        assert_eq!(
            harness.get_by_label(toggle_label).rect().top(),
            toggle.top(),
            "toggle moved after switching pages (collapsed={collapsed})"
        );
    }
}

#[test]
fn sidebar_toggle_collapses_and_expands_the_navigation() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (app, _commands) = app_with_workspace(Workspace::default());
    let mut harness = Harness::builder()
        .with_size([240.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    assert_eq!(harness.state().sidebar_width(), SIDEBAR_WIDTH);
    harness.get_by_label("Collapse sidebar").click();
    harness.run();
    assert!(harness.state().workspace.sidebar_collapsed());
    assert_eq!(harness.state().sidebar_width(), SIDEBAR_COLLAPSED_WIDTH);
    assert!(harness.query_by_label("Collapse sidebar").is_none());
    assert!(harness.query_by_label("Expand sidebar").is_some());
    assert!(harness.query_by_label("Git").is_some());

    harness.get_by_label("Coder").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::Coder);

    harness.get_by_label("Expand sidebar").click();
    harness.run();
    assert!(!harness.state().workspace.sidebar_collapsed());
    assert_eq!(harness.state().sidebar_width(), SIDEBAR_WIDTH);
    assert!(harness.query_by_label("Collapse sidebar").is_some());
    assert!(harness.query_by_label("Expand sidebar").is_none());
}

#[test]
fn sidebar_nav_glyphs_are_large_enough_to_read() {
    use egui_kittest::{Harness, kittest::Queryable};

    fn collect_points(shape: &egui::Shape, out: &mut Vec<egui::Pos2>) {
        match shape {
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_points(shape, out);
                }
            }
            egui::Shape::Path(path) => out.extend(path.points.iter().copied()),
            egui::Shape::LineSegment { points, .. } => out.extend(points.iter().copied()),
            _ => {}
        }
    }

    let (app, _commands) = app_with_workspace(Workspace::default());
    let mut harness = Harness::builder()
        .with_size([SIDEBAR_WIDTH + 16.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let margin = app.sidebar_margin();
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    let row = harness.get_by_label("Editor").rect();
    let mut points = Vec::new();
    for clipped in &harness.output().shapes {
        let is_stroke = matches!(
            clipped.shape,
            egui::Shape::Path(_) | egui::Shape::LineSegment { .. }
        );
        if is_stroke {
            let mut shape_points = Vec::new();
            collect_points(&clipped.shape, &mut shape_points);
            if shape_points.iter().all(|point| row.contains(*point)) && !shape_points.is_empty() {
                points.extend(shape_points);
            }
        }
    }
    let (min, max) = points.iter().fold(
        (
            egui::pos2(f32::MAX, f32::MAX),
            egui::pos2(f32::MIN, f32::MIN),
        ),
        |(min, max), point| (min.min(*point), max.max(*point)),
    );
    let glyph_height = max.y - min.y;
    let glyph_width = max.x - min.x;
    assert!(
        glyph_height >= 13.0 && glyph_width >= 13.0,
        "the sidebar glyph should be large enough to read, got {glyph_width}x{glyph_height}"
    );
    assert!(
        glyph_height <= NAV_ROW_HEIGHT,
        "the sidebar glyph should stay inside its row, got {glyph_height}"
    );
    assert!(
        min.x >= row.left() + 2.0 && max.x <= row.left() + NAV_TEXT_OFFSET,
        "the sidebar glyph should sit left of its label: {min:?}..{max:?} vs {:?}",
        row.left()
    );
}

#[test]
fn sidebar_toggle_glyph_is_smaller_than_the_nav_glyphs() {
    use egui_kittest::{Harness, kittest::Queryable};

    fn collect_points(shape: &egui::Shape, out: &mut Vec<egui::Pos2>) {
        match shape {
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_points(shape, out);
                }
            }
            egui::Shape::Path(path) => out.extend(path.points.iter().copied()),
            egui::Shape::LineSegment { points, .. } => out.extend(points.iter().copied()),
            _ => {}
        }
    }

    fn glyph_size_in(harness: &Harness<'_, CentolaApp>, area: egui::Rect) -> (f32, f32) {
        let mut points = Vec::new();
        for clipped in &harness.output().shapes {
            let is_stroke = matches!(
                clipped.shape,
                egui::Shape::Path(_) | egui::Shape::LineSegment { .. }
            );
            if !is_stroke {
                continue;
            }
            let mut shape_points = Vec::new();
            collect_points(&clipped.shape, &mut shape_points);
            if !shape_points.is_empty() && shape_points.iter().all(|point| area.contains(*point)) {
                points.extend(shape_points);
            }
        }
        let (min, max) = points.iter().fold(
            (
                egui::pos2(f32::MAX, f32::MAX),
                egui::pos2(f32::MIN, f32::MIN),
            ),
            |(min, max), point| (min.min(*point), max.max(*point)),
        );
        (max.x - min.x, max.y - min.y)
    }

    let (app, _commands) = app_with_workspace(Workspace::default());
    let mut harness = Harness::builder()
        .with_size([SIDEBAR_WIDTH + 16.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let margin = app.sidebar_margin();
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    let row = harness.get_by_label("Editor").rect();
    let (nav_width, nav_height) = glyph_size_in(&harness, row);
    assert!(
        nav_width > 0.0 && nav_height > 0.0,
        "the Editor glyph should be painted, got {nav_width}x{nav_height}"
    );

    let toggle = harness.get_by_label("Collapse sidebar").rect();
    let (toggle_width, toggle_height) = glyph_size_in(&harness, toggle);
    assert!(
        toggle_width > 0.0 && toggle_height > 0.0,
        "the sidebar toggle glyph should be painted, got {toggle_width}x{toggle_height}"
    );
    assert!(
        toggle_height < nav_height && toggle_width < nav_width,
        "the sidebar toggle glyph should read smaller than the nav icons: \
         toggle {toggle_width}x{toggle_height} vs Editor {nav_width}x{nav_height}"
    );
    assert!(
        toggle_height <= nav_height * 0.6 && toggle_width <= nav_width * 0.6,
        "the sidebar toggle glyph should be clearly smaller than the nav icons: \
         toggle {toggle_width}x{toggle_height} vs Editor {nav_width}x{nav_height}"
    );
    assert!(
        toggle_height <= 6.0 && toggle_width <= 6.0,
        "the sidebar toggle glyph should stay a small secondary control: \
         got {toggle_width}x{toggle_height}"
    );
}

#[test]
fn sidebar_icons_stay_in_place_when_collapsed() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (app, _commands) = app_with_workspace(Workspace::default());
    let mut harness = Harness::builder()
        .with_size([SIDEBAR_WIDTH + 16.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                theme::apply(ui.ctx(), app.theme);
                let palette = *theme::active_palette(ui);
                egui::Panel::left("app-sidebar")
                    .resizable(false)
                    .exact_size(app.sidebar_width())
                    .frame(
                        egui::Frame::new()
                            .fill(palette.panel)
                            .inner_margin(app.sidebar_margin())
                            .stroke(egui::Stroke::new(SIDEBAR_BORDER_WIDTH, palette.border)),
                    )
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    let mut status = pending_status();
    status.ahead = 3;
    status.behind = 2;
    harness.state_mut().state.status = Some(status);
    harness.run();
    let labels = [
        "Editor", "Coder", "Reviewer", "Auditor", "Settings", "About",
    ];
    let expanded: Vec<egui::Rect> = labels
        .iter()
        .map(|label| harness.get_by_label(label).rect())
        .collect();
    let collapse = harness.get_by_label("Collapse sidebar").rect();

    harness.get_by_label("Collapse sidebar").click();
    harness.run();

    for (label, before) in labels.iter().zip(expanded) {
        let after = harness.get_by_label(label).rect();
        assert!(
            (after.left() - before.left()).abs() < 0.5,
            "{label} moved horizontally when collapsed: {before:?} -> {after:?}"
        );
    }
    let expand = harness.get_by_label("Expand sidebar").rect();
    assert!((expand.left() - collapse.left()).abs() < 0.5);
    assert!((expand.top() - collapse.top()).abs() < 0.5);
}

#[test]
fn compact_sidebar_centers_icons_and_keeps_labels_accessible() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.set_sidebar_collapsed(true);
    let (app, _commands) = app_with_workspace(workspace);
    let mut harness = Harness::builder()
        .with_size([SIDEBAR_COLLAPSED_WIDTH + 16.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let palette = *theme::active_palette(ui);
                let margin = app.sidebar_margin();
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(margin)
                    .stroke(egui::Stroke::new(SIDEBAR_BORDER_WIDTH, palette.border))
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    let editor = harness.get_by_label("Editor").rect();
    let settings = harness.get_by_label("Settings").rect();
    let about = harness.get_by_label("About").rect();
    let toggle = harness.get_by_label("Expand sidebar").rect();
    let margin = harness.state().sidebar_margin();
    let content_width = harness.state().sidebar_width()
        - f32::from(margin.left + margin.right)
        - 2.0 * SIDEBAR_BORDER_WIDTH;
    assert_eq!(content_width, NAV_ROW_HEIGHT);
    assert!((editor.width() - NAV_ROW_HEIGHT).abs() < 1.0);
    assert!((editor.height() - NAV_ROW_HEIGHT).abs() < 0.5);
    assert!((settings.width() - NAV_ROW_HEIGHT).abs() < 1.0);
    assert!((about.width() - NAV_ROW_HEIGHT).abs() < 1.0);
    assert!((editor.center().x - toggle.center().x).abs() < 1.0);
    assert!((settings.center().x - toggle.center().x).abs() < 1.0);
    assert!((about.center().x - toggle.center().x).abs() < 1.0);
    assert!(harness.query_by_label("Agents").is_none());
}

#[test]
fn agent_toggles_do_nothing_when_ai_is_disabled() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.ai_available = false;

    app.toggle_coder();
    app.toggle_reviewer();
    app.toggle_auditor();

    assert!(!app.coder.open);
    assert!(!app.reviewer.open);
    assert!(!app.auditor.open);
}

#[test]
fn review_with_ai_is_ignored_when_ai_is_disabled() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.ai_available = false;

    app.handle_graph_action(
        GraphAction::ReviewWithAi("abc123".to_owned()),
        &egui::Context::default(),
    );

    assert!(!app.reviewer.open);
    assert!(app.state.selected_commit.is_none());
    assert!(commands.try_recv().is_err());
}

#[test]
fn disabling_ai_closes_both_windows_and_applies_to_the_app() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.coder.open = true;
    app.reviewer.open = true;
    app.auditor.open = true;
    let mut settings = Settings::default();
    settings.ai.enabled = false;
    let request_id = RequestId(7);

    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::SettingsUpdated {
                settings: settings.public(),
            },
        })
        .expect("queue settings event");
    app.drain_events(&egui::Context::default());

    assert!(!app.ai_available);
    assert!(!app.coder.open);
    assert!(!app.reviewer.open);
}

#[test]
fn settings_updates_refresh_the_review_rule_used_for_prompts() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let mut settings = Settings::default();
    settings.review.instructions = "new review instructions".to_owned();

    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(7),
            result: git_centola_types::CommandResult::SettingsUpdated {
                settings: settings.public(),
            },
        })
        .expect("queue settings event");
    app.drain_events(&egui::Context::default());

    assert_eq!(app.review_rule.instructions, "new review instructions");
}

#[test]
fn completion_watcher_notifies_when_a_review_job_finishes() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let session = AgentSession::with_job(RepoId(1), sample_changes(7), sample_job("rev-1"));
    app.reviewer.add_session(session);

    assert!(!app.observe_agent_completions());
    app.reviewer.sessions[0]
        .job
        .as_mut()
        .expect("review job")
        .state = git_centola_types::ReviewJobState::Done;
    assert!(app.observe_agent_completions());
    assert!(!app.observe_agent_completions());
}

#[test]
fn settings_updates_refresh_the_agent_finish_sound_setting() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let mut settings = Settings::default();
    settings.ui.agent_finish_sound = true;

    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(7),
            result: git_centola_types::CommandResult::SettingsUpdated {
                settings: settings.public(),
            },
        })
        .expect("queue settings event");
    app.drain_events(&egui::Context::default());

    assert!(app.agent_finish_sound);
}

#[test]
fn enabling_ai_without_a_configured_model_keeps_ai_actions_hidden() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.reviewer.open = true;
    let settings = Settings::default();

    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(7),
            result: git_centola_types::CommandResult::SettingsUpdated {
                settings: settings.public(),
            },
        })
        .expect("queue settings event");
    app.drain_events(&egui::Context::default());

    assert!(!app.ai_available);
    assert!(!app.reviewer.open);

    app.handle_graph_action(
        GraphAction::ReviewWithAi("abc123".to_owned()),
        &egui::Context::default(),
    );

    assert!(app.state.selected_commit.is_none());
    assert!(commands.try_recv().is_err());
}

#[test]
fn the_conflict_graph_status_reveals_the_detail_panel() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_graph_action(GraphAction::OpenConflicts, &egui::Context::default());

    assert_eq!(app.detail_view, DetailView::Conflicts);
    assert!(app.reveal_detail);
}

#[test]
fn the_pending_changes_graph_status_reveals_the_detail_panel() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_graph_action(GraphAction::OpenPendingChanges, &egui::Context::default());

    assert_eq!(app.detail_view, DetailView::PendingChanges);
    assert!(app.reveal_detail);
}

#[test]
fn the_detail_panel_lists_pending_changes_and_opens_their_diff() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.status = Some(git_centola_types::RepoStatus {
        clean: false,
        files: vec![git_centola_types::StatusFile {
            path: "src/a.rs".to_owned(),
            old_path: None,
            status: git_centola_types::StatusEntry {
                index: ' ',
                worktree: 'M',
            },
            additions: 3,
            deletions: 1,
            binary: false,
        }],
        ..git_centola_types::RepoStatus::default()
    });

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
    harness.run();

    assert!(harness.query_by_label("Pending changes (1)").is_none());
    harness
        .state_mut()
        .handle_graph_action(GraphAction::OpenPendingChanges, &egui::Context::default());
    harness.run();

    assert!(harness.query_by_label("Pending changes (1)").is_some());
    assert!(harness.query_by_label("Diff").is_none());
    harness.get_by_label("+3 -1  M  src/a.rs").click();
    harness.run();

    assert_eq!(
        commands.try_recv().expect("worktree diff command").command,
        Command::WorktreeDiff {
            repo: RepoId(7),
            path: "src/a.rs".to_owned(),
            old_path: None,
        }
    );
}

#[test]
fn the_detail_panel_pending_changes_context_menu_reverts_the_file() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.status = Some(git_centola_types::RepoStatus {
        clean: false,
        files: vec![git_centola_types::StatusFile {
            path: "src/new.rs".to_owned(),
            old_path: Some("src/old.rs".to_owned()),
            status: git_centola_types::StatusEntry {
                index: 'R',
                worktree: ' ',
            },
            additions: 3,
            deletions: 1,
            binary: false,
        }],
        ..git_centola_types::RepoStatus::default()
    });
    app.detail_view = DetailView::PendingChanges;

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
    harness.run();

    harness
        .get_by_label("+3 -1 R   src/new.rs")
        .click_secondary();
    harness.run();

    harness.get_by_label("Revert").click();
    harness.run();

    assert!(harness.state().dialogs.confirm.open);
    assert_eq!(
        harness.state().dialogs.confirm.intent,
        Some(ConfirmIntent::RevertPaths {
            paths: vec!["src/old.rs".to_owned(), "src/new.rs".to_owned()],
        })
    );
    assert!(commands.try_recv().is_err());

    harness.state_mut().handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Confirm(ConfirmIntent::RevertPaths {
            paths: vec!["src/old.rs".to_owned(), "src/new.rs".to_owned()],
        })],
    );
    assert_eq!(
        commands.try_recv().expect("revert command").command,
        Command::RevertPaths {
            repo: RepoId(7),
            paths: vec!["src/old.rs".to_owned(), "src/new.rs".to_owned()],
        }
    );
}

#[test]
fn the_detail_panel_shows_conflicts_instead_of_the_commit_detail() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    let commit = git_centola_types::Commit {
        id: "abc123".to_owned(),
        short_id: "abc123".to_owned(),
        summary: "Selected commit summary".to_owned(),
        author_name: "Ada".to_owned(),
        author_email: "ada@example.com".to_owned(),
        authored_at: "2024-01-01".to_owned(),
        parents: Vec::new(),
        refs: Vec::new(),
    };
    app.state.selected_commit = Some(commit.id.clone());
    app.state.commit_details = Some(git_centola_types::CommitDetails {
        commit,
        message: "Selected commit summary".to_owned(),
        files: Vec::new(),
    });
    app.state.conflicts = vec![git_centola_types::ConflictEntry {
        path: "src/a.rs".to_owned(),
        status: git_centola_types::StatusEntry {
            index: 'U',
            worktree: 'U',
        },
    }];
    app.detail_view = DetailView::Commit;

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
    harness.run();

    assert!(harness.query_by_label("Selected commit summary").is_some());
    assert!(harness.query_by_label("Conflicts (1)").is_none());

    harness
        .state_mut()
        .handle_graph_action(GraphAction::OpenConflicts, &egui::Context::default());
    harness.run();

    assert!(harness.query_by_label("Selected commit summary").is_none());
    assert!(harness.query_by_label("Conflicts (1)").is_some());
    assert!(harness.state().state.selected_commit.is_none());
    assert!(harness.state().state.commit_details.is_none());
}

#[test]
fn the_detail_panel_renders_commit_metadata() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    let commit = git_centola_types::Commit {
        id: "0123456789abcdef".to_owned(),
        short_id: "0123456".to_owned(),
        summary: "Selected commit summary".to_owned(),
        author_name: "Ada Lovelace".to_owned(),
        author_email: "ada@example.com".to_owned(),
        authored_at: "2026-12-08T08:57:15Z".to_owned(),
        parents: Vec::new(),
        refs: Vec::new(),
    };
    app.state.selected_commit = Some(commit.id.clone());
    app.state.commit_details = Some(git_centola_types::CommitDetails {
        commit,
        message: "Selected commit summary\n\nThis is the full commit description.".to_owned(),
        files: Vec::new(),
    });
    app.detail_view = DetailView::Commit;

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
    harness.run();

    assert!(harness.query_by_label("Selected commit summary").is_some());
    assert!(
        harness
            .query_by_label("This is the full commit description.")
            .is_some()
    );
    assert!(harness.query_by_label("Ada Lovelace").is_some());
    assert!(harness.query_by_label("<ada@example.com>").is_some());
    assert!(harness.query_by_label("0123456").is_some());
    assert!(harness.query_by_label("No changed files.").is_some());
}

#[test]
fn the_detail_panel_commit_file_menu_edits_in_commit_or_workspace() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/repo", 7));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.worktrees = vec![explorer_worktree("/tmp/repo", "main")];
    let commit = commit("abc123");
    app.state.selected_commit = Some(commit.id.clone());
    app.state.commit_details = Some(git_centola_types::CommitDetails {
        commit,
        message: "Selected commit summary".to_owned(),
        files: vec![git_centola_types::ChangedFile {
            path: "src/a.rs".to_owned(),
            additions: 1,
            deletions: 1,
            binary: false,
        }],
    });
    app.detail_view = DetailView::Commit;

    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
    harness.run();

    harness.get_by_label("+1 -1 src/a.rs").click_secondary();
    harness.run();

    assert!(harness.query_by_label("Open diff").is_some());
    assert!(harness.query_by_label("Edit file in commit…").is_some());
    assert!(harness.query_by_label("Edit file in workspace").is_some());
    assert!(harness.query_by_label("Copy path").is_some());

    harness.get_by_label("Edit file in workspace").click();
    harness.run();

    let app = harness.state();
    assert_eq!(app.page, AppPage::Editor);
    let tab = app.editor.active_tab().expect("editor tab");
    assert_eq!(tab.path, "src/a.rs");
    assert_eq!(tab.source, crate::editor::EditorSource::Worktree);
    let envelope = commands.try_recv().expect("file contents command");
    assert_eq!(
        envelope.command,
        Command::FileContents {
            repo: RepoId(7),
            hash: None,
            path: "src/a.rs".to_owned(),
            old_path: None,
        }
    );
    assert!(commands.try_recv().is_err());
}

#[test]
fn the_detail_panel_conflict_button_opens_the_resolver() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.apply_actions(
        vec![UiAction::LoadConflictSides("src/a.rs".to_owned())],
        None,
    );

    assert!(app.dialogs.conflict.open);
    assert_eq!(app.dialogs.conflict.resolver.path, "src/a.rs");
    assert_eq!(
        commands.try_recv().expect("conflict sides command").command,
        Command::ConflictSides {
            repo: RepoId(7),
            path: "src/a.rs".to_owned(),
        }
    );
}

#[test]
fn the_conflict_file_row_opens_the_resolver() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.conflicts = vec![git_centola_types::ConflictEntry {
        path: "src/a.rs".to_owned(),
        status: git_centola_types::StatusEntry {
            index: 'U',
            worktree: 'U',
        },
    }];
    app.detail_view = DetailView::Conflicts;

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
    harness.run();

    harness.get_by_label("UU  src/a.rs").click();
    harness.run();

    assert!(harness.state().dialogs.conflict.open);
    assert_eq!(harness.state().dialogs.conflict.resolver.path, "src/a.rs");
}

#[test]
fn fixing_every_conflict_with_ai_starts_a_live_coder_session() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.conflicts = vec![
        git_centola_types::ConflictEntry {
            path: "src/a.rs".to_owned(),
            status: git_centola_types::StatusEntry {
                index: 'U',
                worktree: 'U',
            },
        },
        git_centola_types::ConflictEntry {
            path: "src/b.rs".to_owned(),
            status: git_centola_types::StatusEntry {
                index: 'U',
                worktree: 'U',
            },
        },
    ];
    app.state.status = Some(git_centola_types::RepoStatus {
        operation: Some(git_centola_types::OperationKind::CherryPick),
        ..git_centola_types::RepoStatus::default()
    });

    app.apply_actions(vec![UiAction::FixConflictsWithAi], None);

    assert_eq!(
        app.coder.sessions.len(),
        1,
        "one session for every conflict"
    );
    let agent = app.coder.sessions[0].coder.as_ref().expect("agent state");
    assert!(agent.starting);
    let envelope = commands.try_recv().expect("start command");
    assert_eq!(
        envelope.command,
        Command::StartAgentJob {
            repo: RepoId(7),
            mode: git_centola_types::AgentTaskMode::Build,
            task: String::new(),
            images: Vec::new(),
            base_ref: None,
            provider_id: None,
            model: None,
            network_allowed: None,
            test_command: None,
            merge_on_finish: false,
            fix_conflicts: true,
            main_worktree: true,
        }
    );
    assert_eq!(app.page, AppPage::Coder);
}

#[test]
fn fixing_conflicts_with_ai_is_hidden_when_ai_is_disabled() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.conflicts = vec![git_centola_types::ConflictEntry {
        path: "src/a.rs".to_owned(),
        status: git_centola_types::StatusEntry {
            index: 'U',
            worktree: 'U',
        },
    }];
    app.state.status = Some(git_centola_types::RepoStatus {
        operation: Some(git_centola_types::OperationKind::CherryPick),
        ..git_centola_types::RepoStatus::default()
    });
    app.ai_available = false;
    app.detail_view = DetailView::Conflicts;

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
    harness.run();

    assert!(
        harness.query_by_label("Fix conflicts with AI").is_none(),
        "the AI conflict fix must be hidden when AI features are off"
    );

    // Turning AI features on reveals the button, and clicking it starts the
    // session that fixes every conflicted file.
    harness.state_mut().ai_available = true;
    harness.run();
    harness.get_by_label("Fix conflicts with AI").click();
    harness.run();
    assert!(harness.state().coder.sessions.len() == 1);
    assert!(commands.try_recv().is_ok());
}

#[test]
fn the_conflict_file_row_opens_a_context_menu() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.conflicts = vec![git_centola_types::ConflictEntry {
        path: "src/a.rs".to_owned(),
        status: git_centola_types::StatusEntry {
            index: 'U',
            worktree: 'U',
        },
    }];
    app.detail_view = DetailView::Conflicts;

    let mut harness = Harness::builder()
        .with_size([420.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.detail_panel(ui), app);
    harness.run();

    harness.get_by_label("UU  src/a.rs").click_secondary();
    harness.run();

    assert!(harness.query_by_label("Open resolver…").is_some());
    assert!(harness.query_by_label("Use current file").is_some());
    assert!(harness.query_by_label("Use incoming file").is_some());
    assert!(harness.query_by_label("Fix conflicts with AI").is_some());
    assert!(harness.query_by_label("Copy path").is_some());

    harness.get_by_label("Use incoming file").click();
    harness.run();

    assert_eq!(
        commands.try_recv().expect("resolve side command").command,
        Command::ResolveConflictSide {
            repo: RepoId(7),
            path: "src/a.rs".to_owned(),
            side: ConflictResolution::Theirs,
        }
    );
}

#[test]
fn revealing_the_detail_panel_activates_the_commit_tab() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    let mut dock = default_dock();
    app.reveal_detail = true;

    app.reveal_detail_panel(&mut dock);

    assert!(!app.reveal_detail);
    let (node, _) = dock
        .main_surface()
        .find_tab(&PanelKind::Commit)
        .expect("commit tab");
    let leaf = match &dock.main_surface()[node] {
        egui_dock::Node::Leaf(leaf) => leaf,
        _ => panic!("commit tab lives in a leaf"),
    };
    assert_eq!(leaf.tabs.get(leaf.active.0), Some(&PanelKind::Commit));
}

#[test]
fn syncing_a_remote_branch_sends_fast_forward() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    let repo = git_centola_types::RepoInfo {
        id: RepoId(7),
        path: PathBuf::from("/tmp/repo"),
        git_dir: PathBuf::from("/tmp/repo/.git"),
        name: "repo".to_owned(),
    };
    app.state.repo = Some(repo.clone());

    app.handle_graph_action(
        GraphAction::SyncRemoteBranch {
            remote: "origin".to_owned(),
            branch: "feature".to_owned(),
        },
        &egui::Context::default(),
    );

    assert_eq!(
        commands.try_recv().expect("fast-forward command").command,
        Command::FastForwardBranch {
            repo: repo.id,
            name: "feature".to_owned(),
            target: "origin/feature".to_owned(),
        }
    );
}

#[test]
fn double_clicking_a_remote_branch_checks_out_and_updates_it() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    let repo = git_centola_types::RepoInfo {
        id: RepoId(7),
        path: PathBuf::from("/tmp/repo"),
        git_dir: PathBuf::from("/tmp/repo/.git"),
        name: "repo".to_owned(),
    };
    app.state.repo = Some(repo.clone());

    app.handle_graph_action(
        GraphAction::CheckoutRemoteBranch {
            remote: "origin".to_owned(),
            branch: "feature".to_owned(),
        },
        &egui::Context::default(),
    );

    assert_eq!(
        commands.try_recv().expect("checkout command").command,
        Command::CheckoutBranch {
            repo: repo.id,
            name: "origin/feature".to_owned(),
            remote: true,
            update: true,
        }
    );
}

#[test]
fn selecting_a_stash_loads_its_details_in_the_detail_panel() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    let info = repo("/tmp/repo", 7);
    app.state.repo = Some(info.clone());
    app.state.stashes = vec![StashEntry {
        selector: "stash@{0}".to_owned(),
        id: "abc1234".to_owned(),
        base: "def5678".to_owned(),
        message: "WIP fixture".to_owned(),
    }];

    app.select_stash("stash@{0}");

    assert_eq!(app.state.selected_commit.as_deref(), Some("abc1234"));
    assert!(app.state.commit_details.is_none());
    assert!(app.reveal_detail);
    assert_eq!(
        commands.try_recv().expect("stash details command").command,
        Command::CommitDetails {
            repo: info.id,
            id: "abc1234".to_owned(),
        }
    );
    assert_eq!(
        app.selected_stash().map(|stash| stash.selector),
        Some("stash@{0}".to_owned())
    );
}

#[test]
fn compare_with_branch_opens_the_diff_dialog_and_requests_changes() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    let repo = git_centola_types::RepoInfo {
        id: RepoId(7),
        path: PathBuf::from("/tmp/repo"),
        git_dir: PathBuf::from("/tmp/repo/.git"),
        name: "repo".to_owned(),
    };
    app.state.repo = Some(repo.clone());
    app.state.status = Some(git_centola_types::RepoStatus {
        branch: Some("main".to_owned()),
        upstream: None,
        ahead: 0,
        behind: 0,
        detached: false,
        clean: true,
        operation: None,
        files: Vec::new(),
    });

    app.compare_with_branch("feature".to_owned());

    assert!(app.dialogs.compare.open);
    assert_eq!(app.dialogs.compare.base, "main");
    assert_eq!(app.dialogs.compare.head, "feature");
    assert_eq!(
        commands.try_recv().expect("compare command").command,
        Command::CompareChanges {
            repo: repo.id,
            base: "main".to_owned(),
            head: "feature".to_owned(),
        }
    );
}

#[test]
fn merge_request_changes_start_a_review_and_add_an_agent_session() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    let repo = git_centola_types::RepoInfo {
        id: RepoId(7),
        path: PathBuf::from("/tmp/repo"),
        git_dir: PathBuf::from("/tmp/repo/.git"),
        name: "repo".to_owned(),
    };
    app.state.repo = Some(repo.clone());
    app.workspace.tabs_mut()[0].repo = Some(repo.clone());

    let rule = ReviewRule {
        instructions: "custom merge request rule".to_owned(),
        ..ReviewRule::default()
    };
    let request_id = RequestId(41);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::MergeRequestStart {
                tab: 0,
                iid: 7,
                rule: Some(rule.clone()),
                key: None,
                provider_id: None,
                model: None,
            }),
            repo: Some(repo.id),
            kind: CommandKind::GetReviewChanges,
            label: None,
        },
    );
    let changes = sample_changes(7);
    let pending = app.pending.remove(&request_id);
    app.route_review_event(
        &Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::ReviewChanges {
                changes: changes.clone(),
            },
        },
        pending,
    );

    assert_eq!(app.state.notice.as_deref(), Some("starting review of #7"));
    assert!(
        !app.workspace.tabs()[0]
            .merge_requests
            .status
            .contains("starting review")
    );

    let envelope = commands.try_recv().expect("start review command");
    assert_eq!(
        envelope.command,
        Command::StartReview {
            repo: repo.id,
            changes: Box::new(changes),
            provider_id: None,
            model: None,
            rule: Some(rule),
        }
    );

    let pending = app.pending.remove(&envelope.request_id);
    app.route_review_event(
        &Event::CommandCompleted {
            request_id: envelope.request_id,
            result: git_centola_types::CommandResult::ReviewStarted {
                job: sample_job("rev-1"),
            },
        },
        pending,
    );
    assert!(app.reviewer.open);
    assert!(!app.coder.open);
    assert_eq!(app.reviewer.sessions.len(), 1);
    assert_eq!(app.reviewer.sessions[0].repo, repo.id);
    assert_eq!(app.reviewer.sessions[0].job_id(), Some("rev-1"));
}

#[test]
fn merge_request_prompt_fetches_changes_with_the_edited_rule() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    app.open_review_prompt(
        repo,
        ReviewStartTarget::MergeRequest { tab: 3, iid: 9 },
        app.review_rule.instructions.clone(),
    );

    app.handle_reviewer_action(
        &egui::Context::default(),
        0,
        ReviewerAction::Start {
            prompt: "focus on races".to_owned(),
            model: None,
        },
    );

    let envelope = commands.try_recv().expect("fetch changes");
    assert_eq!(envelope.command, Command::GetReviewChanges { repo, iid: 9 });
    let pending = app.pending.remove(&envelope.request_id).expect("pending");
    let Some(PendingTarget::MergeRequestStart { tab, iid, rule, .. }) = pending.target else {
        panic!("expected a merge request start target");
    };
    assert_eq!((tab, iid), (3, 9));
    assert_eq!(rule.expect("rule").instructions, "focus on races");
}

#[test]
fn compare_review_action_opens_a_reviewer_conversation_draft() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.dialogs.compare.open = true;

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::StartCompareReview {
            base: "main".to_owned(),
            head: "feature".to_owned(),
        }],
    );

    assert_eq!(app.page, AppPage::Reviewer);
    assert!(!app.dialogs.compare.open);
    assert!(app.reviewer.open);
    assert_eq!(app.reviewer.sessions.len(), 1);
    let session = &app.reviewer.sessions[0];
    assert_eq!(session.panel, ReviewerPanelTab::Conversation);
    assert_eq!(session.review_prompt, app.review_rule.instructions);
    assert_eq!(
        session.pending_review,
        Some(ReviewStartTarget::Compare {
            base: "main".to_owned(),
            head: "feature".to_owned(),
        })
    );
    assert!(commands.try_recv().is_err(), "nothing starts before send");
}

#[test]
fn the_conflict_dialog_action_starts_the_live_conflict_fix_session() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.status = Some(git_centola_types::RepoStatus {
        operation: Some(git_centola_types::OperationKind::CherryPick),
        ..git_centola_types::RepoStatus::default()
    });
    app.dialogs.conflict.open = true;

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::FixConflictsWithAi],
    );

    assert_eq!(app.page, AppPage::Coder);
    assert_eq!(app.coder.sessions.len(), 1);
    assert_eq!(
        commands.try_recv().expect("start command").command,
        Command::StartAgentJob {
            repo: RepoId(7),
            mode: git_centola_types::AgentTaskMode::Build,
            task: String::new(),
            images: Vec::new(),
            base_ref: None,
            provider_id: None,
            model: None,
            network_allowed: None,
            test_command: None,
            merge_on_finish: false,
            fix_conflicts: true,
            main_worktree: true,
        }
    );

    // With AI features off the same action is a no-op.
    app.ai_available = false;
    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::FixConflictsWithAi],
    );
    assert_eq!(app.coder.sessions.len(), 1);
    assert!(commands.try_recv().is_err());
}

#[test]
fn compare_audit_action_opens_an_auditor_prompt_draft() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.audit_rule.instructions = "focus on secrets".to_owned();
    app.dialogs.compare.open = true;

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::StartCompareAudit {
            base: "main".to_owned(),
            head: "feature".to_owned(),
        }],
    );

    assert_eq!(app.page, AppPage::Auditor);
    assert!(!app.dialogs.compare.open);
    assert!(app.auditor.open);
    assert_eq!(app.auditor.sessions.len(), 1);
    let session = &app.auditor.sessions[0];
    let auditor = session.auditor.as_ref().expect("auditor state");
    assert_eq!(auditor.instructions, "focus on secrets");
    assert_eq!(auditor.scope_kind, crate::agent::AuditScopeKind::Compare);
    assert_eq!(
        (auditor.base.as_str(), auditor.head.as_str()),
        ("main", "feature")
    );
    assert!(auditor.job.is_none());
    assert!(commands.try_recv().is_err(), "nothing starts before send");
}

#[test]
fn auditor_prompt_starts_an_audit_with_the_edited_rule() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    let repo_info = repo("/tmp/repo", 7);
    app.state.repo = Some(repo_info.clone());
    let repo = repo_info.id;
    app.audit_rule.instructions = "old rule".to_owned();
    app.open_audit_prompt(
        repo,
        AuditScope::Repository {
            rev: "HEAD".to_owned(),
        },
        "old rule".to_owned(),
    );
    let key = app.auditor.sessions[0].id;

    app.handle_auditor_action(
        key,
        AuditorAction::Start {
            repo,
            scope: AuditScope::Repository {
                rev: "HEAD".to_owned(),
            },
            model: None,
            instructions: "focus on secrets".to_owned(),
        },
    );

    let command = commands.try_recv().expect("start audit").command;
    let Command::StartAudit { rule, .. } = command else {
        panic!("expected a start audit command");
    };
    assert_eq!(rule.expect("rule").instructions, "focus on secrets");
}

#[test]
fn settings_updates_refresh_the_audit_rule_used_for_prompts() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let mut settings = Settings::default();
    settings.audit.instructions = "new audit instructions".to_owned();

    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(7),
            result: git_centola_types::CommandResult::SettingsUpdated {
                settings: settings.public(),
            },
        })
        .expect("queue settings event");
    app.drain_events(&egui::Context::default());

    assert_eq!(app.audit_rule.instructions, "new audit instructions");
}

#[test]
fn compare_prompt_starts_a_review_with_the_edited_rule() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    let repo_info = repo("/tmp/repo", 7);
    app.state.repo = Some(repo_info.clone());
    let repo = repo_info.id;
    app.dialogs.compare.open = true;
    app.open_review_prompt(
        repo,
        ReviewStartTarget::Compare {
            base: "main".to_owned(),
            head: "feature".to_owned(),
        },
        "old rule".to_owned(),
    );

    app.handle_reviewer_action(
        &egui::Context::default(),
        0,
        ReviewerAction::Start {
            prompt: "focus on tests".to_owned(),
            model: None,
        },
    );

    assert!(!app.dialogs.compare.open);
    let command = commands.try_recv().expect("compare review").command;
    let Command::StartCompareReview {
        repo: command_repo,
        base,
        head,
        rule,
        ..
    } = command
    else {
        panic!("expected a compare review command");
    };
    assert_eq!(command_repo, repo);
    assert_eq!((base.as_str(), head.as_str()), ("main", "feature"));
    assert_eq!(rule.expect("rule").instructions, "focus on tests");
}

#[test]
fn closing_a_running_review_tab_pauses_its_review() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    app.reviewer.add_session(AgentSession::with_job(
        repo,
        sample_changes(7),
        sample_job("rev-1"),
    ));

    app.close_reviewer_session(0);

    assert_eq!(
        commands.try_recv().expect("pause command").command,
        Command::PauseReview {
            repo,
            job_id: "rev-1".to_owned(),
        }
    );
    assert!(app.reviewer.sessions.is_empty());
}

#[test]
fn implementation_session_start_does_not_reopen_the_prompt_editor() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    app.coder.add_coder_session(repo, None);
    let key = app.coder.sessions[0].id;

    app.handle_coder_response(
        &egui::Context::default(),
        AgentWindowResponse {
            coding_actions: vec![(
                key,
                CoderAction::Start {
                    mode: git_centola_types::AgentTaskMode::Build,
                    task: "build it".to_owned(),
                    images: Vec::new(),
                    model: None,
                    merge_on_finish: false,
                    main_worktree: false,
                },
            )],
            ..Default::default()
        },
    );

    assert!(app.coder.open);
    assert!(!app.reviewer.open);
    assert_eq!(
        commands.try_recv().expect("start command").command,
        Command::StartAgentJob {
            repo,
            mode: git_centola_types::AgentTaskMode::Build,
            task: "build it".to_owned(),
            images: Vec::new(),
            base_ref: None,
            provider_id: None,
            model: None,
            network_allowed: None,
            test_command: None,
            merge_on_finish: false,
            fix_conflicts: false,
            main_worktree: false,
        }
    );
    let agent = app.coder.sessions[0].coder.as_ref().expect("agent");
    assert_eq!(agent.task, "build it");
    assert!(agent.starting);
}

#[test]
fn fix_with_ai_prefills_the_coder_conversation() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let comment = git_centola_types::ReviewComment {
        id: "c1".to_owned(),
        file_path: "src/lib.rs".to_owned(),
        old_line: None,
        new_line: Some(2),
        severity: git_centola_types::ReviewSeverity::Warning,
        body: "Check this".to_owned(),
        suggestion: None,
        suggestion_start_line: None,
        status: git_centola_types::ReviewCommentStatus::Pending,
        stage: git_centola_types::ReviewCommentStage::Parsed,
        hidden: false,
        discussion_id: None,
        error: None,
    };
    app.reviewer.add_session(AgentSession::with_job(
        repo,
        sample_changes(7),
        sample_job("rev-1"),
    ));

    app.handle_reviewer_action(
        &egui::Context::default(),
        0,
        ReviewerAction::FixWithAi { comment },
    );

    assert!(
        commands.try_recv().is_err(),
        "nothing starts before the coder prompt is sent"
    );
    assert_eq!(app.reviewer.sessions.len(), 1);
    assert_eq!(app.coder.sessions.len(), 1);
    assert!(app.coder.open);
    let key = app.coder.sessions[0].id;
    let agent = app.coder.sessions[0]
        .coder
        .as_ref()
        .expect("implementation session");
    assert!(agent.task.contains("Check this"));
    assert_eq!(agent.base_ref, Some("b".repeat(40)));
    assert!(!agent.starting);

    app.handle_coder_response(
        &egui::Context::default(),
        AgentWindowResponse {
            coding_actions: vec![(
                key,
                CoderAction::Start {
                    mode: git_centola_types::AgentTaskMode::Build,
                    task: "edited fix prompt".to_owned(),
                    images: Vec::new(),
                    model: None,
                    merge_on_finish: false,
                    main_worktree: false,
                },
            )],
            ..Default::default()
        },
    );

    let envelope = commands.try_recv().expect("start command");
    let Command::StartAgentJob {
        repo: command_repo,
        mode,
        task,
        base_ref,
        ..
    } = envelope.command
    else {
        panic!("expected a start agent job command");
    };
    assert_eq!(command_repo, repo);
    assert_eq!(mode, git_centola_types::AgentTaskMode::Build);
    assert_eq!(base_ref, Some("b".repeat(40)));
    assert_eq!(task, "edited fix prompt");

    let agent = app.coder.sessions[0]
        .coder
        .as_ref()
        .expect("implementation session");
    assert_eq!(agent.task, "edited fix prompt");
    assert!(agent.starting);
}

#[test]
fn agent_results_route_to_coder_sessions() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    app.coder.add_coder_session(repo, None);
    let key = app.coder.sessions[0].id;
    let job = sample_agent_job("agent-1", git_centola_types::AgentJobState::Running);

    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentStarted { job: job.clone() },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(repo),
            kind: CommandKind::StartAgentJob,
            label: None,
        }),
    );

    let agent = app.coder.sessions[0].coder.as_ref().expect("agent state");
    assert_eq!(agent.selected.as_deref(), Some("agent-1"));
    assert_eq!(agent.jobs, vec![job]);
}

#[test]
fn coder_rebase_merge_action_asks_and_dispatches_one_command() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    let repo_id = RepoId(7);
    let key = app.coder.add_coder_session(
        repo_id,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Done {
                commits: vec!["a".repeat(40)],
            },
        )),
    );

    app.handle_coder_response(
        &egui::Context::default(),
        AgentWindowResponse {
            coding_actions: vec![(key, CoderAction::RebaseMerge("agent-1".to_owned()))],
            ..Default::default()
        },
    );

    assert!(app.dialogs.confirm.open);
    assert_eq!(
        app.dialogs.confirm.intent,
        Some(ConfirmIntent::RebaseMergeAgentSession {
            key,
            job_id: "agent-1".to_owned(),
        })
    );
    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Confirm(
            ConfirmIntent::RebaseMergeAgentSession {
                key,
                job_id: "agent-1".to_owned(),
            },
        )],
    );
    assert_eq!(
        commands.try_recv().expect("rebase merge command").command,
        Command::RebaseAndMergeAgent {
            repo: repo_id,
            job_id: "agent-1".to_owned(),
        }
    );
}

#[test]
fn coder_rebase_worktree_action_dispatches_without_dialog() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    let repo_id = RepoId(7);
    let key = app.coder.add_coder_session(
        repo_id,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Done {
                commits: vec!["a".repeat(40)],
            },
        )),
    );

    app.handle_coder_response(
        &egui::Context::default(),
        AgentWindowResponse {
            coding_actions: vec![(key, CoderAction::RebaseWorktree("agent-1".to_owned()))],
            ..Default::default()
        },
    );

    assert!(!app.dialogs.confirm.open);
    assert_eq!(
        commands
            .try_recv()
            .expect("rebase worktree command")
            .command,
        Command::RebaseAgentWorktree {
            repo: repo_id,
            job_id: "agent-1".to_owned(),
        }
    );
}

#[test]
fn coder_rebase_resolve_starts_conflict_fix_without_extra_dialog() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    let repo_id = RepoId(7);
    let key = app.coder.add_coder_session(
        repo_id,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Done {
                commits: vec!["a".repeat(40)],
            },
        )),
    );

    app.send_with(
        Command::RebaseAndMergeAgent {
            repo: repo_id,
            job_id: "agent-1".to_owned(),
        },
        Some(PendingTarget::CoderWindow { key }),
    );
    let request_id = commands.try_recv().expect("rebase command").request_id;
    let mut job = sample_agent_job("agent-1", git_centola_types::AgentJobState::Running);
    job.merge_in_progress = true;
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::AgentRebaseFixStarted { job },
        })
        .expect("queue conflict fix");
    app.drain_events(&egui::Context::default());

    assert!(!app.dialogs.confirm.open);
    let agent = app.coder.sessions[0].coder.as_ref().expect("agent");
    assert_eq!(agent.status, "Fixing conflicts and merging…");
}

#[test]
fn rebased_agent_result_updates_the_job_and_clears_the_cached_diff() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let key = app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Done {
                commits: vec!["old".to_owned()],
            },
        )),
    );
    {
        let agent = app.coder.sessions[0].coder.as_mut().expect("agent");
        agent.diff = Some("old diff".to_owned());
        agent.diff_for = Some("agent-1".to_owned());
    }
    let mut job = sample_agent_job(
        "agent-1",
        git_centola_types::AgentJobState::Done {
            commits: vec!["new".to_owned()],
        },
    );
    job.commits = vec!["new".to_owned()];

    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentRebased { job },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(repo),
            kind: CommandKind::RebaseAgentWorktree,
            label: None,
        }),
    );

    let agent = app.coder.sessions[0].coder.as_ref().expect("agent");
    assert!(agent.diff.is_none());
    assert!(agent.diff_for.is_none());
    assert_eq!(agent.jobs[0].commits, vec!["new".to_owned()]);
    assert_eq!(agent.status, "Rebased onto current HEAD");
}

#[test]
fn agent_status_updates_an_open_model_log_with_function_calls() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let key = app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Running,
        )),
    );
    let started = app.coder.sessions[0]
        .coder
        .as_ref()
        .expect("agent state")
        .jobs[0]
        .clone();
    app.dialogs
        .review_log
        .start_coder_for_repo(repo, &started, Vec::new());

    let mut job = sample_agent_job("agent-1", git_centola_types::AgentJobState::Running);
    job.trace.push(git_centola_types::ReviewTraceStep {
        batch_index: 0,
        step: 1,
        tool: "read_file".to_owned(),
        args: serde_json::json!({ "path": "src/lib.rs" }),
        result_summary: "fn main() {}".to_owned(),
        result: "fn main() {}".to_owned(),
        duration_ms: 1,
        started_at_ms: 0,
    });

    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentStatus { job },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(repo),
            kind: CommandKind::AgentStatus,
            label: None,
        }),
    );

    let logged = app.dialogs.review_log.job.as_ref().expect("open log");
    assert_eq!(logged.trace.len(), 1);
    assert_eq!(logged.trace[0].tool, "read_file");
}

#[test]
fn polling_running_jobs_refreshes_agent_tool_traces_outside_the_active_tab() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let key = app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Running,
        )),
    );

    app.poll_running_jobs();

    let mut polled = false;
    while let Ok(envelope) = commands.try_recv() {
        let Command::AgentStatus {
            repo: polled_repo,
            job_id,
        } = envelope.command
        else {
            continue;
        };
        if polled_repo != repo || job_id != "agent-1" {
            continue;
        }
        polled = true;
        let target = app
            .pending
            .get(&envelope.request_id)
            .and_then(|pending| pending.target.as_ref());
        assert!(matches!(
            target,
            Some(PendingTarget::CoderWindow { key: target_key }) if *target_key == key
        ));
    }
    assert!(
        polled,
        "a running agent job must be polled while its log is open"
    );
}

#[test]
fn agent_session_list_splits_into_one_tab_per_job() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let draft = app.coder.add_coder_session(repo, None);
    let jobs = vec![
        sample_agent_job("agent-1", git_centola_types::AgentJobState::Running),
        sample_agent_job(
            "agent-2",
            git_centola_types::AgentJobState::Done {
                commits: Vec::new(),
            },
        ),
    ];

    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentSessions {
                sessions: jobs.clone(),
            },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key: draft }),
            repo: Some(repo),
            kind: CommandKind::ListAgentSessions,
            label: None,
        }),
    );

    assert_eq!(app.coder.sessions.len(), 2);
    assert_eq!(app.coder.session_order().len(), 2);
    assert_eq!(app.coder.index_of_key(draft), Some(0));
    for (session, job) in app.coder.sessions.iter().zip(&jobs) {
        let agent = session.coder.as_ref().expect("agent state");
        assert_eq!(agent.jobs, vec![job.clone()]);
    }
}

#[test]
fn auto_loaded_agent_jobs_become_tabs() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let jobs = vec![
        sample_agent_job("agent-1", git_centola_types::AgentJobState::Running),
        sample_agent_job(
            "agent-2",
            git_centola_types::AgentJobState::Paused {
                reason: "stopped".to_owned(),
                commits: Vec::new(),
            },
        ),
    ];

    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentSessions { sessions: jobs },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderJobList { repo }),
            repo: Some(repo),
            kind: CommandKind::ListAgentSessions,
            label: None,
        }),
    );

    assert_eq!(app.coder.sessions.len(), 2);
    assert_eq!(app.coder.session_order().len(), 2);
}

#[test]
fn coder_job_list_failure_is_reported_instead_of_being_swallowed() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let request_id = RequestId(9);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::CoderJobList { repo }),
            repo: Some(repo),
            kind: CommandKind::ListAgentSessions,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id,
            command: CommandKind::ListAgentSessions,
            error: git_centola_types::ErrorPayload::new(
                "agent_failed",
                "could not list coder jobs",
                "",
            ),
        })
        .expect("queue failure");
    app.drain_events(&egui::Context::default());
    assert!(app.coder.notice.is_error());
    assert_eq!(app.coder.notice.text(), "could not list coder jobs");
}

#[test]
fn closed_coder_jobs_stay_closed_when_the_job_list_reloads() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let key = app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Paused {
                reason: "stopped".to_owned(),
                commits: Vec::new(),
            },
        )),
    );
    app.close_coder_session(app.coder.index_of_key(key).expect("session"));
    assert!(app.coder.sessions.is_empty());

    let jobs = vec![
        sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Paused {
                reason: "stopped".to_owned(),
                commits: Vec::new(),
            },
        ),
        sample_agent_job("agent-2", git_centola_types::AgentJobState::Running),
    ];

    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentSessions { sessions: jobs },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderJobList { repo }),
            repo: Some(repo),
            kind: CommandKind::ListAgentSessions,
            label: None,
        }),
    );

    assert_eq!(app.coder.sessions.len(), 1);
    let agent = app.coder.sessions[0].coder.as_ref().expect("agent state");
    assert_eq!(agent.jobs[0].id, "agent-2");
}

#[test]
fn discarding_an_agent_job_closes_its_tab() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let key = app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Paused {
                reason: "stopped".to_owned(),
                commits: Vec::new(),
            },
        )),
    );

    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentDiscarded { discarded: true },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(repo),
            kind: CommandKind::DiscardAgent,
            label: None,
        }),
    );

    assert!(app.coder.sessions.is_empty());
}

#[test]
fn merging_a_coder_session_keeps_the_tab_open() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let key = app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Done {
                commits: Vec::new(),
            },
        )),
    );

    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentMerged { merged: true },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(repo),
            kind: CommandKind::RebaseAndMergeAgent,
            label: None,
        }),
    );

    assert_eq!(app.coder.sessions.len(), 1, "merged session stays open");
    let agent = app.coder.sessions[0].coder.as_ref().expect("coder state");
    assert!(
        agent.jobs.iter().any(|job| job.id == "agent-1"),
        "merged job stays listed"
    );
}

#[test]
fn merging_a_coder_session_refreshes_its_conversation_transcript() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let key = app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Done {
                commits: Vec::new(),
            },
        )),
    );

    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::AgentMerged { merged: true },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(repo),
            kind: CommandKind::RebaseAndMergeAgent,
            label: None,
        }),
    );

    let mut saw_history = false;
    let mut saw_status = false;
    while let Ok(envelope) = commands.try_recv() {
        match envelope.command {
            Command::AgentHistory { job_id, .. } if job_id == "agent-1" => saw_history = true,
            Command::AgentStatus { job_id, .. } if job_id == "agent-1" => saw_status = true,
            _ => {}
        }
    }
    assert!(
        saw_history,
        "merging must fetch the transcript that carries the merge note"
    );
    assert!(saw_status, "merging must refresh the job status");
}

#[test]
fn closing_a_running_implementation_tab_pauses_its_job() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    app.coder.add_coder_session(repo, None);
    let job = sample_agent_job("agent-1", git_centola_types::AgentJobState::Running);
    if let Some(agent) = app.coder.sessions[0].coder.as_mut() {
        agent.jobs = vec![job];
        agent.selected = Some("agent-1".to_owned());
    }

    app.close_coder_session(0);

    assert_eq!(
        commands.try_recv().expect("pause command").command,
        Command::PauseAgent {
            repo,
            job_id: "agent-1".to_owned(),
        }
    );
    assert!(app.coder.sessions.is_empty());
}

#[test]
fn restoring_sessions_requests_the_unified_saved_list() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);

    app.handle_reviewer_response(
        &egui::Context::default(),
        AgentWindowResponse {
            refresh_sessions: true,
            sessions_repo: Some(repo),
            ..Default::default()
        },
    );

    assert_eq!(
        commands.try_recv().expect("saved list command").command,
        Command::ListSavedSessions { repo }
    );
}

#[test]
fn coder_session_list_fills_the_restore_dialog() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    app.coder.saved_repo = Some(repo);
    let job = sample_agent_job(
        "agent-1",
        git_centola_types::AgentJobState::Done {
            commits: Vec::new(),
        },
    );

    let summary = git_centola_types::SessionSummary {
        id: job.id.clone(),
        kind: git_centola_types::SessionKind::Coder,
        title: if job.title.is_empty() {
            job.id.clone()
        } else {
            job.title.clone()
        },
        state: git_centola_types::SessionState::Done,
        updated_at: 1,
        review: None,
        coder: Some(job.clone()),
        auditor: None,
    };
    app.route_review_event(
        &Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::SavedSessions {
                sessions: vec![summary.clone()],
            },
        },
        Some(PendingRequest {
            target: Some(PendingTarget::SavedSessions {
                repo,
                kind: AgentWindowKind::Coder,
            }),
            repo: Some(repo),
            kind: CommandKind::ListSavedSessions,
            label: None,
        }),
    );

    assert_eq!(app.coder.saved_sessions, vec![summary]);
}

#[test]
fn restored_agent_sessions_keep_their_order_and_do_not_open_the_window() {
    use git_centola_types as T;

    let mut workspace = Workspace::default();
    let repo = repo("/tmp/repo", 7);
    let index = workspace.open_repo(repo.clone());
    workspace.set_active(index);
    let (mut app, _commands) = app_with_workspace(workspace);

    let view = |id: &str| T::ReviewSessionView {
        session: T::ReviewSession {
            id: id.to_owned(),
            iid: 7,
            title: "Fix the thing".to_owned(),
            state: T::ReviewJobState::Paused,
            updated_at: 1,
            provider_id: None,
            comment_count: 0,
            batch_index: 0,
            batch_total: 1,
            llm_duration_ms: 0,
            forge: T::ForgeKind::GitLab,
            commit: None,
            compare: None,
        },
        changes: sample_changes(7),
        job: sample_job(id),
    };
    let restore_target = |id: &str, position: usize, active: bool| PendingRequest {
        target: Some(PendingTarget::ReviewerRestore {
            repo: repo.id,
            repo_path: repo.path.clone(),
            session_id: id.to_owned(),
            position,
            selected_file: 0,
            panel: ReviewerPanelTab::Diff,
            show_hidden_comments: false,
            active,
        }),
        repo: Some(repo.id),
        kind: CommandKind::LoadReviewSession,
        label: None,
    };
    app.reviewer_restore = vec![
        Some(PersistedAgentSession {
            repo_path: repo.path.clone(),
            session_id: "second".to_owned(),
            selected_file: 0,
            panel: ReviewerPanelTab::Diff,
            show_hidden_comments: false,
        }),
        Some(PersistedAgentSession {
            repo_path: repo.path.clone(),
            session_id: "first".to_owned(),
            selected_file: 0,
            panel: ReviewerPanelTab::Diff,
            show_hidden_comments: false,
        }),
    ];
    app.reviewer_restore_active = Some(1);

    for (id, position, active) in [("second", 1, false), ("first", 0, true)] {
        app.route_review_event(
            &Event::CommandCompleted {
                request_id: RequestId(1),
                result: T::CommandResult::ReviewSessionLoaded { view: view(id) },
            },
            Some(restore_target(id, position, active)),
        );
    }

    let ids: Vec<_> = app
        .reviewer
        .sessions
        .iter()
        .map(|session| session.job_id().expect("job id"))
        .collect();
    assert_eq!(ids, ["first", "second"]);
    assert_eq!(
        app.reviewer
            .active
            .and_then(|index| app.reviewer.sessions.get(index))
            .and_then(|session| session.job_id()),
        Some("first")
    );
    assert!(!app.reviewer.open);
    assert_eq!(
        app.reviewer.sessions[0].repo_path,
        PathBuf::from("/tmp/repo")
    );
}

#[test]
fn reviewer_restore_failure_keeps_the_entry_and_reports_the_error() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    let repo_path = PathBuf::from("/tmp/repo");
    let request_id = RequestId(11);
    app.reviewer_restore = vec![None];
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::ReviewerRestore {
                repo,
                repo_path: repo_path.clone(),
                session_id: "lost-session".to_owned(),
                position: 0,
                selected_file: 2,
                panel: ReviewerPanelTab::Conversation,
                show_hidden_comments: true,
                active: true,
            }),
            repo: Some(repo),
            kind: CommandKind::LoadReviewSession,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id,
            command: CommandKind::LoadReviewSession,
            error: git_centola_types::ErrorPayload::new(
                "session_missing",
                "session file is missing",
                "",
            ),
        })
        .expect("queue failure");
    app.drain_events(&egui::Context::default());
    assert!(app.reviewer.notice.is_error());
    assert_eq!(app.reviewer.notice.text(), "session file is missing");
    let restored = app.reviewer_restore[0]
        .as_ref()
        .expect("restore entry kept");
    assert_eq!(restored.repo_path, repo_path);
    assert_eq!(restored.session_id, "lost-session");
    assert_eq!(restored.selected_file, 2);
    assert!(restored.show_hidden_comments);
    assert_eq!(app.reviewer_restore_active, Some(0));
}

#[test]
fn branch_row_opens_a_context_menu_on_right_click() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.refs = vec![
        ref_info("main", "refs/heads/main", RefKind::Branch),
        ref_info("feature", "refs/heads/feature", RefKind::Branch),
    ];

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
    harness.run();

    harness.get_by_label("main").click_secondary();
    harness.run();

    assert!(harness.query_by_label("Copy branch name").is_some());
    assert!(harness.query_by_label("Rebase onto this branch").is_some());
    assert!(harness.query_by_label("Interactive rebase…").is_some());
}

#[test]
fn double_clicking_a_branch_row_checks_it_out() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.refs = vec![ref_info("main", "refs/heads/main", RefKind::Branch)];

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
    harness.run();

    let row = harness.get_by_label("main");
    row.click();
    row.click();
    harness.run();

    assert_eq!(
        commands.try_recv().expect("checkout command").command,
        Command::CheckoutBranch {
            repo: RepoId(7),
            name: "main".to_owned(),
            remote: false,
            update: false,
        }
    );
}

#[test]
fn double_clicking_a_remote_branch_row_checks_it_out_and_updates_it() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.refs = vec![ref_info(
        "origin/feature",
        "refs/remotes/origin/feature",
        RefKind::RemoteBranch,
    )];

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .with_step_dt(0.05)
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
    harness.run();

    let row = harness.get_by_label("origin/feature");
    row.click();
    row.click();
    harness.run();

    assert_eq!(
        commands.try_recv().expect("checkout command").command,
        Command::CheckoutBranch {
            repo: RepoId(7),
            name: "origin/feature".to_owned(),
            remote: true,
            update: true,
        }
    );
}

#[test]
fn branch_rows_highlight_on_hover() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.refs = vec![ref_info("main", "refs/heads/main", RefKind::Branch)];

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
    harness.run();

    let center = harness.get_by_label("main").rect().center();
    assert!(!has_hover_highlight(&harness, center));
    harness.hover_at(center);
    harness.run();

    assert!(
        has_hover_highlight(&harness, center),
        "hovered branch row did not paint its highlight"
    );
}

#[test]
fn branches_search_filters_rows_by_name() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.refs = vec![
        ref_info("main", "refs/heads/main", RefKind::Branch),
        ref_info("feature/login", "refs/heads/feature/login", RefKind::Branch),
        ref_info(
            "origin/main",
            "refs/remotes/origin/main",
            RefKind::RemoteBranch,
        ),
    ];
    app.state.branch_search = "FEATURE".to_owned();

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
    harness.run();

    assert!(harness.query_by_label("feature/login").is_some());
    assert!(harness.query_by_label("main").is_none());
    assert!(harness.query_by_label("origin/main").is_none());
}

#[test]
fn branches_search_reports_no_matches() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.refs = vec![ref_info("main", "refs/heads/main", RefKind::Branch)];
    app.state.branch_search = "missing".to_owned();

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
    harness.run();

    assert!(harness.query_by_label("main").is_none());
    assert!(
        harness
            .query_by_label("No branches match the search.")
            .is_some()
    );
}

#[test]
fn long_branch_name_keeps_the_context_menu_header_on_one_line() {
    use egui_kittest::{Harness, kittest::Queryable};

    let name = "feature/a-very-long-branch-name-that-must-not-wrap-the-context-menu-header";
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.refs = vec![ref_info(
        name,
        "refs/heads/feature/a-very-long-branch-name-that-must-not-wrap-the-context-menu-header",
        RefKind::Branch,
    )];

    let mut harness = Harness::builder()
        .with_size([800.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.branches_panel(ui), app);
    harness.run();

    harness.get_by_label(name).click_secondary();
    harness.run();

    let header_label = format!("Branch {name}");
    let header = harness.get_by_label(&header_label);
    let rect = header.rect();
    assert!(
        rect.height() <= 24.0,
        "header wrapped to {}px",
        rect.height()
    );
    assert!(
        rect.width() <= theme::MENU_WIDTH + 1.0,
        "header widened the menu to {}px",
        rect.width()
    );
}

#[test]
fn tag_row_opens_a_context_menu_on_right_click() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.refs = vec![
        ref_info("v1.0", "refs/tags/v1.0", RefKind::Tag),
        ref_info("v2.0", "refs/tags/v2.0", RefKind::Tag),
    ];

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.tags_panel(ui), app);
    harness.run();

    harness.get_by_label("v1.0").click_secondary();
    harness.run();

    assert!(harness.query_by_label("Copy tag name").is_some());
    assert!(harness.query_by_label("Rebase onto this tag").is_some());
    assert!(harness.query_by_label("Interactive rebase…").is_some());
}

#[test]
fn tag_rows_highlight_on_hover() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.refs = vec![ref_info("v1.0", "refs/tags/v1.0", RefKind::Tag)];

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.tags_panel(ui), app);
    harness.run();

    let center = harness.get_by_label("v1.0").rect().center();
    assert!(!has_hover_highlight(&harness, center));
    harness.hover_at(center);
    harness.run();

    assert!(
        has_hover_highlight(&harness, center),
        "hovered tag row did not paint its highlight"
    );
}

#[test]
fn tags_search_filters_rows_by_name() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.refs = vec![
        ref_info("v1.0", "refs/tags/v1.0", RefKind::Tag),
        ref_info("v1.2", "refs/tags/v1.2", RefKind::Tag),
        ref_info("release-2026", "refs/tags/release-2026", RefKind::Tag),
    ];
    app.state.tag_search = "V1".to_owned();

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.tags_panel(ui), app);
    harness.run();

    assert!(harness.query_by_label("v1.0").is_some());
    assert!(harness.query_by_label("v1.2").is_some());
    assert!(harness.query_by_label("release-2026").is_none());
}

#[test]
fn tags_search_reports_no_matches() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.refs = vec![ref_info("v1.0", "refs/tags/v1.0", RefKind::Tag)];
    app.state.tag_search = "missing".to_owned();

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.tags_panel(ui), app);
    harness.run();

    assert!(harness.query_by_label("v1.0").is_none());
    assert!(
        harness
            .query_by_label("No tags match the search.")
            .is_some()
    );
}

#[test]
fn submodule_row_opens_a_context_menu_on_right_click() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.submodules = vec![git_centola_types::SubmoduleInfo {
        path: "vendor/lib".to_owned(),
        id: "0123456789abcdef".to_owned(),
        state: git_centola_types::SubmoduleState::Current,
        describe: None,
    }];

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.submodules_panel(ui), app);
    harness.run();

    harness.get_by_label("vendor/lib").click_secondary();
    harness.run();

    assert!(harness.query_by_label("Update").is_some());
}

#[test]
fn submodule_context_update_checks_out_the_recorded_commit() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.submodules = vec![git_centola_types::SubmoduleInfo {
        path: "vendor/lib".to_owned(),
        id: "0123456789abcdef".to_owned(),
        state: git_centola_types::SubmoduleState::Modified,
        describe: None,
    }];

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.submodules_panel(ui), app);
    harness.run();

    harness.get_by_label("vendor/lib").click_secondary();
    harness.run();
    harness.get_by_label("Update").click();
    harness.run();

    assert_eq!(
        commands.try_recv().expect("update command").command,
        Command::UpdateSubmodule {
            repo: RepoId(7),
            path: Some("vendor/lib".to_owned()),
            remote: false,
            init: true,
        }
    );
}

#[test]
fn submodule_update_all_checks_out_recorded_commits() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.submodules = vec![git_centola_types::SubmoduleInfo {
        path: "vendor/lib".to_owned(),
        id: "0123456789abcdef".to_owned(),
        state: git_centola_types::SubmoduleState::Modified,
        describe: None,
    }];

    let mut harness = Harness::builder()
        .with_size([320.0, 240.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.submodules_panel(ui), app);
    harness.run();

    harness.get_by_label("Update all").click();
    harness.run();

    assert_eq!(
        commands.try_recv().expect("update command").command,
        Command::UpdateSubmodule {
            repo: RepoId(7),
            path: None,
            remote: false,
            init: true,
        }
    );
}

fn explorer_worktree(path: &str, branch: &str) -> WorktreeInfo {
    WorktreeInfo {
        path: PathBuf::from(path),
        head: Some("0123456789abcdef".to_owned()),
        branch: Some(branch.to_owned()),
        bare: false,
        detached: false,
        locked: None,
        prunable: None,
    }
}

/// Open a worktree editor tab on `worktree` without loading its contents.
fn open_editor_file(app: &mut CentolaApp, worktree: &str, path: &str) -> crate::editor::EditorKey {
    let key = app.editor.alloc_key();
    app.editor.open(
        key,
        RepoId(7),
        PathBuf::from(worktree),
        path.to_owned(),
        crate::editor::EditorSource::Worktree,
    );
    key
}

#[test]
fn worktree_tree_panel_shows_the_root_node_and_loads_children() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/wt", 7));
    app.state.worktrees = vec![
        explorer_worktree("/tmp/wt", "feature"),
        explorer_worktree("/tmp/other", "main"),
    ];
    open_editor_file(&mut app, "/tmp/wt", "src/main.rs");
    app.state.explorer.listings.insert(
        (PathBuf::from("/tmp/wt"), "src".to_owned()),
        vec![git_centola_types::FileNodeInfo {
            path: "src/main.rs".to_owned(),
            name: "main.rs".to_owned(),
            is_dir: false,
        }],
    );
    app.state.explorer.listings.insert(
        (PathBuf::from("/tmp/wt"), String::new()),
        vec![git_centola_types::FileNodeInfo {
            path: "src".to_owned(),
            name: "src".to_owned(),
            is_dir: true,
        }],
    );
    app.state
        .explorer
        .expanded
        .insert((PathBuf::from("/tmp/wt"), "src".to_owned()));

    let mut harness = Harness::builder()
        .with_size([320.0, 480.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.worktree_tree_panel(ui), app);
    harness.run();

    assert!(
        harness.query_by_label("folder /tmp/wt").is_some(),
        "the root node is always present and expanded"
    );
    assert!(harness.query_by_label("folder src").is_some());
    assert!(harness.query_by_label("file src/main.rs").is_some());
    assert!(harness.query_by_label("New file").is_none());
    assert!(harness.query_by_label("New folder").is_none());
    assert!(harness.query_by_label("Refresh").is_none());
    assert!(commands.try_recv().is_err(), "listing is already cached");
}

#[test]
fn worktree_root_menu_creates_entries_at_the_root() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/wt", 7));
    app.state.worktrees = vec![explorer_worktree("/tmp/wt", "feature")];
    open_editor_file(&mut app, "/tmp/wt", "README.md");
    app.state
        .explorer
        .listings
        .insert((PathBuf::from("/tmp/wt"), String::new()), Vec::new());
    let mut harness = Harness::builder()
        .with_size([320.0, 480.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.worktree_tree_panel(ui), app);
    harness.run();

    harness.get_by_label("folder /tmp/wt").click_secondary();
    harness.run();
    assert!(harness.query_by_label("New file…").is_some());
    assert!(harness.query_by_label("New folder…").is_some());
    harness.get_by_label("New file…").click();
    harness.run();
    assert!(harness.state().dialogs.prompt.open);
    assert!(matches!(
        harness.state().dialogs.prompt.intent,
        Some(PromptIntent::CreateExplorerEntry {
            ref parent,
            is_dir: false,
            ..
        }) if parent.is_empty()
    ));
}

#[test]
fn worktree_tree_panel_requests_expanded_directories_and_opens_files() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/wt", 7));
    app.state.worktrees = vec![explorer_worktree("/tmp/wt", "feature")];
    open_editor_file(&mut app, "/tmp/wt", "src/main.rs");
    app.state.explorer.listings.insert(
        (PathBuf::from("/tmp/wt"), String::new()),
        vec![
            git_centola_types::FileNodeInfo {
                path: "src".to_owned(),
                name: "src".to_owned(),
                is_dir: true,
            },
            git_centola_types::FileNodeInfo {
                path: "README.md".to_owned(),
                name: "README.md".to_owned(),
                is_dir: false,
            },
        ],
    );

    let mut harness = Harness::builder()
        .with_size([320.0, 480.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.worktree_tree_panel(ui), app);
    harness.run();

    harness.get_by_label("folder src").click();
    harness.run();
    assert!(matches!(
        commands.try_recv().expect("list command").command,
        Command::ListDirectory { path, .. } if path == "src"
    ));

    harness.get_by_label("file README.md").click();
    harness.run();
    assert!(matches!(
        commands.try_recv().expect("file command").command,
        Command::FileContents { ref path, .. } if path == "README.md"
    ));
}

#[test]
fn explorer_mutations_clear_the_parent_listing_and_update_editor_paths() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/wt"));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/wt", 7));
    let worktree = PathBuf::from("/tmp/wt");
    app.state.explorer.listings.insert(
        (worktree.clone(), "src".to_owned()),
        vec![git_centola_types::FileNodeInfo {
            path: "src/main.rs".to_owned(),
            name: "main.rs".to_owned(),
            is_dir: false,
        }],
    );
    app.state
        .explorer
        .expanded
        .insert((worktree.clone(), "src".to_owned()));

    app.rename_explorer_path(&worktree, "src", "lib");
    assert!(
        app.state
            .explorer
            .listings
            .contains_key(&(worktree.clone(), "lib".to_owned()))
    );
    assert!(
        app.state
            .explorer
            .expanded
            .contains(&(worktree.clone(), "lib".to_owned()))
    );

    app.forget_explorer_path(&worktree, "lib");
    assert!(app.state.explorer.listings.is_empty());
    assert!(app.state.explorer.expanded.is_empty());
}

#[test]
fn sidebar_editor_item_opens_the_editor_page_without_a_worktree_sidebar() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/wt"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/wt", 7));
    app.state.worktrees = vec![
        explorer_worktree("/tmp/wt", "feature"),
        explorer_worktree("/tmp/other", "main"),
    ];
    let mut harness = Harness::builder()
        .with_size([240.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();
    assert_eq!(harness.state().page, AppPage::History);

    harness.get_by_label("Editor").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::Editor);
    assert_eq!(
        harness.state().active_editor_worktree(),
        None,
        "no file is open, so the Editor sidebar shows no worktree"
    );
    assert!(
        commands.try_recv().is_err(),
        "opening the page must not load the root listing before it renders"
    );
}

#[test]
fn opening_a_worktree_file_reveals_its_worktree_in_the_left_panel() {
    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/wt", 7));
    workspace.open_repo(repo("/tmp/other", 8));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/wt", 7));
    app.state.worktrees = vec![
        explorer_worktree("/tmp/wt", "feature"),
        explorer_worktree("/tmp/other", "main"),
    ];
    app.page = AppPage::History;
    app.open_worktree_file("src/app/main.rs".to_owned());
    assert_eq!(app.page, AppPage::Editor);
    assert_eq!(app.active_editor_worktree(), Some(PathBuf::from("/tmp/wt")));
    assert!(
        app.state
            .explorer
            .expanded
            .contains(&(PathBuf::from("/tmp/wt"), "src".to_owned()))
    );
    assert!(
        app.state
            .explorer
            .expanded
            .contains(&(PathBuf::from("/tmp/wt"), "src/app".to_owned()))
    );
    let mut listed = Vec::new();
    while let Ok(envelope) = commands.try_recv() {
        if let Command::ListDirectory { path, .. } = envelope.command {
            listed.push(path);
        }
    }
    assert!(
        listed.is_empty(),
        "opening a file must not queue directory listings: {listed:?}"
    );
}

#[test]
fn editor_title_bar_refresh_reloads_the_active_worktree() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/wt", 7));
    app.state.worktrees = vec![explorer_worktree("/tmp/wt", "feature")];
    open_editor_file(&mut app, "/tmp/wt", "src/main.rs");
    app.page = AppPage::Editor;
    app.state
        .explorer
        .listings
        .insert((PathBuf::from("/tmp/wt"), String::new()), Vec::new());
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    harness.get_by_label("Refresh").click();
    harness.run();
    assert!(
        !harness
            .state()
            .state
            .explorer
            .listings
            .contains_key(&(PathBuf::from("/tmp/wt"), String::new()))
    );
    assert!(matches!(
        commands.try_recv().expect("refresh root").command,
        Command::ListDirectory { path, .. } if path.is_empty()
    ));
}

#[test]
fn editor_title_tabs_only_show_file_tabs() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/wt", 7));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/wt", 7));
    app.state.worktrees = vec![
        explorer_worktree("/tmp/wt", "feature"),
        explorer_worktree("/tmp/other", "main"),
    ];
    open_editor_file(&mut app, "/tmp/wt", "src/main.rs");
    open_editor_file(&mut app, "/tmp/other", "src/lib.rs");
    app.page = AppPage::Editor;
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    assert!(harness.query_by_label("main.rs").is_some());
    assert!(harness.query_by_label("lib.rs").is_some());
    assert!(
        harness.query_by_label("feature").is_none(),
        "worktrees must not get tabs"
    );
    assert!(
        harness.query_by_label("main").is_none(),
        "worktrees must not get tabs"
    );
}

#[test]
fn closing_a_file_tab_hides_the_tree_sidebar_when_no_file_remains() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/wt", 7));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/wt", 7));
    app.state.worktrees = vec![explorer_worktree("/tmp/wt", "feature")];
    let key = open_editor_file(&mut app, "/tmp/wt", "src/main.rs");
    app.state
        .explorer
        .listings
        .insert((PathBuf::from("/tmp/wt"), String::new()), Vec::new());
    app.page = AppPage::Editor;
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                egui::CentralPanel::default().show(ui, |ui| app.page_content(ui));
            },
            app,
        );
    harness.run();
    assert!(
        harness.query_by_label("folder /tmp/wt").is_some(),
        "the tree sidebar shows the active file's worktree"
    );

    harness.state_mut().close_editor_tab(key);
    harness.run();
    assert!(
        harness.query_by_label("folder /tmp/wt").is_none(),
        "closing the last file must close the tree sidebar"
    );
    assert!(harness.query_by_label("No file open").is_some());
}

#[test]
fn editor_tree_sidebar_follows_the_active_file_worktree() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/wt", 7));
    workspace.open_repo(repo("/tmp/other", 8));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/wt", 7));
    app.state.worktrees = vec![
        explorer_worktree("/tmp/wt", "feature"),
        explorer_worktree("/tmp/other", "main"),
    ];
    let main = open_editor_file(&mut app, "/tmp/wt", "src/main.rs");
    open_editor_file(&mut app, "/tmp/other", "src/lib.rs");
    app.state
        .explorer
        .listings
        .insert((PathBuf::from("/tmp/other"), String::new()), Vec::new());
    app.state
        .explorer
        .listings
        .insert((PathBuf::from("/tmp/wt"), String::new()), Vec::new());
    app.page = AppPage::Editor;
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                egui::CentralPanel::default().show(ui, |ui| app.page_content(ui));
            },
            app,
        );
    harness.run();
    assert!(harness.query_by_label("folder /tmp/other").is_some());
    assert!(harness.query_by_label("folder /tmp/wt").is_none());

    harness.state_mut().editor.focus(main);
    harness.run();
    assert!(harness.query_by_label("folder /tmp/wt").is_some());
    assert!(
        harness.query_by_label("folder /tmp/other").is_none(),
        "only the active file's worktree is shown"
    );
}

#[test]
fn worktree_row_opens_a_context_menu_on_right_click() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.worktrees = vec![WorktreeInfo {
        path: PathBuf::from("/tmp/wt"),
        head: Some("0123456789abcdef".to_owned()),
        branch: Some("feature".to_owned()),
        bare: false,
        detached: false,
        locked: None,
        prunable: None,
    }];

    let mut harness = Harness::builder()
        .with_size([600.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.worktrees_panel(ui), app);
    harness.run();

    harness.get_by_label("/tmp/wt").click_secondary();
    harness.run();

    assert!(harness.query_by_label("Open").is_some());
    assert!(harness.query_by_label("Open in explorer").is_none());
    assert!(harness.query_by_label("Copy path").is_some());
    assert!(harness.query_by_label("Remove").is_some());
    assert!(harness.query_by_label("Force remove").is_none());
}

#[test]
fn terminal_panel_uses_the_tab_repository_without_a_worktree_selector() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    let index = workspace.open_repo(repo("/tmp/wt-one", 1));
    workspace.tabs_mut()[index]
        .terminal_failed
        .insert(PathBuf::from("/tmp/wt-one"));
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.worktrees = vec![WorktreeInfo {
        path: PathBuf::from("/tmp/wt-two"),
        head: Some("0123456789abcdef".to_owned()),
        branch: Some("feature".to_owned()),
        bare: false,
        detached: false,
        locked: None,
        prunable: None,
    }];

    let mut harness = Harness::builder()
        .with_size([600.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| app.terminal_panel(ui, index),
            app,
        );
    harness.run();

    assert!(harness.query_by_label("Select worktree").is_none());
    assert!(harness.query_by_label("/tmp/wt-one").is_none());
    assert!(harness.query_by_label("/tmp/wt-two").is_none());
    assert!(
        harness
            .query_by_label("Unable to start a terminal for this repository.")
            .is_some()
    );
}

#[test]
fn closing_the_terminal_releases_its_tab() {
    let mut workspace = Workspace::default();
    let index = workspace.open_repo(repo("/tmp/wt-one", 1));
    workspace.reveal_terminal(index);
    let (mut app, _commands) = app_with_workspace(workspace);

    assert!(app.terminal_open());

    app.close_terminal_at(index);

    assert!(!app.terminal_open());
    assert!(app.workspace.tabs()[index].terminals.is_empty());
    assert!(app.workspace.tabs()[index].active_terminal.is_none());
}

#[test]
fn clicking_the_top_bar_closes_the_terminal() {
    use egui_kittest::Harness;

    let mut workspace = Workspace::default();
    let index = workspace.open_repo(repo("/tmp/wt-one", 1));
    workspace.reveal_terminal(index);
    let (app, _commands) = app_with_workspace(workspace);

    let mut harness = Harness::builder()
        .with_size([800.0, 80.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (CentolaApp, Option<egui::Rect>)| {
                state.1 = Some(ui.max_rect());
                state.0.toolbar(ui);
            },
            (app, None),
        );
    harness.run();

    let bar = harness.state().1.expect("toolbar rect");
    let pos = bar.left_top() + egui::vec2(1.0, 1.0);
    harness.hover_at(pos);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();

    assert!(!harness.state().0.terminal_open());
}

#[test]
fn opening_the_commit_window_keeps_the_terminal_open() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    let index = workspace.open_repo(repo("/tmp/wt-one", 1));
    workspace.reveal_terminal(index);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/wt-one", 1));

    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    harness.get_by_label("Commit").click();
    harness.run();

    assert!(harness.state().dialogs.commit.open);
    assert!(harness.state().terminal_open());
}

#[test]
fn terminal_panel_has_no_tab() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    let index = workspace.open_repo(repo("/tmp/wt-one", 1));
    workspace.reveal_terminal(index);
    workspace.tabs_mut()[index]
        .terminal_failed
        .insert(PathBuf::from("/tmp/wt-one"));
    let (app, _commands) = app_with_workspace(workspace);

    let mut harness = Harness::builder()
        .with_size([800.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.repo_content(ui), app);
    harness.run();

    assert!(harness.query_by_label("💻 Terminal").is_none());
    assert!(
        harness
            .query_by_label("Unable to start a terminal for this repository.")
            .is_some()
    );
    assert!(harness.state().terminal_open());
}

fn sidebar_scroll(app: &CentolaApp) -> Option<f32> {
    app.workspace
        .tabs()
        .first()?
        .dock
        .main_surface()
        .iter()
        .find_map(|node| match node {
            egui_dock::Node::Leaf(leaf) if leaf.tabs.contains(&PanelKind::Branches) => {
                Some(leaf.scroll)
            }
            _ => None,
        })
}

fn sidebar_tab_rect(app: &CentolaApp) -> Option<egui::Rect> {
    app.workspace
        .tabs()
        .first()?
        .dock
        .main_surface()
        .iter()
        .find_map(|node| match node {
            egui_dock::Node::Leaf(leaf) if leaf.tabs.contains(&PanelKind::Branches) => {
                Some(leaf.rect)
            }
            _ => None,
        })
}

#[test]
fn sidebar_arrows_sit_outside_the_tab_area() {
    let leaf = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(300.0, 200.0));
    let (inner, left, right) = controls::tab_arrow_rects(leaf, 30.0, 0.0, 22.0, 23.0, 30.0);

    assert!(left.right() <= inner.left(), "left arrow overlaps the tabs");
    assert!(
        right.left() >= inner.right(),
        "right arrow overlaps the tabs"
    );
    assert!(left.min.x >= leaf.min.x && left.max.x <= leaf.max.x);
    assert!(right.min.x >= leaf.min.x && right.max.x <= leaf.max.x);
}

#[test]
fn sidebar_tabs_scroll_with_arrows_instead_of_a_scroll_bar() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/wt-one", 1));
    let (app, _commands) = app_with_workspace(workspace);
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.repo_content(ui), app);
    harness.run();

    harness.get_by_label("Scroll sidebar tabs right").click();
    harness.run();

    assert!(
        sidebar_scroll(harness.state()).is_some_and(|scroll| scroll < 0.0),
        "the sidebar right arrow did not scroll the panel tabs"
    );

    let leaf = sidebar_tab_rect(harness.state()).expect("sidebar tab bar");
    let gutter = crate::workspace::SIDEBAR_TAB_GUTTER as f32;
    let left = harness.get_by_label("Scroll sidebar tabs left").rect();
    let right = harness.get_by_label("Scroll sidebar tabs right").rect();
    assert!(
        left.right() <= leaf.min.x + gutter,
        "left arrow covers a tab: {left:?}"
    );
    assert!(
        right.left() >= leaf.max.x - gutter,
        "right arrow covers a tab: {right:?}"
    );
}

fn ref_info(name: &str, full_name: &str, kind: RefKind) -> git_centola_types::RefInfo {
    git_centola_types::RefInfo {
        name: name.to_owned(),
        full_name: full_name.to_owned(),
        target: "0123456789abcdef".to_owned(),
        kind,
    }
}

fn has_hover_highlight(harness: &egui_kittest::Harness<'_, CentolaApp>, pos: egui::Pos2) -> bool {
    let fill = harness
        .ctx
        .style_of(harness.ctx.theme())
        .visuals
        .widgets
        .hovered
        .weak_bg_fill;
    harness.output().shapes.iter().any(|clipped| {
        matches!(
            &clipped.shape,
            egui::Shape::Rect(rect) if rect.fill == fill && rect.rect.contains(pos)
        )
    })
}

#[test]
fn commit_file_numbers_use_green_and_red() {
    let job = change_count_job(
        "src/main.rs",
        ChangeCounts {
            additions: 3,
            deletions: 1,
            binary: false,
        },
        crate::widgets::diff::ChangeCountWidths {
            additions: 1,
            numbers: 5,
        },
        &egui::FontId::monospace(12.0),
        egui::Color32::WHITE,
        egui::Color32::GREEN,
        egui::Color32::RED,
    );
    let added = egui::Color32::GREEN;
    let deleted = egui::Color32::RED;
    let sections: Vec<(&str, egui::Color32)> = job
        .sections
        .iter()
        .map(|section| {
            (
                &job.text[section.byte_range.start.0..section.byte_range.end.0],
                section.format.color,
            )
        })
        .collect();
    assert_eq!(sections[0], ("+3", added));
    assert_eq!(sections[2], ("-1", deleted));
}
#[test]
fn refresh_bursts_are_coalesced() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(git_centola_types::RepoInfo {
        id: RepoId(1),
        path: std::path::PathBuf::from("/tmp/repo"),
        git_dir: std::path::PathBuf::from("/tmp/repo/.git"),
        name: "repo".to_owned(),
    });

    app.refresh();
    let mut sent = 0;
    while commands.try_recv().is_ok() {
        sent += 1;
    }
    assert_eq!(sent, 10, "initial refresh sends one batch");

    app.refresh();
    assert!(
        commands.try_recv().is_err(),
        "a refresh inside the debounce window must be coalesced"
    );
    assert!(app.refresh_pending);
}

#[test]
fn manual_refresh_fetches_all_remote_branches() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = git_centola_types::RepoInfo {
        id: RepoId(1),
        path: std::path::PathBuf::from("/tmp/repo"),
        git_dir: std::path::PathBuf::from("/tmp/repo/.git"),
        name: "repo".to_owned(),
    };
    app.state.repo = Some(repo.clone());

    app.fetch_and_refresh();

    let mut fetched = false;
    while let Ok(request) = commands.try_recv() {
        if let Command::Fetch { repo: fetched_repo } = request.command
            && fetched_repo == repo.id
        {
            fetched = true;
        }
    }
    assert!(fetched, "manual refresh fetches every remote");
}

#[test]
fn checkout_action_reports_in_flight_feedback() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_graph_action(
        GraphAction::Checkout("feature/login".to_owned()),
        &egui::Context::default(),
    );

    assert_eq!(
        app.in_flight_action().as_deref(),
        Some("checking out feature/login")
    );
    assert!(matches!(
        commands.try_recv().expect("checkout command").command,
        Command::CheckoutBranch { name, .. } if name == "feature/login"
    ));

    let request_id = *app.pending.keys().next().expect("pending checkout");
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::BranchCheckedOut {
                branch: "feature/login".to_owned(),
                auto_stashed: false,
                reapply_warning: None,
            },
        })
        .expect("queue checkout completion");
    app.drain_events(&egui::Context::default());

    assert!(app.in_flight_action().is_none());
}

#[test]
fn copy_comment_action_reads_and_copies_the_full_message() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_graph_action(
        GraphAction::CopyComment("abc123".to_owned()),
        &egui::Context::default(),
    );

    assert!(matches!(
        commands.try_recv().expect("read commit message").command,
        Command::ReadCommitMessage { id, .. } if id == "abc123"
    ));

    let request_id = *app.pending.keys().next().expect("pending copy");
    let context = egui::Context::default();
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::CommitMessageRead {
                id: "abc123".to_owned(),
                message: "Subject\n\nFull body".to_owned(),
            },
        })
        .expect("queue copy completion");
    app.drain_events(&context);

    assert_eq!(app.state.notice.as_deref(), Some("copied comment"));
    let copied = context.output(|output| output.commands.clone());
    assert!(copied.iter().any(|command| matches!(
        command,
        egui::OutputCommand::CopyText(text) if text == "Subject\n\nFull body"
    )));
}

#[test]
fn edit_commit_message_action_checks_the_rewrite_before_allowing_save() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_graph_action(
        GraphAction::EditCommitMessage("abc123".to_owned()),
        &egui::Context::default(),
    );

    assert!(app.dialogs.commit_message.open);
    assert!(matches!(
        commands.try_recv().expect("read commit message").command,
        Command::ReadCommitMessage { id, .. } if id == "abc123"
    ));
    assert!(matches!(
        commands.try_recv().expect("check commit message edit").command,
        Command::CheckCommitMessageEdit { id, .. } if id == "abc123"
    ));

    let mut read_id = None;
    let mut check_id = None;
    for (request_id, pending) in &app.pending {
        match pending.kind {
            git_centola_types::CommandKind::ReadCommitMessage => read_id = Some(*request_id),
            git_centola_types::CommandKind::CheckCommitMessageEdit => check_id = Some(*request_id),
            _ => {}
        }
    }
    let read_id = read_id.expect("read pending");
    let check_id = check_id.expect("check pending");
    let context = egui::Context::default();
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: read_id,
            result: git_centola_types::CommandResult::CommitMessageRead {
                id: "abc123".to_owned(),
                message: "old message".to_owned(),
            },
        })
        .expect("queue read completion");
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: check_id,
            result: git_centola_types::CommandResult::CommitMessageEditChecked {
                id: "abc123".to_owned(),
                blocker: Some("editing a merge commit's message is not supported".to_owned()),
                warning: None,
            },
        })
        .expect("queue check completion");
    app.drain_events(&context);

    assert_eq!(app.dialogs.commit_message.message, "old message");
    assert!(app.dialogs.commit_message.blocker.contains("merge commit"));
}

#[test]
fn edit_commit_file_action_loads_and_checks_the_file() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_graph_action(
        GraphAction::EditCommitFile("abc123".to_owned()),
        &egui::Context::default(),
    );
    assert!(app.dialogs.prompt.open);
    assert!(matches!(
        app.dialogs.prompt.intent,
        Some(PromptIntent::EditCommitFile { ref id }) if id == "abc123"
    ));

    app.open_edit_commit_file("abc123".to_owned(), "README.md".to_owned());
    assert_eq!(app.page, AppPage::Editor);
    let tab = app.editor.active_tab().expect("editor tab");
    assert_eq!(tab.path, "README.md");
    assert!(matches!(
        tab.source,
        crate::editor::EditorSource::Commit { .. }
    ));
    assert!(matches!(
        commands.try_recv().expect("read commit file").command,
        Command::ReadCommitFileEdit { id, path, .. } if id == "abc123" && path == "README.md"
    ));

    let request_id = *app.pending.keys().next().expect("read pending");
    let context = egui::Context::default();
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::CommitFileEditLoaded {
                id: "abc123".to_owned(),
                path: "README.md".to_owned(),
                content: Some("old\n".to_owned()),
                blocker: Some("editing a merge commit's file is not supported".to_owned()),
                warning: None,
            },
        })
        .expect("queue file completion");
    app.drain_events(&context);

    let tab = app.editor.active_tab().expect("editor tab");
    assert_eq!(tab.content, "old\n");
    assert!(tab.blocker.contains("merge commit"));
}

#[test]
fn opening_a_worktree_file_from_the_commit_dialog_navigates_to_the_editor() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.dialogs.commit.open(
        None,
        vec![git_centola_types::StatusFile {
            path: "src/main.rs".to_owned(),
            old_path: None,
            status: git_centola_types::StatusEntry {
                index: ' ',
                worktree: 'M',
            },
            additions: 0,
            deletions: 0,
            binary: false,
        }],
    );

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::OpenWorktreeFile {
            path: "src/main.rs".to_owned(),
        }],
    );

    assert!(!app.dialogs.commit.open);
    assert_eq!(app.page, AppPage::Editor);
    assert_eq!(
        app.editor.active_tab().expect("editor tab").path,
        "src/main.rs"
    );
    assert!(matches!(
        commands.try_recv().expect("read working file").command,
        Command::FileContents { repo, hash: None, ref path, .. } if repo == RepoId(7) && path == "src/main.rs"
    ));
}

#[test]
fn editor_opens_saves_and_blames_worktree_files() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.open_worktree_file("src/main.rs".to_owned());
    assert_eq!(app.page, AppPage::Editor);
    let key = app.editor.active_tab().expect("editor tab").key;
    assert!(matches!(
        commands.try_recv().expect("read working file").command,
        Command::FileContents { repo, hash: None, ref path, .. } if repo == RepoId(7) && path == "src/main.rs"
    ));
    let request_id = *app.pending.keys().next().expect("read pending");
    let context = egui::Context::default();
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::FileContents {
                contents: git_centola_types::FileContents {
                    path: "src/main.rs".to_owned(),
                    original: Some("fn main() {}\n".to_owned()),
                    modified: Some("fn main() {}\n".to_owned()),
                    binary: false,
                },
            },
        })
        .expect("queue load");
    app.drain_events(&context);
    {
        let tab = app.editor.tab_mut(key).expect("editor tab");
        assert!(tab.loaded);
        assert!(!tab.dirty());
        tab.content = "fn main() { let x = 1; }\n".to_owned();
        assert!(tab.dirty());
    }

    app.editor_save(key);
    assert!(matches!(
        commands.try_recv().expect("save working file").command,
        Command::WriteFile { repo, ref path, ref content }
            if repo == RepoId(7)
                && path == "src/main.rs"
                && content == "fn main() { let x = 1; }\n"
    ));
    let request_id = *app.pending.keys().next().expect("save pending");
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::FileSaved {
                path: "src/main.rs".to_owned(),
            },
        })
        .expect("queue save");
    app.drain_events(&context);
    assert!(!app.editor.tab(key).expect("editor tab").dirty());

    app.editor_toggle_blame(key);
    let mut blamed = false;
    while let Ok(envelope) = commands.try_recv() {
        if matches!(
            envelope.command,
            Command::BlameFile { repo, hash: None, ref path }
                if repo == RepoId(7) && path == "src/main.rs"
        ) {
            blamed = true;
            break;
        }
    }
    assert!(blamed, "expected a blame command");
    let request_id = *app
        .pending
        .iter()
        .find(|(_, request)| matches!(request.target, Some(PendingTarget::EditorBlame { .. })))
        .map(|(id, _)| id)
        .expect("blame pending");
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::FileBlame {
                path: "src/main.rs".to_owned(),
                hash: None,
                lines: vec![git_centola_types::BlameLine {
                    line: 1,
                    commit: "a".repeat(40),
                    short_commit: "aaaaaaaa".to_owned(),
                    author: "Ada".to_owned(),
                    author_email: "ada@example.com".to_owned(),
                    author_time: 0,
                    summary: "Initial".to_owned(),
                    uncommitted: false,
                }],
            },
        })
        .expect("queue blame");
    app.drain_events(&context);
    let tab = app.editor.tab(key).expect("editor tab");
    assert!(tab.show_blame);
    assert_eq!(tab.blame.len(), 1);
}

#[test]
fn editor_commit_tab_saves_and_updates_commit_id() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.open_commit_file("abc123".to_owned(), "README.md".to_owned());
    assert_eq!(app.page, AppPage::Editor);
    let key = app.editor.active_tab().expect("editor tab").key;
    assert!(matches!(
        commands.try_recv().expect("read commit file").command,
        Command::ReadCommitFileEdit { ref id, ref path, .. }
            if id == "abc123" && path == "README.md"
    ));
    let request_id = *app.pending.keys().next().expect("load pending");
    let context = egui::Context::default();
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::CommitFileEditLoaded {
                id: "abc123".to_owned(),
                path: "README.md".to_owned(),
                content: Some("old\n".to_owned()),
                blocker: None,
                warning: None,
            },
        })
        .expect("queue load");
    app.drain_events(&context);
    app.editor.tab_mut(key).expect("tab").content = "new\n".to_owned();

    app.editor_save(key);
    assert!(matches!(
        commands.try_recv().expect("save commit file").command,
        Command::EditCommitFile { ref id, ref path, ref content, .. }
            if id == "abc123" && path == "README.md" && content == "new\n"
    ));
    let request_id = *app
        .pending
        .iter()
        .find(|(_, pending)| matches!(pending.target, Some(PendingTarget::EditorSave { .. })))
        .map(|(id, _)| id)
        .expect("save pending");
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::CommitFileEdited {
                id: "def4567890".to_owned(),
            },
        })
        .expect("queue save");
    app.drain_events(&context);

    let tab = app.editor.tab(key).expect("editor tab");
    assert!(!tab.dirty());
    assert!(matches!(
        &tab.source,
        crate::editor::EditorSource::Commit { id, short_id }
            if id == "def4567890" && short_id == "def45678"
    ));
}

#[test]
fn editor_page_empty_state_shows_no_file_open() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.page = AppPage::Editor;
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                egui::CentralPanel::default().show(ui, |ui| app.page_content(ui));
            },
            app,
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("No file open").is_some());
    assert!(harness.query_by_label("No workspace/file open").is_none());
    assert!(
        harness
            .query_by_label("Open a workspace or a file from Git.")
            .is_none(),
        "the editor empty state shows only the title"
    );
}

fn render_shell(ui: &mut egui::Ui, app: &mut CentolaApp) {
    let palette = *theme::active_palette(ui);
    egui::Panel::left("app-sidebar")
        .exact_size(app.sidebar_width())
        .frame(egui::Frame::new().fill(palette.panel))
        .show(ui, |_| {});
    egui::Panel::top("toolbar")
        .exact_size(40.0)
        .frame(egui::Frame::new().fill(palette.panel))
        .show(ui, |_| {});
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.canvas))
        .show(ui, |ui| app.page_content(ui));
}

#[test]
fn editor_empty_state_aligns_with_agent_empty_state() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.status = Some(pending_status());
    app.state.notice = Some("Ready".to_owned());
    app.page = AppPage::Editor;
    let mut editor_harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(render_shell, app);
    editor_harness.run_steps(2);
    let editor_title = editor_harness.get_by_label("No file open").rect();

    let agent_kind = AgentWindowKind::Coder;
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.status = Some(pending_status());
    app.state.notice = Some("Ready".to_owned());
    app.page = AppPage::Coder;
    let mut agent_harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(render_shell, app);
    agent_harness.run_steps(2);
    let agent_title = agent_harness.get_by_label(agent_kind.empty_title()).rect();
    let agent_body = agent_harness.get_by_label(agent_kind.empty_body()).rect();
    // Widget rects include a couple of pixels of label padding, so compare
    // within a small tolerance rather than pixel-exact.
    let agent_center = (agent_title.top() + agent_body.bottom()) * 0.5;

    assert!(
        (editor_title.center().y - agent_center).abs() < 3.0,
        "editor empty state should center at the same height as the agent empty state: \
         editor={editor_title:?} agent_title={agent_title:?} agent_body={agent_body:?}"
    );
}

#[test]
fn editor_page_renders_open_tabs_and_source_status() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.page = AppPage::Editor;
    app.open_worktree_file("src/main.rs".to_owned());
    let key = app.editor.active_tab().expect("editor tab").key;
    app.editor.load_worktree(
        key,
        &git_centola_types::FileContents {
            path: "src/main.rs".to_owned(),
            original: Some("fn main() {}\n".to_owned()),
            modified: Some("fn main() {}\n".to_owned()),
            binary: false,
        },
    );
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                egui::CentralPanel::default().show(ui, |ui| app.page_content(ui));
            },
            app,
        );
    harness.run_steps(2);
    assert_eq!(
        harness
            .state()
            .editor
            .active_tab()
            .map(|tab| tab.path.as_str()),
        Some("src/main.rs")
    );
    let source = harness.get_by_label("/tmp/repo").rect();
    assert!(
        source.right() > 850.0,
        "source status should align right: {source:?}"
    );
    assert!(
        source.top() > 500.0,
        "source status should sit in the bottom status bar: {source:?}"
    );
}

#[test]
fn editor_page_shows_commit_source_status() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.page = AppPage::Editor;
    app.open_commit_file("abc1234567890".to_owned(), "README.md".to_owned());
    let key = app.editor.active_tab().expect("editor tab").key;
    app.editor.load_commit(
        key,
        "abc1234567890",
        "README.md",
        Some("old\n".to_owned()),
        None,
        None,
    );
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                egui::CentralPanel::default().show(ui, |ui| app.page_content(ui));
            },
            app,
        );
    harness.run_steps(2);
    assert_eq!(
        harness
            .state()
            .editor
            .active_tab()
            .map(|tab| tab.path.as_str()),
        Some("README.md")
    );
    let source = harness.get_by_label("commit abc12345").rect();
    assert!(
        source.right() > 850.0,
        "commit status should align right: {source:?}"
    );
    assert!(
        source.top() > 500.0,
        "commit status should sit in the bottom status bar: {source:?}"
    );
    let workspace = harness.get_by_label("/tmp/repo").rect();
    assert!(
        workspace.top() > 500.0,
        "workspace path should sit in the bottom status bar: {workspace:?}"
    );
    assert!(
        workspace.right() <= source.left() + 1.0,
        "workspace path should sit left of the commit chip: workspace={workspace:?} chip={source:?}"
    );
}

#[test]
fn editor_toolbar_shows_options_and_toggles_blame() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.page = AppPage::Editor;
    app.open_worktree_file("src/main.rs".to_owned());
    let key = app.editor.active_tab().expect("editor tab").key;
    app.editor.load_worktree(
        key,
        &git_centola_types::FileContents {
            path: "src/main.rs".to_owned(),
            original: Some("fn main() {}\n".to_owned()),
            modified: Some("fn main() {}\n".to_owned()),
            binary: false,
        },
    );
    while commands.try_recv().is_ok() {}
    let mut harness = Harness::builder()
        .with_size([900.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run_steps(2);
    for label in ["Save", "Reload", "Find", "Replace", "Blame"] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    harness.get_by_label("Blame").click();
    harness.run_steps(2);
    assert!(matches!(
        commands.try_recv().expect("blame command").command,
        Command::BlameFile { repo, hash: None, ref path }
            if repo == RepoId(7) && path == "src/main.rs"
    ));
    assert!(harness.state().editor.tab(key).expect("tab").show_blame);
}

#[test]
fn blame_commit_click_navigates_to_history() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.page = AppPage::Editor;
    let id = "b".repeat(40);
    app.open_commit_in_history(RepoId(7), id.clone());
    assert_eq!(app.page, AppPage::History);
    assert_eq!(app.state.selected_commit.as_deref(), Some(id.as_str()));
    assert!(matches!(app.detail_view, DetailView::Commit));
    assert!(app.reveal_detail);
    assert!(matches!(
        commands.try_recv().expect("commit details command").command,
        Command::CommitDetails { repo, id: commit_id }
            if repo == RepoId(7) && commit_id == id
    ));
}

#[test]
fn non_interactive_rebase_action_sends_the_rebase_command() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_graph_action(
        GraphAction::RebaseNonInteractive("origin/main".to_owned()),
        &egui::Context::default(),
    );

    assert_eq!(
        app.in_flight_action().as_deref(),
        Some("rebasing onto origin/main")
    );
    assert!(matches!(
        commands.try_recv().expect("rebase command").command,
        Command::Rebase { upstream, .. } if upstream == "origin/main"
    ));
}

#[test]
fn interactive_rebase_action_opens_the_plan_dialog() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_graph_action(
        GraphAction::RebaseInteractive("origin/main".to_owned()),
        &egui::Context::default(),
    );

    assert!(app.dialogs.rebase.open);
    assert_eq!(app.dialogs.rebase.onto, "origin/main");
    assert!(
        commands.try_recv().is_err(),
        "the plan is only requested from the dialog"
    );
}

#[test]
fn background_commands_do_not_report_in_flight_feedback() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.send_refresh_commands();

    assert!(app.in_flight_action().is_none());
}

#[test]
fn background_workspace_opens_do_not_report_in_flight_feedback() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());

    app.send_with(
        Command::OpenRepo {
            path: PathBuf::from("/tmp/repo"),
        },
        Some(PendingTarget::WorkspaceRepo),
    );

    assert!(app.in_flight_action().is_none());
}

fn reject_push(app: &mut CentolaApp, force_with_lease: bool) {
    let request_id = RequestId(7);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::Push {
                remote: "origin".to_owned(),
                branch: "main".to_owned(),
                force_with_lease,
            }),
            repo: app.state.repo.as_ref().map(|repo| repo.id),
            kind: CommandKind::Push,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id,
            command: CommandKind::Push,
            error: git_centola_types::ErrorPayload::new(
                "push_rejected",
                "the remote rejected the push because it has commits you do not have",
                " ! [rejected]        main -> main (non-fast-forward)",
            ),
        })
        .expect("queue rejected push");
    app.drain_events(&egui::Context::default());
}

#[test]
fn the_toolbar_push_offers_a_force_push_after_rejection() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    let info = repo("/tmp/repo", 7);
    app.state.repo = Some(info.clone());

    app.push_branch(info.id, "origin".to_owned(), "main".to_owned(), false);
    let request_id = commands.try_recv().expect("push command").request_id;

    app.event_tx
        .try_send(Event::CommandFailed {
            request_id,
            command: CommandKind::Push,
            error: git_centola_types::ErrorPayload::new(
                "push_rejected",
                "the remote rejected the push because it has commits you do not have",
                " ! [rejected]        main -> main (non-fast-forward)",
            ),
        })
        .expect("queue rejected push");
    app.drain_events(&egui::Context::default());

    assert!(app.dialogs.confirm.open);
    assert_eq!(
        app.dialogs.confirm.intent,
        Some(ConfirmIntent::ForcePush {
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
        })
    );
}

#[test]
fn a_rejected_push_offers_a_force_push_with_lease() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    reject_push(&mut app, false);

    assert!(app.dialogs.confirm.open);
    assert_eq!(app.dialogs.confirm.title, "Push rejected");
    assert_eq!(
        app.dialogs.confirm.intent,
        Some(ConfirmIntent::ForcePush {
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
        })
    );
    assert!(app.state.error.is_none());
}

#[test]
fn a_rejected_force_push_does_not_offer_another_force_push() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    reject_push(&mut app, true);

    assert!(!app.dialogs.confirm.open);
    assert!(app.state.error.is_some());
}

#[test]
fn the_last_error_is_shown_in_the_git_status_bar() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id: RequestId(1),
            command: CommandKind::Status,
            error: git_centola_types::ErrorPayload::new(
                "failed",
                "fatal: repository not found",
                "",
            ),
        })
        .expect("queue failure");
    app.drain_events(&egui::Context::default());

    let mut harness = Harness::builder()
        .with_size([800.0, 200.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.status_bar(ui), app);
    harness.run();

    assert!(
        harness
            .query_by_label("fatal: repository not found")
            .is_some()
    );
}

#[test]
fn a_successful_git_action_clears_the_last_error() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id: RequestId(1),
            command: CommandKind::Status,
            error: git_centola_types::ErrorPayload::new(
                "failed",
                "fatal: repository not found",
                "",
            ),
        })
        .expect("queue failure");
    app.drain_events(&egui::Context::default());
    assert!(app.state.status_message().is_some_and(|m| m.is_error()));

    let request_id = RequestId(2);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: None,
            repo: Some(RepoId(7)),
            kind: CommandKind::Push,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::PushCompleted,
        })
        .expect("queue push completion");
    app.drain_events(&egui::Context::default());

    assert!(app.state.error.is_none());
    assert_eq!(app.state.notice.as_deref(), Some("push completed"));
    let message = app.state.status_message().expect("status message");
    assert!(!message.is_error());
    assert_eq!(message.text(), "push completed");
}

#[test]
fn an_older_completion_does_not_dismiss_a_newer_error() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/plain"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);

    // A completion for a request issued before the failing OpenRepo.
    app.pending.insert(
        RequestId(3),
        PendingRequest {
            target: None,
            repo: None,
            kind: CommandKind::Fetch,
            label: None,
        },
    );
    app.pending.insert(
        RequestId(5),
        PendingRequest {
            target: None,
            repo: None,
            kind: CommandKind::OpenRepo,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id: RequestId(5),
            command: CommandKind::OpenRepo,
            error: git_centola_types::ErrorPayload::new(
                "not_a_repository",
                "/tmp/plain is not a git worktree",
                "",
            ),
        })
        .expect("queue failure");
    app.drain_events(&egui::Context::default());
    assert_eq!(
        app.state.error.as_deref(),
        Some("/tmp/plain is not a git worktree")
    );

    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(3),
            result: git_centola_types::CommandResult::PushCompleted,
        })
        .expect("queue older completion");
    app.drain_events(&egui::Context::default());
    assert_eq!(
        app.state.error.as_deref(),
        Some("/tmp/plain is not a git worktree"),
        "an older command must not clear the newer OpenRepo error"
    );

    app.pending.insert(
        RequestId(6),
        PendingRequest {
            target: None,
            repo: None,
            kind: CommandKind::Push,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(6),
            result: git_centola_types::CommandResult::PushCompleted,
        })
        .expect("queue newer completion");
    app.drain_events(&egui::Context::default());
    assert!(app.state.error.is_none());

    // Background housekeeping commands sent right after a user action must not
    // dismiss that action's error either, even when their id is newer.
    app.pending.insert(
        RequestId(8),
        PendingRequest {
            target: None,
            repo: None,
            kind: CommandKind::ListSkills,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id: RequestId(7),
            command: CommandKind::OpenRepo,
            error: git_centola_types::ErrorPayload::new(
                "not_a_repository",
                "/tmp/plain is not a git worktree",
                "",
            ),
        })
        .expect("queue second failure");
    app.drain_events(&egui::Context::default());
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(8),
            result: git_centola_types::CommandResult::Skills { skills: Vec::new() },
        })
        .expect("queue housekeeping completion");
    app.drain_events(&egui::Context::default());
    assert_eq!(
        app.state.error.as_deref(),
        Some("/tmp/plain is not a git worktree"),
        "background housekeeping must not clear the OpenRepo error"
    );

    // A background workspace tab opening successfully must not dismiss the
    // error either.
    app.pending.insert(
        RequestId(9),
        PendingRequest {
            target: Some(PendingTarget::WorkspaceRepo),
            repo: None,
            kind: CommandKind::OpenRepo,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(9),
            result: git_centola_types::CommandResult::RepoOpened {
                repo: repo("/tmp/other", 11),
            },
        })
        .expect("queue background repo open");
    app.drain_events(&egui::Context::default());
    assert_eq!(
        app.state.error.as_deref(),
        Some("/tmp/plain is not a git worktree"),
        "a background workspace repo open must not clear the OpenRepo error"
    );
}

#[test]
fn agent_failures_stay_in_the_agent_status_bar_and_not_git_state() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    let key = app.coder.add_coder_session(
        RepoId(7),
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Running,
        )),
    );
    let request_id = RequestId(3);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(RepoId(7)),
            kind: CommandKind::AgentStatus,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id,
            command: CommandKind::AgentStatus,
            error: git_centola_types::ErrorPayload::new("agent_failed", "agent backend broke", ""),
        })
        .expect("queue agent failure");
    app.drain_events(&egui::Context::default());

    assert!(app.state.error.is_none());
    let status = app.coder.sessions[0].status.clone();
    assert!(status.is_error());
    assert_eq!(status.text(), "agent backend broke");

    let request_id = RequestId(4);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::CoderWindow { key }),
            repo: Some(RepoId(7)),
            kind: CommandKind::AgentStatus,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id,
            result: git_centola_types::CommandResult::AgentStatus {
                job: sample_agent_job("agent-1", git_centola_types::AgentJobState::Running),
            },
        })
        .expect("queue agent status");
    app.drain_events(&egui::Context::default());

    let status = app.coder.sessions[0].status.clone();
    assert!(status.is_empty());
}

fn unmerged_branch_delete(app: &mut CentolaApp, force: bool) {
    let request_id = RequestId(9);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::DeleteBranch {
                name: "feature/unmerged".to_owned(),
                remote: false,
                force,
            }),
            repo: app.state.repo.as_ref().map(|repo| repo.id),
            kind: CommandKind::DeleteBranch,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id,
            command: CommandKind::DeleteBranch,
            error: git_centola_types::ErrorPayload::new(
                "branch_not_fully_merged",
                "error: the branch 'feature/unmerged' is not fully merged",
                "",
            ),
        })
        .expect("queue unmerged branch delete");
    app.drain_events(&egui::Context::default());
}

#[test]
fn an_unmerged_branch_delete_offers_a_force_delete() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    unmerged_branch_delete(&mut app, false);

    assert!(app.dialogs.confirm.open);
    assert_eq!(app.dialogs.confirm.title, "Branch not fully merged");
    assert_eq!(
        app.dialogs.confirm.intent,
        Some(ConfirmIntent::DeleteBranch {
            name: "feature/unmerged".to_owned(),
            force: true,
            remote: false,
        })
    );
    assert!(app.state.error.is_none());
}

#[test]
fn a_forced_unmerged_branch_delete_does_not_offer_another_confirmation() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    unmerged_branch_delete(&mut app, true);

    assert!(!app.dialogs.confirm.open);
    assert!(app.state.error.is_some());
}

fn failed_worktree_remove(app: &mut CentolaApp, force: bool) {
    let request_id = RequestId(10);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::RemoveWorktree {
                path: PathBuf::from("/tmp/wt"),
                force,
            }),
            repo: app.state.repo.as_ref().map(|repo| repo.id),
            kind: CommandKind::RemoveWorktree,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id,
            command: CommandKind::RemoveWorktree,
            error: git_centola_types::ErrorPayload::new(
                "worktree_remove_needs_force",
                "fatal: '/tmp/wt' contains modified or untracked files, use --force to delete it",
                "fatal: '/tmp/wt' contains modified or untracked files, use --force to delete it\n",
            ),
        })
        .expect("queue failed worktree remove");
    app.drain_events(&egui::Context::default());
}

#[test]
fn a_failed_worktree_remove_offers_a_force_remove() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    failed_worktree_remove(&mut app, false);

    assert!(app.dialogs.confirm.open);
    assert_eq!(app.dialogs.confirm.title, "Worktree not clean");
    assert_eq!(
        app.dialogs.confirm.intent,
        Some(ConfirmIntent::RemoveWorktree {
            path: PathBuf::from("/tmp/wt"),
            force: true,
        })
    );
    assert!(app.state.error.is_none());
}

#[test]
fn a_forced_worktree_remove_does_not_offer_another_confirmation() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, _commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    failed_worktree_remove(&mut app, true);

    assert!(!app.dialogs.confirm.open);
    assert!(app.state.error.is_some());
}

#[test]
fn confirming_a_force_worktree_remove_sends_force_remove() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Confirm(ConfirmIntent::RemoveWorktree {
            path: PathBuf::from("/tmp/wt"),
            force: true,
        })],
    );

    assert_eq!(
        commands
            .try_recv()
            .expect("remove worktree command")
            .command,
        Command::RemoveWorktree {
            repo: RepoId(7),
            path: PathBuf::from("/tmp/wt"),
            force: true,
        }
    );
}

#[test]
fn model_log_resume_targets_the_logged_review_repository() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/other", 8));
    let mut job = sample_job("rev-1");
    job.state = git_centola_types::ReviewJobState::Error;
    app.dialogs.review_log.start_for_repo(RepoId(7), Some(job));

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::ResumeReviewAtStep {
            job_id: "rev-1".to_owned(),
            index: 2,
        }],
    );

    assert_eq!(
        commands.try_recv().expect("resume review command").command,
        Command::ResumeReviewAtStep {
            repo: RepoId(7),
            job_id: "rev-1".to_owned(),
            index: 2,
        }
    );
}

#[test]
fn model_log_audit_resume_targets_the_logged_audit_repository() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/other", 8));
    let job = git_centola_types::AuditJob {
        id: "audit-1".to_owned(),
        instructions: String::new(),
        scope: git_centola_types::AuditScope::Repository {
            rev: "HEAD".to_owned(),
        },
        state: git_centola_types::AuditJobState::Error,
        batch_index: 1,
        batch_total: 1,
        batch_step: 2,
        trace: Vec::new(),
        prompts: Vec::new(),
        findings: Vec::new(),
        llm_duration_ms: 0,
        error: None,
        stalled_batch: None,
        context_usage: None,
    };
    app.dialogs.review_log.start_audit_for_repo(RepoId(7), &job);

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::ResumeAuditAtStep {
            job_id: "audit-1".to_owned(),
            index: 1,
        }],
    );

    assert_eq!(
        commands.try_recv().expect("resume audit command").command,
        Command::ResumeAuditAtStep {
            repo: RepoId(7),
            job_id: "audit-1".to_owned(),
            index: 1,
        }
    );
}

#[test]
fn opening_a_directory_without_git_offers_to_initialize_it() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("plain");
    std::fs::create_dir_all(&path).expect("plain dir");
    let (mut app, mut commands) = app_with_workspace(Workspace::default());

    app.open_repository_path(path.clone());

    let envelope = commands.try_recv().expect("open repo command");
    assert_eq!(envelope.command, Command::OpenRepo { path: path.clone() });
    let request_id = envelope.request_id;
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::OpenDirectory { path: path.clone() }),
            repo: None,
            kind: CommandKind::OpenRepo,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id,
            command: CommandKind::OpenRepo,
            error: git_centola_types::ErrorPayload::new(
                "not_a_repository",
                format!("{} is not a git worktree", path.display()),
                "",
            ),
        })
        .expect("queue not a repository failure");

    app.drain_events(&egui::Context::default());

    assert!(app.state.error.is_none());
    assert!(app.dialogs.confirm.open);
    assert_eq!(app.dialogs.confirm.title, "Initialize Git repository?");
    assert_eq!(
        app.dialogs.confirm.intent,
        Some(ConfirmIntent::InitializeRepository { path: path.clone() })
    );

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Confirm(ConfirmIntent::InitializeRepository {
            path: path.clone(),
        })],
    );
    let init = commands.try_recv().expect("init repo command");
    assert_eq!(init.command, Command::InitRepo { path });
}

#[test]
fn background_workspace_refusals_do_not_offer_to_initialize_git() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("plain");
    std::fs::create_dir_all(&path).expect("plain dir");
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let request_id = RequestId(4);
    app.pending.insert(
        request_id,
        PendingRequest {
            target: Some(PendingTarget::WorkspaceRepo),
            repo: None,
            kind: CommandKind::OpenRepo,
            label: None,
        },
    );
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id,
            command: CommandKind::OpenRepo,
            error: git_centola_types::ErrorPayload::new(
                "not_a_repository",
                format!("{} is not a git worktree", path.display()),
                "",
            ),
        })
        .expect("queue workspace repo failure");
    app.drain_events(&egui::Context::default());

    assert!(!app.dialogs.confirm.open);
    assert!(!matches!(
        app.dialogs.confirm.intent,
        Some(ConfirmIntent::InitializeRepository { .. })
    ));
}

#[test]
fn confirming_an_unmerged_branch_delete_sends_force_delete() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Confirm(ConfirmIntent::DeleteBranch {
            name: "feature/unmerged".to_owned(),
            force: true,
            remote: false,
        })],
    );

    assert_eq!(
        commands.try_recv().expect("delete branch command").command,
        Command::DeleteBranch {
            repo: RepoId(7),
            name: "feature/unmerged".to_owned(),
            force: true,
            remote: false,
        }
    );
}

#[test]
fn confirming_a_rejected_push_sends_a_force_push_with_lease() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Confirm(ConfirmIntent::ForcePush {
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
        })],
    );

    assert_eq!(
        commands.try_recv().expect("force push command").command,
        Command::Push {
            repo: RepoId(7),
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
            set_upstream: false,
            force_with_lease: true,
        }
    );
}

#[test]
fn reverting_commit_dialog_files_requires_confirmation_before_sending_the_command() {
    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::RevertPaths {
            paths: vec!["a.rs".to_owned()],
        }],
    );
    assert!(app.dialogs.confirm.open);
    assert!(commands.try_recv().is_err());

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Confirm(ConfirmIntent::RevertPaths {
            paths: vec!["a.rs".to_owned()],
        })],
    );
    assert_eq!(
        commands.try_recv().expect("revert command").command,
        Command::RevertPaths {
            repo: RepoId(7),
            paths: vec!["a.rs".to_owned()],
        }
    );
}

#[test]
fn partial_commit_unstages_deselected_files_and_stages_selected_ones() {
    use git_centola_types::{RepoStatus, StatusEntry, StatusFile};

    let mut workspace = Workspace::default();
    workspace.open_path(PathBuf::from("/tmp/repo"));
    workspace.set_active(0);
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.state.repo = Some(repo("/tmp/repo", 7));
    let status_file = |path: &str, index: char, worktree: char| StatusFile {
        path: path.to_owned(),
        old_path: None,
        status: StatusEntry { index, worktree },
        additions: 0,
        deletions: 0,
        binary: false,
    };
    app.state.status = Some(RepoStatus {
        clean: false,
        files: vec![
            status_file("staged.rs", 'M', ' '),
            status_file("unstaged.rs", ' ', 'M'),
            status_file("untracked.rs", '?', '?'),
        ],
        ..RepoStatus::default()
    });

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Commit {
            message: "Commit selected".to_owned(),
            paths: vec!["unstaged.rs".to_owned()],
        }],
    );

    assert_eq!(
        commands.try_recv().expect("unstage").command,
        Command::UnstagePaths {
            repo: RepoId(7),
            paths: vec!["staged.rs".to_owned()],
        }
    );
    assert_eq!(
        commands.try_recv().expect("stage").command,
        Command::StagePaths {
            repo: RepoId(7),
            paths: vec!["unstaged.rs".to_owned()],
        }
    );
    assert_eq!(
        commands.try_recv().expect("commit").command,
        Command::Commit {
            repo: RepoId(7),
            message: "Commit selected".to_owned(),
            all: false,
        }
    );
}

#[test]
fn chosen_model_is_sent_with_coder_and_reviewer_starts() {
    use git_centola_types::ModelRef;

    let model = ModelRef {
        provider_id: "p1".to_owned(),
        model_id: "coder-model".to_owned(),
    };
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    app.coder.add_coder_session(repo, None);
    let key = app.coder.sessions[0].id;
    app.handle_coder_response(
        &egui::Context::default(),
        AgentWindowResponse {
            coding_actions: vec![(
                key,
                CoderAction::Start {
                    mode: git_centola_types::AgentTaskMode::Build,
                    task: "build it".to_owned(),
                    images: Vec::new(),
                    model: Some(model.clone()),
                    merge_on_finish: false,
                    main_worktree: false,
                },
            )],
            ..Default::default()
        },
    );
    let Command::StartAgentJob {
        provider_id, model, ..
    } = commands.try_recv().expect("start command").command
    else {
        panic!("expected a start agent job command");
    };
    assert_eq!(provider_id.as_deref(), Some("p1"));
    assert_eq!(model.as_deref(), Some("coder-model"));

    let reviewer_repo = RepoId(8);
    app.open_review_prompt(
        reviewer_repo,
        ReviewStartTarget::Commit {
            hash: "abc123".to_owned(),
        },
        "review".to_owned(),
    );
    let review_model = ModelRef {
        provider_id: "p1".to_owned(),
        model_id: "review-model".to_owned(),
    };
    app.handle_reviewer_action(
        &egui::Context::default(),
        0,
        ReviewerAction::Start {
            prompt: "review".to_owned(),
            model: Some(review_model),
        },
    );
    let Command::StartCommitReview {
        provider_id, model, ..
    } = commands.try_recv().expect("review command").command
    else {
        panic!("expected a start commit review command");
    };
    assert_eq!(provider_id.as_deref(), Some("p1"));
    assert_eq!(model.as_deref(), Some("review-model"));
}

#[test]
fn main_window_status_bars_match_the_sidebar_background() {
    let palette = theme::DARK;
    let sidebar = egui::Frame::new().fill(palette.panel);
    assert_eq!(controls::status_bar_frame(&palette).fill, sidebar.fill);
    assert_eq!(title_bar_frame(&palette).fill, sidebar.fill);
    assert_eq!(sidebar.fill, palette.panel);
}

#[test]
fn agent_and_git_status_bars_share_the_same_geometry() {
    use egui_kittest::{Harness, kittest::Queryable};

    fn render(ui: &mut egui::Ui, app: &mut CentolaApp) {
        let palette = *theme::active_palette(ui);
        egui::Panel::left("app-sidebar")
            .exact_size(app.sidebar_width())
            .frame(egui::Frame::new().fill(palette.panel))
            .show(ui, |_| {});
        egui::Panel::top("toolbar")
            .exact_size(40.0)
            .frame(title_bar_frame(&palette))
            .show(ui, |_| {});
        if app.page == AppPage::History {
            egui::Panel::bottom("status-bar")
                .frame(controls::status_bar_frame(&palette))
                .show(ui, |ui| app.status_bar(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(palette.canvas))
            .show(ui, |ui| {
                if app.page == AppPage::History {
                    app.repo_content(ui);
                } else {
                    app.page_content(ui);
                }
            });
    }

    fn render_page(page: AppPage) -> (egui::Rect, egui::Rect) {
        let mut workspace = Workspace::default();
        workspace.open_path(PathBuf::from("/tmp/one"));
        workspace.set_active(0);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.page = page;
        app.state.repo = Some(repo("/tmp/one", 1));
        app.state.status = Some(pending_status());
        app.state.notice = Some("Ready".to_owned());
        if page != AppPage::History {
            match page {
                AppPage::Coder => app.coder.add_session(AgentSession::new_coder(RepoId(1))),
                AppPage::Reviewer => app.reviewer.add_session(AgentSession::new_coder(RepoId(1))),
                AppPage::Auditor => app.auditor.add_session(AgentSession::new_coder(RepoId(1))),
                AppPage::Skills => app.skills.status = Some("Ready".to_owned()),
                _ => {}
            };
        }
        let mut harness = Harness::builder()
            .with_size([900.0, 600.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(render, app);
        harness.run_steps(2);
        let status_left = if page == AppPage::History {
            harness.get_by_label("detached").rect()
        } else {
            harness.get_by_label("Ready").rect()
        };
        let status_text = harness.get_by_label("Ready").rect();
        (status_left, status_text)
    }

    let (git_status_left, git_status_text) = render_page(AppPage::History);
    let (coder_status_left, coder_status_text) = render_page(AppPage::Coder);
    let (reviewer_status_left, reviewer_status_text) = render_page(AppPage::Reviewer);
    let (auditor_status_left, auditor_status_text) = render_page(AppPage::Auditor);
    let (skills_status_left, skills_status_text) = render_page(AppPage::Skills);

    for (name, status_left, status_text) in [
        ("coder", coder_status_left, coder_status_text),
        ("reviewer", reviewer_status_left, reviewer_status_text),
        ("auditor", auditor_status_left, auditor_status_text),
        ("skills", skills_status_left, skills_status_text),
    ] {
        assert!(
            (status_left.left() - git_status_left.left()).abs() < 0.5,
            "{name} status bar left edge is misaligned: git={git_status_left:?} {name}={status_left:?}"
        );
        assert!(
            (status_text.center().y - git_status_text.center().y).abs() < 0.5,
            "{name} status text is misaligned: git={git_status_text:?} {name}={status_text:?}"
        );
    }
}

#[test]
fn remotes_panel_opens_add_and_edit_dialogs() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.remotes = vec![git_centola_types::RemoteInfo {
        name: "origin".to_owned(),
        fetch_url: "https://fetch.example/repo.git".to_owned(),
        push_url: "https://push.example/repo.git".to_owned(),
    }];

    let mut harness = Harness::builder()
        .with_size([600.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.remotes_panel(ui), app);
    harness.run();

    harness.get_by_label("Add remote…").click();
    harness.run();
    assert!(harness.state().dialogs.remote.open);
    assert_eq!(harness.state().dialogs.remote.original_name, None);
    assert!(harness.state().dialogs.remote.name.is_empty());

    harness.state_mut().dialogs.remote.open = false;
    harness.run();
    harness.get_by_label("Edit…").click();
    harness.run();
    let remote = &harness.state().dialogs.remote;
    assert!(remote.open);
    assert_eq!(remote.original_name.as_deref(), Some("origin"));
    assert_eq!(remote.name, "origin");
    assert_eq!(remote.fetch_url, "https://fetch.example/repo.git");
    assert_eq!(remote.push_url, "https://push.example/repo.git");
}

#[test]
fn remote_dialog_actions_dispatch_add_and_update_commands() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/repo", 7));
    let context = egui::Context::default();

    app.handle_dialog_actions(
        &context,
        vec![DialogAction::AddRemote {
            name: "upstream".to_owned(),
            fetch_url: "https://example.com/repo.git".to_owned(),
            push_url: Some("ssh://git@example.com/repo.git".to_owned()),
        }],
    );
    assert_eq!(
        commands.try_recv().expect("add remote command").command,
        Command::AddRemote {
            repo: RepoId(7),
            name: "upstream".to_owned(),
            fetch_url: "https://example.com/repo.git".to_owned(),
            push_url: Some("ssh://git@example.com/repo.git".to_owned()),
        }
    );

    app.handle_dialog_actions(
        &context,
        vec![DialogAction::UpdateRemote {
            name: "upstream".to_owned(),
            new_name: "origin".to_owned(),
            fetch_url: "https://example.com/other.git".to_owned(),
            push_url: None,
        }],
    );
    assert_eq!(
        commands.try_recv().expect("update remote command").command,
        Command::UpdateRemote {
            repo: RepoId(7),
            name: "upstream".to_owned(),
            new_name: "origin".to_owned(),
            fetch_url: "https://example.com/other.git".to_owned(),
            push_url: None,
        }
    );
}

#[test]
fn removing_a_remote_from_the_panel_requires_confirmation() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.state.repo = Some(repo("/tmp/repo", 7));
    app.state.remotes = vec![git_centola_types::RemoteInfo {
        name: "origin".to_owned(),
        fetch_url: "https://example.com/repo.git".to_owned(),
        push_url: "https://example.com/repo.git".to_owned(),
    }];

    let mut harness = Harness::builder()
        .with_size([600.0, 300.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.remotes_panel(ui), app);
    harness.run();

    harness.get_by_label("Remove…").click();
    harness.run();

    let app = harness.state();
    assert!(app.dialogs.confirm.open);
    assert_eq!(
        app.dialogs.confirm.intent,
        Some(ConfirmIntent::RemoveRemote {
            name: "origin".to_owned(),
        })
    );
    assert!(commands.try_recv().is_err());

    harness.state_mut().handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Confirm(ConfirmIntent::RemoveRemote {
            name: "origin".to_owned(),
        })],
    );
    assert_eq!(
        commands.try_recv().expect("remove remote command").command,
        Command::RemoveRemote {
            repo: RepoId(7),
            name: "origin".to_owned(),
        }
    );
}

#[test]
fn remote_results_refresh_and_keep_the_selection_in_sync() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());

    app.state.apply_event(Event::CommandCompleted {
        request_id: RequestId(1),
        result: git_centola_types::CommandResult::RemoteAdded {
            name: "origin".to_owned(),
        },
    });
    assert_eq!(app.state.selected_remote, "origin");
    assert_eq!(app.state.notice.as_deref(), Some("added remote origin"));
    assert!(app.state.needs_refresh);

    app.state.needs_refresh = false;
    app.state.apply_event(Event::CommandCompleted {
        request_id: RequestId(2),
        result: git_centola_types::CommandResult::RemoteUpdated {
            name: "origin".to_owned(),
            new_name: "upstream".to_owned(),
        },
    });
    assert_eq!(app.state.selected_remote, "upstream");
    assert_eq!(
        app.state.notice.as_deref(),
        Some("renamed remote origin to upstream")
    );
    assert!(app.state.needs_refresh);

    app.state.needs_refresh = false;
    app.state.apply_event(Event::CommandCompleted {
        request_id: RequestId(3),
        result: git_centola_types::CommandResult::RemoteRemoved {
            name: "upstream".to_owned(),
        },
    });
    assert!(app.state.selected_remote.is_empty());
    assert_eq!(app.state.notice.as_deref(), Some("removed remote upstream"));
    assert!(app.state.needs_refresh);
}

#[test]
fn rebuild_sandbox_action_opens_the_progress_dialog_and_sends_the_command() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::RebuildSandboxImage { clean: false }],
    );

    assert!(app.dialogs.sandbox_rebuild.open);
    assert!(app.dialogs.sandbox_rebuild.running);
    assert!(matches!(
        commands.try_recv().expect("rebuild command").command,
        Command::RebuildSandboxImage { clean: false }
    ));
}

#[test]
fn sandboxes_sidebar_item_opens_the_sandboxes_page_and_lists_containers() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.skills.skills_enabled = true;
    let mut harness = Harness::builder()
        .with_size([240.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let margin = app.sidebar_margin();
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();

    let sandboxes = harness.get_by_label("Sandboxes").rect();
    let skills = harness.get_by_label("Skills").rect();
    assert!(
        sandboxes.top() < skills.top(),
        "Sandboxes should sit before Skills in the sidebar: {sandboxes:?} vs {skills:?}"
    );

    harness.get_by_label("Sandboxes").click();
    harness.run();
    assert_eq!(harness.state().page, AppPage::Sandboxes);
    let command = commands
        .try_recv()
        .expect("list sandbox containers command");
    assert!(matches!(command.command, Command::ListSandboxContainers));
}

#[test]
fn title_bar_shows_sandboxes_page_actions() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut app = app_with_workspace(Workspace::default()).0;
    app.page = AppPage::Sandboxes;
    app.sandboxes.loaded = true;
    app.sandboxes.containers = vec![git_centola_types::SandboxContainerInfo {
        name: "centola-sandbox-a".to_owned(),
        repo: "centola".to_owned(),
        running: true,
        in_use: false,
        persistent: true,
    }];
    let mut harness = Harness::builder()
        .with_size([1100.0, 120.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.toolbar(ui), app);
    harness.run();

    for label in ["Reload", "Stop inactive", "Remove inactive"] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
    let reload = harness.get_by_label("Reload").rect();
    let stop = harness.get_by_label("Stop inactive").rect();
    assert!(
        reload.right() <= stop.left() + 1.0,
        "Reload should be the leftmost sandbox action: reload={reload:?} stop={stop:?}"
    );
    harness.get_by_label("Reload").click();
    harness.run();
    assert!(harness.state().sandboxes.loading);
}

#[test]
fn sandboxes_page_lists_containers_in_a_table() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.sandboxes.set_containers(vec![
        git_centola_types::SandboxContainerInfo {
            name: "centola-sandbox-a".to_owned(),
            repo: "centola".to_owned(),
            running: true,
            in_use: true,
            persistent: true,
        },
        git_centola_types::SandboxContainerInfo {
            name: "centola-sandbox-b".to_owned(),
            repo: String::new(),
            running: false,
            in_use: false,
            persistent: false,
        },
    ]);
    let mut harness = Harness::builder()
        .with_size([900.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.sandboxes_page(ui), app);
    harness.run();

    for label in [
        "Name",
        "Repo",
        "State",
        "Persistence",
        "centola",
        "centola-sandbox-a",
        "centola-sandbox-b",
        "persistent",
        "orphan",
    ] {
        assert!(harness.query_by_label(label).is_some(), "missing {label}");
    }
}

#[test]
fn sandboxes_page_tracks_listing_and_cleanup() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.list_sandbox_containers();
    assert!(app.sandboxes.loading);
    assert!(matches!(
        commands.try_recv().expect("list command").command,
        Command::ListSandboxContainers
    ));

    app.handle_sandboxes_event(&Event::CommandCompleted {
        request_id: RequestId(1),
        result: git_centola_types::CommandResult::SandboxContainers {
            containers: vec![git_centola_types::SandboxContainerInfo {
                name: "centola-sandbox-a".to_owned(),
                repo: "centola".to_owned(),
                running: true,
                in_use: false,
                persistent: false,
            }],
        },
    });
    assert!(!app.sandboxes.loading);
    assert!(app.sandboxes.loaded);
    assert_eq!(
        app.sandboxes.status.as_deref(),
        Some("1 sandbox container(s), 1 running.")
    );

    app.stop_inactive_sandboxes(false);
    assert_eq!(app.sandboxes.stopping, Some(false));
    assert!(matches!(
        commands.try_recv().expect("stop command").command,
        Command::StopSandboxContainers { remove: false }
    ));
    app.handle_sandboxes_event(&Event::CommandCompleted {
        request_id: RequestId(2),
        result: git_centola_types::CommandResult::SandboxContainersStopped {
            stopped: vec!["centola-sandbox-a".to_owned()],
            removed: Vec::new(),
        },
    });
    assert!(app.sandboxes.stopping.is_none());
    assert!(!app.sandboxes.containers[0].running);

    app.handle_sandboxes_event(&Event::CommandFailed {
        request_id: RequestId(3),
        command: CommandKind::ListSandboxContainers,
        error: git_centola_types::ErrorPayload::new("upstream", "runtime unavailable", ""),
    });
    assert_eq!(app.sandboxes.error.as_deref(), Some("runtime unavailable"));
}

#[test]
fn startup_restores_open_coder_sessions_even_with_a_stale_closed_marker() {
    let mut workspace = Workspace::default();
    let repo = repo("/tmp/repo", 7);
    workspace.open_repo(repo.clone());
    workspace.set_active(0);
    workspace.close_coder_job("agent-1");
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.coder_restore = vec![Some(PersistedAgentSession {
        repo_path: repo.path.clone(),
        session_id: "agent-1".to_owned(),
        selected_file: 0,
        panel: ReviewerPanelTab::Diff,
        show_hidden_comments: false,
    })];
    app.coder_restore_active = Some(0);

    app.restore_coder_sessions_for_repo(&repo);
    let envelope = commands.try_recv().expect("list agent sessions");
    let target = app
        .pending
        .get(&envelope.request_id)
        .and_then(|pending| pending.target.clone());
    app.route_review_event(
        &Event::CommandCompleted {
            request_id: envelope.request_id,
            result: git_centola_types::CommandResult::AgentSessions {
                sessions: vec![sample_agent_job(
                    "agent-1",
                    git_centola_types::AgentJobState::Paused {
                        reason: "paused".to_owned(),
                        commits: Vec::new(),
                    },
                )],
            },
        },
        Some(PendingRequest {
            target,
            repo: Some(repo.id),
            kind: CommandKind::ListAgentSessions,
            label: None,
        }),
    );

    assert_eq!(app.coder.sessions.len(), 1);
    assert!(!app.workspace.coder_job_closed("agent-1"));
    assert_eq!(app.coder.active, Some(0));
}

#[test]
fn watcher_restarts_with_new_ignore_globs() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path().join("repo");
    std::fs::create_dir_all(root.join(".git")).expect(".git");
    let info = git_centola_types::RepoInfo {
        id: RepoId(12),
        path: root.clone(),
        git_dir: root.join(".git"),
        name: "repo".to_owned(),
    };
    let mut workspace = Workspace::default();
    workspace.open_repo(info.clone());
    let (mut app, _commands) = app_with_workspace(workspace);

    app.sync_watcher();
    assert!(app.watcher.is_some());

    // Unchanged globs (same public settings) must not respawn the watcher.
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(1),
            result: git_centola_types::CommandResult::SettingsUpdated {
                settings: Settings::default().public(),
            },
        })
        .expect("queue settings event");
    app.drain_events(&egui::Context::default());
    assert!(app.watcher.is_some());

    let updated = Settings {
        ignore_globs: vec!["**/*.tmp".to_owned()],
        ..Settings::default()
    };
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(2),
            result: git_centola_types::CommandResult::SettingsUpdated {
                settings: updated.public(),
            },
        })
        .expect("queue settings event");
    app.drain_events(&egui::Context::default());

    assert_eq!(app.ignore_globs, vec!["**/*.tmp".to_owned()]);
    assert!(app.watcher.is_some());
    assert_eq!(app.watcher_repo, Some(info.id));
}

#[test]
fn watcher_stops_when_the_git_tab_is_not_shown() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path().join("repo");
    std::fs::create_dir_all(root.join(".git")).expect(".git");
    let info = git_centola_types::RepoInfo {
        id: RepoId(11),
        path: root.clone(),
        git_dir: root.join(".git"),
        name: "repo".to_owned(),
    };
    let mut workspace = Workspace::default();
    workspace.open_repo(info.clone());
    let (mut app, _commands) = app_with_workspace(workspace);

    app.sync_watcher();
    assert!(app.watcher.is_some());
    assert_eq!(app.watcher_repo, Some(info.id));

    // Repeated sync for the same repo must not respawn the watcher.
    app.watcher_repo = Some(info.id);
    app.sync_watcher();
    assert!(app.watcher.is_some());

    // Leaving the git tab arms a grace period instead of stopping at once.
    app.page = AppPage::Editor;
    app.sync_watcher();
    assert!(app.watcher.is_some());
    assert_eq!(app.watcher_repo, Some(info.id));
    assert!(app.pending_watcher_stop().is_some());

    // Coming back inside the grace period keeps the same watcher, no respawn.
    app.page = AppPage::History;
    app.sync_watcher();
    assert!(app.watcher.is_some());
    assert_eq!(app.watcher_repo, Some(info.id));
    assert_eq!(app.pending_watcher_stop(), None);

    // Staying away past the deadline stops the watcher.
    app.page = AppPage::Coder;
    app.sync_watcher();
    assert!(app.watcher.is_some());
    app.watcher_stop_deadline = Some(std::time::Instant::now());
    app.sync_watcher();
    assert!(app.watcher.is_none());
    assert_eq!(app.watcher_repo, None);
    assert_eq!(app.pending_watcher_stop(), None);

    // Another page without a watcher keeps it stopped and arms nothing.
    app.page = AppPage::Settings;
    app.sync_watcher();
    assert!(app.watcher.is_none());
    assert_eq!(app.pending_watcher_stop(), None);

    app.page = AppPage::History;
    app.sync_watcher();
    assert!(app.watcher.is_some());
    assert_eq!(app.watcher_repo, Some(info.id));
}

#[test]
fn watcher_is_not_started_without_an_active_repo_tab() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.sync_watcher();
    assert!(app.watcher.is_none());
    assert_eq!(app.watcher_repo, None);
}

#[test]
fn sidebar_skills_item_opens_the_skills_page_and_stays_in_the_footer() {
    use egui_kittest::{Harness, kittest::Queryable};

    for collapsed in [false, true] {
        let mut workspace = Workspace::default();
        workspace.set_sidebar_collapsed(collapsed);
        let (mut app, _commands) = app_with_workspace(workspace);
        app.skills.skills_enabled = true;
        let size = if collapsed {
            [SIDEBAR_COLLAPSED_WIDTH, 640.0]
        } else {
            [240.0, 640.0]
        };
        let mut harness = Harness::builder()
            .with_size(size)
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, app: &mut CentolaApp| {
                    let margin = app.sidebar_margin();
                    egui::Frame::new()
                        .inner_margin(margin)
                        .show(ui, |ui| app.sidebar(ui));
                },
                app,
            );
        harness.run();

        let skills = harness.get_by_label("Skills").rect();
        let settings = harness.get_by_label("Settings").rect();
        assert!(
            skills.bottom() <= settings.top(),
            "Skills nav item should sit above Settings (collapsed={collapsed})"
        );

        harness.get_by_label("Skills").click();
        harness.run();
        assert_eq!(harness.state().page, AppPage::Skills);

        harness.get_by_label("Settings").click();
        harness.run();
        assert_eq!(harness.state().page, AppPage::Settings);
        assert_eq!(
            harness.get_by_label("Skills").rect().top(),
            skills.top(),
            "Skills moved after switching pages (collapsed={collapsed})"
        );
    }
}

#[test]
fn sidebar_hides_the_skills_item_until_skills_are_enabled() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (app, _commands) = app_with_workspace(Workspace::default());
    let mut harness = Harness::builder()
        .with_size([240.0, 640.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                let margin = app.sidebar_margin();
                egui::Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| app.sidebar(ui));
            },
            app,
        );
    harness.run();
    assert!(harness.query_by_label("Skills").is_none());
    assert!(harness.query_by_label("Settings").is_some());
}

#[test]
fn toggling_a_skill_emits_set_skill_enabled() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.skills.loaded = true;
    app.skills.repositories_loaded = true;
    app.skills.skills = vec![git_centola_types::PublicSkill {
        id: "review".to_owned(),
        name: "Code review".to_owned(),
        description: "Review changes".to_owned(),
        enabled: true,
        source: "local".to_owned(),
        bytes: 12,
    }];
    let mut harness = Harness::builder()
        .with_size([800.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.skills_page(ui), app);
    harness.run();

    let checkboxes: Vec<_> = harness
        .query_all_by_role(egui::accesskit::Role::CheckBox)
        .collect();
    assert_eq!(
        checkboxes.len(),
        3,
        "the skills page should have Select all plus the per-skill select and enable checkboxes"
    );
    // Last checkbox in the row is the enable toggle.
    checkboxes[2].click();
    harness.run();

    let mut toggled = false;
    while let Ok(envelope) = commands.try_recv() {
        if matches!(
            envelope.command,
            Command::SetSkillEnabled { id, enabled }
                if id == "review" && !enabled
        ) {
            toggled = true;
        }
    }
    assert!(toggled, "expected a SetSkillEnabled command");
}

#[test]
fn failed_skill_toggle_reloads_the_skill_list() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.skills.skills = vec![skill("one")];
    app.event_tx
        .try_send(Event::CommandFailed {
            request_id: git_centola_types::RequestId(98),
            command: git_centola_types::CommandKind::SetSkillEnabled,
            error: git_centola_types::ErrorPayload::new(
                "skill_failed",
                "could not update skill",
                "",
            ),
        })
        .expect("queue failure");
    app.drain_events(&egui::Context::default());

    let mut reloaded = false;
    while let Ok(envelope) = commands.try_recv() {
        if matches!(envelope.command, Command::ListSkills) {
            reloaded = true;
        }
    }
    assert!(reloaded, "a failed toggle must reload the skills from disk");
    assert_eq!(app.skills.error.as_deref(), Some("could not update skill"));
}

fn skills_app(skills: Vec<git_centola_types::PublicSkill>) -> CentolaApp {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.skills.loaded = true;
    app.skills.repositories_loaded = true;
    app.skills.skills_enabled = true;
    app.skills.skills = skills;
    app
}

fn skill(id: &str) -> git_centola_types::PublicSkill {
    git_centola_types::PublicSkill {
        id: id.to_owned(),
        name: id.to_owned(),
        description: "d".to_owned(),
        enabled: true,
        source: "local".to_owned(),
        bytes: 12,
    }
}

#[test]
fn select_all_ticks_every_skill_and_remove_selected_asks_to_confirm() {
    use egui_kittest::{Harness, kittest::Queryable};

    let app = skills_app(vec![skill("one"), skill("two")]);
    let mut harness = Harness::builder()
        .with_size([800.0, 800.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, app: &mut CentolaApp| {
                app.skills_page(ui);
                let actions = app.dialogs.show_all(ui.ctx(), false);
                app.handle_dialog_actions(ui.ctx(), actions);
            },
            app,
        );
    harness.run();

    assert!(harness.query_by_label("Remove selected").is_none());
    harness.get_by_label("Select all").click();
    harness.run_steps(2);
    assert_eq!(
        harness.state().skills.selected_ids(),
        vec!["one".to_owned(), "two".to_owned()]
    );
    assert!(harness.query_by_label("2 selected").is_some());

    harness.get_by_label("Remove selected").click();
    harness.run_steps(2);
    assert!(harness.state().dialogs.confirm.open);
    assert_eq!(harness.state().dialogs.confirm.title, "Remove 2 skills?");
    assert_eq!(
        harness.state().dialogs.confirm.intent,
        Some(ConfirmIntent::DeleteSkills {
            ids: vec!["one".to_owned(), "two".to_owned()],
        })
    );
}

#[test]
fn confirming_skill_removal_sends_one_delete_per_skill() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.skills.loaded = true;
    app.skills.skills = vec![skill("one"), skill("two")];
    app.skills.selected.insert("one".to_owned());
    app.skills.selected.insert("two".to_owned());

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::Confirm(ConfirmIntent::DeleteSkills {
            ids: vec!["one".to_owned(), "two".to_owned()],
        })],
    );

    let mut deleted = Vec::new();
    while let Ok(envelope) = commands.try_recv() {
        if let Command::DeleteSkill { id } = envelope.command {
            deleted.push(id);
        }
    }
    assert_eq!(deleted, vec!["one".to_owned(), "two".to_owned()]);
}

#[test]
fn removing_a_single_skill_asks_for_confirmation_instead_of_deleting_immediately() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.skills.loaded = true;
    app.skills.skills = vec![skill("one")];

    app.handle_dialog_actions(
        &egui::Context::default(),
        vec![DialogAction::DeleteSkill {
            id: "one".to_owned(),
        }],
    );

    assert!(app.dialogs.confirm.open);
    assert_eq!(
        app.dialogs.confirm.intent,
        Some(ConfirmIntent::DeleteSkills {
            ids: vec!["one".to_owned()],
        })
    );
    assert!(commands.try_recv().is_err(), "no delete before confirming");
}

#[test]
fn bulk_enable_and_disable_buttons_apply_to_selected_skills() {
    use egui_kittest::{Harness, kittest::Queryable};

    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    app.skills.loaded = true;
    app.skills.repositories_loaded = true;
    app.skills.skills_enabled = true;
    app.skills.skills = vec![skill("one"), skill("two"), skill("three")];
    app.skills.selected.insert("one".to_owned());
    app.skills.selected.insert("three".to_owned());
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.skills_page(ui), app);
    harness.run();

    harness.get_by_label("Disable all").click();
    harness.run_steps(2);
    let mut disabled = Vec::new();
    while let Ok(envelope) = commands.try_recv() {
        if let Command::SetSkillEnabled { id, enabled } = envelope.command
            && !enabled
        {
            disabled.push(id);
        }
    }
    assert_eq!(disabled, vec!["one".to_owned(), "three".to_owned()]);
    let skills = &harness.state().skills;
    assert!(!skills.skills[0].enabled);
    assert!(skills.skills[1].enabled);
    assert!(!skills.skills[2].enabled);

    harness.get_by_label("Enable all").click();
    harness.run_steps(2);
    let mut enabled = Vec::new();
    while let Ok(envelope) = commands.try_recv() {
        if let Command::SetSkillEnabled {
            id,
            enabled: was_enabled,
        } = envelope.command
            && was_enabled
        {
            enabled.push(id);
        }
    }
    assert_eq!(enabled, vec!["one".to_owned(), "three".to_owned()]);
}

#[test]
fn showing_bulk_skill_actions_does_not_shift_the_table_down() {
    use egui_kittest::{Harness, kittest::Queryable};

    let app = skills_app(vec![skill("one"), skill("two")]);
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.skills_page(ui), app);
    harness.run();

    let header_before = harness.get_by_label("Name").rect();
    assert!(harness.query_by_label("Remove selected").is_none());

    harness.get_by_label("Select all").click();
    harness.run_steps(2);

    let header_after = harness.get_by_label("Name").rect();
    let select_all = harness.get_by_label("Select all").rect();
    let remove = harness.get_by_label("Remove selected").rect();
    assert_eq!(
        header_before.top(),
        header_after.top(),
        "appearing bulk actions must not push the table down: before={header_before:?} after={header_after:?}"
    );
    assert!(
        (select_all.center().y - remove.center().y).abs() < 1.0,
        "toolbar controls should share one row: select_all={select_all:?} remove={remove:?}"
    );
}

#[test]
fn skills_page_shows_status_messages_in_its_status_bar() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut app = skills_app(vec![skill("one")]);
    app.skills.status = Some("Removed \"one\"".to_owned());
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.skills_page(ui), app);
    harness.run();

    let message = harness.get_by_label("Removed \"one\"").rect();
    let select_all = harness.get_by_label("Select all").rect();
    assert!(
        message.top() > select_all.bottom(),
        "status message should sit in the bottom bar, below the page body: message={message:?} toolbar={select_all:?}"
    );
    assert!(
        message.left() < select_all.left(),
        "status message should align to the bar frame, not the page body margin: message={message:?} toolbar={select_all:?}"
    );
}

#[test]
fn skills_errors_win_over_the_last_status_message_in_the_bar() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut app = skills_app(vec![skill("one")]);
    app.skills.status = Some("Removed \"one\"".to_owned());
    app.skills.error = Some("could not remove skill".to_owned());
    let mut harness = Harness::builder()
        .with_size([900.0, 600.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut CentolaApp| app.skills_page(ui), app);
    harness.run();

    assert!(harness.query_by_label("could not remove skill").is_some());
    assert!(harness.query_by_label("Removed \"one\"").is_none());
}

#[test]
fn selection_drops_ids_that_no_longer_exist() {
    let mut state = SkillsPageState {
        skills: vec![skill("one")],
        ..SkillsPageState::default()
    };
    state.selected.insert("one".to_owned());
    state.selected.insert("gone".to_owned());
    state.retain_selection();
    assert_eq!(state.selected_ids(), vec!["one".to_owned()]);
    assert!(state.all_selected());
    state.set_all_selected(false);
    assert!(!state.all_selected());
    assert!(state.selected_ids().is_empty());
}

#[test]
fn closing_a_repo_with_an_active_agent_session_is_refused() {
    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/repo", 7));
    let (mut app, mut commands) = app_with_workspace(workspace);
    app.coder.add_coder_session(
        RepoId(7),
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Running,
        )),
    );
    if let Some(session) = app.coder.sessions.first_mut() {
        session.repo_path = PathBuf::from("/tmp/repo");
    }

    app.close_tab(0, Some(0));

    assert_eq!(app.workspace.tabs().len(), 1, "repo tab stays open");
    assert!(
        app.state
            .error
            .as_deref()
            .is_some_and(|error| error.contains("active")),
        "close must explain the active session: {:?}",
        app.state.error
    );
    assert!(
        commands.try_recv().is_err(),
        "no CloseRepo command may be sent while a session is active"
    );
    assert_eq!(app.coder.sessions.len(), 1);
}

#[test]
fn closing_a_repo_with_unsaved_editor_files_is_refused() {
    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/repo", 7));
    let (mut app, mut commands) = app_with_workspace(workspace);
    let key = app.editor.alloc_key();
    app.editor.open(
        key,
        RepoId(7),
        PathBuf::from("/tmp/repo"),
        "src/main.rs".to_owned(),
        crate::editor::EditorSource::Worktree,
    );
    let tab = app.editor.tab_mut(key).expect("editor tab");
    tab.loaded = true;
    tab.original = "old".to_owned();
    tab.content = "changed".to_owned();
    assert!(tab.dirty());

    app.close_tab(0, Some(0));

    assert_eq!(app.workspace.tabs().len(), 1, "repo tab stays open");
    assert_eq!(
        app.editor.tabs.len(),
        1,
        "dirty editor tab is not discarded"
    );
    assert!(
        app.state
            .error
            .as_deref()
            .is_some_and(|error| error.contains("unsaved changes")),
        "close must explain the unsaved files: {:?}",
        app.state.error
    );
    assert!(
        commands.try_recv().is_err(),
        "no CloseRepo command may be sent while editor files are dirty"
    );
}

#[test]
fn closing_a_repo_closes_its_editor_tabs_and_agent_sessions() {
    let mut workspace = Workspace::default();
    workspace.open_repo(repo("/tmp/repo", 7));
    workspace.open_repo(repo("/tmp/other", 8));
    let (mut app, mut commands) = app_with_workspace(workspace);

    let repo_key = app.editor.alloc_key();
    app.editor.open(
        repo_key,
        RepoId(7),
        PathBuf::from("/tmp/repo"),
        "src/main.rs".to_owned(),
        crate::editor::EditorSource::Worktree,
    );
    let other_key = app.editor.alloc_key();
    app.editor.open(
        other_key,
        RepoId(8),
        PathBuf::from("/tmp/other"),
        "src/lib.rs".to_owned(),
        crate::editor::EditorSource::Worktree,
    );

    app.coder.add_coder_session(
        RepoId(7),
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Paused {
                reason: "stopped".to_owned(),
                commits: Vec::new(),
            },
        )),
    );
    if let Some(session) = app.coder.sessions.first_mut() {
        session.repo_path = PathBuf::from("/tmp/repo");
    }
    app.coder.add_coder_session(RepoId(8), None);
    if let Some(session) = app.coder.sessions.last_mut() {
        session.repo_path = PathBuf::from("/tmp/other");
    }

    app.close_tab(0, Some(0));

    assert_eq!(app.workspace.tabs().len(), 1);
    assert_eq!(app.editor.tabs.len(), 1);
    assert_eq!(app.editor.tabs[0].repo_path, PathBuf::from("/tmp/other"));
    assert_eq!(app.coder.sessions.len(), 1);
    assert_eq!(app.coder.sessions[0].repo_path, PathBuf::from("/tmp/other"));
    let mut closed = Vec::new();
    while let Ok(envelope) = commands.try_recv() {
        closed.push(envelope.command);
    }
    assert!(
        closed
            .iter()
            .any(|command| matches!(command, Command::CloseRepo { repo } if *repo == RepoId(7))),
        "closing the tab must tell the backend to close the repo: {closed:?}"
    );
}

fn settle_web_interface(app: &mut CentolaApp) {
    for _ in 0..2000 {
        if !app.pump_web_interface() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("web interface did not settle");
}

#[test]
fn web_interface_lifecycle_follows_coder_settings() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let (bridge_tx, _bridge_rx) = mpsc::channel(8);
    let bridge = git_centola_web::CommandBridge::new(bridge_tx);
    let (notice_tx, notice_rx) = mpsc::unbounded_channel();
    let certs = tempfile::tempdir().expect("cert dir");
    app.web = web::WebInterface::new(bridge, notice_tx, notice_rx, certs.path().to_path_buf());

    let mut settings = git_centola_types::PublicAgentSettings {
        web_enabled: true,
        web_bind_ip: "127.0.0.1".parse().expect("ip"),
        web_port: 0,
        ..Default::default()
    };

    // Enabling the web interface without a token generates and saves one
    // instead of opening a prompt.
    app.configure_web_interface(&settings);
    settle_web_interface(&mut app);
    assert!(
        !app.dialogs.prompt.open,
        "no popup asks for the token: {:?}",
        app.dialogs.prompt.title
    );
    assert!(
        app.dialogs
            .settings
            .coder_web_runtime_status
            .contains("running"),
        "{}",
        app.dialogs.settings.coder_web_runtime_status
    );
    let generated_url = app.dialogs.settings.coder_web_url.clone();
    assert!(
        generated_url.starts_with("https://127.0.0.1:"),
        "{generated_url}"
    );
    assert!(generated_url.contains("?token="), "{generated_url}");
    assert!(app.dialogs.settings.coder_web_has_token);
    let mut generated_token: Option<String> = None;
    let mut commands = _commands;
    while let Ok(envelope) = commands.try_recv() {
        if let Command::UpdateSettings { patch } = envelope.command
            && let Some(token) = patch
                .agent
                .as_ref()
                .and_then(|agent| agent.web_token.clone())
        {
            generated_token = Some(token);
        }
    }
    let generated_token = generated_token.expect("the generated token is saved in the settings");
    assert!(
        generated_url.contains(&format!("token={generated_token}")),
        "{generated_url}"
    );

    app.web.set_token("manual-token");
    app.configure_web_interface(&settings);
    settle_web_interface(&mut app);
    assert!(
        app.dialogs
            .settings
            .coder_web_runtime_status
            .contains("running"),
        "{}",
        app.dialogs.settings.coder_web_runtime_status
    );
    let url = app.dialogs.settings.coder_web_url.clone();
    assert!(url.starts_with("https://127.0.0.1:"), "{url}");
    assert!(url.contains("token=manual-token"), "{url}");
    assert!(app.dialogs.settings.coder_web_has_token);

    // The same settings keep the running server and its token.
    let port = url
        .trim_start_matches("https://127.0.0.1:")
        .split('?')
        .next()
        .and_then(|port| port.parse::<u16>().ok())
        .expect("ephemeral port");
    settings.web_port = port;
    app.configure_web_interface(&settings);
    settle_web_interface(&mut app);
    assert_eq!(app.dialogs.settings.coder_web_url, url);

    // Regenerating the token restarts the server with the new token.
    app.regenerate_web_token();
    settle_web_interface(&mut app);
    let regenerated = app.dialogs.settings.coder_web_url.clone();
    assert_ne!(regenerated, url);
    assert!(regenerated.contains("?token="), "{regenerated}");
    assert!(!regenerated.contains("token=manual-token"), "{regenerated}");
    let mut saved_token: Option<String> = None;
    while let Ok(envelope) = commands.try_recv() {
        if let Command::UpdateSettings { patch } = envelope.command
            && let Some(token) = patch
                .agent
                .as_ref()
                .and_then(|agent| agent.web_token.clone())
        {
            saved_token = Some(token);
        }
    }
    let saved_token = saved_token.expect("the generated token is saved in the settings");
    assert!(
        regenerated.contains(&format!("token={saved_token}")),
        "{regenerated}"
    );

    // A token saved explicitly is used and starts the server.
    settings.web_enabled = false;
    app.configure_web_interface(&settings);
    settle_web_interface(&mut app);
    assert!(app.dialogs.settings.coder_web_url.is_empty());
    settings.web_enabled = true;
    app.web.set_token("");
    app.configure_web_interface(&settings);
    settle_web_interface(&mut app);
    assert!(!app.dialogs.prompt.open, "no popup asks for the token");
    app.save_web_token("typed-token".to_owned());
    settle_web_interface(&mut app);
    assert!(!app.dialogs.prompt.open, "no popup asks for the token");
    assert!(
        app.dialogs
            .settings
            .coder_web_url
            .contains("token=typed-token")
    );

    settings.web_enabled = false;
    app.configure_web_interface(&settings);
    settle_web_interface(&mut app);
    assert!(app.dialogs.settings.coder_web_url.is_empty());
    assert!(
        app.dialogs
            .settings
            .coder_web_runtime_status
            .contains("off")
    );
}

#[test]
fn web_notices_refresh_coder_sessions() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let (bridge_tx, _bridge_rx) = mpsc::channel(8);
    let bridge = git_centola_web::CommandBridge::new(bridge_tx);
    let (notice_tx, notice_rx) = mpsc::unbounded_channel();
    let certs = tempfile::tempdir().expect("cert dir");
    app.web = web::WebInterface::new(
        bridge,
        notice_tx.clone(),
        notice_rx,
        certs.path().to_path_buf(),
    );

    notice_tx
        .send(git_centola_web::WebNotice::CoderSessionsChanged { repo: RepoId(3) })
        .expect("notice");
    app.drain_web_notices();
    let envelope = commands.try_recv().expect("refresh command");
    assert!(matches!(
        envelope.command,
        Command::ListAgentSessions { repo } if repo == RepoId(3)
    ));
    assert!(matches!(
        app.pending.get(&envelope.request_id).and_then(|pending| pending.target.as_ref()),
        Some(PendingTarget::CoderJobList { repo }) if *repo == RepoId(3)
    ));
}

#[test]
fn web_session_refresh_closes_tabs_for_sessions_deleted_in_the_browser() {
    let (mut app, mut commands) = app_with_workspace(Workspace::default());
    let repo = RepoId(7);
    app.coder.add_coder_session(
        repo,
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Paused {
                reason: "stopped".to_owned(),
                commits: Vec::new(),
            },
        )),
    );
    let (bridge_tx, _bridge_rx) = mpsc::channel(8);
    let bridge = git_centola_web::CommandBridge::new(bridge_tx);
    let (notice_tx, notice_rx) = mpsc::unbounded_channel();
    let certs = tempfile::tempdir().expect("cert dir");
    app.web = web::WebInterface::new(
        bridge,
        notice_tx.clone(),
        notice_rx,
        certs.path().to_path_buf(),
    );

    notice_tx
        .send(git_centola_web::WebNotice::CoderSessionsChanged { repo })
        .expect("notice");
    app.drain_web_notices();
    let envelope = commands.try_recv().expect("refresh command");
    let target = app
        .pending
        .get(&envelope.request_id)
        .and_then(|pending| pending.target.clone());
    app.route_review_event(
        &Event::CommandCompleted {
            request_id: envelope.request_id,
            result: git_centola_types::CommandResult::AgentSessions {
                sessions: Vec::new(),
            },
        },
        Some(PendingRequest {
            target,
            repo: Some(repo),
            kind: CommandKind::ListAgentSessions,
            label: None,
        }),
    );
    assert!(app.coder.sessions.is_empty());
}

#[test]
fn web_notices_close_the_clicked_coder_session_tab() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let key = app.coder.add_coder_session(
        RepoId(7),
        Some(sample_agent_job(
            "agent-1",
            git_centola_types::AgentJobState::Paused {
                reason: "stopped".to_owned(),
                commits: Vec::new(),
            },
        )),
    );
    app.coder.set_active_key(key);
    let (bridge_tx, _bridge_rx) = mpsc::channel(8);
    let bridge = git_centola_web::CommandBridge::new(bridge_tx);
    let (notice_tx, notice_rx) = mpsc::unbounded_channel();
    let certs = tempfile::tempdir().expect("cert dir");
    app.web = web::WebInterface::new(
        bridge,
        notice_tx.clone(),
        notice_rx,
        certs.path().to_path_buf(),
    );

    notice_tx
        .send(git_centola_web::WebNotice::CloseCoderSession {
            repo: RepoId(7),
            job_id: "agent-1".to_owned(),
        })
        .expect("notice");
    app.drain_web_notices();
    assert!(app.coder.sessions.is_empty());
    assert!(app.workspace.coder_job_closed("agent-1"));
}

#[test]
fn web_origin_command_results_are_ignored_by_the_desktop_ui() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    app.state.repo = None;
    app.event_tx
        .try_send(Event::CommandCompleted {
            request_id: RequestId(git_centola_web::WEB_REQUEST_ID_BASE),
            result: git_centola_types::CommandResult::RepoOpened {
                repo: repo("/tmp/web-origin", 9),
            },
        })
        .expect("event");
    app.drain_events(&egui::Context::default());
    assert!(app.state.repo.is_none());
}

#[test]
fn event_draining_is_bounded_per_frame_and_resumes() {
    let (mut app, _commands) = app_with_workspace(Workspace::default());
    let total = crate::app::events::EVENT_BUDGET_PER_FRAME + 5;
    let (tx, rx) = mpsc::channel(total);
    app.event_tx = EventChannel::new(tx);
    app.event_rx = rx;
    for index in 0..total {
        app.event_tx
            .try_send(Event::RepoChanged {
                repo: RepoId(index as u64 + 1),
            })
            .expect("queue event");
    }
    let context = egui::Context::default();
    app.drain_events(&context);
    let remaining = app.event_rx.try_recv();
    assert!(
        remaining.is_ok(),
        "events beyond the per-frame budget stay queued for the next frame"
    );
    app.drain_events(&context);
    assert!(
        app.event_rx.try_recv().is_err(),
        "the next frame drains the remaining events"
    );
}

/// While the desktop UI stops draining its event channel (busy rendering a
/// large agent response), the forwarder must keep answering browser requests
/// instead of blocking on the full UI channel and stalling the serial
/// dispatcher.
#[tokio::test]
async fn web_requests_are_answered_while_the_ui_event_channel_is_full() {
    let (dispatch_tx, dispatch_rx) = mpsc::channel(8);
    let (ui_tx, mut ui_rx) = mpsc::channel(1);
    let ui_events = EventChannel::new(ui_tx);
    let (commands_tx, mut commands_rx) = mpsc::channel(8);
    let bridge = git_centola_web::CommandBridge::new(commands_tx);
    tokio::spawn(web::forward_dispatch_events(
        dispatch_rx,
        bridge.clone(),
        ui_events,
    ));

    // Two dispatcher events: the first fills the single-slot UI channel, the
    // second has nowhere to go while the UI is stuck. Neither may block the
    // forwarder from draining the next web completion.
    dispatch_tx
        .send(Event::RepoChanged { repo: RepoId(1) })
        .await
        .expect("first event");
    dispatch_tx
        .send(Event::RepoChanged { repo: RepoId(2) })
        .await
        .expect("second event");
    let web_request = {
        let bridge = bridge.clone();
        tokio::spawn(async move { bridge.execute(Command::ListRepos).await })
    };
    let envelope = commands_rx
        .recv()
        .await
        .expect("web command reaches the dispatcher");
    dispatch_tx
        .send(Event::CommandCompleted {
            request_id: envelope.request_id,
            result: git_centola_types::CommandResult::RepoList { repos: Vec::new() },
        })
        .await
        .expect("web completion");

    let result = tokio::time::timeout(std::time::Duration::from_secs(2), web_request)
        .await
        .expect("web request is answered without the UI draining")
        .expect("join")
        .expect("result");
    assert!(
        matches!(result, git_centola_types::CommandResult::RepoList { repos } if repos.is_empty())
    );

    // Once the UI drains again, the backlog is delivered in arrival order
    // without losing any event.
    assert!(matches!(
        ui_rx.recv().await.expect("first UI event"),
        Event::RepoChanged { repo: RepoId(1) }
    ));
    let mut saw_second_repo = false;
    let mut saw_completion = false;
    for _ in 0..256 {
        while let Ok(event) = ui_rx.try_recv() {
            match event {
                Event::RepoChanged { repo: RepoId(2) } => saw_second_repo = true,
                Event::CommandCompleted { .. } => saw_completion = true,
                _ => {}
            }
        }
        if saw_second_repo && saw_completion {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(
        saw_second_repo,
        "the queued repo event must still reach the UI"
    );
    assert!(saw_completion, "the web completion must also reach the UI");
}
