use super::*;

impl CentolaApp {
    pub fn new(
        creation_context: &eframe::CreationContext<'_>,
    ) -> Result<Self, Box<dyn Error + Send + Sync>> {
        let paths = AppPaths::discover()?;
        let settings = Settings::load(&paths).unwrap_or_default();
        let diff_view = settings.ui.diff_view;
        let ai_settings = settings.public().ai;
        let ai_available = ai_settings.is_configured();
        let ui_state_path = paths.state_dir().join("ui-state.json");
        let mut workspace = Workspace::load(&ui_state_path);
        let reviewer_restore_state = workspace.take_reviewer_restore();
        let reviewer_restore: Vec<Option<PersistedAgentSession>> = reviewer_restore_state
            .sessions
            .into_iter()
            .map(Some)
            .collect();
        let reviewer_restore_active = reviewer_restore_state.active;
        let coder_restore_state = workspace.take_coder_restore();
        let coder_restore: Vec<Option<PersistedAgentSession>> =
            coder_restore_state.sessions.into_iter().map(Some).collect();
        let coder_restore_active = coder_restore_state.active;
        let auditor_restore_state = workspace.take_auditor_restore();
        let auditor_restore: Vec<Option<PersistedAgentSession>> = auditor_restore_state
            .sessions
            .into_iter()
            .map(Some)
            .collect();
        let auditor_restore_active = auditor_restore_state.active;
        let editor_restore_state = workspace.take_editor_restore();
        let editor_restore_active = editor_restore_state
            .active
            .and_then(|index| editor_restore_state.tabs.get(index).cloned());
        let editor_restore = editor_restore_state.tabs;
        let mut open_session_repos: Vec<(PathBuf, String)> = Vec::new();
        for entry in coder_restore
            .iter()
            .chain(reviewer_restore.iter())
            .chain(auditor_restore.iter())
            .flatten()
        {
            let key = (entry.repo_path.clone(), entry.session_id.clone());
            if !open_session_repos.contains(&key) {
                open_session_repos.push(key);
            }
        }
        open_session_repos.sort();
        // Claim the restored session tabs before the startup sweep so its
        // orphan cleanup never stops a container that a restored session uses.
        let open_session_holds: Vec<git_centola_backend::agent::sandbox::OpenSessionHold> =
            open_session_repos
                .iter()
                .map(|(path, session_id)| {
                    git_centola_backend::agent::sandbox::hold_open_session_tab(path, session_id)
                })
                .collect();
        theme::apply(&creation_context.egui_ctx, settings.ui.theme);
        store_layout(&creation_context.egui_ctx, diff_view);
        let diff_viewer = DiffViewer::with_layout(diff_view);

        let web_cert_dir = paths.config_dir().join("web-tls");
        let backend = Backend::new(paths)?;
        let (commands, command_rx) = mpsc::channel(64);
        let (event_tx, event_rx) = mpsc::channel(256);
        let (dispatch_tx, dispatch_rx) = mpsc::channel(256);
        let (web_notice_raw_tx, mut web_notice_raw_rx) =
            mpsc::unbounded_channel::<git_centola_web::WebNotice>();
        let (web_notice_tx, web_notice_rx) =
            mpsc::unbounded_channel::<git_centola_web::WebNotice>();
        let repaint_context = creation_context.egui_ctx.clone();
        let event_tx = EventChannel::with_wake(event_tx, move || {
            repaint_context.request_repaint();
        });
        let repaint_dispatch = creation_context.egui_ctx.clone();
        let dispatch_tx = EventChannel::with_wake(dispatch_tx, move || {
            repaint_dispatch.request_repaint();
        });
        let cancel = CancellationToken::new();
        let runtime = Runtime::new()?;

        let repaint_notices = creation_context.egui_ctx.clone();
        runtime.spawn(async move {
            while let Some(notice) = web_notice_raw_rx.recv().await {
                repaint_notices.request_repaint();
                if web_notice_tx.send(notice).is_err() {
                    break;
                }
            }
        });
        let web_bridge = git_centola_web::CommandBridge::new(commands.clone());
        runtime.spawn(web::forward_dispatch_events(
            dispatch_rx,
            web_bridge.clone(),
            event_tx.clone(),
        ));
        runtime.block_on(backend.sweep_orphaned_sandboxes());
        runtime.spawn(run_dispatcher(
            backend,
            command_rx,
            dispatch_tx,
            cancel.clone(),
        ));

        let mut coder = AgentWindowState::coder();
        coder.vnc_enabled = settings.agent.vnc_enabled;
        let mut app = Self {
            state: AppState::default(),
            workspace,
            editor: EditorState::default(),
            commands,
            event_tx,
            event_rx,
            cancel,
            runtime: Some(runtime),
            watcher: None,
            watcher_repo: None,
            watcher_stop_deadline: None,
            next_request: 1,
            graph: GraphInteraction::default(),
            diff_viewer,
            diff_view,
            dialogs: Dialogs::default(),
            skills: SkillsPageState {
                skills_enabled: settings.skills.enabled,
                ..SkillsPageState::default()
            },
            sandboxes: SandboxesPageState::default(),
            page: AppPage::History,
            coder,
            reviewer: AgentWindowState::reviewer(),
            auditor: AgentWindowState::auditor(),
            theme: settings.ui.theme,
            ai_available,
            ai_settings,
            agent_finish_sound: settings.ui.agent_finish_sound,
            agent_completion: AgentCompletionWatcher::default(),
            review_rule: settings.review.clone(),
            audit_rule: settings.audit.clone(),
            ignore_globs: settings.ignore_globs.clone(),
            pending_theme: None,
            ui_state_path,
            last_activity_poll: 0.0,
            last_review_poll: 0.0,
            refresh_pending: false,
            last_refresh: None,
            reveal_detail: false,
            pending_open_file: None,
            detail_view: DetailView::default(),
            editor_restore,
            editor_restore_active,
            history_layout: None,
            history_layout_revision: 0,
            pending: HashMap::new(),
            sidebar_resized: false,
            title_tab_drag: None,
            reviewer_restore,
            reviewer_restore_active,
            coder_restore,
            coder_restore_active,
            auditor_restore,
            auditor_restore_active,
            open_session_repos,
            open_session_holds,
            web: web::WebInterface::new(web_bridge, web_notice_raw_tx, web_notice_rx, web_cert_dir),
        };
        app.web.set_token(settings.agent.web_token.clone());
        let agent_settings = settings.agent.public();
        app.configure_web_interface(&agent_settings);

        if let Some(path) = host::initial_repository() {
            app.state.repo_path = path.display().to_string();
            app.send_with_repo(
                None,
                Command::OpenRepo { path: path.clone() },
                Some(PendingTarget::OpenDirectory { path }),
            );
        } else if let Some(path) = app.workspace.active_path() {
            app.state.repo_path = path.display().to_string();
            app.send(Command::OpenRepo { path });
        }
        app.open_workspace_repos();
        Ok(app)
    }

