(() => {
  "use strict";

  const state = {
    settings: null,
    repos: [],
    server: null,
    repoId: null,
    sessions: [],
    selectedJobId: null,
    job: null,
    turns: [],
    lastSessionsJson: "",
    lastJobJson: "",
    lastTurnsJson: "",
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

  function parseState(value) {
    if (typeof value === "string") {
      return { kind: value, label: stateLabel(value) };
    }
    if (value && typeof value === "object") {
      const key = Object.keys(value)[0] || "unknown";
      const body = value[key] || {};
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
    state.selectedJobId = null;
    state.job = null;
    state.turns = [];
    state.lastJobJson = "";
    state.lastTurnsJson = "";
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
      const name = el("span", "session-name", job.title || job.id);
      const sub = el("span", "session-sub", `${info.label} · ${job.mode} · ${job.promptCount || 0} prompt(s)`);
      button.append(name, sub);
      button.addEventListener("click", () => selectJob(job.id));
      list.appendChild(button);
    }
    $("session-empty").classList.toggle("hidden", state.sessions.length > 0);
  }

  function showWelcome() {
    $("welcome-panel").classList.remove("hidden");
    $("session-panel").classList.add("hidden");
    $("new-session-panel").classList.add("hidden");
  }

  function showNewSession() {
    if (state.repoId === null) {
      $("repo-error").textContent = "Open or select a repository first.";
      return;
    }
    $("welcome-panel").classList.add("hidden");
    $("session-panel").classList.add("hidden");
    $("new-session-panel").classList.remove("hidden");
    $("new-session-error").textContent = "";
    $("task-input").focus();
  }

  async function selectJob(jobId) {
    state.selectedJobId = jobId;
    state.job = null;
    state.turns = [];
    state.lastJobJson = "";
    state.lastTurnsJson = "";
    renderSessions();
    $("welcome-panel").classList.add("hidden");
    $("new-session-panel").classList.add("hidden");
    $("session-panel").classList.remove("hidden");
    $("session-error").textContent = "";
    await refreshJob(true);
  }

  async function refreshJob(forceHistory) {
    const jobId = state.selectedJobId;
    const repoId = state.repoId;
    if (jobId === null || repoId === null) return;
    try {
      const data = await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}`);
      if (state.selectedJobId !== jobId) return;
      const job = data.job;
      const jobJson = JSON.stringify(job);
      if (jobJson !== state.lastJobJson) {
        state.lastJobJson = jobJson;
        state.job = job;
        renderJob(job);
      }
      const needHistory = forceHistory || state.turns.length === 0 || (job.historyCount || 0) !== state.turns.length;
      if (needHistory) {
        await loadHistory(jobId, repoId);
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
        renderTranscript();
      }
    } catch (error) {
      $("session-error").textContent = error.message;
    }
  }

  function renderJob(job) {
    const info = parseState(job.state);
    $("session-title").textContent = job.title || job.id;
    const parts = [info.label, job.mode, `${job.promptCount || 0} prompt(s)`];
    if (job.commits && job.commits.length) parts.push(`${job.commits.length} commit(s)`);
    if (job.merged) parts.push("merged");
    if (job.live) parts.push("live checkout");
    if (job.mainWorktree) parts.push("main worktree");
    $("session-meta").textContent = parts.join(" · ");
    $("session-mode").value = job.mode || "build";
    $("session-merge-on-finish").checked = Boolean(job.mergeOnFinish);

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
    if ((kind === "done" || kind === "cancelled" || kind === "paused") && !job.live) {
      add("Merge", () => postAction("merge"));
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
    panel.replaceChildren();
    if (!todos.length) {
      panel.classList.add("hidden");
      return;
    }
    panel.classList.remove("hidden");
    panel.appendChild(el("strong", null, "Todo"));
    const list = el("ul");
    const marks = { pending: "○", in_progress: "◐", done: "✓" };
    for (const todo of todos) {
      list.appendChild(el("li", null, `${marks[todo.status] || "•"} ${todo.text}`));
    }
    panel.appendChild(list);
  }

  function renderTranscript() {
    const container = $("transcript");
    container.replaceChildren();
    if (!state.turns.length) {
      container.appendChild(el("p", "muted", "No messages yet."));
      return;
    }
    for (const turn of state.turns) {
      const role = turn.role || "assistant";
      const card = el("article", "turn " + role);
      const label = role === "user" ? "You" : role === "answer" ? "You answered" : role === "question" ? "Agent question" : "Agent";
      card.appendChild(el("div", "role", label));
      card.appendChild(el("div", "text", turn.text || ""));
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
    }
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
        task,
        mode: $("mode-select").value,
        baseRef: $("base-ref-input").value.trim() || null,
        providerId: model ? model.providerId : null,
        model: model ? model.modelId : null,
        images,
        mergeOnFinish: $("merge-on-finish").checked,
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
      await api(`/api/repos/${repoId}/coder/sessions/${encodeURIComponent(jobId)}/prompt`, {
        method: "POST",
        body: { prompt, images },
      });
      input.value = "";
      $("follow-up-images").value = "";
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

  async function openRepo(event) {
    event.preventDefault();
    const path = $("repo-path").value.trim();
    if (!path) return;
    $("repo-error").textContent = "";
    try {
      const data = await api("/api/repos/open", { method: "POST", body: { path } });
      $("repo-path").value = "";
      state.repos = data.repo ? [data.repo, ...state.repos.filter((repo) => repo.id !== data.repo.id)] : state.repos;
      state.repoId = data.repo ? data.repo.id : state.repoId;
      renderRepos();
      await loadSessions();
    } catch (error) {
      $("repo-error").textContent = error.message;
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
  $("open-repo-form").addEventListener("submit", openRepo);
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
})();
