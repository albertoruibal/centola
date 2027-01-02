(() => {
  "use strict";

  const state = {
    settings: null,
    repos: [],
    server: null,
    repoId: null,
    sessions: [],
    /** Selected coder session id and the repository that owns it. */
    selectedJobId: null,
    selectedJobRepoId: null,
    tabJobId: null,
    tabRepoId: null,
    tabHeartbeat: null,
    /** Stable id for this browser tab, so several tabs and browsers can
        watch the same session without releasing each other's holds. */
    clientTabId: null,
    job: null,
    turns: [],
    lastSessionsJson: "",
    lastJobJson: "",
    lastTurnsJson: "",
    lastTraceJson: "",
    /** Rendered conversation kept per session (turns, trace and the built
        transcript nodes), so switching back to a session tab shows its
        conversation instantly without waiting for history or re-rendering
        the markdown. */
    transcriptCache: new Map(),
    /** Key of the turns/trace currently rendered in the transcript, so a poll
        with no new messages or a cached switch-back skips rebuilding it. */
    lastTranscriptRenderKey: "",
    /** Session key whose status and conversation are being fetched, so the
        poll timer does not start a duplicate poll for the same switch. */
    loadingJobKey: "",
    lastTodosJson: "",
    /** Coder sessions open in restore dialog (unified saved-sessions list). */
    savedSessions: [],
    restoreOpen: false,
    sessionsSheetOpen: false,
    actionsOpen: false,
    composerOptionsOpen: false,
    composerOptionsTrigger: null,
    /** Latest state-derived session actions, mirrored in the actions menu. */
    jobActions: [],
    /** Coder session tabs open in the desktop app, mirrored here. */
    openTabIds: [],
    /** Session tabs opened from the web UI (new or restored), kept in the
        strip until the desktop mirror also lists them or they disappear. */
    webTabs: [],
    /** Session selected before a page refresh, restored once sessions load. */
    restoredSelection: null,
    desktopActiveJobId: null,
    /** Repository owning the desktop active tab, so ids stay unique across repos. */
    desktopActiveRepoId: null,
    lastActiveJson: "",
    /** Restore dialog repository chooser. */
    restoreRepoId: null,
    busy: false,
    /** True while a new session's start request is in flight (worktree and
        sandbox provisioning takes seconds on the backend). */
    starting: false,
    pollTicks: 0,
    /** Whether the initial state load ever succeeded. */
    loaded: false,
    loadingState: false,
    /** Set while requests fail, so a recovered backend clears the notice. */
    backendDown: false,
    backendErrorText: "",
    /** Consecutive read timeouts; transient while the backend runs a long command. */
    backendTimeouts: 0,
    /** Active second-level session view: "conversation" or "diff". */
    sessionTab: "conversation",
    lastDiffKey: "",
    lastDiffJobId: null,
    /** Loaded patch plus the selected file, layout and change navigation. */
    diffPatch: null,
    diffFiles: [],
    diffSelected: 0,
    diffLayout: "unified",
    diffChangeIndex: 0,
    /** True while scrolling down in a session has tucked away the title bar
        and Conversation/Diff tabs. */
    chromeHidden: false,
    /** Last scrollTop per scrollable session element, for direction detection. */
    scrollTops: new WeakMap(),
    /** Ignore scroll events caused by our own auto-scroll to the transcript end. */
    ignoreScrollUntil: 0,
    /** Force the next transcript render to jump to the newest message (after
        sending a prompt or answering a question). */
    scrollTranscriptToBottom: false,
    /** Last theme version rendered, so a desktop theme change reloads /theme.css. */
    themeVersion: null,
  };

  const $ = (id) => document.getElementById(id);

  /* The full-screen toggle is the last row of the session actions menu.
     Re-rendering the menu clears its children, so keep a reference to the
     element itself and re-append it after every render. */
  const fullscreenButton = $("fullscreen-toggle");

  /* Open/close animation support: the drawer and bottom sheet slide and fade
     in via CSS the moment hidden is removed, and closing adds .closing for the
     short exit animation before hidden is put back. */
  const OVERLAY_CLOSE_MS = 110;
  const overlayCloseTimers = new Map();

  function prefersReducedMotion() {
    return Boolean(
      window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches
    );
  }

  function revealOverlay(id) {
    const node = $(id);
    const timer = overlayCloseTimers.get(id);
    if (timer !== undefined) {
      clearTimeout(timer);
      overlayCloseTimers.delete(id);
    }
    node.classList.remove("closing");
    node.classList.remove("hidden");
  }

  function concealOverlay(id) {
    const node = $(id);
    if (node.classList.contains("hidden")) return;
    const timer = overlayCloseTimers.get(id);
    if (timer !== undefined) clearTimeout(timer);
    if (prefersReducedMotion()) {
      overlayCloseTimers.delete(id);
      node.classList.remove("closing");
      node.classList.add("hidden");
      return;
    }
    node.classList.add("closing");
    overlayCloseTimers.set(id, setTimeout(() => {
      overlayCloseTimers.delete(id);
      node.classList.remove("closing");
      node.classList.add("hidden");
    }, OVERLAY_CLOSE_MS));
  }

  /* One id per loaded page: heartbeats and close reports carry it so the
     server keeps a session held while any browser tab still has it open. */
  function newClientTabId() {
    if (window.crypto && typeof window.crypto.randomUUID === "function") {
      return window.crypto.randomUUID();
    }
    return `tab-${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
  }
  state.clientTabId = newClientTabId();

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = String(text);
    return node;
  }

  /** Abort a request the backend never answers so the UI never hangs on it. */
  const REQUEST_TIMEOUT_MS = 20000;
  /** A mutating command (merge, discard, start) can legitimately take minutes. */
  const MUTATION_TIMEOUT_MS = 120000;
  /** Quietly retry this many timed-out reads before calling the backend stalled. */
  const MAX_TRANSIENT_TIMEOUTS = 3;

  async function api(path, options = {}) {
    const init = {
      method: options.method || "GET",
      headers: { "Accept": "application/json" },
      credentials: "same-origin",
    };
    if (options.body !== undefined) {
      init.headers["Content-Type"] = "application/json";
      init.body = JSON.stringify(options.body);
    }
    const controller = typeof AbortController === "function" ? new AbortController() : null;
    let timer = null;
    if (controller) {
      const timeoutMs = init.method === "GET" ? REQUEST_TIMEOUT_MS : MUTATION_TIMEOUT_MS;
      init.signal = controller.signal;
      timer = window.setTimeout(() => controller.abort(), timeoutMs);
    }
    let response;
    let text;
    try {
      response = await fetch(path, init);
      text = await response.text();
    } catch (error) {
      // A dropped connection, a refused socket, or an aborted request means the
      // backend stopped answering. Browsers report those as a bare
      // "Failed to fetch" / "NetworkError" TypeError, which tells the user
      // nothing about their connection, so replace it with an explanation.
      const reason = error && error.name === "AbortError"
        ? "the backend did not respond"
        : "cannot reach the coder backend (the desktop app may have stopped or restarted)";
      const failure = new Error(reason);
      failure.status = 0;
      failure.network = true;
      // An abort is our own read deadline, not a dropped connection: tag it like
      // a backend timeout so a slow poll is retried quietly instead of flashing
      // "Reconnecting…" as if the connection had been lost.
      failure.code = error && error.name === "AbortError" ? "timeout" : "";
      throw failure;
    } finally {
      if (timer !== null) window.clearTimeout(timer);
    }
    let data = null;
    if (text) {
      try { data = JSON.parse(text); } catch (_) { data = { error: text }; }
    }
    if (!response.ok) {
      const message = response.status === 401
        ? "your web session expired — reload the page and sign in again"
        : (data && (data.error || data.message)) || `Request failed (${response.status})`;
      const error = new Error(message);
      error.status = response.status;
      error.code = (data && data.code) || "";
      error.data = data;
      throw error;
    }
    return data || {};
  }

  /* A failed poll means the backend is unreachable or stalled. Surface it so
     the user sees why nothing updates, and clear it once a poll succeeds. The
     pill stays short (it sits in the app bar) and carries the full reason in
     its tooltip; polls keep running so a restarted backend recovers by itself. */
  function isTimeoutError(error) {
    if (!error) return false;
    return error.code === "timeout" || /timed out/i.test(error.message || "");
  }

  /* The backend notice is the one place the connection failure is worded, so
     per-view error lines must not repeat the same sentence in the window. */
  function isBackendNotice(error) {
    return state.backendDown && Boolean(error) && error.message === state.backendErrorText;
  }

  /* Show an error inside a view unless the centred backend notice already says
     the same thing. */
  function setViewError(id, error) {
    const node = $(id);
    if (!node) return;
    node.textContent = isBackendNotice(error) ? "" : ((error && error.message) || "");
  }

  /* Returns whether the failure was surfaced. A read that misses its deadline
     while the backend is busy with a long command is retried quietly, so a
     transiently busy backend does not flash "backend request timed out". */
  function reportBackendFailure(error) {
    if (isTimeoutError(error)) {
      state.backendTimeouts += 1;
      if (state.backendTimeouts < MAX_TRANSIENT_TIMEOUTS) return false;
    } else {
      state.backendTimeouts = 0;
    }
    const message = (error && error.message) || "backend unavailable";
    state.backendDown = true;
    state.backendErrorText = message;
    const network = !error || error.status === 0;
    setStatus(network ? "Reconnecting…" : "Backend error", "error", message);
    $("repo-error").textContent = message;
    // Any copy of this failure an action already put in a view would now read
    // twice, once in the centred notice and once in the view.
    for (const id of ["session-error", "new-session-error", "restore-error"]) {
      const node = $(id);
      if (node && node.textContent === message) node.textContent = "";
    }
    return true;
  }

  /* A successful request clears the failure notice. If the page never loaded
     its state (the backend was down when it opened), reload it now so the app
     does not stay stuck on an empty screen after the backend comes back. */
  function reportBackendOk() {
    state.backendTimeouts = 0;
    setStatus("Connected", "ok", "");
    if (!state.backendDown) return;
    state.backendDown = false;
    if ($("repo-error").textContent === state.backendErrorText) {
      $("repo-error").textContent = "";
    }
    state.backendErrorText = "";
    if (!state.loaded) loadState();
  }

  /* A healthy connection is the quiet default: the top-bar pill only appears
     when the backend is unhealthy, while the sessions drawer keeps the plain
     text status always visible. */
  function setStatus(text, kind, detail) {
    const node = $("connection-status");
    node.textContent = text;
    node.className = "status-pill" + (kind ? " " + kind : "") + (kind === "ok" ? " hidden" : "");
    node.title = detail || "";
    const drawerNode = $("sessions-connection-status");
    if (drawerNode) {
      drawerNode.textContent = text;
      drawerNode.className = "sessions-connection-status" + (kind ? " " + kind : "");
      drawerNode.title = detail || "";
    }
  }

  /* Apply the resolved desktop theme. `/theme.css` is a same-origin
     stylesheet so the palette update does not need inline styles, which the
     server's Content Security Policy rejects. */
  function applyTheme(theme, version) {
    if (!theme) return;
    if (version !== null && version !== undefined && version !== state.themeVersion) {
      state.themeVersion = version;
      const link = document.getElementById("theme-stylesheet");
      if (link) link.href = `/theme.css?v=${encodeURIComponent(version)}`;
    }
    if (typeof theme.dark === "boolean") {
      document.documentElement.classList.toggle("theme-light", !theme.dark);
    }
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta && theme.canvas) {
      const { r, g, b } = theme.canvas;
      const hex = [r, g, b]
        .map((value) => Number(value).toString(16).padStart(2, "0"))
        .join("");
      meta.setAttribute("content", `#${hex}`);
    }
  }

  async function refreshTheme() {
    const data = await api("/api/theme");
    applyTheme(data.theme, data.themeVersion);
  }

  const STATE_ALIASES = {
    awaiting_input: "awaitingInput",
    awaitinginput: "awaitingInput",
    error: "failed",
  };

  function parseState(value) {
    if (typeof value === "string") {
      const kind = STATE_ALIASES[value] || value;
      return { kind, label: stateLabel(kind), body: {} };
    }
    if (value && typeof value === "object") {
      const raw = Object.keys(value)[0] || "unknown";
      const key = STATE_ALIASES[raw] || raw;
      const body = value[raw] || {};
      return { kind: key, label: stateLabel(key), body };
    }
    return { kind: "unknown", label: "Unknown", body: {} };
  }

  function stateLabel(kind) {
    switch (kind) {
      case "running": return "Running";
      case "awaitingInput": return "Needs answer";
      case "done": return "Done";
      case "paused": return "Paused";
      case "cancelled": return "Cancelled";
      case "failed": return "Failed";
      default: return kind || "Unknown";
    }
  }

  /* Active sessions are the ones the agent is still working on. */
  function isActiveState(kind) {
    return kind === "running" || kind === "awaitingInput";
  }

  /* Session tab status, mirroring the desktop app: "question" while the agent
     waits for the user's answer, "running" while it is working, "changes" when
     a paused or finished session still has changes to merge, and "idle"
     otherwise. */
  function sessionTabStatus(job) {
    if (!job) return "idle";
    const parsed = parseState(job.state);
    if (parsed.kind === "awaitingInput") return "question";
    if (isActiveState(parsed.kind)) return "running";
    return hasChangesToMerge(job) ? "changes" : "idle";
  }

  /* Whether a paused or finished session still has changes waiting for a
     merge, mirroring AgentJob::has_changes_to_merge on the desktop app:
     merged results, live checkouts, main-worktree sessions and a running
     merge loop have nothing left to merge. */
  function hasChangesToMerge(job) {
    if (!job) return false;
    if (job.merged || job.live || job.mainWorktree || job.mergeInProgress) return false;
    const parsed = parseState(job.state);
    if (isActiveState(parsed.kind)) return false;
    const stateCommits = parsed.body && Array.isArray(parsed.body.commits) ? parsed.body.commits : [];
    const jobCommits = Array.isArray(job.commits) ? job.commits : [];
    const hasCommits = stateCommits.length > 0 || jobCommits.length > 0;
    return Boolean(hasCommits || (job.diffBytes || 0) > 0);
  }

  function sessionStatusLabel(status) {
    if (status === "question") return "Needs your answer";
    if (status === "running") return "Running";
    if (status === "changes") return "Changes to merge";
    return "No changes to merge";
  }

  /* The session status mark shown at the left of session tabs and drawer
     rows: a blue question badge while waiting for an answer, a green dot while
     running, a hollow ring when there is nothing to merge, and an amber ringed
     dot when changes are waiting to merge. */
  function sessionStatusMark(status, title) {
    const mark = el("span", "session-status-mark " + status);
    const label = `${title} · ${sessionStatusLabel(status)}`;
    mark.title = sessionStatusLabel(status);
    mark.setAttribute("role", "img");
    mark.setAttribute("aria-label", label);
    return mark;
  }

  /* Session action icons, mirroring the desktop top-bar RunControl icons
     (icons/icon_paint.rs) so a web menu row reads as icon + label like the
     desktop toolbar button. The markup uses no style attributes (CSP allows
     only stylesheet and script-src 'self' resources). */
  const ACTION_ICON_PATHS = {
    pause: '<path d="M9 5v14M15 5v14" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"/>',
    play: '<path d="M7 4.5l12 7.5-12 7.5z" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linejoin="round"/>',
    cancel: '<path d="M6 6l12 12M18 6L6 18" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>',
    discard: '<path d="M6 6l12 12M18 6L6 18" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>',
    close: '<path d="M6 6l12 12M18 6L6 18" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>',
    rebase: '<circle cx="11.5" cy="5.5" r="2.1" fill="none" stroke="currentColor" stroke-width="1.9"/><circle cx="5.5" cy="18.5" r="2.1" fill="none" stroke="currentColor" stroke-width="1.9"/><circle cx="18.5" cy="18.5" r="2.1" fill="none" stroke="currentColor" stroke-width="1.9"/><path d="M11.5 7.6v3.9H5.5v4.9M11.5 11.5h7v4.9" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>',
  };

  function actionIconSvg(icon) {
    const body = ACTION_ICON_PATHS[icon] || ACTION_ICON_PATHS.close;
    const wrap = document.createElement("span");
    wrap.className = "session-action-icon";
    wrap.innerHTML = `<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true" focusable="false" fill="none">${body}</svg>`;
    return wrap;
  }

  /** Map an action to the desktop RunControl icon it mirrors. */
  function actionIconFor(label) {
    if (label === "Pause") return "pause";
    if (label === "Resume") return "play";
    if (label === "Cancel") return "cancel";
    if (label === "Discard") return "discard";
    if (label === "Close") return "close";
    // Both rebase rows share the desktop branch icon.
    if (label.indexOf("Rebase") === 0) return "rebase";
    return "close";
  }

  const MODE_COMMANDS = [
    { mode: "plan", command: "/plan" },
    { mode: "ask", command: "/ask" },
    { mode: "build", command: "/build" },
  ];
  const MERGE_COMMAND = "/merge";

  /* Parse a leading `/plan`, `/ask`, or `/build` (only when followed by
     whitespace or the end of the text) and strip standalone `/merge` tokens
     anywhere in the prompt. Returns the remaining prompt plus the requested
     mode and merge-on-finish flag. */
  function parsePromptCommands(text) {
    let prompt = text.trim();
    let mode = null;
    for (let i = 0; i < MODE_COMMANDS.length; i += 1) {
      const { mode: candidate, command } = MODE_COMMANDS[i];
      if (!prompt.startsWith(command)) continue;
      const rest = prompt.slice(command.length);
      if (rest === "" || /^\s/.test(rest)) {
        mode = candidate;
        prompt = rest.trimStart();
        break;
      }
    }
    const lines = prompt.split("\n").map((line) => {
      const tokens = line.split(/\s+/).filter((token) => token.length > 0);
      const kept = tokens.filter((token) => token !== MERGE_COMMAND);
      return { line, kept, found: kept.length !== tokens.length };
    });
    let mergeOnFinish = false;
    if (lines.some((entry) => entry.found)) {
      mergeOnFinish = true;
      prompt = lines
        .map((entry) => (entry.kept.length === 0 ? "" : entry.kept.join(" ")))
        .join("\n")
        .trim();
    } else {
      prompt = prompt.trim();
    }
    return { prompt, mode, mergeOnFinish };
  }

  /* Repositories are listed by name only in the combos: the full workspace
     path is long and does not help tell open repositories apart. */
  function repoLabel(repo) {
    const name = String(repo.name || "").trim();
    if (name) return name;
    const path = String(repo.path || "").replace(/[\\/]+$/, "");
    const base = path.split(/[\\/]/).pop() || "";
    return base || path || `Repo ${repo.id}`;
  }

  function repoName(repoId) {
    const repo = state.repos.find((entry) => entry.id === repoId);
    return repo ? repoLabel(repo) : (repoId !== null ? `Repo ${repoId}` : "");
  }

  /* A session is identified by repository and job id, because job ids are
     only unique inside one repository once several repos are open. */
  function sessionKey(repoId, jobId) {
    return `${repoId}:${jobId}`;
  }

  /* The desktop mirror only knows about tabs the desktop app has opened, and it
     lags a web-initiated session by a round trip, so a session started or
     restored from the browser is kept as a web-opened tab in the strip. */
  function rememberWebTab(repoId, jobId) {
    if (repoId === null || repoId === undefined || jobId === null || jobId === undefined) return;
    const key = sessionKey(repoId, jobId);
    if (state.webTabs.some((tab) => sessionKey(tab.repoId, tab.jobId) === key)) return;
    state.webTabs.push({ repoId, jobId });
    saveWebTabs();
  }

  function forgetWebTab(repoId, jobId) {
    const key = sessionKey(repoId, jobId);
    state.webTabs = state.webTabs.filter((tab) => sessionKey(tab.repoId, tab.jobId) !== key);
    saveWebTabs();
  }

  /* Open sessions and the selected session survive a page refresh, so the
     tab strip comes back as it was and is merged with the desktop mirror. */
  const WEB_TABS_STORAGE_KEY = "centola.coder.openTabs";

  function normalizeStoredTab(tab) {
    if (!tab || tab.repoId === null || tab.repoId === undefined) return null;
    if (typeof tab.jobId !== "string" || !tab.jobId) return null;
    const repoId = Number(tab.repoId);
    if (!Number.isFinite(repoId)) return null;
    return { repoId, jobId: tab.jobId };
  }

  function readStoredWebTabs() {
    try {
      const raw = window.sessionStorage.getItem(WEB_TABS_STORAGE_KEY);
      if (!raw) return null;
      const data = JSON.parse(raw);
      if (!data || typeof data !== "object") return null;
      const tabs = Array.isArray(data.tabs) ? data.tabs.map(normalizeStoredTab).filter(Boolean) : [];
      return { tabs, selected: normalizeStoredTab(data.selected) };
    } catch (_) {
      return null;
    }
  }

  function saveWebTabs() {
    try {
      const selected = state.selectedJobRepoId !== null && state.selectedJobId !== null
        ? { repoId: state.selectedJobRepoId, jobId: state.selectedJobId }
        : null;
      window.sessionStorage.setItem(
        WEB_TABS_STORAGE_KEY,
        JSON.stringify({ tabs: state.webTabs, selected }),
      );
    } catch (_) { /* storage may be unavailable */ }
  }

  function renderRepos() {
    const select = $("repo-select");
    const previous = state.repoId !== null ? String(state.repoId) : "";
    select.replaceChildren();
    if (state.repos.length === 0) {
      const option = el("option", null, "No open repositories");
      option.value = "";
      select.appendChild(option);
    }
    for (const repo of state.repos) {
      const option = el("option", null, repoLabel(repo));
      option.value = String(repo.id);
      select.appendChild(option);
    }
    if (previous && state.repos.some((repo) => String(repo.id) === previous)) {
      select.value = previous;
    } else if (state.repos.length > 0) {
      state.repoId = state.repos[0].id;
      select.value = String(state.repoId);
    } else {
      state.repoId = null;
    }
    if ((state.restoreRepoId === null || !state.repos.some((repo) => repo.id === state.restoreRepoId)) && state.repos.length > 0) {
      state.restoreRepoId = state.repoId !== null ? state.repoId : state.repos[0].id;
    }
    renderNewSessionRepoLabel();
    renderRestoreRepos();
  }

  /* Restore dialog repository combo, mirroring the desktop saved-sessions
     dialog: it lists the open repositories and reloads that repo's sessions. */
  function renderRestoreRepos() {
    const select = $("restore-repo-select");
    select.replaceChildren();
    if (state.repos.length === 0) {
      const option = el("option", null, "No open repositories");
      option.value = "";
      select.appendChild(option);
      select.value = "";
      return;
    }
    for (const repo of state.repos) {
      const option = el("option", null, repoLabel(repo));
      option.value = String(repo.id);
      select.appendChild(option);
    }
    select.value = state.restoreRepoId !== null ? String(state.restoreRepoId) : "";
  }

  function renderModels() {
    const select = $("model-select");
    select.replaceChildren();
    const defaultOption = el("option", null, "Default model");
    defaultOption.value = "";
    select.appendChild(defaultOption);
    const ai = state.settings && state.settings.ai;
    if (!ai) return;
    for (const provider of ai.providers || []) {
      for (const model of provider.models || []) {
        if (!model.id || !model.id.trim()) continue;
        const option = el("option", null, `${provider.name} / ${model.id}`);
        option.value = JSON.stringify({ providerId: provider.id, modelId: model.id });
        if (ai.preferredModel && ai.preferredModel.providerId === provider.id && ai.preferredModel.modelId === model.id) {
          option.selected = true;
        }
        select.appendChild(option);
      }
    }
  }

  function setSelectedRepo(repoId) {
    if (state.repoId === repoId) return;
    state.repoId = repoId;
    renderNewSessionRepoLabel();
  }

  /* The new-session composer shows the chosen repository under its input row
     (the repository combo itself lives in the input-options sheet). */
  function renderNewSessionRepoLabel() {
    const name = $("new-session-repo").querySelector(".repo-label-name");
    if (name) name.textContent = state.repoId !== null ? repoName(state.repoId) : "—";
  }

  async function loadState() {
    if (state.loadingState) return;
    state.loadingState = true;
    try {
      const data = await api("/api/state");
      state.settings = data.settings;
      state.repos = data.repos || [];
      state.server = data.server || null;
      applyTheme(data.theme, data.themeVersion);
      state.loaded = true;
      renderRepos();
      renderModels();
      reportBackendOk();
      await loadSessions();
    } catch (error) {
      reportBackendFailure(error);
    } finally {
      state.loadingState = false;
    }
  }

  async function loadRepos() {
    try {
      const data = await api("/api/repos");
      state.repos = data.repos || [];
      renderRepos();
      reportBackendOk();
      await loadSessions();
    } catch (error) {
      reportBackendFailure(error);
    }
  }

  /* Sessions are listed for every open repository, while the tab strip uses
     the desktop title-bar tab order and active tab mirrored by the server. */
  async function loadSessions() {
    if (state.repos.length === 0) {
      state.sessions = [];
      state.openTabIds = [];
      state.desktopActiveJobId = null;
      state.desktopActiveRepoId = null;
      renderSessionTabs();
      reportBackendOk();
      return;
    }
    try {
      const repos = state.repos.slice();
      const [perRepo, desktopOrder] = await Promise.all([
        Promise.all(repos.map(async (repo) => ({
          repo,
          sessions: (await api(`/api/repos/${repo.id}/coder/sessions`)).sessions || [],
        }))),
        loadDesktopActiveOrder(),
      ]);
      const jobs = [];
      const byKey = new Map();
      for (const entry of perRepo) {
        for (const job of entry.sessions) {
          const session = { ...job, repoId: entry.repo.id };
          jobs.push(session);
          byKey.set(sessionKey(entry.repo.id, job.id), session);
        }
      }
      const tabs = [];
      for (const tab of desktopOrder.tabs) {
        const key = sessionKey(tab.repoId, tab.jobId);
        if (!byKey.has(key)) continue;
        if (tabs.some((existing) => existing.repoId === tab.repoId && existing.jobId === tab.jobId)) continue;
        tabs.push({ repoId: tab.repoId, jobId: tab.jobId });
      }
      // Keep the tabs opened from the web UI that the desktop mirror does not
      // list yet, dropping any whose session no longer exists.
      const keptWebTabs = state.webTabs.filter((tab) => byKey.has(sessionKey(tab.repoId, tab.jobId)));
      if (keptWebTabs.length !== state.webTabs.length) {
        state.webTabs = keptWebTabs;
        saveWebTabs();
      }
      const tabKeys = new Set(tabs.map((tab) => sessionKey(tab.repoId, tab.jobId)));
      for (const tab of state.webTabs) {
        const key = sessionKey(tab.repoId, tab.jobId);
        if (tabKeys.has(key)) continue;
        tabKeys.add(key);
        tabs.push({ repoId: tab.repoId, jobId: tab.jobId });
      }
      let desktopActiveJobId = null;
      let desktopActiveRepoId = null;
      const active = desktopOrder.active;
      if (active && byKey.has(sessionKey(active.repoId, active.jobId))) {
        desktopActiveJobId = active.jobId;
        desktopActiveRepoId = active.repoId;
      }
      const serialized = JSON.stringify(jobs);
      const activeJson = JSON.stringify({ tabs, active: [desktopActiveRepoId, desktopActiveJobId] });
      if (serialized !== state.lastSessionsJson || activeJson !== state.lastActiveJson) {
        state.lastSessionsJson = serialized;
        state.lastActiveJson = activeJson;
        state.sessions = jobs;
        state.openTabIds = tabs;
        state.desktopActiveJobId = desktopActiveJobId;
        state.desktopActiveRepoId = desktopActiveRepoId;
        renderSessionTabs();
        if (state.selectedJobId !== null && !hasSession(state.selectedJobRepoId, state.selectedJobId)) {
          closeWebTab();
          state.selectedJobId = null;
          state.selectedJobRepoId = null;
          state.job = null;
          state.turns = [];
          resetDiff();
          renderSessionTabs();
          showWelcome();
          saveWebTabs();
        }
      }
      if (state.selectedJobId === null && state.openTabIds.length > 0 && $("new-session-panel").classList.contains("hidden")) {
        // After a refresh, reopen the session that was selected before it.
        const restored = state.restoredSelection;
        state.restoredSelection = null;
        const hasTab = (tab) => Boolean(tab) && state.openTabIds.some(
          (open) => open.repoId === tab.repoId && open.jobId === tab.jobId
        );
        const preferred = (hasTab(restored) && restored)
          || state.openTabIds.find(
            (tab) => tab.jobId === state.desktopActiveJobId && tab.repoId === state.desktopActiveRepoId
          )
          || state.openTabIds[0];
        await selectJob(preferred.repoId, preferred.jobId);
      } else if (state.selectedJobId === null) {
        state.restoredSelection = null;
      }
      reportBackendOk();
    } catch (error) {
      reportBackendFailure(error);
    }
  }

  function hasSession(repoId, jobId) {
    return state.sessions.some((job) => job.id === jobId && job.repoId === repoId);
  }

  /* ---------- Active session tabs mirrored from the desktop app ---------- */

  async function loadDesktopActiveOrder() {
    try {
      const data = await api("/api/coder/active-sessions");
      const normalize = (tab) => {
        if (!tab || typeof tab.jobId !== "string") return null;
        const repoId = tab.repoId !== undefined ? tab.repoId : tab.repo;
        if (repoId === undefined || repoId === null) return null;
        return { repoId: Number(repoId), jobId: tab.jobId };
      };
      const tabs = Array.isArray(data.tabs) ? data.tabs.map(normalize).filter(Boolean) : [];
      const active = normalize(data.active);
      return { tabs, active };
    } catch (_) {
      const active = state.desktopActiveRepoId !== null && state.desktopActiveJobId !== null
        ? { repoId: state.desktopActiveRepoId, jobId: state.desktopActiveJobId }
        : null;
      return { tabs: state.openTabIds.slice(), active };
    }
  }

  function renderSessionTabs() {
    const tabs = state.openTabIds;
    const byKey = new Map(state.sessions.map((job) => [sessionKey(job.repoId, job.id), job]));
    const entries = tabs.map((tab) => ({
      repoId: tab.repoId,
      jobId: tab.jobId,
      job: byKey.get(sessionKey(tab.repoId, tab.jobId)),
      selected: state.selectedJobId === tab.jobId && state.selectedJobRepoId === tab.repoId,
    }));
    renderSessionSheet(entries);
  }

  /* The session actions menu is only shown while a session with actions is
     open; its trigger lives in the top bar. */
  function updateSessionActionsFab() {
    const hasSession = state.selectedJobId !== null
      && !$("session-panel").classList.contains("hidden")
      && state.jobActions.length > 0;
    $("session-actions-toggle").classList.toggle("hidden", !hasSession);
    // On wide desktop screens (>= 1660px) the same actions are docked in a
    // fixed right-hand panel, which only shows while the session has actions
    // available; narrower windows keep the top-right dropdown.
    $("session-actions-panel").classList.toggle("hidden", !hasSession);
    document.body.classList.toggle("has-actions-panel", hasSession);
    if (!hasSession && state.actionsOpen) closeSessionActions({ returnFocus: false });
  }

  /* Sessions drawer: the top-bar hamburger opens a left-side drawer listing
     every open session (title and active dot), with New session and Recover
     sessions pinned at the bottom. */
  function renderSessionSheet(entries) {
    const list = $("sessions-sheet-list");
    list.replaceChildren();
    if (entries.length === 0) {
      const empty = el("p", "muted sessions-drawer-empty", "No open sessions");
      list.appendChild(empty);
    }
    for (const entry of entries) {
      const job = entry.job;
      const row = el("div", "sessions-row" + (entry.selected ? " selected" : ""));
      const main = el("button", "sessions-row-main");
      main.type = "button";
      main.setAttribute("aria-current", entry.selected ? "true" : "false");
      const title = job ? job.title || job.id : entry.jobId;
      if (job) {
        main.appendChild(sessionStatusMark(sessionTabStatus(job), title));
      }
      const info = el("span", "sessions-row-info");
      info.appendChild(el("span", "sessions-row-title", title));
      main.appendChild(info);
      main.addEventListener("click", () => {
        closeSessionSheet({ returnFocus: false });
        selectJob(entry.repoId, entry.jobId);
      });
      row.appendChild(main);
      list.appendChild(row);
    }
  }

  function openSessionSheet() {
    state.sessionsSheetOpen = true;
    revealOverlay("sessions-sheet-overlay");
    revealOverlay("sessions-drawer");
    $("sessions-toggle").setAttribute("aria-expanded", "true");
    $("sessions-sheet-close").focus();
  }

  function closeSessionSheet(options = {}) {
    const returnFocus = options.returnFocus !== false;
    if (!state.sessionsSheetOpen) return;
    state.sessionsSheetOpen = false;
    concealOverlay("sessions-sheet-overlay");
    concealOverlay("sessions-drawer");
    $("sessions-toggle").setAttribute("aria-expanded", "false");
    if (returnFocus) $("sessions-toggle").focus();
  }

  function openSessionActions() {
    if (state.jobActions.length === 0) return;
    state.actionsOpen = true;
    const menu = $("session-actions-menu");
    menu.classList.remove("hidden");
    $("session-actions-overlay").classList.remove("hidden");
    const toggle = $("session-actions-toggle");
    toggle.setAttribute("aria-expanded", "true");
    // Anchor the dropdown right below its top-bar button.
    const rect = toggle.getBoundingClientRect();
    menu.style.top = `${Math.round(rect.bottom + 6)}px`;
    menu.style.right = `${Math.max(8, Math.round(window.innerWidth - rect.right))}px`;
    const first = menu.querySelector("button");
    if (first) first.focus();
  }

  function closeSessionActions(options = {}) {
    const returnFocus = options.returnFocus !== false;
    if (!state.actionsOpen) return;
    state.actionsOpen = false;
    $("session-actions-overlay").classList.add("hidden");
    $("session-actions-menu").classList.add("hidden");
    $("session-actions-toggle").setAttribute("aria-expanded", "false");
    if (returnFocus) $("session-actions-toggle").focus();
  }

  function openComposerOptions(trigger) {
    state.composerOptionsOpen = true;
    state.composerOptionsTrigger = trigger || null;
    // The sheet shows only the options of the composer that opened it.
    const forNewSession = trigger && trigger.id === "task-options-button";
    $("new-session-options").classList.toggle("hidden", !forNewSession);
    $("follow-up-options").classList.toggle("hidden", forNewSession);
    revealOverlay("composer-options-overlay");
    if (trigger) trigger.setAttribute("aria-expanded", "true");
    $("composer-options-close").focus();
  }

  function closeComposerOptions(options = {}) {
    const returnFocus = options.returnFocus !== false;
    if (!state.composerOptionsOpen) return;
    state.composerOptionsOpen = false;
    concealOverlay("composer-options-overlay");
    const trigger = state.composerOptionsTrigger;
    state.composerOptionsTrigger = null;
    if (trigger) trigger.setAttribute("aria-expanded", "false");
    if (returnFocus && trigger) trigger.focus();
  }

  /* ---------- Restore previous session dialog (shared saved-sessions list) ---------- */

  async function openRestoreDialog() {
    if (state.repos.length === 0) {
      // Do not overwrite a backend failure with a repository hint while the
      // backend is unreachable; the real reason is already shown.
      if (!state.backendDown) {
        $("repo-error").textContent = "Open a repository in the Centola desktop app first.";
      }
      return;
    }
    if (state.restoreRepoId === null || !state.repos.some((repo) => repo.id === state.restoreRepoId)) {
      state.restoreRepoId = state.repoId !== null ? state.repoId : state.repos[0].id;
    }
    state.restoreOpen = true;
    closeSessionSheet({ returnFocus: false });
    closeSessionActions({ returnFocus: false });
    closeComposerOptions({ returnFocus: false });
    $("restore-overlay").classList.remove("hidden");
    $("restore-error").textContent = "";
    renderRestoreRepos();
    await loadSavedSessions();
  }

  function closeRestoreDialog() {
    state.restoreOpen = false;
    $("restore-overlay").classList.add("hidden");
  }

  async function loadSavedSessions() {
    const repoId = state.restoreRepoId;
    if (repoId === null) return;
    $("restore-error").textContent = "";
    try {
      const data = await api(`/api/repos/${repoId}/coder/saved-sessions`);
      if (state.restoreRepoId !== repoId) return;
      const sessions = data.sessions || [];
      // The unified saved-sessions list holds review, coder, and audit rows;
      // the web Coder only offers the coding-agent ones.
      const coder = sessions.filter((session) => {
        const kind = session.kind === "coder" ? "agent" : session.kind;
        return kind === "agent";
      });
      state.savedSessions = coder;
      renderSavedSessions();
    } catch (error) {
      if (state.restoreRepoId !== repoId) return;
      setViewError("restore-error", error);
      state.savedSessions = [];
      renderSavedSessions();
    }
  }

  function renderSavedSessions() {
    const sessions = state.savedSessions;
    $("restore-subtitle").textContent = `${sessions.length} saved session(s)`;
    const list = $("restore-list");
    list.replaceChildren();
    $("restore-empty").classList.toggle("hidden", sessions.length > 0);
    for (const session of sessions) {
      const job = session.coder || {};
      const row = el("div", "restore-row");
      const info = el("div", "restore-info");
      info.appendChild(el("span", "restore-title", session.title || session.id));
      const stateLabelText = stateLabel(
        STATE_ALIASES[String(session.state || "").toLowerCase()] || session.state || "unknown"
      );
      const metaParts = [stateLabelText];
      if (job.mode) metaParts.push(job.mode);
      if (job.promptCount !== undefined) metaParts.push(`${job.promptCount} prompt(s)`);
      if (job.merged) metaParts.push("merged");
      info.appendChild(el("span", "restore-meta", metaParts.join(" · ")));
      row.appendChild(info);
      const actions = el("div", "restore-actions");
      const open = el("button", null, "Open");
      open.type = "button";
      open.addEventListener("click", () => openSavedSession(session));
      const remove = el("button", "secondary", "Delete");
      remove.type = "button";
      remove.addEventListener("click", () => deleteSavedSession(session));
      actions.append(open, remove);
      row.appendChild(actions);
      list.appendChild(row);
    }
  }

  async function openSavedSession(session) {
    const repoId = state.restoreRepoId;
    if (repoId === null) return;
    state.restoreOpen = false;
    $("restore-overlay").classList.add("hidden");
    // Pull the full job into the repository's agent list, like reopening a
    // saved session in the desktop app does.
    await loadSessions();
    if (!hasSession(repoId, session.id)) {
      const job = session.coder || { id: session.id, title: session.title, state: session.state || "done" };
      state.sessions.push({ ...job, repoId });
      state.lastSessionsJson = JSON.stringify(state.sessions);
    }
    rememberWebTab(repoId, session.id);
    if (!state.openTabIds.some((tab) => tab.repoId === repoId && tab.jobId === session.id)) {
      state.openTabIds.push({ repoId, jobId: session.id });
      saveWebTabs();
    }
    renderSessionTabs();
    await selectJob(repoId, session.id);
  }

  async function deleteSavedSession(session) {
    const repoId = state.restoreRepoId;
    if (repoId === null) return;
    if (!window.confirm("Delete this coder session and discard its scratch worktree and branch?")) return;
    $("restore-error").textContent = "";
    try {
      await api(
        `/api/repos/${repoId}/coder/saved-sessions/${encodeURIComponent(session.id)}`,
        { method: "DELETE" },
      );
      await loadSavedSessions();
      await loadSessions();
    } catch (error) {
      setViewError("restore-error", error);
    }
  }

  /* The top bar carries the same session status mark as the session's drawer
     row, just before the title; it is omitted outside a session. */
  function setTopBarStatus(status, title) {
    const bar = document.querySelector(".top-bar-title");
    const current = bar.querySelector(".session-status-mark");
    if (!status) {
      if (current) current.remove();
      return;
    }
    const mark = sessionStatusMark(status, title || "Session");
    if (current) current.replaceWith(mark);
    else bar.insertBefore(mark, $("session-title"));
  }

  /* Top bar reflects the current view: its title, the session status mark and
     the active dot. The session view tabs are shown only while a session is
     open. The title stays centred on the bar's middle, between the two
     floating controls. */
  function updateTopBar(options = {}) {
    const title = options.title || "Centola Coder";
    $("session-title").textContent = title;
    $("session-title").title = title;
    setTopBarStatus(options.session ? options.status || "idle" : null, title);
    $("session-view-tabs").classList.toggle("hidden", !options.session);
    if (!options.session) setChromeHidden(false);
  }

  /* Hide the title bar and Conversation/Diff tabs while reading down a
     conversation or diff; the floating menu and session-actions buttons stay
     visible, and scrolling back up brings the chrome back. Both collapse with
     a short ease in CSS, like the drawer and the input-options sheet. */
  function setChromeHidden(hidden) {
    if (state.chromeHidden === hidden) return;
    state.chromeHidden = hidden;
    document.body.classList.toggle("chrome-hidden", hidden);
  }

  function resetSessionChrome() {
    state.scrollTops = new WeakMap();
    state.scrollTranscriptToBottom = false;
    setChromeHidden(false);
    updateJumpToBottom();
  }

  function showWelcome() {
    closeSessionSheet({ returnFocus: false });
    closeSessionActions({ returnFocus: false });
    closeComposerOptions({ returnFocus: false });
    $("welcome-panel").classList.remove("hidden");
    $("session-panel").classList.add("hidden");
    $("new-session-panel").classList.add("hidden");
    resetSessionChrome();
    updateTopBar();
    resetDiff();
    renderSessionTabs();
    updateSessionActionsFab();
  }

  function showNewSession() {
    if (state.repos.length === 0) {
      if (!state.backendDown) {
        $("repo-error").textContent = "Open a repository in the Centola desktop app first.";
      }
      return;
    }
    closeRestoreDialog();
    closeSessionSheet({ returnFocus: false });
    closeSessionActions({ returnFocus: false });
    closeComposerOptions({ returnFocus: false });
    $("welcome-panel").classList.add("hidden");
    $("session-panel").classList.add("hidden");
    $("new-session-panel").classList.remove("hidden");
    $("new-session-error").textContent = "";
    resetSessionChrome();
    updateTopBar({ title: "New coder session" });
    updateSessionActionsFab();
    $("task-input").focus();
  }

  function closeWebTab() {
    if (state.tabJobId === null || state.tabRepoId === null) return;
    const repoId = state.tabRepoId;
    const jobId = state.tabJobId;
    state.tabJobId = null;
    state.tabRepoId = null;
    if (state.tabHeartbeat !== null) {
      clearInterval(state.tabHeartbeat);
      state.tabHeartbeat = null;
    }
    try {
      fetch(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/tab`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        credentials: "same-origin",
        keepalive: true,
        body: JSON.stringify({ tabId: state.clientTabId, open: false }),
      });
    } catch (_) { /* ignore */ }
  }

  function openWebTab(repoId, jobId) {
    if (repoId === null || jobId === null || jobId === undefined) return;
    if (state.tabRepoId === repoId && state.tabJobId === jobId) return;
    closeWebTab();
    state.tabRepoId = repoId;
    state.tabJobId = jobId;
    const report = (body) => {
      try {
        fetch(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/tab`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          credentials: "same-origin",
          body: JSON.stringify({ tabId: state.clientTabId, ...body }),
        });
      } catch (_) { /* ignore */ }
    };
    // A restored background tab also keeps its sandbox hold; it just does not
    // steal focus.
    report({ open: true });
    state.tabHeartbeat = setInterval(() => {
      if (state.tabRepoId !== repoId || state.tabJobId !== jobId) return;
      report({ heartbeat: true });
    }, 15000);
  }

  /* Cache key for a session's conversation turns/trace, so switching back to
     an already opened session tab can show its messages before the network
     round trip completes. */
  function sessionCacheKey(repoId, jobId) {
    return `${repoId}:${jobId}`;
  }

  /* Remember a session's rendered conversation so switching back to its tab
     restores the messages instantly while the status/history revalidates in
     the background. Keep only the most recently used sessions so the map
     does not grow without bound. */
  const TRANSCRIPT_CACHE_LIMIT = 8;

  function cacheCurrentTranscript() {
    const container = $("transcript");
    if (state.selectedJobId === null || state.selectedJobRepoId === null) return;
    if (!container.childNodes.length || !state.lastTranscriptRenderKey) return;
    const key = sessionCacheKey(state.selectedJobRepoId, state.selectedJobId);
    state.transcriptCache.delete(key);
    state.transcriptCache.set(key, {
      turns: state.turns,
      turnsJson: state.lastTurnsJson,
      traceJson: state.lastTraceJson,
      renderKey: state.lastTranscriptRenderKey,
      nodes: Array.from(container.childNodes),
    });
    container.replaceChildren();
    while (state.transcriptCache.size > TRANSCRIPT_CACHE_LIMIT) {
      const oldest = state.transcriptCache.keys().next().value;
      state.transcriptCache.delete(oldest);
    }
  }

  async function selectJob(repoId, jobId) {
    closeSessionSheet({ returnFocus: false });
    closeSessionActions({ returnFocus: false });
    cacheCurrentTranscript();
    state.selectedJobId = jobId;
    state.selectedJobRepoId = repoId;
    saveWebTabs();
    state.job = null;
    state.turns = [];
    // Drop the previous session's messages right away so they cannot flash
    // while the new history loads (and the jump-to-bottom button cannot
    // anchor itself to a stale transcript).
    $("transcript").replaceChildren();
    state.lastJobJson = "";
    state.lastTurnsJson = "";
    state.lastTraceJson = "";
    state.lastTodosJson = "";
    resetDiff();
    resetSessionChrome();
    state.lastTranscriptRenderKey = "";
    state.scrollTranscriptToBottom = true;
    state.sessionTab = "conversation";
    renderSessionViewTabs();
    renderSessionTabs();
    $("welcome-panel").classList.add("hidden");
    $("new-session-panel").classList.add("hidden");
    $("session-panel").classList.remove("hidden");
    $("session-error").textContent = "";
    // A session whose conversation was already rendered shows its messages
    // right away instead of waiting for the status and history round trips;
    // the fresh reads below still update them when they changed.
    const cacheKey = sessionCacheKey(repoId, jobId);
    const cached = state.transcriptCache.get(cacheKey);
    if (cached) {
      state.transcriptCache.delete(cacheKey);
      state.turns = cached.turns;
      state.lastTurnsJson = cached.turnsJson;
      state.lastTraceJson = cached.traceJson;
      state.lastTranscriptRenderKey = cached.renderKey;
      $("transcript").append(...cached.nodes);
      // Re-render hits the skip path (same render key) and just scrolls the
      // restored conversation to the newest message.
      renderTranscript();
    }
    const selected = state.sessions.find(
      (job) => job.id === jobId && job.repoId === repoId,
    );
    updateTopBar({
      title: (selected && selected.title) || jobId,
      status: selected ? sessionTabStatus(selected) : "idle",
      session: true,
    });
    if (repoId !== null) openWebTab(repoId, jobId);
    // The top-right session actions menu is populated as soon as a session is
    // selected, from the session summary, so Discard is always offered even
    // while the job details are still loading (or when the status read fails);
    // renderJob replaces this list with the full state-derived actions.
    const summary = selected || { id: jobId };
    const summaryKind = parseState(summary.state).kind;
    const summaryActions = [];
    if (summaryKind === "running" || summaryKind === "awaitingInput") {
      summaryActions.push({ label: "Pause", handler: () => postAction("pause"), kind: "secondary" });
      summaryActions.push({ label: "Cancel", handler: () => postAction("cancel"), kind: "secondary" });
    }
    // Closing keeps the saved session and its worktree; discarding removes the
    // session, its scratch worktree and branch as well.
    summaryActions.push({ label: "Close", handler: () => postAction("close"), kind: "secondary" });
    if (summaryKind !== "running" && summaryKind !== "awaitingInput") {
      summaryActions.push({ label: "Discard", handler: () => postAction("discard"), kind: "secondary" });
    }
    state.jobActions = summaryActions;
    renderSessionActionsMenu(summaryActions);
    updateSessionActionsFab();
    await refreshJob(true);
  }

  async function refreshJob(forceHistory) {
    const jobId = state.selectedJobId;
    const repoId = state.selectedJobRepoId;
    if (jobId === null || repoId === null) return;
    const key = sessionCacheKey(repoId, jobId);
    // The 1.2s poll timer must not stack another status/history request on top
    // of the one still loading a freshly selected tab.
    if (state.loadingJobKey === key && !forceHistory) return;
    state.loadingJobKey = key;
    try {
      const data = await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}`);
      if (state.selectedJobId !== jobId || state.selectedJobRepoId !== repoId) return;
      const job = data.job || data;
      const jobJson = JSON.stringify(job);
      if (jobJson !== state.lastJobJson) {
        state.lastJobJson = jobJson;
        state.job = job;
        renderJob(job);
      }
      maybeLoadDiff(Boolean(forceHistory));
      const traceJson = JSON.stringify(job.trace || []);
      const traceChanged = traceJson !== state.lastTraceJson;
      if (traceChanged) state.lastTraceJson = traceJson;
      const needHistory = forceHistory || state.turns.length === 0 || (job.historyCount || 0) !== state.turns.length;
      if (needHistory) {
        await loadHistory(jobId, repoId);
      } else if (traceChanged) {
        renderTranscript();
      }
      reportBackendOk();
    } catch (error) {
      if (state.selectedJobId === jobId && state.selectedJobRepoId === repoId) {
        if (reportBackendFailure(error)) {
          setViewError("session-error", error);
        }
      }
    } finally {
      if (state.loadingJobKey === key) state.loadingJobKey = "";
    }
  }

  async function loadHistory(jobId, repoId) {
    try {
      const data = await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/history`);
      if (state.selectedJobId !== jobId || state.selectedJobRepoId !== repoId) return;
      const turns = data.turns || [];
      const serialized = JSON.stringify(turns);
      if (serialized !== state.lastTurnsJson) {
        state.lastTurnsJson = serialized;
        state.turns = turns;
      }
      // renderTranscript skips the rebuild when neither the turns nor the
      // trace changed, so this only redraws when there is something new.
      renderTranscript();
    } catch (error) {
      if (state.selectedJobId !== jobId || state.selectedJobRepoId !== repoId) return;
      if (reportBackendFailure(error)) {
        setViewError("session-error", error);
      }
    }
  }

  function renderJob(job) {
    job = job.job || job;
    const info = parseState(job.state);
    const followUpRepoName = $("follow-up-repo").querySelector(".repo-label-name");
    if (followUpRepoName) followUpRepoName.textContent = repoName(state.selectedJobRepoId);
    updateTopBar({
      title: job.title || job.id,
      status: sessionTabStatus(job),
      session: true,
    });
    $("session-mode").value = job.mode || "build";
    $("session-merge-on-finish").checked = Boolean(job.mergeOnFinish);
    $("session-merge-on-finish").disabled = Boolean(job.mainWorktree);

    const actions = [];
    const add = (label, handler, kind, icon) => {
      actions.push({ label, handler, kind: kind || "secondary", icon: icon || actionIconFor(label) });
    };

    const kind = info.kind;
    if (kind === "running" || kind === "awaitingInput") {
      add("Pause", () => postAction("pause"));
      add("Cancel", () => postAction("cancel"));
    }
    if ((kind === "paused" || kind === "failed") && job.resumable) {
      add("Resume", () => postAction("resume"));
    }
    if (kind === "paused" || kind === "cancelled") {
      add("Cancel", () => postAction("cancel"));
    }
    // Once the result has been rebased and merged the scratch worktree is gone,
    // so neither the merge nor the standalone rebase action applies anymore.
    // Merging is also pointless when the session has no changes to merge
    // (empty branch, live checkout, main worktree), so hide it like the desktop
    // app does. A standalone rebase still applies to an unchanged worktree.
    if (
      (kind === "done" || kind === "cancelled" || kind === "paused") &&
      !job.live &&
      !job.merged
    ) {
      if (hasChangesToMerge(job)) {
        add("Rebase & merge", () => postAction("rebase-and-merge"));
      }
      if (!job.mainWorktree) {
        add("Rebase worktree", () => postAction("rebase-worktree"));
      }
    }
    // Closing keeps the saved session and its worktree; discarding removes the
    // session, its scratch worktree and branch as well. A running agent must be
    // paused or cancelled before it can be discarded.
    add("Close", () => postAction("close"));
    if (kind !== "running" && kind !== "awaitingInput") {
      add("Discard", () => postAction("discard"));
    }
    if (kind === "failed" && info.body && info.body.error) {
      $("session-error").textContent = info.body.error;
    }

    state.jobActions = actions;
    renderSessionActionsMenu(actions);
    updateSessionActionsFab();

    renderQuestion(job, info);
    renderTodos(job.todos || []);
    renderSessionViewTabs();
    updateJumpToBottom();
  }

  /* Session actions: the state-derived actions for the current session are
     mirrored in the top-right dropdown (narrow windows, mobile view mode) and
     in the fixed right-hand actions panel (wide desktop screens). */
  function renderSessionActionsMenu(actions) {
    const menu = $("session-actions-menu");
    const panel = $("session-actions-panel-list");
    menu.replaceChildren();
    panel.replaceChildren();
    for (const action of actions) {
      // The desktop top bar shows each session action as icon + label, so the
      // web menu rows carry the same icon beside the text.
      for (const target of [menu, panel]) {
        const button = el("button", action.kind + " session-action-row");
        button.type = "button";
        button.setAttribute("role", "menuitem");
        button.appendChild(actionIconSvg(action.icon || actionIconFor(action.label)));
        button.appendChild(el("span", "session-action-label", action.label));
        button.addEventListener("click", () => {
          closeSessionActions({ returnFocus: false });
          action.handler();
        });
        target.appendChild(button);
      }
    }
    // Keep the full-screen toggle pinned at the bottom of the mobile dropdown;
    // the docked desktop panel never shows it.
    if (fullscreenButton) menu.appendChild(fullscreenButton);
  }

  function renderQuestion(job, info) {
    const panel = $("question-panel");
    panel.replaceChildren();
    if (info.kind !== "awaitingInput") {
      panel.classList.add("hidden");
      return;
    }
    const question = info.body.question;
    if (!question) {
      panel.classList.add("hidden");
      return;
    }
    panel.classList.remove("hidden");
    panel.appendChild(el("h3", null, "Needs your answer"));
    panel.appendChild(el("p", "turn-text", question.prompt));
    const options = el("div", "options");
    for (const option of question.options || []) {
      // One button per option holds both its label and its description, so the
      // description cannot be read as belonging to a neighbouring button.
      const button = el("button", "secondary question-option");
      button.type = "button";
      button.appendChild(el("span", "question-option-label", option.label));
      if (option.description) {
        button.appendChild(el("span", "question-option-description", option.description));
      }
      button.addEventListener("click", () => answerQuestion(question.id, { option: option.label }));
      options.appendChild(button);
    }
    panel.appendChild(options);
    if (question.allowFreeText !== false) {
      const row = el("div", "composer-row");
      const input = el("input");
      input.type = "text";
      input.placeholder = "Type your own answer";
      const submit = el("button", null, "Submit");
      submit.type = "button";
      submit.addEventListener("click", () => {
        const text = input.value.trim();
        if (text) answerQuestion(question.id, { freeText: text });
      });
      row.append(input, submit);
      panel.appendChild(row);
    }
  }

  function renderTodos(todos) {
    const panel = $("todos");
    const serialized = JSON.stringify(todos);
    // Polling re-renders the job on every message update; leave the list alone
    // unless its items actually changed so it does not blink.
    if (serialized === state.lastTodosJson) return;
    state.lastTodosJson = serialized;
    panel.replaceChildren();
    if (!todos.length) {
      panel.classList.add("hidden");
      return;
    }
    panel.classList.remove("hidden");
    panel.appendChild(el("strong", null, "TO-DO"));
    const list = el("ul");
    const marks = { pending: "○", in_progress: "◐", done: "✓" };
    const markClasses = { pending: "pending", in_progress: "in-progress", done: "done" };
    for (const todo of todos) {
      const row = el("li");
      row.appendChild(
        el("span", "todo-mark " + (markClasses[todo.status] || "pending"), marks[todo.status] || "•")
      );
      row.appendChild(document.createTextNode(" " + todo.text));
      list.appendChild(row);
    }
    panel.appendChild(list);
  }

  /* ---------- Markdown rendering (mirrors the desktop markdown widget) ---------- */

  function appendInline(parent, text) {
    let index = 0;
    let buffer = "";
    const flush = () => {
      if (buffer) {
        parent.appendChild(document.createTextNode(buffer));
        buffer = "";
      }
    };
    const findClose = (delimiter, from) => {
      let cursor = text.indexOf(delimiter, from);
      while (cursor !== -1) {
        if (cursor > from) return cursor;
        cursor = text.indexOf(delimiter, cursor + delimiter.length);
      }
      return -1;
    };
    while (index < text.length) {
      const ch = text[index];
      if (ch === "`") {
        const end = findClose("`", index + 1);
        if (end !== -1) {
          flush();
          parent.appendChild(el("code", "md-code", text.slice(index + 1, end)));
          index = end + 1;
          continue;
        }
      }
      if (ch === "*" && text[index + 1] === "*") {
        const end = findClose("**", index + 2);
        if (end !== -1) {
          flush();
          const strong = el("strong");
          appendInline(strong, text.slice(index + 2, end));
          parent.appendChild(strong);
          index = end + 2;
          continue;
        }
      }
      if (ch === "~" && text[index + 1] === "~") {
        const end = findClose("~~", index + 2);
        if (end !== -1) {
          flush();
          const del = el("del");
          appendInline(del, text.slice(index + 2, end));
          parent.appendChild(del);
          index = end + 2;
          continue;
        }
      }
      if (ch === "[" || (ch === "!" && text[index + 1] === "[")) {
        const start = ch === "!" ? index + 1 : index;
        const close = text.indexOf("](", start + 1);
        if (close > start) {
          const end = text.indexOf(")", close + 2);
          const label = text.slice(start + 1, close);
          const href = end > close ? text.slice(close + 2, end).trim() : "";
          if (end > close && label && /^https?:\/\//i.test(href)) {
            flush();
            const link = el("a", "md-link", label);
            link.href = href;
            link.target = "_blank";
            link.rel = "noopener noreferrer";
            parent.appendChild(link);
            index = end + 1;
            continue;
          }
        }
      }
      if (ch === "*" && text[index + 1] !== "*" && text[index + 1] !== " ") {
        let end = text.indexOf("*", index + 1);
        while (end !== -1 && (text[end - 1] === " " || text[end + 1] === "*")) {
          end = text.indexOf("*", end + 1);
        }
        if (end > index + 1) {
          flush();
          const em = el("em");
          appendInline(em, text.slice(index + 1, end));
          parent.appendChild(em);
          index = end + 1;
          continue;
        }
      }
      if (ch === "_" && !/[A-Za-z0-9]/.test(text[index - 1] || "")) {
        let end = text.indexOf("_", index + 1);
        while (end !== -1 && /[A-Za-z0-9]/.test(text[end - 1] || "")) {
          end = text.indexOf("_", end + 1);
        }
        if (end > index + 1 && !/[A-Za-z0-9]/.test(text[end + 1] || "")) {
          flush();
          const em = el("em");
          appendInline(em, text.slice(index + 1, end));
          parent.appendChild(em);
          index = end + 1;
          continue;
        }
      }
      buffer += ch;
      index += 1;
    }
    flush();
  }

  function fenceStart(line) {
    const trimmed = line.trimStart();
    const ch = trimmed[0];
    if (ch !== "`" && ch !== "~") return null;
    let count = 0;
    while (count < trimmed.length && trimmed[count] === ch) count += 1;
    if (count < 3) return null;
    return { char: ch, len: count, tag: trimmed.slice(count).trim() };
  }

  function isFenceEnd(line, fence) {
    const trimmed = line.trim();
    return trimmed.length >= fence.len && Array.from(trimmed).every((ch) => ch === fence.char);
  }

  function headingMatch(line) {
    const trimmed = line.trimStart();
    let level = 0;
    while (level < trimmed.length && trimmed[level] === "#") level += 1;
    if (level < 1 || level > 6) return null;
    const rest = trimmed.slice(level);
    if (rest && !/\s/.test(rest[0])) return null;
    return { level, text: rest.trim() };
  }

  function isHorizontalRule(line) {
    const compact = line.replace(/\s+/g, "");
    if (compact.length < 3) return false;
    const first = compact[0];
    if (!"-*_".includes(first)) return false;
    for (const ch of compact) if (ch !== first) return false;
    return true;
  }

  function splitTableRow(line) {
    let trimmed = line.trim();
    if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
    if (trimmed.endsWith("|") && !trimmed.endsWith("\\|")) trimmed = trimmed.slice(0, -1);
    const cells = [];
    let current = "";
    for (let i = 0; i < trimmed.length; i += 1) {
      const ch = trimmed[i];
      if (ch === "\\" && trimmed[i + 1] === "|") {
        current += "|";
        i += 1;
      } else if (ch === "|") {
        cells.push(current.trim());
        current = "";
      } else {
        current += ch;
      }
    }
    cells.push(current.trim());
    return cells;
  }

  function tableStart(lines, index) {
    const headerLine = lines[index];
    if (!headerLine || !headerLine.includes("|") || isBlockStart(headerLine)) return null;
    const delimiter = lines[index + 1];
    if (!delimiter || !delimiter.includes("|")) return null;
    const cells = splitTableRow(delimiter);
    if (!cells.length) return null;
    for (const cell of cells) {
      const dashes = cell.replace(/^:+/, "").replace(/:+$/, "");
      if (!dashes || !Array.from(dashes).every((ch) => ch === "-")) return null;
    }
    const header = splitTableRow(headerLine);
    if (!header.length || header.length !== cells.length) return null;
    const rows = [];
    let next = index + 2;
    while (next < lines.length) {
      const line = lines[next];
      if (!line.trim() || !line.includes("|") || isBlockStart(line)) break;
      const row = splitTableRow(line);
      while (row.length < header.length) row.push("");
      rows.push(row.slice(0, header.length));
      next += 1;
    }
    return { header, rows, widths: cells.length, next };
  }

  function listItem(line) {
    const trimmed = line.trimStart();
    const indent = line.length - trimmed.length;
    const depth = Math.min(4, Math.floor(indent / 2));
    for (const marker of ["- ", "* ", "+ "]) {
      if (trimmed.startsWith(marker)) {
        return { depth, marker: "•", text: trimmed.slice(marker.length).trim() };
      }
    }
    const digits = (trimmed.match(/^\d+/) || [""])[0].length;
    if (digits > 0) {
      const sep = trimmed[digits];
      if (sep === "." || sep === ")") {
        if (trimmed[digits + 1] === " ") {
          return {
            depth,
            marker: trimmed.slice(0, digits + 1),
            text: trimmed.slice(digits + 2).trim(),
          };
        }
      }
    }
    return null;
  }

  function isBlockStart(line) {
    return Boolean(
      fenceStart(line) ||
      headingMatch(line) ||
      line.trimStart().startsWith(">") ||
      listItem(line) ||
      isHorizontalRule(line)
    );
  }

  function renderMarkdown(container, text) {
    if (!String(text || "").trim()) return;
    const root = el("div", "markdown");
    const lines = String(text || "").split("\n");
    let index = 0;
    let wroteBlock = false;
    const gap = () => {
      if (wroteBlock) root.appendChild(el("div", "md-gap"));
    };
    while (index < lines.length) {
      if (!lines[index].trim()) {
        index += 1;
        continue;
      }
      const fence = fenceStart(lines[index]);
      if (fence) {
        gap();
        index += 1;
        const start = index;
        while (index < lines.length && !isFenceEnd(lines[index], fence)) index += 1;
        const code = lines.slice(start, index).join("\n");
        if (index < lines.length) index += 1;
        const pre = el("pre", "md-pre");
        const codeNode = el("code", fence.tag ? "language-" + fence.tag.split(/\s+/)[0] : null, code);
        pre.appendChild(codeNode);
        root.appendChild(pre);
        wroteBlock = true;
        continue;
      }
      const heading = headingMatch(lines[index]);
      if (heading) {
        gap();
        const node = el("h" + heading.level, "md-heading");
        appendInline(node, heading.text);
        root.appendChild(node);
        index += 1;
        wroteBlock = true;
        continue;
      }
      if (isHorizontalRule(lines[index])) {
        gap();
        root.appendChild(el("hr", "md-hr"));
        index += 1;
        wroteBlock = true;
        continue;
      }
      const table = tableStart(lines, index);
      if (table) {
        gap();
        const wrap = el("div", "md-table-wrap");
        const tableNode = el("table", "md-table");
        const thead = el("thead");
        const headRow = el("tr");
        for (const cell of table.header) {
          const th = el("th");
          appendInline(th, cell);
          headRow.appendChild(th);
        }
        thead.appendChild(headRow);
        tableNode.appendChild(thead);
        const tbody = el("tbody");
        for (const row of table.rows) {
          const tr = el("tr");
          for (const cell of row) {
            const td = el("td");
            appendInline(td, cell);
            tr.appendChild(td);
          }
          tbody.appendChild(tr);
        }
        tableNode.appendChild(tbody);
        wrap.appendChild(tableNode);
        root.appendChild(wrap);
        index = table.next;
        wroteBlock = true;
        continue;
      }
      if (lines[index].trimStart().startsWith(">")) {
        gap();
        const quoted = [];
        while (index < lines.length) {
          const trimmed = lines[index].trimStart();
          if (!trimmed.startsWith(">")) break;
          const rest = trimmed.slice(1);
          quoted.push(rest.startsWith(" ") ? rest.slice(1) : rest);
          index += 1;
        }
        const quote = el("blockquote", "md-quote plain-block");
        appendInline(quote, quoted.join("\n"));
        root.appendChild(quote);
        wroteBlock = true;
        continue;
      }
      if (listItem(lines[index])) {
        gap();
        const list = el("div", "md-list");
        while (index < lines.length) {
          const item = listItem(lines[index]);
          if (!item) break;
          const row = el("div", "md-list-item" + (item.depth ? " md-depth-" + item.depth : ""));
          row.appendChild(el("span", "md-marker", item.marker));
          const body = el("span", "md-list-text");
          appendInline(body, item.text);
          row.appendChild(body);
          list.appendChild(row);
          index += 1;
        }
        root.appendChild(list);
        wroteBlock = true;
        continue;
      }
      gap();
      const start = index;
      index += 1;
      while (
        index < lines.length &&
        lines[index].trim() &&
        !fenceStart(lines[index]) &&
        !headingMatch(lines[index]) &&
        !isHorizontalRule(lines[index]) &&
        !lines[index].trimStart().startsWith(">") &&
        !listItem(lines[index]) &&
        !tableStart(lines, index)
      ) {
        index += 1;
      }
      const paragraph = lines.slice(start, index).map((line) => line.trim()).join("\n");
      const p = el("p", "md-paragraph");
      appendInline(p, paragraph);
      root.appendChild(p);
      wroteBlock = true;
    }
    container.appendChild(root);
  }

  /* ---------- Tool calls ---------- */

  const PREFERRED_ARGUMENTS = {
    read_file: ["path"],
    write_file: ["path"],
    edit_file: ["path"],
    list_files: ["pattern", "ref"],
    search_code: ["pattern", "glob", "ref"],
    git_log: ["path", "ref"],
    show_commit: ["sha"],
    bash: ["command", "cmd"],
    scratch_commit: ["message"],
    todo_write: ["items"],
    firecrawl_search: ["query"],
    firecrawl_scrape: ["url"],
    firecrawl_extract: ["url", "urls", "prompt"],
    browser_run: ["url"],
    add_comment: ["filePath", "body"],
    finish: ["summary"],
    finish_batch: ["summary"],
  };

  function argumentText(value) {
    if (value === null || value === undefined) return null;
    let text;
    if (typeof value === "string") text = value;
    else text = JSON.stringify(value);
    text = String(text).split(/\s+/).filter(Boolean).join(" ");
    return text || null;
  }

  function traceArgumentValue(tool, args) {
    if (!args || typeof args !== "object" || Array.isArray(args)) return argumentText(args);
    const preferred = PREFERRED_ARGUMENTS[tool] || [];
    for (const key of preferred) {
      if (Object.prototype.hasOwnProperty.call(args, key)) {
        const text = argumentText(args[key]);
        if (text) return text;
      }
    }
    if (preferred.length === 0 && (tool === "finish" || tool === "finish_batch")) return null;
    for (const key of Object.keys(args)) {
      const text = argumentText(args[key]);
      if (text) return text;
    }
    return null;
  }

  function renderToolCalls(traces) {
    if (!traces.length) return null;
    const details = el("details", "tool-calls");
    details.open = true;
    details.appendChild(el("summary", null, "Tool calls"));
    const list = el("div", "tool-call-list");
    for (const trace of traces) {
      const row = el("div", "tool-call");
      row.appendChild(el("span", "tool-name", trace.tool || "tool"));
      const arg = traceArgumentValue(trace.tool || "", trace.args);
      if (arg) row.appendChild(el("span", "tool-arg", arg));
      list.appendChild(row);
    }
    details.appendChild(list);
    return details;
  }

  /* Distance from the transcript's scrollport bottom, within which it counts as
     being at the newest message. Mirrors the desktop app's 8px slack. */
  const JUMP_TO_BOTTOM_SLACK = 8;

  function transcriptAtBottom() {
    const container = $("transcript");
    return container.scrollHeight - container.scrollTop - container.clientHeight <= JUMP_TO_BOTTOM_SLACK;
  }

  /* Show the floating jump-to-bottom button only while the conversation is
     scrolled away from its newest message, and anchor it to the transcript's
     bottom-right corner above the composer. */
  function updateJumpToBottom() {
    const button = $("jump-to-bottom");
    if (!button) return;
    const container = $("transcript");
    const view = $("conversation-view");
    const visible = !$("session-panel").classList.contains("hidden")
      && state.sessionTab === "conversation"
      && container.clientHeight > 0
      && !transcriptAtBottom();
    if (visible) {
      const viewRect = view.getBoundingClientRect();
      const containerRect = container.getBoundingClientRect();
      button.style.right = `${Math.max(12, Math.round(viewRect.right - containerRect.right + 12))}px`;
      button.style.bottom = `${Math.max(12, Math.round(viewRect.bottom - containerRect.bottom + 12))}px`;
    }
    button.classList.toggle("hidden", !visible);
  }

  function scrollTranscriptToBottom() {
    const container = $("transcript");
    state.ignoreScrollUntil = Date.now() + 150;
    container.scrollTop = container.scrollHeight;
    updateJumpToBottom();
  }

  function renderTranscript() {
    const container = $("transcript");
    // Preserve the reading position when a poll re-renders the transcript;
    // only follow the newest message while the reader is already at the bottom
    // (or just sent a prompt, which forces the jump).
    const previousTop = container.scrollTop;
    const follow = state.scrollTranscriptToBottom || transcriptAtBottom();
    state.scrollTranscriptToBottom = false;
    const turns = state.turns || [];
    const trace = (state.job && state.job.trace) || [];
    // Re-rendering the same turns and trace (a poll with no new messages, or
    // a switch back to a session whose cached turns render first) just keeps
    // the nodes that are already in the DOM instead of rebuilding every
    // markdown block.
    const renderKey = `${state.selectedJobRepoId}:${state.selectedJobId}:${state.lastTurnsJson}:${state.lastTraceJson}`;
    if (container.children.length && state.lastTranscriptRenderKey === renderKey) {
      if (follow) {
        state.ignoreScrollUntil = Date.now() + 150;
        container.scrollTop = container.scrollHeight;
      }
      updateJumpToBottom();
      return;
    }
    state.lastTranscriptRenderKey = renderKey;
    container.replaceChildren();
    if (!turns.length && !trace.length) {
      container.appendChild(el("p", "muted", "No messages yet."));
      updateJumpToBottom();
      return;
    }
    let traceIndex = 0;
    const showToolCalls = (slice) => {
      const node = renderToolCalls(slice);
      if (node) container.appendChild(node);
    };
    for (let i = 0; i < turns.length; i += 1) {
      const turn = turns[i];
      const role = turn.role || "assistant";
      const userTurn = role === "user" || role === "answer";
      const before = traceIndex;
      while (traceIndex < trace.length && trace[traceIndex].step < turn.step) traceIndex += 1;
      if (traceIndex > before) showToolCalls(trace.slice(before, traceIndex));

      const card = el("article", "turn " + role + (userTurn ? " left" : ""));
      const label = role === "user" ? "You"
        : role === "answer" ? "You answered"
        : role === "question" ? "Agent question"
        : "Agent";
      card.appendChild(el("div", "role", label));
      if (userTurn) {
        if (turn.text) card.appendChild(el("div", "text plain", turn.text));
      } else {
        const body = el("div", "text markdown-host");
        renderMarkdown(body, turn.text || "");
        card.appendChild(body);
      }
      if (turn.images && turn.images.length) {
        const attachments = el("div", "attachments");
        for (const image of turn.images) {
          const img = document.createElement("img");
          img.alt = "Attached image";
          img.src = `data:${image.mediaType};base64,${image.data}`;
          attachments.appendChild(img);
        }
        card.appendChild(attachments);
      }
      container.appendChild(card);

      const nextStep = i + 1 < turns.length ? turns[i + 1].step : undefined;
      if (nextStep !== turn.step) {
        const after = traceIndex;
        while (traceIndex < trace.length && trace[traceIndex].step <= turn.step) traceIndex += 1;
        if (traceIndex > after) showToolCalls(trace.slice(after, traceIndex));
      }
    }
    if (traceIndex < trace.length) showToolCalls(trace.slice(traceIndex));
    if (follow) {
      // Re-rendering after a poll scrolls to the newest message; do not treat
      // that programmatic jump as a downward scroll that tucks away the chrome.
      state.ignoreScrollUntil = Date.now() + 150;
      container.scrollTop = container.scrollHeight;
    } else {
      // Keep the reader at the same message when the transcript re-renders
      // while scrolled back from the bottom: hold the scroll offset from the
      // top (clamped to the new content) instead of jumping to the newest
      // message.
      const maxTop = Math.max(0, container.scrollHeight - container.clientHeight);
      state.ignoreScrollUntil = Date.now() + 150;
      container.scrollTop = Math.min(previousTop, maxTop);
      state.scrollTops.set(container, container.scrollTop);
    }
    updateJumpToBottom();
  }

  /* ---------- Session views: Conversation / Diff (mirrors desktop) ---------- */

  /* Mirrors Coder::has_diff in the desktop app: while the job is live the diff
     tab stays available; once finished it only shows when commits or a diff
     were recorded; a merged job hides the diff. */  function hasDiff(job) {
    if (!job || job.merged) return false;
    const parsed = parseState(job.state);
    const kind = parsed.kind;
    if (kind === "running" || kind === "awaitingInput") return true;
    const stateCommits = parsed.body && Array.isArray(parsed.body.commits) ? parsed.body.commits : [];
    const jobCommits = Array.isArray(job.commits) ? job.commits : [];
    const hasCommits = stateCommits.length > 0 || jobCommits.length > 0;
    return Boolean(hasCommits || (job.diffBytes || 0) > 0);
  }

  function setSessionTab(tab) {
    state.sessionTab = tab === "diff" ? "diff" : "conversation";
    setChromeHidden(false);
    renderSessionViewTabs();
    if (state.sessionTab === "diff") maybeLoadDiff(false);
  }

  function renderSessionViewTabs() {
    const job = state.job;
    const diffAvailable = hasDiff(job);
    if (!diffAvailable && state.sessionTab === "diff") {
      state.sessionTab = "conversation";
    }
    const tabs = $("session-view-tabs");
    if (!tabs) return;
    for (const button of tabs.querySelectorAll("[data-session-tab]")) {
      const name = button.dataset.sessionTab;
      if (name === "diff") button.classList.toggle("hidden", !diffAvailable);
      const active = name === state.sessionTab;
      button.classList.toggle("active", active);
      button.setAttribute("aria-selected", active ? "true" : "false");
    }
    $("conversation-panel").classList.toggle("hidden", state.sessionTab !== "conversation");
    $("diff-panel").classList.toggle("hidden", state.sessionTab !== "diff");
    updateJumpToBottom();
  }

  function resetDiff() {
    state.lastDiffKey = "";
    state.lastDiffJobId = null;
    state.diffPatch = null;
    state.diffFiles = [];
    state.diffSelected = 0;
    state.diffChangeIndex = 0;
    $("diff-summary").textContent = "Changes in this session";
    $("diff-content").replaceChildren();
  }

  /* The diff only changes when the job identity, state, or prompt count
     changes, so poll ticks reuse the loaded patch unless forced. */
  function diffKey(job) {
    return `${state.selectedJobRepoId}:${job.id}:${job.historyCount || 0}:${job.diffBytes || 0}:${JSON.stringify(job.state || null)}`;
  }

  function maybeLoadDiff(force) {
    if (state.sessionTab !== "diff") return;
    const jobId = state.selectedJobId;
    const repoId = state.selectedJobRepoId;
    const job = state.job;
    if (jobId === null || repoId === null || !job) return;
    const key = diffKey(job);
    if (!force && key === state.lastDiffKey) return;
    state.lastDiffKey = key;
    loadDiff(jobId, repoId);
  }

  async function loadDiff(jobId, repoId) {
    const content = $("diff-content");
    const job = state.job;
    if (job && (job.live || job.mainWorktree)) {
      state.diffPatch = null;
      state.diffFiles = [];
      $("diff-summary").textContent = "No worktree diff";
      content.replaceChildren(el("p", "muted", "This session runs in the main worktree; there is no isolated branch diff to show."));
      return;
    }
    if (state.lastDiffJobId !== jobId) {
      state.lastDiffJobId = jobId;
      content.replaceChildren(el("p", "muted", "Loading diff…"));
    }
    try {
      const data = await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/diff`);
      if (state.selectedJobId !== jobId || state.selectedJobRepoId !== repoId) return;
      applyDiffPatch(data.patch || "");
    } catch (error) {
      if (state.selectedJobId !== jobId || state.selectedJobRepoId !== repoId) return;
      state.lastDiffKey = "";
      state.diffPatch = null;
      state.diffFiles = [];
      $("diff-summary").textContent = "Diff unavailable";
      const message = isBackendNotice(error)
        ? "The diff could not be loaded while the backend is unreachable."
        : error.message;
      content.replaceChildren(el("p", "muted", message));
    }
  }

  /* ---------- Diff parsing (mirrors widgets/diff/parsing.rs) ---------- */

  function parseHunkHeader(line) {
    if (!line.startsWith("@@ -")) return null;
    const rest = line.slice(4);
    const space = rest.indexOf(" ");
    if (space < 0) return null;
    const oldPart = rest.slice(0, space);
    let tail = rest.slice(space + 1);
    if (!tail.startsWith("+")) return null;
    tail = tail.slice(1);
    const next = tail.indexOf(" ");
    if (next < 0) return null;
    const newPart = tail.slice(0, next);
    const oldStart = Number.parseInt(oldPart.split(",")[0], 10);
    const newStart = Number.parseInt(newPart.split(",")[0], 10);
    if (!Number.isFinite(oldStart) || !Number.isFinite(newStart)) return null;
    return { oldStart, newStart };
  }

  function isGitHeaderLine(line) {
    return line.startsWith("diff --git ")
      || line.startsWith("index ")
      || line.startsWith("--- ")
      || line.startsWith("+++ ");
  }

  /* Parse one unified patch section into its meta lines and hunks with line
     numbers, matching parse_patch in the desktop viewer. */
  function parsePatchSections(patch) {
    const sections = [];
    let section = { meta: [], hunks: [] };
    let hunk = null;
    let oldNo = 0;
    let newNo = 0;
    for (const raw of String(patch || "").split("\n")) {
      if (!raw) continue;
      if (raw.startsWith("diff --git ")) {
        if (section.meta.length || section.hunks.length) sections.push(section);
        section = { meta: [], hunks: [] };
        hunk = null;
        continue;
      }
      const header = parseHunkHeader(raw);
      if (header) {
        oldNo = header.oldStart;
        newNo = header.newStart;
        hunk = { header: raw, oldStart: header.oldStart, newStart: header.newStart, lines: [] };
        section.hunks.push(hunk);
        continue;
      }
      if (!hunk) {
        if (!isGitHeaderLine(raw)) {
          section.meta.push({ kind: "meta", oldNo: null, newNo: null, text: raw });
        }
        continue;
      }
      if (raw.startsWith("\\")) {
        hunk.lines.push({ kind: "nonewline", oldNo: null, newNo: null, text: raw });
      } else if (raw.startsWith("+")) {
        hunk.lines.push({ kind: "add", oldNo: null, newNo, text: raw.slice(1) });
        newNo += 1;
      } else if (raw.startsWith("-")) {
        hunk.lines.push({ kind: "del", oldNo, newNo: null, text: raw.slice(1) });
        oldNo += 1;
      } else {
        const text = raw.startsWith(" ") ? raw.slice(1) : raw;
        hunk.lines.push({ kind: "context", oldNo, newNo, text });
        oldNo += 1;
        newNo += 1;
      }
    }
    if (section.meta.length || section.hunks.length) sections.push(section);
    return sections;
  }

  function unquotePath(path) {
    const trimmed = String(path || "").trim();
    if (trimmed.startsWith("\"") && trimmed.endsWith("\"")) return trimmed.slice(1, -1);
    return trimmed;
  }

  function stripGitPrefix(path, prefix) {
    return path.startsWith(prefix) ? path.slice(prefix.length) : path;
  }

  /* Mirror patch_files/file_from_patch in the desktop coder: split a patch into
     one file entry each with paths, status and line counts. */
  function parsePatchFiles(patch) {
    const chunks = [];
    for (const line of String(patch || "").split("\n")) {
      if (line.startsWith("diff --git ") || chunks.length === 0) chunks.push([]);
      chunks[chunks.length - 1].push(line);
    }
    const files = [];
    for (const lines of chunks) {
      const chunk = lines.join("\n");
      if (!chunk.trim()) continue;
      let oldPath = "";
      let newPath = "";
      let newFile = false;
      let deletedFile = false;
      let renamedFile = false;
      let binary = false;
      for (const line of lines) {
        if (line.startsWith("--- ")) {
          const path = unquotePath(line.slice(4));
          if (path === "/dev/null") newFile = true;
          else oldPath = stripGitPrefix(path, "a/");
        } else if (line.startsWith("+++ ")) {
          const path = unquotePath(line.slice(4));
          if (path === "/dev/null") deletedFile = true;
          else newPath = stripGitPrefix(path, "b/");
        } else if (line.startsWith("rename from ")) {
          renamedFile = true;
          oldPath = unquotePath(line.slice(12));
        } else if (line.startsWith("rename to ")) {
          renamedFile = true;
          newPath = unquotePath(line.slice(10));
        } else if (line.startsWith("Binary files ") || line.startsWith("GIT binary patch")) {
          binary = true;
        }
      }
      if (!oldPath && !newPath) {
        const header = lines[0] && lines[0].startsWith("diff --git ") ? lines[0].slice(11) : "";
        const parts = header.split(/\s+/).filter(Boolean);
        if (parts.length >= 2) {
          oldPath = stripGitPrefix(unquotePath(parts[0]), "a/");
          newPath = stripGitPrefix(unquotePath(parts[parts.length - 1]), "b/");
        }
      }
      if (!newPath) newPath = oldPath;
      const sections = parsePatchSections(chunk);
      let additions = 0;
      let deletions = 0;
      for (const section of sections) {
        for (const hunk of section.hunks) {
          for (const line of hunk.lines) {
            if (line.kind === "add") additions += 1;
            else if (line.kind === "del") deletions += 1;
          }
        }
      }
      files.push({
        oldPath,
        newPath,
        newFile,
        deletedFile,
        renamedFile,
        binary,
        additions,
        deletions,
        diff: chunk,
        sections,
      });
    }
    return files;
  }

  /* Pair each hunk's removed and added lines into split rows, matching the
     desktop viewer's split layout. */
  function splitRowsForFile(file) {
    const rows = [];
    for (const section of file.sections) {
      for (const hunk of section.hunks) {
        const lines = hunk.lines;
        let index = 0;
        while (index < lines.length) {
          const kind = lines[index].kind;
          if (kind === "context") {
            rows.push({ old: lines[index], new: lines[index], kind: "context" });
            index += 1;
          } else if (kind === "nonewline") {
            index += 1;
          } else {
            const deleted = [];
            const added = [];
            while (index < lines.length) {
              const current = lines[index];
              if (current.kind === "nonewline") { index += 1; continue; }
              if (current.kind !== "add" && current.kind !== "del") break;
              if (current.kind === "del") deleted.push(current);
              else added.push(current);
              index += 1;
            }
            const count = Math.max(deleted.length, added.length);
            for (let offset = 0; offset < count; offset += 1) {
              rows.push({
                old: deleted[offset] || null,
                new: added[offset] || null,
                kind: deleted[offset] || added[offset] ? "change" : "context",
                change: true,
              });
            }
          }
        }
      }
    }
    return rows;
  }

  /* Unified rows plus the row index of every change block, for navigation. */
  function unifiedRowsForFile(file) {
    const rows = [];
    const changeRows = [];
    for (const section of file.sections) {
      for (const line of section.meta) rows.push({ rowKind: "meta", line });
      for (const hunk of section.hunks) {
        let index = 0;
        while (index < hunk.lines.length) {
          const line = hunk.lines[index];
          if (line.kind === "add" || line.kind === "del") {
            changeRows.push(rows.length);
            const removed = [];
            const added = [];
            let end = index;
            while (end < hunk.lines.length) {
              const current = hunk.lines[end];
              if (current.kind !== "add" && current.kind !== "del" && current.kind !== "nonewline") break;
              if (current.kind === "del") removed.push(current);
              else if (current.kind === "add") added.push(current);
              end += 1;
            }
            const count = Math.max(removed.length, added.length);
            for (let offset = 0; offset < count; offset += 1) {
              if (removed[offset] && added[offset]) {
                rows.push({ rowKind: "changed", old: removed[offset], new: added[offset], side: "del" });
                rows.push({ rowKind: "changed", old: removed[offset], new: added[offset], side: "add" });
              } else if (removed[offset]) {
                rows.push({ rowKind: "line", line: removed[offset] });
              } else if (added[offset]) {
                rows.push({ rowKind: "line", line: added[offset] });
              }
            }
            index = end;
          } else {
            rows.push({ rowKind: "line", line });
            index += 1;
          }
        }
      }
    }
    return { rows, changeRows };
  }

  /* Word-level diff for a paired removed/added line, mirroring similar's
     TextDiff::from_words in the desktop renderer. Returns tokens tagged equal,
     del, or add. Lines that are too long or too token-heavy fall back to the
     whole-line highlight so one pathological line cannot stall the page. */
  function wordDiffTokens(oldText, newText) {
    const limit = 2048;
    if (oldText.length > limit * 4 || newText.length > limit * 4) return null;
    if (Array.from(oldText).length > limit || Array.from(newText).length > limit) return null;
    const tokenize = (text) => text.match(/[\p{L}\p{N}_]+|\s+|[^\p{L}\p{N}_\s]+/gu) || [];
    const oldTokens = tokenize(oldText);
    const newTokens = tokenize(newText);
    const n = oldTokens.length;
    const m = newTokens.length;
    if (n * m > 65536) return null;
    // LCS table; the token product cap above keeps this interactive.
    const table = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
    for (let i = n - 1; i >= 0; i -= 1) {
      for (let j = m - 1; j >= 0; j -= 1) {
        table[i][j] = oldTokens[i] === newTokens[j]
          ? table[i + 1][j + 1] + 1
          : Math.max(table[i + 1][j], table[i][j + 1]);
      }
    }
    const oldParts = [];
    const newParts = [];
    let i = 0;
    let j = 0;
    while (i < n && j < m) {
      if (oldTokens[i] === newTokens[j]) {
        oldParts.push({ value: oldTokens[i], tag: "equal" });
        newParts.push({ value: newTokens[j], tag: "equal" });
        i += 1;
        j += 1;
      } else if (table[i + 1][j] >= table[i][j + 1]) {
        oldParts.push({ value: oldTokens[i], tag: "del" });
        i += 1;
      } else {
        newParts.push({ value: newTokens[j], tag: "add" });
        j += 1;
      }
    }
    while (i < n) { oldParts.push({ value: oldTokens[i], tag: "del" }); i += 1; }
    while (j < m) { newParts.push({ value: newTokens[j], tag: "add" }); j += 1; }
    return { oldParts, newParts };
  }

  /* ---------- Diff viewer rendering (mirrors desktop show_file_changes + DiffViewer) ---------- */

  function applyDiffPatch(patch) {
    const text = String(patch || "");
    if (state.diffPatch === text) return;
    const previousPath = state.diffFiles[state.diffSelected] ? state.diffFiles[state.diffSelected].newPath : null;
    state.diffPatch = text;
    state.diffFiles = parsePatchFiles(text);
    if (previousPath) {
      const index = state.diffFiles.findIndex((file) => file.newPath === previousPath);
      state.diffSelected = index >= 0 ? index : 0;
    } else {
      state.diffSelected = 0;
    }
    state.diffChangeIndex = 0;
    renderDiffViewer();
  }

  function selectedDiffFile() {
    const files = state.diffFiles;
    if (!files.length) return null;
    if (state.diffSelected >= files.length) state.diffSelected = files.length - 1;
    return files[state.diffSelected];
  }

  function appendCounts(parent, file) {
    if (file.binary) {
      parent.appendChild(el("span", "diff-counts", "binary"));
      return;
    }
    const counts = el("span", "diff-counts");
    counts.appendChild(el("span", "diff-count-add", `+${file.additions}`));
    counts.appendChild(document.createTextNode(" "));
    counts.appendChild(el("span", "diff-count-del", `-${file.deletions}`));
    parent.appendChild(counts);
  }

  function diffStatusLetter(file) {
    if (file.newFile) return "A";
    if (file.deletedFile) return "D";
    if (file.renamedFile) return "R";
    return "M";
  }

  function appendWordTokens(parent, tokens, side) {
    const markClass = side === "del" ? "diff-word-del" : "diff-word-add";
    for (const token of tokens) {
      const changed = token.tag !== "equal";
      if (changed) {
        parent.appendChild(el("span", markClass, token.value));
      } else {
        parent.appendChild(document.createTextNode(token.value));
      }
    }
  }

  function diffLineTextNode(line, paired, side) {
    const text = line ? line.text : "";
    const content = el("span", "diff-code");
    if (paired && line && (line.kind === "add" || line.kind === "del")) {
      const tokens = wordDiffTokens(paired.oldText, paired.newText);
      if (tokens) {
        appendWordTokens(content, side === "del" ? tokens.oldParts : tokens.newParts, side);
        return content;
      }
    }
    content.textContent = text;
    return content;
  }

  function unifiedLineRow(row) {
    const node = el("div", "diff-row diff-unified-row");
    if (row.rowKind === "meta") {
      node.classList.add("diff-line", "meta");
      node.appendChild(el("span", "diff-gutter", ""));
      node.appendChild(el("span", "diff-code", row.line.text));
      return node;
    }
    if (row.rowKind === "changed") {
      const line = row.side === "del" ? row.old : row.new;
      const kindClass = row.side === "del" ? "del" : "add";
      node.classList.add("diff-line", kindClass);
      const number = line.newNo != null ? line.newNo : (line.oldNo != null ? line.oldNo : "");
      node.appendChild(el("span", "diff-gutter", number));
      node.appendChild(el("span", "diff-prefix", row.side === "del" ? "-" : "+"));
      const oldText = row.old ? row.old.text : "";
      const newText = row.new ? row.new.text : "";
      node.appendChild(diffLineTextNode(line, { oldText, newText }, row.side));
      return node;
    }
    const line = row.line;
    const kind = line.kind;
    const kindClass = kind === "add" ? "add" : kind === "del" ? "del" : "context";
    node.classList.add("diff-line", kindClass);
    const number = line.newNo != null ? line.newNo : (line.oldNo != null ? line.oldNo : "");
    node.appendChild(el("span", "diff-gutter", number));
    const prefix = kind === "add" ? "+" : kind === "del" ? "-" : " ";
    node.appendChild(el("span", "diff-prefix", prefix));
    const code = el("span", "diff-code", line.text);
    if (kind === "nonewline") code.classList.add("diff-nonewline");
    node.appendChild(code);
    return node;
  }

  function splitSideCell(line, paired, side) {
    const cell = el("div", "diff-split-cell");
    if (!line) {
      cell.classList.add("diff-split-filler");
      cell.appendChild(el("span", "diff-gutter", ""));
      cell.appendChild(el("span", "diff-code", ""));
      return cell;
    }
    const kind = line.kind;
    cell.classList.add(kind === "add" ? "add" : kind === "del" ? "del" : "context");
    if (line.oldNo == null && line.newNo == null) cell.classList.add("diff-split-filler");
    const number = side === "old" ? (line.oldNo != null ? line.oldNo : "") : (line.newNo != null ? line.newNo : "");
    if (number !== "") cell.appendChild(el("span", "diff-gutter", number));
    else cell.appendChild(el("span", "diff-gutter", ""));
    const code = el("span", "diff-code");
    if (paired && line && (line.kind === "add" || line.kind === "del")) {
      const tokens = wordDiffTokens(paired.oldText, paired.newText);
      if (tokens) {
        appendWordTokens(code, side === "old" ? tokens.oldParts : tokens.newParts, side === "old" ? "del" : "add");
        cell.appendChild(code);
        return cell;
      }
    }
    code.textContent = line.text;
    cell.appendChild(code);
    return cell;
  }

  function renderUnifiedViewer(container, file) {
    const { rows, changeRows } = unifiedRowsForFile(file);
    const changeSet = new Set(changeRows);
    const wrap = el("div", "diff-scroll");
    const body = el("div", "diff-rows");
    for (let index = 0; index < rows.length; index += 1) {
      const row = rows[index];
      const node = unifiedLineRow(row);
      if (changeSet.has(index)) node.classList.add("diff-change-row");
      body.appendChild(node);
    }
    wrap.appendChild(body);
    container.appendChild(wrap);
    return { changeRows, scroll: wrap, body };
  }

  function renderSplitViewer(container, file) {
    const rows = splitRowsForFile(file);
    const wrap = el("div", "diff-scroll diff-split-scroll");
    const body = el("div", "diff-rows");
    const changeRows = [];
    let rowIndex = 0;
    let previousChange = false;
    for (const entry of rows) {
      const oldLine = entry.old;
      const newLine = entry.new;
      const paired = (oldLine && newLine && (oldLine.kind === "del" || newLine.kind === "add"))
        ? { oldText: oldLine.text, newText: newLine.text }
        : null;
      const row = el("div", "diff-row diff-split-row");
      if (entry.change && !previousChange) {
        changeRows.push(rowIndex);
        row.classList.add("diff-change-row");
      }
      previousChange = Boolean(entry.change);
      row.appendChild(splitSideCell(oldLine, paired, "old"));
      row.appendChild(splitSideCell(newLine, paired, "new"));
      body.appendChild(row);
      rowIndex += 1;
    }
    wrap.appendChild(body);
    container.appendChild(wrap);
    return { changeRows, scroll: wrap, body };
  }

  function renderDiffViewer() {
    const content = $("diff-content");
    content.replaceChildren();
    const files = state.diffFiles;
    if (!files.length) {
      $("diff-summary").textContent = "No changes against the base ref";
      content.appendChild(el("p", "muted", "The session has no changes against its base ref."));
      return;
    }
    $("diff-summary").textContent = `${files.length} file(s) changed`;
    const layout = el("div", "diff-layout");
    const list = el("div", "diff-files");
    list.appendChild(el("div", "diff-files-head", `Changes (${files.length})`));
    for (let index = 0; index < files.length; index += 1) {
      const file = files[index];
      const button = el("button", "diff-file-row" + (index === state.diffSelected ? " selected" : ""));
      button.type = "button";
      button.title = file.newPath;
      button.appendChild(el("span", "diff-status", diffStatusLetter(file)));
      button.appendChild(el("span", "diff-file-path", file.newPath));
      appendCounts(button, file);
      button.addEventListener("click", () => {
        if (state.diffSelected === index) return;
        state.diffSelected = index;
        state.diffChangeIndex = 0;
        renderDiffViewer();
      });
      list.appendChild(button);
    }
    const main = el("div", "diff-main");
    const file = selectedDiffFile();
    const toolbar = el("div", "diff-viewer-toolbar");
    toolbar.appendChild(el("span", "diff-viewer-path", file.newPath));
    const controls = el("div", "diff-viewer-controls");
    const makeLayoutButton = (value, label) => {
      const button = el("button", "secondary diff-layout-button" + (state.diffLayout === value ? " active" : ""), label);
      button.type = "button";
      button.addEventListener("click", () => {
        if (state.diffLayout === value) return;
        state.diffLayout = value;
        renderDiffViewer();
      });
      return button;
    };
    controls.appendChild(makeLayoutButton("split", "Split"));
    controls.appendChild(makeLayoutButton("unified", "Unified"));
    toolbar.appendChild(controls);
    main.appendChild(toolbar);

    const body = el("div", "diff-file-body");
    if (file.binary) {
      body.appendChild(el("p", "muted", "Binary file"));
    } else if (!file.sections.some((section) => section.hunks.length)) {
      body.appendChild(el("p", "muted", "No diff available."));
    } else {
      const view = state.diffLayout === "split"
        ? renderSplitViewer(body, file)
        : renderUnifiedViewer(body, file);
      const nav = el("div", "diff-nav");
      const total = view.changeRows.length;
      if (state.diffChangeIndex >= total) state.diffChangeIndex = total ? total - 1 : 0;
      const prev = el("button", "secondary", "↑");
      prev.type = "button";
      prev.title = "Previous diff (P)";
      prev.disabled = !(total > 0 && state.diffChangeIndex > 0);
      const label = el("span", "diff-nav-label", total ? `diff ${state.diffChangeIndex + 1} / ${total}` : "no changes");
      const next = el("button", "secondary", "↓");
      next.type = "button";
      next.title = "Next diff (N)";
      next.disabled = !(total > 0 && state.diffChangeIndex + 1 < total);
      const scrollToChange = (index) => {
        state.diffChangeIndex = index;
        renderDiffViewer();
        const rows = $("diff-content").querySelectorAll(".diff-change-row");
        const row = rows[index];
        if (!row) return;
        const scroller = row.closest(".diff-scroll");
        if (!scroller) return;
        const rowRect = row.getBoundingClientRect();
        const scrollerRect = scroller.getBoundingClientRect();
        scroller.scrollTop += (rowRect.top - scrollerRect.top) - (scroller.clientHeight - rowRect.height) / 2;
      };
      prev.addEventListener("click", () => scrollToChange(Math.max(0, state.diffChangeIndex - 1)));
      next.addEventListener("click", () => scrollToChange(Math.min(total - 1, state.diffChangeIndex + 1)));
      nav.append(prev, label, next);
      toolbar.appendChild(nav);
    }
    main.appendChild(body);
    layout.appendChild(list);
    layout.appendChild(main);
    content.appendChild(layout);
  }


  async function readImages(input) {
    const files = Array.from(input.files || []);
    const images = [];
    for (const file of files) {
      const dataUrl = await new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result || ""));
        reader.onerror = () => reject(new Error(`Could not read ${file.name}`));
        reader.readAsDataURL(file);
      });
      const comma = dataUrl.indexOf(",");
      if (comma < 0) continue;
      images.push({ mediaType: file.type || "image/png", data: dataUrl.slice(comma + 1) });
    }
    return images;
  }

  /* Provisioning a new session's worktree and sandbox takes a few seconds. Show
     that immediately and hold the polls: they would queue behind the long
     backend command and leave the page stuck on an unanswered request. */
  function beginStarting() {
    state.starting = true;
    setStatus("Starting session…", "busy", "");
    $("new-session-panel").classList.add("starting");
  }

  function endStarting() {
    state.starting = false;
    $("new-session-panel").classList.remove("starting");
  }

  async function startSession(event) {
    event.preventDefault();
    if (state.starting) return;
    if (state.repoId === null) {
      $("repo-error").textContent = "Choose a repository under the task prompt first.";
      return;
    }
    const repoId = state.repoId;
    const task = $("task-input").value.trim();
    // A leading `/plan`, `/ask`, or `/build` command switches the session mode
    // and is stripped from the task; `/merge` anywhere turns on "Merge on
    // finish". A bare command without images only switches the composer mode.
    const parsed = parsePromptCommands(task);
    if (
      parsed.mode &&
      parsed.prompt === "" &&
      !parsed.mergeOnFinish &&
      $("task-images").files.length === 0 &&
      task !== ""
    ) {
      $("mode-select").value = parsed.mode;
      clearComposerInput($("task-input"));
      return;
    }
    if (!task) return;
    $("new-session-error").textContent = "";
    const submit = event.submitter || event.target.querySelector("button[type=submit]");
    if (submit) submit.disabled = true;
    beginStarting();
    try {
      const images = await readImages($("task-images"));
      let model = null;
      if ($("model-select").value) {
        model = JSON.parse($("model-select").value);
      }
      const body = {
        task: parsed.prompt,
        mode: parsed.mode || $("mode-select").value,
        providerId: model ? model.providerId : null,
        model: model ? model.modelId : null,
        images,
        mergeOnFinish: parsed.mergeOnFinish || $("merge-on-finish").checked,
        mainWorktree: $("main-worktree").checked,
      };
      const data = await api(`/api/repos/${repoId}/coder/sessions`, { method: "POST", body });
      const job = data.job;
      // The session exists now, so the normal polls can resume while its tab
      // and history load.
      endStarting();
      $("new-session-form").reset();
      clearComposerInput($("task-input"));
      // The task options live in the input-options sheet outside the form, so
      // reset them explicitly like the old in-form fields.
      $("mode-select").value = "build";
      $("merge-on-finish").checked = false;
      $("main-worktree").checked = false;
      $("model-select").value = "";
      $("task-images").value = "";
      // Keep the chosen repository so the next session starts in the same repo.
      if (state.repoId !== null) $("repo-select").value = String(state.repoId);
      $("new-session-panel").classList.add("hidden");
      if (job && job.id) {
        // Show the new session's tab at once instead of waiting for the
        // desktop mirror to notice the job.
        rememberWebTab(repoId, job.id);
        await loadSessions();
        await selectJob(repoId, job.id);
      } else {
        await loadSessions();
      }
    } catch (error) {
      setViewError("new-session-error", error);
    } finally {
      endStarting();
      if (submit) submit.disabled = false;
    }
  }

  async function postAction(action) {
    const jobId = state.selectedJobId;
    const repoId = state.selectedJobRepoId;
    if (jobId === null || repoId === null) return;
    if (action === "discard" && !window.confirm("Discard this coder session and its worktree?")) return;
    if (action === "close" && !window.confirm("Close this coder session? Its saved session and worktree stay.")) return;
    if ((action === "merge" || action === "rebase-and-merge") && !window.confirm("Merge this coder session's changes into HEAD?")) return;
    $("session-error").textContent = "";
    try {
      await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/${action}`, { method: "POST", body: {} });
      if (action === "discard") forgetWebTab(repoId, jobId);
      if (action === "close") {
        // Closing the tab leaves the saved session and worktree intact, so drop
        // the tab locally and open the next one (or the welcome panel).
        forgetWebTab(repoId, jobId);
        state.openTabIds = state.openTabIds.filter(
          (tab) => !(tab.repoId === repoId && tab.jobId === jobId),
        );
        closeWebTab();
        state.selectedJobId = null;
        state.selectedJobRepoId = null;
        saveWebTabs();
        state.job = null;
        state.turns = [];
        resetDiff();
        renderSessionTabs();
        const next = state.openTabIds.find((tab) => tab.repoId === repoId) || state.openTabIds[0];
        if (next) await selectJob(next.repoId, next.jobId);
        else showWelcome();
        return;
      }
      if (action === "merge" || action === "discard") {
        await loadSessions();
        return;
      }
      await refreshJob(true);
      await loadSessions();
    } catch (error) {
      setViewError("session-error", error);
    }
  }

  async function answerQuestion(questionId, answer) {
    const jobId = state.selectedJobId;
    const repoId = state.selectedJobRepoId;
    if (jobId === null || repoId === null) return;
    $("session-error").textContent = "";
    try {
      await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/answer`, {
        method: "POST",
        body: { questionId, answer },
      });
      state.scrollTranscriptToBottom = true;
      await refreshJob(true);
    } catch (error) {
      setViewError("session-error", error);
    }
  }

  async function sendFollowUp(event) {
    event.preventDefault();
    const jobId = state.selectedJobId;
    const repoId = state.selectedJobRepoId;
    const input = $("follow-up-input");
    const prompt = input.value.trim();
    if (jobId === null || repoId === null || !prompt) return;
    $("session-error").textContent = "";
    const submit = event.submitter || event.target.querySelector("button[type=submit]");
    if (submit) submit.disabled = true;
    try {
      const images = await readImages($("follow-up-images"));
      const parsed = parsePromptCommands(prompt);
      const bareModeCommand = parsed.mode && parsed.prompt === "" && !parsed.mergeOnFinish && images.length === 0;
      if (bareModeCommand) {
        // Every bare mode command switches the session mode without sending a
        // prompt, except `/build` after a finished Plan run which also asks the
        // agent to implement the plan.
        const job = state.job || {};
        const planFinished = parsed.mode === "build" && job.mode === "plan" && parseState(job.state).kind === "done";
        if (!planFinished) {
          const data = await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/mode`, {
            method: "PATCH",
            body: { mode: parsed.mode },
          });
          clearComposerInput(input);
          if (data.job) {
            state.job = data.job;
            state.lastJobJson = JSON.stringify(data.job);
            renderJob(data.job);
          }
          return;
        }
        parsed.prompt = "Implement the plan above.";
      }
      const body = { prompt: parsed.prompt, images };
      if (parsed.mode) body.mode = parsed.mode;
      if (parsed.mergeOnFinish) body.mergeOnFinish = true;
      await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/prompt`, {
        method: "POST",
        body,
      });
      clearComposerInput(input);
      $("follow-up-images").value = "";
      if (parsed.mode) {
        // Reflect a `/plan`, `/ask`, or `/build` switch immediately; the poll
        // would otherwise briefly show the old mode.
        $("session-mode").value = parsed.mode;
        state.job = state.job ? { ...state.job, mode: parsed.mode } : state.job;
      }
      state.scrollTranscriptToBottom = true;
      await refreshJob(true);
    } catch (error) {
      setViewError("session-error", error);
    } finally {
      if (submit) submit.disabled = false;
    }
  }

  async function updateMode() {
    const jobId = state.selectedJobId;
    const repoId = state.selectedJobRepoId;
    if (jobId === null || repoId === null) return;
    try {
      const data = await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/mode`, {
        method: "PATCH",
        body: { mode: $("session-mode").value },
      });
      if (data.job) {
        state.job = data.job;
        state.lastJobJson = JSON.stringify(data.job);
        renderJob(data.job);
      }
    } catch (error) {
      setViewError("session-error", error);
    }
  }

  async function updateMergeOnFinish() {
    const jobId = state.selectedJobId;
    const repoId = state.selectedJobRepoId;
    if (jobId === null || repoId === null) return;
    try {
      const data = await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/merge-on-finish`, {
        method: "PATCH",
        body: { mergeOnFinish: $("session-merge-on-finish").checked },
      });
      if (data.job) {
        state.job = data.job;
        state.lastJobJson = JSON.stringify(data.job);
        renderJob(data.job);
      }
    } catch (error) {
      setViewError("session-error", error);
    }
  }

  async function tick() {
    if (state.busy || state.starting) return;
    state.busy = true;
    try {
      state.pollTicks += 1;
      // If the page opened while the backend was unreachable, keep retrying the
      // initial state load so it recovers by itself once the backend is back.
      if (!state.loaded) {
        await loadState();
        return;
      }
      if (state.repos.length > 0 && state.pollTicks % 3 === 0) {
        await loadSessions();
      }
      if (state.pollTicks % 5 === 0) {
        await refreshTheme();
      }
      if (state.selectedJobId !== null && !$("session-panel").classList.contains("hidden")) {
        await refreshJob(false);
      }
    } catch (error) {
      // Never let a failed poll leave the UI marked busy or silently stalled.
      reportBackendFailure(error);
    } finally {
      state.busy = false;
    }
  }

  $("repo-select").addEventListener("change", (event) => {
    const value = event.target.value;
    setSelectedRepo(value ? Number(value) : null);
  });
  $("restore-repo-select").addEventListener("change", (event) => {
    const value = event.target.value;
    state.restoreRepoId = value ? Number(value) : null;
    renderRestoreRepos();
    loadSavedSessions();
  });
  $("new-session").addEventListener("click", showNewSession);
  $("restore-sessions").addEventListener("click", openRestoreDialog);
  $("diff-refresh").addEventListener("click", () => {
    const jobId = state.selectedJobId;
    const repoId = state.selectedJobRepoId;
    if (jobId !== null && repoId !== null) {
      state.lastDiffKey = "";
      loadDiff(jobId, repoId);
    }
  });
  $("sessions-toggle").addEventListener("click", openSessionSheet);
  $("sessions-sheet-close").addEventListener("click", () => closeSessionSheet());
  $("sessions-sheet-overlay").addEventListener("click", (event) => {
    if (event.target === $("sessions-sheet-overlay")) closeSessionSheet();
  });
  $("session-actions-toggle").addEventListener("click", () => {
    if (state.actionsOpen) closeSessionActions();
    else openSessionActions();
  });
  $("session-actions-overlay").addEventListener("click", () => closeSessionActions());
  $("composer-options-button").addEventListener("click", (event) => openComposerOptions(event.currentTarget));
  $("composer-options-close").addEventListener("click", () => closeComposerOptions());
  $("composer-options-overlay").addEventListener("click", (event) => {
    if (event.target === $("composer-options-overlay")) closeComposerOptions();
  });
  $("session-view-tabs").addEventListener("click", (event) => {
    const tab = event.target.closest ? event.target.closest("[data-session-tab]") : null;
    if (tab) setSessionTab(tab.dataset.sessionTab);
  });
  /* Track scrolling inside the session transcript and diff panes: down hides
     the title bar and view tabs, up (or reaching the top) brings them back. */
  document.addEventListener("scroll", (event) => {
    const target = event.target;
    if (!target || typeof target.scrollTop !== "number") return;
    if (!target.closest || !target.closest("#session-panel")) return;
    const now = Date.now();
    const previous = state.scrollTops.has(target)
      ? state.scrollTops.get(target)
      : target.scrollTop;
    state.scrollTops.set(target, target.scrollTop);
    if (target.id === "transcript") updateJumpToBottom();
    const atTop = target.scrollTop <= 4;
    if (atTop) {
      // Landing at the top of a freshly rendered transcript is the initial
      // render, not the user scrolling up: only restore chrome if we hid it.
      if (state.chromeHidden) setChromeHidden(false);
      return;
    }
    if (now < state.ignoreScrollUntil) return;
    const delta = target.scrollTop - previous;
    if (delta > 6) setChromeHidden(true);
    else if (delta < -6) setChromeHidden(false);
  }, true);
  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && state.restoreOpen) {
      closeRestoreDialog();
      return;
    }
    if (event.key === "Escape" && state.composerOptionsOpen) {
      closeComposerOptions();
      return;
    }
    if (event.key === "Escape" && state.actionsOpen) {
      closeSessionActions();
      return;
    }
    if (event.key === "Escape" && state.sessionsSheetOpen) {
      closeSessionSheet();
      return;
    }
    if (state.sessionTab !== "diff") return;
    if ($("diff-panel").classList.contains("hidden")) return;
    const tag = event.target && event.target.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
    const nav = $("diff-content").querySelectorAll(".diff-nav button");
    if (nav.length !== 2) return;
    const [prev, next] = nav;
    if (event.key === "n" || event.key === "N") {
      event.preventDefault();
      if (!next.disabled) next.click();
    } else if (event.key === "p" || event.key === "P") {
      event.preventDefault();
      if (!prev.disabled) prev.click();
    }
  });
  $("restore-close").addEventListener("click", closeRestoreDialog);
  $("restore-refresh").addEventListener("click", loadSavedSessions);
  $("restore-overlay").addEventListener("click", (event) => {
    if (event.target === $("restore-overlay")) closeRestoreDialog();
  });
  $("new-session-form").addEventListener("submit", startSession);
  $("follow-up-form").addEventListener("submit", sendFollowUp);
  $("jump-to-bottom").addEventListener("click", scrollTranscriptToBottom);
  window.addEventListener("resize", updateJumpToBottom);
  /* Phones in full-screen mode (and the iOS standalone web app) keep the
     layout viewport at the full display height when the on-screen keyboard
     opens, so the docked composer ends up behind the keyboard. Pin the app
     body to the visual viewport height instead: it shrinks above the
     keyboard, keeping the session input visible. */
  function syncViewportHeight() {
    const viewport = window.visualViewport;
    const height = Math.round((viewport && viewport.height) || window.innerHeight || 0);
    if (height > 0) {
      document.documentElement.style.setProperty("--viewport-height", `${height}px`);
    }
    updateJumpToBottom();
  }
  if (window.visualViewport) {
    window.visualViewport.addEventListener("resize", syncViewportHeight);
  }
  window.addEventListener("resize", syncViewportHeight);
  window.addEventListener("orientationchange", syncViewportHeight);
  syncViewportHeight();
  // Expanding or collapsing a tool-call group changes the transcript height
  // without a scroll or render event; keep the button in sync.
  document.addEventListener("toggle", (event) => {
    const target = event.target;
    if (target && target.closest && target.closest("#transcript")) updateJumpToBottom();
  }, true);
  /* The composer inputs start as one line and grow with their text (the CSS
     field-sizing rule handles it; the height recalculation below covers
     browsers without it). The corner resize handle is disabled in CSS so the
     field cannot be stretched with the mouse. */
  const autoSizeComposer = (input) => {
    if (window.CSS && CSS.supports && CSS.supports("field-sizing", "content")) return;
    // A hidden field has no layout; keep its natural rows height until shown.
    if (!input.scrollHeight) {
      input.style.height = "";
      return;
    }
    input.style.height = "auto";
    input.style.height = `${input.scrollHeight + 2}px`;
  };
  const bindComposerAutoSize = (input) => {
    input.addEventListener("input", () => autoSizeComposer(input));
    autoSizeComposer(input);
  };
  const clearComposerInput = (input) => {
    input.value = "";
    autoSizeComposer(input);
  };
  bindComposerAutoSize($("task-input"));
  bindComposerAutoSize($("follow-up-input"));
  /* ENTER sends the prompt; SHIFT+ENTER inserts a newline. */
  const bindComposerKeys = (input, form) => {
    input.addEventListener("keydown", (event) => {
      if (event.key !== "Enter") return;
      if (event.shiftKey || event.altKey || event.isComposing) return;
      event.preventDefault();
      if (typeof form.requestSubmit === "function") form.requestSubmit();
      else form.dispatchEvent(new Event("submit", { cancelable: true }));
    });
  };
  bindComposerKeys($("task-input"), $("new-session-form"));
  bindComposerKeys($("follow-up-input"), $("follow-up-form"));
  $("task-image-button").addEventListener("click", () => $("task-images").click());
  $("follow-up-image-button").addEventListener("click", () => $("follow-up-images").click());
  $("task-options-button").addEventListener("click", (event) => openComposerOptions(event.currentTarget));
  $("session-mode").addEventListener("change", updateMode);
  $("session-merge-on-finish").addEventListener("change", updateMergeOnFinish);

  /* Full screen on phones: the session actions menu's bottom row requests the
     browser's fullscreen mode (hiding the address bar and system chrome), and
     the page also fills the display when an installed web app starts full
     screen. */
  function fullscreenElement() {
    return document.fullscreenElement || document.webkitFullscreenElement || null;
  }

  function isStandaloneFullscreen() {
    return Boolean(
      window.matchMedia && window.matchMedia("(display-mode: fullscreen)").matches
    );
  }

  function syncFullscreenState() {
    const button = fullscreenButton;
    if (!button) return;
    const active = Boolean(fullscreenElement()) || isStandaloneFullscreen();
    document.documentElement.classList.toggle("fullscreen", active);
    const label = active ? "Exit full screen" : "Full screen";
    button.title = label;
    button.setAttribute("aria-label", label);
    button.setAttribute("aria-pressed", active ? "true" : "false");
    const text = button.querySelector(".fullscreen-label");
    if (text) text.textContent = label;
    const enter = button.querySelector(".fullscreen-enter-icon");
    const exit = button.querySelector(".fullscreen-exit-icon");
    if (enter) enter.classList.toggle("hidden", active);
    if (exit) exit.classList.toggle("hidden", !active);
  }

  async function toggleFullscreen() {
    const root = document.documentElement;
    try {
      if (fullscreenElement()) {
        if (document.exitFullscreen) await document.exitFullscreen();
        else if (document.webkitExitFullscreen) document.webkitExitFullscreen();
      } else if (root.requestFullscreen) {
        await root.requestFullscreen();
      } else if (root.webkitRequestFullscreen) {
        root.webkitRequestFullscreen();
      }
    } catch (_) {
      // Browsers may refuse outside a user gesture; keep the current state.
    }
    syncFullscreenState();
  }

  if (fullscreenButton) {
    fullscreenButton.addEventListener("click", () => {
      closeSessionActions({ returnFocus: false });
      toggleFullscreen();
    });
  }
  document.addEventListener("fullscreenchange", syncFullscreenState);
  document.addEventListener("webkitfullscreenchange", syncFullscreenState);
  syncFullscreenState();

  /* The side panels dock on wide screens (>= 1660px); narrower widths keep
     the mobile drawer, scrim and dropdown. Crossing into desktop mode while a
     mobile overlay is open closes it so the scrim and dropdown do not linger
     over the docked panels; narrowing again restores the mobile view mode. */
  const desktopMedia = window.matchMedia
    ? window.matchMedia("(min-width: 1660px)")
    : null;
  if (desktopMedia) {
    const closeMobileOverlays = () => {
      if (!desktopMedia.matches) return;
      closeSessionSheet({ returnFocus: false });
      closeSessionActions({ returnFocus: false });
    };
    if (desktopMedia.addEventListener) {
      desktopMedia.addEventListener("change", closeMobileOverlays);
    } else if (desktopMedia.addListener) {
      desktopMedia.addListener(closeMobileOverlays);
    }
  }

  const storedTabs = readStoredWebTabs();
  if (storedTabs) {
    state.webTabs = storedTabs.tabs;
    state.restoredSelection = storedTabs.selected;
  }
  loadState();
  window.setInterval(tick, 1200);
  window.addEventListener("pagehide", closeWebTab);
  window.addEventListener("beforeunload", closeWebTab);

})();