    pub(in crate::app) fn open_workspace_repos(&mut self) {
        let paths: Vec<PathBuf> = self
            .workspace
            .tabs()
            .iter()
            .filter(|tab| tab.repo.is_none())
            .map(|tab| tab.path.clone())
            .collect();
        for path in paths {
            self.send_with(
                Command::OpenRepo { path },
                Some(PendingTarget::WorkspaceRepo),
            );
        }
    }

    pub(in crate::app) fn repo_path_for(&self, repo: RepoId) -> Option<PathBuf> {
        self.state
            .repo
            .as_ref()
            .filter(|info| info.id == repo)
            .map(|info| info.path.clone())
            .or_else(|| {
                self.workspace.tabs().iter().find_map(|tab| {
                    tab.repo
                        .as_ref()
                        .filter(|info| info.id == repo)
                        .map(|info| info.path.clone())
                })
            })
    }

    /// Reload agent sessions for a repository that just became available.
    pub(in crate::app) fn restore_reviewer_sessions_for_repo(
        &mut self,
        repo: &git_centola_types::RepoInfo,
    ) {
        for position in 0..self.reviewer_restore.len() {
            let matches = self.reviewer_restore[position]
                .as_ref()
                .is_some_and(|entry| same_path(&entry.repo_path, &repo.path));
            if !matches {
                continue;
            }
            let Some(entry) = self.reviewer_restore[position].take() else {
                continue;
            };
            let active = self.reviewer_restore_active == Some(position);
            self.send_with(
                Command::LoadReviewSession {
                    repo: repo.id,
                    session_id: entry.session_id.clone(),
                },
                Some(PendingTarget::ReviewerRestore {
                    repo: repo.id,
                    repo_path: entry.repo_path,
                    session_id: entry.session_id,
                    position,
                    selected_file: entry.selected_file,
                    panel: entry.panel,
                    show_hidden_comments: entry.show_hidden_comments,
                    active,
                }),
            );
        }
    }

