(() => {
  "use strict";

  const state = {
    settings: null,
    repos: [],
    server: null,
    repoId: null,
    sessions: [],
    selectedJobId: null,
    tabJobId: null,
    tabRepoId: null,
    tabHeartbeat: null,
    job: null,
    turns: [],
    lastSessionsJson: "",
    lastJobJson: "",
    lastTurnsJson: "",
    lastTraceJson: "",
    lastTodosJson: "",
    busy: false,
    pollTicks: 0,
  };

  const $ = (id) => document.getElementById(id);

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = String(text);
    return node;
  }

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
    const response = await fetch(path, init);
    let data = null;
    const text = await response.text();
    if (text) {
      try { data = JSON.parse(text); } catch (_) { data = { error: text }; }
    }
    if (!response.ok) {
      const message = (data && (data.error || data.message)) || `Request failed (${response.status})`;
      const error = new Error(message);
      error.status = response.status;
      error.data = data;
      throw error;
    }
    return data || {};
  }

  function setStatus(text, kind) {
    const node = $("connection-status");
    node.textContent = text;
    node.className = "status-pill" + (kind ? " " + kind : "");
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

  /* Mode slash commands offered by the composer hint, mirroring
     AgentTaskMode::parse_command in the desktop app. */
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
      const option = el("option", null, `${repo.name} — ${repo.path}`);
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
    closeWebTab();
    state.selectedJobId = null;
    state.job = null;
    state.turns = [];
    state.lastJobJson = "";
    state.lastTurnsJson = "";
    state.lastTraceJson = "";
    state.lastTodosJson = "";
    state.lastSessionsJson = "";
    showWelcome();
    if (repoId !== null) {
      loadSessions();
    } else {
      state.sessions = [];
      renderSessions();
    }
  }

  async function loadState() {
    try {
      const data = await api("/api/state");
      state.settings = data.settings;
      state.repos = data.repos || [];
      state.server = data.server || null;
      renderRepos();
      renderModels();
      setStatus("Connected", "ok");
      if (state.repoId !== null) {
        await loadSessions();
      }
    } catch (error) {
      setStatus("Disconnected", "error");
      $("repo-error").textContent = error.message;
    }
  }

  async function loadRepos() {
    try {
      const data = await api("/api/repos");
      state.repos = data.repos || [];
      renderRepos();
      if (state.repoId !== null) await loadSessions();
    } catch (error) {
      $("repo-error").textContent = error.message;
    }
  }

  async function loadSessions() {
    if (state.repoId === null) return;
    try {
      const data = await api(`/api/repos/${state.repoId}/coder/sessions`);
      const sessions = data.sessions || [];
      const serialized = JSON.stringify(sessions);
      if (serialized !== state.lastSessionsJson) {
        state.lastSessionsJson = serialized;
        state.sessions = sessions;
        renderSessions();
        if (state.selectedJobId !== null && !sessions.some((job) => job.id === state.selectedJobId)) {
          closeWebTab();
          state.selectedJobId = null;
          state.job = null;
          state.turns = [];
          showWelcome();
        }
      }
      if (state.selectedJobId === null && sessions.length > 0 && $("new-session-panel").classList.contains("hidden")) {
        await selectJob(sessions[0].id);
      }
    } catch (error) {
      $("session-empty").textContent = error.message;
      $("session-empty").classList.remove("hidden");
    }
  }

  function renderSessions() {
    const list = $("session-list");
    list.replaceChildren();
    for (const job of state.sessions) {
      const info = parseState(job.state);
      const button = el("button", "session-item" + (job.id === state.selectedJobId ? " active" : ""));
      button.type = "button";
      const nameRow = el("span", "session-name-row");
      if (isActiveState(info.kind)) {
        const dot = el("span", "session-dot");
        dot.title = "Active session";
        dot.setAttribute("aria-label", `${job.title || job.id} is active`);
        nameRow.appendChild(dot);
      }
      nameRow.appendChild(el("span", "session-name", job.title || job.id));
      const sub = el("span", "session-sub", `${info.label} · ${job.mode} · ${job.promptCount || 0} prompt(s)`);
      button.append(nameRow, sub);
      button.addEventListener("click", () => selectJob(job.id));
      list.appendChild(button);
    }
    $("session-empty").classList.toggle("hidden", state.sessions.length > 0);
  }

  function showWelcome() {
    $("welcome-panel").classList.remove("hidden");
    $("session-panel").classList.add("hidden");
    $("new-session-panel").classList.add("hidden");
    $("session-active-dot").classList.add("hidden");
  }

  function showNewSession() {
    if (state.repoId === null) {
      $("repo-error").textContent = "Open a repository in the Centola desktop app first.";
      return;
    }
    $("welcome-panel").classList.add("hidden");
    $("session-panel").classList.add("hidden");
    $("new-session-panel").classList.remove("hidden");
    $("new-session-error").textContent = "";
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
        body: JSON.stringify({ open: false }),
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
          body: JSON.stringify(body),
        });
      } catch (_) { /* ignore */ }
    };
    report({ open: true });
    state.tabHeartbeat = setInterval(() => {
      if (state.tabRepoId !== repoId || state.tabJobId !== jobId) return;
      report({ heartbeat: true });
    }, 15000);
  }

  async function selectJob(jobId) {
    const repoId = state.repoId;
    state.selectedJobId = jobId;
    state.job = null;
    state.turns = [];
    state.lastJobJson = "";
    state.lastTurnsJson = "";
    state.lastTraceJson = "";
    state.lastTodosJson = "";
    renderSessions();
    $("welcome-panel").classList.add("hidden");
    $("new-session-panel").classList.add("hidden");
    $("session-panel").classList.remove("hidden");
    $("session-error").textContent = "";
    if (repoId !== null) openWebTab(repoId, jobId);
    await refreshJob(true);
  }

  async function refreshJob(forceHistory) {
    const jobId = state.selectedJobId;
    const repoId = state.repoId;
    if (jobId === null || repoId === null) return;
    try {
      const data = await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}`);
      if (state.selectedJobId !== jobId) return;
      const job = data.job || data;
      const jobJson = JSON.stringify(job);
      if (jobJson !== state.lastJobJson) {
        state.lastJobJson = jobJson;
        state.job = job;
        renderJob(job);
      }
      const traceJson = JSON.stringify(job.trace || []);
      const traceChanged = traceJson !== state.lastTraceJson;
      if (traceChanged) state.lastTraceJson = traceJson;
      const needHistory = forceHistory || state.turns.length === 0 || (job.historyCount || 0) !== state.turns.length;
      if (needHistory) {
        await loadHistory(jobId, repoId);
      } else if (traceChanged) {
        renderTranscript();
      }
      setStatus("Connected", "ok");
    } catch (error) {
      if (state.selectedJobId === jobId) {
        $("session-error").textContent = error.message;
      }
    }
  }

  async function loadHistory(jobId, repoId) {
    try {
      const data = await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/history`);
      if (state.selectedJobId !== jobId) return;
      const turns = data.turns || [];
      const serialized = JSON.stringify(turns);
      if (serialized !== state.lastTurnsJson) {
        state.lastTurnsJson = serialized;
        state.turns = turns;
      }
      renderTranscript();
    } catch (error) {
      $("session-error").textContent = error.message;
    }
  }

  function renderJob(job) {
    job = job.job || job;
    const info = parseState(job.state);
    const active = isActiveState(info.kind);
    $("session-active-dot").classList.toggle("hidden", !active);
    $("session-title").textContent = job.title || job.id;
    const parts = [info.label, job.mode, `${job.promptCount || 0} prompt(s)`];
    if (job.commits && job.commits.length) parts.push(`${job.commits.length} commit(s)`);
    if (job.merged) parts.push("merged");
    if (job.live) parts.push("live checkout");
    if (job.mainWorktree) parts.push("main worktree");
    $("session-meta").textContent = parts.join(" · ");
    $("session-mode").value = job.mode || "build";
    $("session-merge-on-finish").checked = Boolean(job.mergeOnFinish);
    $("session-merge-on-finish").disabled = Boolean(job.mainWorktree);

    const actions = $("session-actions");
    actions.replaceChildren();
    const add = (label, handler, kind) => {
      const button = el("button", kind || "secondary", label);
      button.type = "button";
      button.addEventListener("click", handler);
      actions.appendChild(button);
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
    if (
      (kind === "done" || kind === "cancelled" || kind === "paused") &&
      !job.live &&
      !job.merged
    ) {
      add("Rebase & merge", () => postAction("rebase-and-merge"));
      add("Rebase worktree", () => postAction("rebase-worktree"));
    }
    if (job.mergeInProgress) {
      add("Continue rebase", () => postAction("continue-rebase"));
    }
    if (!job.merged) {
      add("Discard", () => postAction("discard"));
    }
    if (kind === "failed" && info.body && info.body.error) {
      $("session-error").textContent = info.body.error;
    }

    renderQuestion(job, info);
    renderTodos(job.todos || []);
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
      const button = el("button", "secondary", option.label);
      button.type = "button";
      button.addEventListener("click", () => answerQuestion(question.id, { option: option.label }));
      options.appendChild(button);
      if (option.description) {
        options.appendChild(el("span", "muted", option.description));
      }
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
    for (const todo of todos) {
      list.appendChild(el("li", null, `${marks[todo.status] || "•"} ${todo.text}`));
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

  function renderTranscript() {
    const container = $("transcript");
    container.replaceChildren();
    const turns = state.turns || [];
    const trace = (state.job && state.job.trace) || [];
    if (!turns.length && !trace.length) {
      container.appendChild(el("p", "muted", "No messages yet."));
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

      const card = el("article", "turn " + role + (userTurn ? " right" : ""));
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
    container.scrollTop = container.scrollHeight;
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

  async function startSession(event) {
    event.preventDefault();
    if (state.repoId === null) return;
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
      $("task-input").value = "";
      return;
    }
    if (!task) return;
    const errorNode = $("new-session-error");
    errorNode.textContent = "";
    const submit = event.submitter || event.target.querySelector("button[type=submit]");
    if (submit) submit.disabled = true;
    try {
      const images = await readImages($("task-images"));
      let model = null;
      if ($("model-select").value) {
        model = JSON.parse($("model-select").value);
      }
      const body = {
        task: parsed.prompt,
        mode: parsed.mode || $("mode-select").value,
        baseRef: $("base-ref-input").value.trim() || null,
        providerId: model ? model.providerId : null,
        model: model ? model.modelId : null,
        images,
        mergeOnFinish: parsed.mergeOnFinish || $("merge-on-finish").checked,
        mainWorktree: $("main-worktree").checked,
      };
      const data = await api(`/api/repos/${state.repoId}/coder/sessions`, { method: "POST", body });
      const job = data.job;
      $("new-session-form").reset();
      $("new-session-panel").classList.add("hidden");
      if (job && job.id) {
        await loadSessions();
        await selectJob(job.id);
      } else {
        await loadSessions();
      }
    } catch (error) {
      errorNode.textContent = error.message;
    } finally {
      if (submit) submit.disabled = false;
    }
  }

  async function postAction(action) {
    const jobId = state.selectedJobId;
    const repoId = state.repoId;
    if (jobId === null || repoId === null) return;
    if (action === "discard" && !window.confirm("Discard this coder session and its worktree?")) return;
    if ((action === "merge" || action === "rebase-and-merge") && !window.confirm("Merge this coder session's changes into HEAD?")) return;
    $("session-error").textContent = "";
    try {
      await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/${action}`, { method: "POST", body: {} });
      if (action === "merge" || action === "discard") {
        await loadSessions();
        return;
      }
      await refreshJob(true);
      await loadSessions();
    } catch (error) {
      $("session-error").textContent = error.message;
    }
  }

  async function answerQuestion(questionId, answer) {
    const jobId = state.selectedJobId;
    const repoId = state.repoId;
    if (jobId === null || repoId === null) return;
    $("session-error").textContent = "";
    try {
      await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/answer`, {
        method: "POST",
        body: { questionId, answer },
      });
      await refreshJob(true);
    } catch (error) {
      $("session-error").textContent = error.message;
    }
  }

  async function sendFollowUp(event) {
    event.preventDefault();
    const jobId = state.selectedJobId;
    const repoId = state.repoId;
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
          input.value = "";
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
      input.value = "";
      $("follow-up-images").value = "";
      if (parsed.mode) {
        // Reflect a `/plan`, `/ask`, or `/build` switch immediately; the poll
        // would otherwise briefly show the old mode.
        $("session-mode").value = parsed.mode;
        state.job = state.job ? { ...state.job, mode: parsed.mode } : state.job;
      }
      await refreshJob(true);
    } catch (error) {
      $("session-error").textContent = error.message;
    } finally {
      if (submit) submit.disabled = false;
    }
  }

  async function updateMode() {
    const jobId = state.selectedJobId;
    const repoId = state.repoId;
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
      $("session-error").textContent = error.message;
    }
  }

  async function updateMergeOnFinish() {
    const jobId = state.selectedJobId;
    const repoId = state.repoId;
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
      $("session-error").textContent = error.message;
    }
  }

  async function tick() {
    if (state.busy) return;
    state.busy = true;
    try {
      state.pollTicks += 1;
      if (state.repoId !== null && state.pollTicks % 3 === 0) {
        await loadSessions();
      }
      if (state.selectedJobId !== null && !$("session-panel").classList.contains("hidden")) {
        await refreshJob(false);
      }
    } finally {
      state.busy = false;
    }
  }

  $("repo-select").addEventListener("change", (event) => {
    const value = event.target.value;
    setSelectedRepo(value ? Number(value) : null);
  });
  $("new-session").addEventListener("click", showNewSession);
  $("cancel-new-session").addEventListener("click", () => {
    $("new-session-panel").classList.add("hidden");
    showWelcome();
  });
  $("new-session-form").addEventListener("submit", startSession);
  $("follow-up-form").addEventListener("submit", sendFollowUp);
  $("session-mode").addEventListener("change", updateMode);
  $("session-merge-on-finish").addEventListener("change", updateMergeOnFinish);
  $("refresh-all").addEventListener("click", async () => {
    await loadRepos();
    if (state.selectedJobId !== null) await refreshJob(true);
  });

  loadState();
  window.setInterval(tick, 1200);
  window.addEventListener("pagehide", closeWebTab);
  window.addEventListener("beforeunload", closeWebTab);

})();