    /// Reload the coder sessions that were open for a repository that just
    /// became available.
    pub(in crate::app) fn restore_coder_sessions_for_repo(
        &mut self,
        repo: &git_centola_types::RepoInfo,
    ) {
        let matches = self
            .coder_restore
            .iter()
            .flatten()
            .any(|entry| same_path(&entry.repo_path, &repo.path));
        if !matches {
            return;
        }
        self.send_with(
            Command::ListAgentSessions { repo: repo.id },
            Some(PendingTarget::CoderRestore { repo: repo.id }),
        );
    }

    pub(in crate::app) fn restore_coder_jobs(
        &mut self,
        repo: RepoId,
        jobs: &[git_centola_types::AgentJob],
    ) {
        let Some(repo_path) = self.repo_path_for(repo) else {
            return;
        };
        let mut restored = Vec::new();
        let mut missing = false;
        for (position, slot) in self.coder_restore.iter_mut().enumerate() {
            let Some(entry) = slot.as_ref() else {
                continue;
            };
            if !same_path(&entry.repo_path, &repo_path) {
                continue;
            }
            let session_id = entry.session_id.clone();
            let entry_path = entry.repo_path.clone();
            if let Some(job) = jobs.iter().find(|job| job.id == session_id).cloned() {
                let _ = slot.take();
                restored.push((position, entry_path, job));
            } else {
                missing = true;
            }
        }
        for (position, repo_path, job) in restored {
            self.workspace.reopen_coder_job(&job.id);
            let existing = self.coder.sessions.iter().position(|session| {
                session.repo == repo
                    && session
                        .coder
                        .as_ref()
                        .is_some_and(|agent| agent.jobs.iter().any(|current| current.id == job.id))
            });
            let key = if let Some(index) = existing {
                self.coder.sessions[index].id
            } else {
                let mut session = AgentSession::new_coder_with_job(repo, job);
                session.repo_path = repo_path;
                self.coder.insert_session_at(position, session)
            };
            if self.coder_restore_active == Some(position) {
                self.coder.set_active_key(key);
            }
        }
        if missing {
            self.coder
                .notice
                .set_error("could not restore some coder sessions");
        }
        self.persist_workspace();
    }

    /// Reload the auditor sessions that were open for a repository that just
    /// became available.
    pub(in crate::app) fn restore_auditor_sessions_for_repo(
        &mut self,
        repo: &git_centola_types::RepoInfo,
    ) {
        for position in 0..self.auditor_restore.len() {
            let matches = self.auditor_restore[position]
                .as_ref()
                .is_some_and(|entry| same_path(&entry.repo_path, &repo.path));
            if !matches {
                continue;
            }
            let Some(entry) = self.auditor_restore[position].take() else {
                continue;
            };
            let active = self.auditor_restore_active == Some(position);
            let session_id = entry.session_id.clone();
            self.send_with(
                Command::LoadAuditSession {
                    repo: repo.id,
                    session_id,
                },
                Some(PendingTarget::AuditorRestore {
                    repo: repo.id,
                    position,
                    entry,
                    active,
                }),
            );
        }
    }

    pub(in crate::app) fn send(&mut self, command: Command) {
        self.send_with(command, None);
    }

    pub(in crate::app) fn push_branch(
        &mut self,
        repo: RepoId,
        remote: String,
        branch: String,
        force_with_lease: bool,
    ) {
        self.dialogs
            .sync
            .start("Pushing…", format!("{branch} → {remote}"));
        self.send_with(
            Command::Push {
                repo,
                remote: remote.clone(),
                branch: branch.clone(),
                set_upstream: false,
                force_with_lease,
            },
            Some(PendingTarget::Push {
                remote,
                branch,
                force_with_lease,
            }),
        );
    }

    pub(in crate::app) fn send_with(&mut self, command: Command, target: Option<PendingTarget>) {
        self.send_with_repo(self.repo_id(), command, target);
    }

    pub(in crate::app) fn send_with_repo(
        &mut self,
        repo: Option<RepoId>,
        command: Command,
        target: Option<PendingTarget>,
    ) {
        let request_id = RequestId(self.next_request);
        self.next_request += 1;
        let kind = command.kind();
        let label = pending_action_label(&command);
        if matches!(command, Command::Cancel { .. }) {
            if let Err(error) = self
                .commands
                .try_send(CommandEnvelope::new(request_id, command))
            {
                self.state
                    .set_error(format!("backend unavailable: {error}"));
            }
            return;
        }
        if matches!(command, Command::LogPage { .. }) {
            self.state.track_log_page(request_id);
        }
        self.pending.insert(
            request_id,
            PendingRequest {
                target,
                repo,
                kind,
                label,
            },
        );
        if let Err(error) = self
            .commands
            .try_send(CommandEnvelope::new(request_id, command.clone()))
        {
            // Background housekeeping (status polls and refreshes) is issued
            // every half second; if the command queue is momentarily full,
            // drop the poll instead of surfacing an error dialog or leaking a
            // pending entry. User actions still report the failure.
            if kind.is_user_initiated() {
                self.pending.remove(&request_id);
                self.state
                    .set_error(format!("backend unavailable: {error}"));
            } else {
                self.pending.remove(&request_id);
                if matches!(command, Command::LogPage { .. }) {
                    self.state.history_loading = false;
                }
            }
        }
    }

    /// Reload the local view immediately, then fetch every remote so all
    /// remote-tracking branches (and deletions) reach the graph.
    pub(in crate::app) fn fetch_and_refresh(&mut self) {
        self.refresh();
        if let Some(repo) = self.repo_id() {
            self.send(Command::Fetch { repo });
        }
    }

    pub(in crate::app) fn refresh(&mut self) {
        let now = std::time::Instant::now();
        if self
            .last_refresh
            .is_some_and(|last| now.duration_since(last) < REFRESH_DEBOUNCE)
        {
            self.refresh_pending = true;
            return;
        }
        self.last_refresh = Some(now);
        self.refresh_pending = false;
        self.send_refresh_commands();
    }

    pub(in crate::app) fn send_refresh_commands(&mut self) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        self.send(Command::Status { repo });
        self.send(Command::LogPage {
            repo,
            skip: 0,
            limit: HISTORY_PAGE_SIZE as u32,
        });
        self.send(Command::Refs { repo });
        self.send(Command::Stashes { repo });
        self.send(Command::Conflicts { repo });
        self.send(Command::Remotes { repo });
        self.send(Command::RemoteStatus { repo });
        self.send(Command::Submodules { repo });
        self.send(Command::Worktrees { repo });
        self.send(Command::Activity);
    }
}
