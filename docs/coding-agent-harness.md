# centola-coding-agent-harness — plan

Date: 2026-12-12 04:56 UTC (rev 6, 2026-12-12: reconciled this canonical
plan with the tree and replaced the superseded rev-1 copy at
`.hermes/plans/2026-12-12_045600-centola-coding-agent-harness.md` with a
stub; rev 5 rechecked rev 4 against the code — types/settings split, git
command fixes, checkpoint details; rev 4 adds stop/resume checkpoints and
feature-work task modes; rev 3 adds `ask_user` questions with options; rev 2
corrected after a code audit — see the rev sections at the end). Implements
the decisions locked in
`.hermes/plans/2026-12-11_coding-agent-exploration.md` (entry point, tool
surface, autonomy, Qwen4-35B-A3B profile) plus Alberto's 2026-12-12
additions:

- **This is an ADDITIONAL harness** — a second job type beside MR/commit
  review, reusing the review engine's proven parts, not a rewrite.
- **Writes are allowed ONLY to repo files (the scratch worktree) or tmp.**
- **Shell executes in an isolated container**, never on the host.

## Goal

A working agent job type in git-centola-backend: user gives a task, a
Qwen4-35B-A3B loop edits a scratch git worktree via structured tools + a
bash tool inside a per-run container, the agent can pause to ask the human a
multiple-choice question, runs can be stopped and resumed (including after a
backend restart), loop guards terminate pathologies, and the human
reviews/merges or discards the resulting diff. The same job implements new
functionality (feature work), not only fixes: task modes seed the workflow
and the model can keep a visible todo list across multiple commits.

## Sandbox runtimes

The sandbox adapter (`agent/sandbox.rs`) spawns one long-lived container per
run through a selected CLI:

| Runtime | Host | CLI | Hardening |
| --- | --- | --- | --- |
| Docker | Linux, macOS, Windows | `docker` | read-only rootfs, `--pids-limit`, user, memory/CPU caps |
| Apple container | macOS 26+, Apple silicon | `container` | read-only rootfs, user, memory/CPU caps, `nproc` ulimit; no PID cgroup |
| WSL container | Windows 11, WSL 2.9.3+ | `wslc` | memory/CPU caps, `nproc` ulimit; no read-only rootfs, PID cgroup, or explicit user |

`AgentSettings.sandbox_backend` is `auto` by default. Auto prefers Docker,
except on macOS where a ready Apple container runtime wins, and on Windows
where WSL is tried only when Docker is absent. The resolved runtime is frozen
in `AgentRunConfig.runtime` so resume uses the same backend. WSL bind sources
use forward-slash Windows paths, and WSL memory/tmpfs sizes use uppercase
units.

## Current context / assumptions

Verified on this box (commands + output):
- `git -C ~/workspace/centola log --oneline -1` → `3904e29 ui: show each
  tool's identifying argument in the model log`; `cargo 1.100.1`
  (backend is edition 2024; standalone linters misreport Rust-2024 — trust
  cargo; note cargo lives at `~/.cargo/bin` and is not always on `PATH`),
  `git 2.47.3`, `docker --version` → `Docker version 29.9.2`.
- Backend layout (16.2k lines total): `review_jobs.rs` (loop, guards,
  scripted-server tests), `review_tools.rs` 772 L (`ToolDefinition`,
  `ToolCall`, `ChatMessage`, `ToolContext { repo_path, head_ref,
  tool_result_chars }`, `execute_tool`, `safe_repo_path` (private),
  `truncate`, `message_tokens`), `ai.rs` (`chat_completion` returning
  `CompletionResult { content, reasoning, tool_calls, usage,
  finish_reason }`, `ContextOverflowDetails`), `exec.rs`
  (`run_git`, `GitOutput::ensure_success`), `sessions.rs` (persisted
  journals), `config.rs` (`StoredProvider`), `dispatcher.rs`, `watch.rs`.
- `docker ps` works locally (ai-llama-cpp-1 running).
- Backend test count today: 179 test functions (`cargo test -p
  git-centola-backend -- --list`).

Facts established by the 2026-12-12 audit (these change the design):

- **Review read tools are ref-based, not worktree-based.**
  `read_file` uses `git show <ref>:<path>`, `list_files` uses `git
  ls-tree <ref>`, `search_code` uses `git grep <pattern> <ref>`, and
  `git_log` uses `git log <ref>`. Pointing `ToolContext.repo_path` at the
  worktree does NOT make them read the working tree: uncommitted edits are
  invisible, and committed edits are invisible unless `head_ref` is `HEAD`.
  The agent therefore needs its own worktree-based read/list/search tools.
- **`review_tools::truncate` is head-only** (`chars().take(max)`), not
  head+tail. The bash tool needs a new head+tail clamp.
- **`registry.rs` is the repository registry, not a job registry.** Job
  command plumbing lives in `git-centola-types/src/commands.rs` and
  `events.rs`, dispatched by arms in `dispatcher.rs`.
- **`sessions.rs` distinguishes review sessions by the presence of
  `job` + `changes`** and prunes everything else into a generic bucket
  capped at `MAX_SESSIONS_PER_REPO = 12`. Agent sessions need an explicit
  discriminator and their own bucket. `SessionState` values are
  `running/paused/done/error/cancelled` (no `failed`).
- **UI-facing job types live in `git-centola-types`.** `ReviewJob`,
  `ReviewJobState`, `ReviewPromptStep` are in `types/review.rs`; settings
  patches (`SettingsPatch`, `AiSettingsPatch`, `ProviderPatch`) are in
  `types/settings.rs`. Agent status/question/todo/log types must follow the
  same split instead of living only in `agent_jobs.rs`, and the settings
  UI edits through a patch type.
- **`watch.rs` watches the repo worktree and git dir.** `watch_targets`
  collapses them to the worktree when `.git` lives inside it and watches
  both otherwise. A scratch-worktree commit writes
  `<repo>/.git/worktrees/<name>/...` and refs there, so repo refresh events
  will fire; there is no subscription on the scratch `worktree_root` itself.
- **A worktree's `.git` is a gitfile** pointing at
  `<repo>/.git/worktrees/<name>`. Mounting only the worktree into the
  container leaves that path unmounted, so `git` (and cargo/build scripts
  that call `git describe` etc.) fail inside the container.

Assumptions:
- The machine where Centola runs the agent has a working docker daemon.
- Model target: the ai/ llama-cpp service (container `ai-llama-cpp-1`,
  Qwen4-35B-A3B, 131072 ctx, `-rea on` ⇒ expect thinking tokens per round;
  budget rounds accordingly). Access from the backend via the user's
  configured llama.cpp provider URL (same path review uses today).

### Unknowns — check BEFORE T1 (implementer runs these)

1. Docker reachable and able to run throwaway containers from the user
   session (the agent container will run as the USER, not root), with the
   **actual worktree root** as the bind source — not just `$PWD`: a daemon in
   another mount namespace (remote/VM/rootless setups) may not see `/tmp`
   at all:
   ```
   ROOT="$(mktemp -d "${TMPDIR:-/tmp}/centola-probe.XXXXXX")"
   docker run --rm --user "$(id -u):$(id -g)" -v "$ROOT:/w" -w /w \
     alpine:3.20 touch /w/.probe && ls -la "$ROOT/.probe"
   ```
   Expected: file created with the user's uid. If the mount is empty or the
   file is root-owned → the daemon cannot see/relocate the root; point
   `worktree_root` at a shared path (and/or fix the uid mapping) before T2.
   (Observed on the planning box: `/tmp` was not shared with the daemon while
   the workspace was, so `temp_dir()` alone is not a safe default there.)
2. Service meta: `docker exec ai-llama-cpp-1 curl -s 127.0.0.1:11434/v1/models`
   → confirm model id + `meta.n_ctx` = 131072 (feeds the provider profile).
3. `cargo run -p git-centola-cli --` (the binary is `centola-cli`) review
   job still green after the loop-utils extraction (T4 gate).
4. **Opt-in** read-only git inside the container works with the `.git`
   mount (`mount_git=true`); the default is no `.git` mount:
   create a worktree, then
   ```
   GIT_DIR=$(git -C <repo> rev-parse --absolute-git-dir)
   WT=$(git -C <repo> worktree list --porcelain | ...)
   docker run --rm --read-only --user "$(id -u):$(id -g)" -e HOME=/tmp \
     -v "$WT:/workspace" -v "$GIT_DIR:$GIT_DIR:ro" \
     -e GIT_OPTIONAL_LOCKS=0 -w /workspace debian:stable-slim \
     git status
   ```
   Expected: clean status (verified with this layout: `--user` is required,
   otherwise git refuses the directory as "dubious ownership"). If it fails,
   keep `mount_git=false` (the default) and say in the bash tool description
   that git is unavailable. Enabling the mount also exposes repo
   `.git/config` (possible tokens) to the container; see the security caveat
   in T2.

## Architecture / proposed approach

New harness = new agent job type (`agent_jobs.rs`) implementing the
tool-round loop over `ai.rs::chat_completion`. Reuse review's context
management (prune/tokens) by lifting the generic parts into a shared
`engine/loop_utils.rs`; keep review-specific nudge text in
`review_jobs.rs`. State lives in a **git scratch worktree**
(`/tmp/centola-coder-<run>`, branch `centola/coder-<run>`): the model's
`write_file`/`edit_file` tools apply host-side inside it; `bash` runs
inside a docker container bind-mounted with ONLY that worktree
(`/workspace`, rw) + a tmpfs `/tmp`; opt-in, the repo's `.git` at its host
absolute path (ro, so gitfile resolution works); the container rootfs is
read-only. Commits are a host-side tool, so the container never needs git
writes. Git-in-container is off by default (repo config/credential
exposure); see T2. Finish = `finish(summary)` tool call; the job
**snapshots dirty work first** (auto-commit) so uncommitted edits are
never lost, then the artifact is the worktree diff vs base ref. Guards ported from
review_jobs (round/LLM-time cap → capped rounds → Done/Paused, repeat
signatures, no-match search budget, typo-budget for reads).

Runs are **checkpointed at round boundaries** (`AgentCheckpoint`: full
wire messages, step, spent LLM ms, question count, todos, last commit).
`Pause` stops at the next safe point and keeps the worktree; `Resume`
reloads the checkpoint and continues with the spent budget, from the same
scratch branch. This also survives a backend restart: interrupted jobs
reopen as resumable Paused sessions instead of losing the trajectory.

**Task modes** (`Fix | Feature | Tests | Refactor`) seed the system prompt
and finish criteria. `Feature` adds: follow existing repo patterns, keep a
`todo_write` list, add/update tests, run the configured test command, and
commit in logical steps. The model can make multiple `scratch_commit`s;
the artifact records the whole commit list plus the base..HEAD diff.

The agent can also **ask the user a question with options** (`ask_user`):
the loop parks on a oneshot answer channel, the job exposes
`AwaitingInput`, the UI renders the options, and `AnswerAgentQuestion`
feeds the chosen option back as the tool result before the loop continues.
The pending question is part of the checkpoint, so a resume re-asks it.

### Integration — inside Centola, zero external processes

This is not a side tool; every piece lands in Centola's existing structures:

- `git-centola-backend`: agent joins the same job machinery as review
  (its own manager beside `ReviewManager`), driven by the same
  `ai.rs::chat_completion` client and the SAME provider registry the
  AI-settings tab already manages — no parallel provider store. Job
  commands are new variants in `git-centola-types/src/commands.rs`,
  results in `events.rs`, with arms in `dispatcher.rs`.
- Sessions/trajectories: same `sessions.rs` store
  (`~/.config/centola/sessions/`), same prompt-journal format, with an
  explicit agent discriminator so agent sessions get their own prune
  bucket and replay through the same tooling.
- `git-centola-ui`: agent is a panel in the repo view beside MR/commit
  review, reusing the review model-log widget, diff renderer, provider
  settings dialog and its auto-fill from `/v1/models`. Review and agent
  sessions share one saved-sessions list and open path; each row carries a
  `SessionKind` and renders type-specific detail cells.
- Entry points inside existing flows: repo view panel (primary) and an
  "Attempt fix" action on review comments (secondary; see T6b) — the
  agent is reachable FROM the review agent, not a separate app.

## Step-by-step tasks

### T0 — unknown checks (10 min)

Run the four commands above; record outputs in the commit message body of
the next commit. Abort the plan if (1) fails with no uid workaround: the
docker mode stays behind a setting and v1 ships structured-tools-only.
If (4) fails, v1 ships without git in the bash tool (documented).

### T1 — `agent_workspace.rs` (45 min)

File: `crates/git-centola-backend/src/agent_workspace.rs` (new).

```rust
pub struct AgentWorkspace {
    pub root: PathBuf,
    pub base_ref: String,
    pub branch: String,
    pub run_id: String,
}

impl AgentWorkspace {
    /// git worktree add -b centola/coder-<run> <root> <base_ref>
    /// root = worktree_root_for(run_id) (see note below)
    pub fn provision(repo: &Path, base_ref: &str, run_id: &str) -> Result<Self, BackendError>;

    /// git add -A && git -c user.name=<repo user.name> -c user.email=<repo user.email>
    ///   commit -m msg; falls back to Centola Agent when the repo has no identity;
    ///   None = nothing to commit
    pub fn commit_all(&self, message: &str) -> Result<Option<String>, BackendError>;

    /// commit_all(default message) when dirty, then diff(); used on finish/pause.
    /// Call commits() separately for the full hash list.
    pub fn snapshot(&self, message: &str)
        -> Result<(Option<String>, String), BackendError>;

    /// git diff --no-ext-diff <base_ref>..HEAD (full patch text)
    pub fn diff(&self) -> Result<String, BackendError>;

    /// git rev-list --reverse <base_ref>..HEAD (hash list, oldest first)
    pub fn commits(&self) -> Result<Vec<String>, BackendError>;

    /// git worktree remove --force + branch -D (best-effort cleanup)
    pub fn discard(self) -> Result<(), BackendError>;
}
```

Notes:
- Use `exec.rs::run_git` pointed at the main repo (worktree ops go through
  `git -C <repo> worktree ...`).
- Guard `run_id` to `[a-zA-Z0-9_-]+` before interpolating into
  paths/branch names. This matches `sessions.rs::is_valid_id`.
- `worktree_root_for` uses `std::env::temp_dir()` by default but is
  overridable by config: `/tmp` is `noexec` on some distros and the T7
  host-side `cargo test` would fail there.
- `provision` must recover from a stale branch/worktree left by a crashed
  run (`git worktree prune`, delete an existing `centola/coder-<run>`
  branch best-effort) instead of failing with `-b` exists.
- `diff()` is meaningful only after `snapshot()` when there are dirty
  edits; the job always snapshots before reading the artifact.

Tests (`#[cfg(test)]` mod, temp dir + `git init` + one commit as fixture):
- provision creates root with branch; `discard` removes both
  (`git worktree list` empty, branch gone).
- commit_all on clean tree → None; after touching a file → Some(sha); diff
  returns a patch containing the touched path.
- two commits → `commits()` returns both hashes, oldest first, and `diff()`
  contains both changes (the feature-mode multi-commit artifact).
- `snapshot` on a dirty tree commits and the diff contains the edit
  (the T4 "finish without scratch_commit" case).
- stale branch from a previous run is recovered by provision.
- run_id with `../x` or spaces is rejected with an error, no side effects.

### T2 — `agent_docker.rs` (75 min)

File: `crates/git-centola-backend/src/agent_docker.rs` (new). The ONLY
place allowed to spawn containers:

```rust
pub struct DockerSandbox {
    pub container: String,       // centola-coder-<run>
    pub worktree_root: PathBuf,  // mounted at /workspace
    pub git_dir: PathBuf,        // repo .git; only mounted when mount_git
    pub mount_git: bool,         // default false (see security note)
    pub image: String,           // from config
    pub network_allowed: bool,   // effective: config default or per-run override
}

impl DockerSandbox {
    /// docker run --rm -d --name <c> --user <uid>:<gid> -e HOME=/tmp
    ///   -e GIT_OPTIONAL_LOCKS=0 [ --network none unless network_allowed ]
    ///   --read-only --memory 2g --cpus 2 --pids-limit 512
    ///   -v <worktree_root>:/workspace
    ///   [ -v <git_dir>:<git_dir>:ro   only when mount_git ]
    ///   --mount type=tmpfs,destination=/tmp,tmpfs-size=512m
    ///   --workdir /workspace <image> sleep infinity
    pub fn start(...) -> Result<Self, BackendError>;

    /// docker exec -w /workspace -e GIT_OPTIONAL_LOCKS=0 <c>
    ///   timeout -s KILL <secs> bash -lc <command>
    /// A tokio::time::timeout (secs + 5s slack) is a backstop only; if it
    /// fires, docker rm -f the container and mark the sandbox dead.
    /// Exit 124/137 from `timeout` -> "...timed out after Ns" tool text
    /// (NOT an Err). Output clamped by truncate_head_tail before returning.
    pub async fn exec(&self, command: &str, exec_timeout_ms: u64, clamp: usize)
        -> Result<ExecOutput, BackendError>;

    /// docker rm -f <c> (idempotent, best-effort)
    pub fn stop(self);
}
```

Notes:
- Spawn via tokio::process on the `docker` CLI (mirror `exec.rs` style; add
  `run_docker(args)` next to `run_git`).
- Read uid/gid via `id -u`/`id -g` once at start (unix only); on non-unix
  hosts return a clear "docker sandbox needs Linux" error (YAGNI wider
  support).
- `--read-only` protects the image rootfs; `/workspace` and `/tmp` stay
  writable. **Git in the container is opt-in** (`mount_git`, default
  false): without it, the worktree `.git` gitfile points at an unmounted
  host path, so bash `git` is unavailable (host tools + `scratch_commit`
  still work); mask `/workspace/.git` when unmounted if host-path leakage
  matters. When enabled, the `.git` mount is read-only: `git
  status/log/show/diff` work but `git commit` does not, and
  `GIT_OPTIONAL_LOCKS=0` avoids index-lock writes.
- **Security caveat for `mount_git`**: the repo `.git` contains
  `config` (possible remote URLs with tokens) and hooks, all readable
  inside the container by anything the model runs. Set
  `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_CONFIG_NOSYSTEM=1`, and blank
  credential helpers, but that does not hide the config file itself. If
  that exposure is unacceptable for a repo, leave `mount_git` off (default)
  and accept that build scripts calling git fail.
- Resource caps (2g/2cpu/512 pids) live in code constants, not config; bump
  pids if cargo parallel builds hit it.
- **Preflight the image**: `docker exec <c> bash -lc 'timeout 1 true'`
  (and a trivial command) at start; the image must provide `bash` and
  `timeout` (debian:stable-slim does), plus `git --version` when `mount_git` is
  on. Fail with a clear "image lacks bash/timeout/git" error before
  starting the loop, so a configurable image cannot strand every bash call.
- If the container has died (backstop fired, daemon restart), return a
  clear "sandbox stopped" tool result rather than a bare Err.
- The `.git` mount is read-only but `git status` can still want the index;
  `GIT_OPTIONAL_LOCKS=0` avoids that. T0 #4 is the gate for all of this.

Tests (unit, require docker; `#[ignore]`d, names contain `docker`, run
explicitly in validation):
- `docker_echo_ok`: exec("echo hi") → stdout "hi", returncode 0.
- `docker_write_workspace`: exec("echo x > /workspace/probe.txt") → file
  appears in worktree_root; `docker_write_tmp`: /tmp inside container is
  writable, discarded on stop.
- `docker_isolation`: a host sentinel path outside `/workspace`, `/tmp`, and
  the read-only `.git` mount is not visible; `touch /etc/passwd` fails; the
  image rootfs is read-only (`touch /etc/x` fails). (`cat /etc/passwd`
  succeeding is normal — every image has one, so do not assert that it
  fails.)
- `docker_git_readonly` (only when `mount_git=true`; otherwise assert git
  is unavailable): `git -C /workspace status`/`log` succeed;
  `git -C /workspace commit` fails (read-only `.git`).
- `docker_git_unmounted` (default): `git -C /workspace status` fails with a
  clear "not a git repository" result, and the bash description says git is
  unavailable.
- `docker_network_off`: exec("getent hosts crates.io") empty/failed
  (default); with network_allowed=true the image's network resolves
  (opt-in arm only).
- `docker_timeout_keeps_container`: exec("sleep 10", exec_timeout_ms=500)
  returns timed-out text promptly AND a following exec("echo ok") still
  works (the container was not killed).

### T3 — `agent_tools.rs` (75 min)

File: `crates/git-centola-backend/src/agent_tools.rs` (new). Tool set (JSON
schemas like `review_tools::tool_definitions`; all outputs clamped):

- **READ/LIST/SEARCH (new, worktree-based)**: implement `list_files` with
  `git -C <worktree> ls-files --cached --others --exclude-standard`
  (verified: tracked + untracked, respects `.gitignore`; filter index
  entries whose file was deleted), `read_file` (std::fs, optional line
  range), `search_code` with `git -C <worktree> grep --untracked ...`
  **without** a ref (verified; `--no-index` and `--untracked` are mutually
  exclusive, so do not combine them), and `git_log`/`show_commit`
  (read-only `git -C <worktree>`). Do NOT reuse review's ref-based
  `run_tool` for the file tools — it would show stale committed content.
  Reuse `safe_repo_path` (make it `pub(crate)`), the typo-read budget, and
  the "did you mean" suggestions. Reads must see uncommitted edits.
  **Reads also need the container's protection on the host side**: a repo
  can contain a symlink to a host path, and `std::fs` follows it. Before
  reading, canonicalize the resolved file and require it under the
  canonical worktree root (or open with `O_NOFOLLOW`) — host-side file
  tools bypass the docker sandbox.
- **write_file {path, content}**: validate with `safe_repo_path`
  (worktree-relative; rejects `..`, absolute, symlink escapes — same
  discipline + typo budget as review reads). Before writing:
  canonicalize the parent and require it under the canonical root; reject
  if the target itself is a symlink; open with `O_NOFOLLOW` where the
  platform allows (`std::os::unix::fs::OpenOptionsExt`) and re-check the
  resolved parent afterwards. Do not write first and validate later.
- **edit_file {path, old_string, new_string}**: same path validation, then
  the snippet below.
- **bash {command}**: routed to `DockerSandbox::exec`, output clamped with
  the new head+tail helper.
- **scratch_commit {message}**: `AgentWorkspace::commit_all`; result text
  = "committed <sha>" / "nothing to commit" (teaches the model the artifact
  lives only after a commit).
- **todo_write {items}**: NEW (feature work). 1..=20 items of
  `{text, status: pending|in_progress|done}`; replace-all semantics; result
  = "updated N items". Stored in the checkpoint and shown in the agent
  panel so a small model can keep a multi-step plan visible while it
  implements a feature. No side effects. Refused after the round cap (only
  `finish` is executable then).
- **ask_user {question, options, allow_free_text?}**: NEW. Pauses the run
  and asks the human a single-choice question. `options` is 2–5 objects
  `{label, description?}`; `allow_free_text` (default true) adds a "type
  your own answer" field. Result text = `"selected: <label>"` (plus index)
  or the typed answer. The tool description must say: ask only when
  genuinely blocked (ambiguous requirement, a destructive/irreversible
  choice, missing credential); never ask for permission when the task is
  already clear; put the safest/recommended option first. Not executable
  past the round cap.
- **finish {summary}**: in-process sentinel; raises the agent's
  `Submitted`-equivalent. For `Feature`/`Tests` work the description asks
  the model to state what was implemented, which tests it ran (and the
  result), and any remaining risk; the job snapshots with that summary as
  the commit message and records **all** commits, not just the last one.

`edit_file` core (complete):

```rust
let s = std::fs::read_to_string(&abs_path)?;
let matches = s.match_indices(old_string).collect::<Vec<_>>();
let n = matches.len();
if n == 0 {
    return Ok(format!("old_string not found in {path}. Read the file again (exact bytes)."));
}
if n > 1 && !replace_all {
    return Ok(format!("old_string matches {n} times; include more surrounding context to make it unique, \
                       or set replace_all=true to replace every occurrence."));
}
let replaced = if replace_all { n } else { 1 };
std::fs::write(&abs_path, s.replacen(old_string, new_string, replaced))?;
Ok(format!("{path}: applied edit ({replaced} occurrence(s); {} -> {} bytes)", old_string.len(), new_string.len()))
```

Head+tail clamp: add `truncate_head_tail(text, max)` (e.g. first 60% / last
40% + a `[truncated N chars]` marker) in `loop_utils.rs` or
`review_tools.rs`. Keep `review_tools::truncate` head-only so review
behavior is unchanged.

Bash tool description text must tell the model: "runs inside a container;
only /workspace (the repo) and /tmp exist; git is unavailable by default
(if this run enabled it, git is read-only — use scratch_commit, not git
commit); network is disabled unless the session granted it; do not install
anything unless asked."

### T4 — `agent_jobs.rs` + shared loop utils (135 min)

1. Mechanically move the generic parts of `review_jobs.rs` into a new
   `crates/git-centola-backend/src/engine/loop_utils.rs` (add
   `pub mod engine;` + `engine/mod.rs`): `prune_messages`, message /
   signature helpers (`repeats_cycle`, `signature_occurrences` internals),
   token/truncate helpers. **Keep review's nudge/guard copy in
   `review_jobs.rs`** — `ROUND_LIMIT_NUDGE`, `WRAPUP_NUDGE`, the search /
   typo messages and the seen-calls hint all name `read_file`,
   `add_comment`, `finish_batch`. Introduce a small `LoopVocabulary {
   finish_tool, read_tools, write_tools }` in loop_utils and let the agent
   pass its own wording. Make moved fns `pub(crate)`. Keep review_jobs'
   behavior identical. Run the FULL review test suite — this step commits
   alone (gate: all backend tests green, fmt, clippy -D warnings).
2. New `agent_jobs.rs` (modeled on review_jobs.rs but simpler):

```rust
pub enum AgentJobState {
    Running,
    AwaitingInput { question: AgentQuestion },
    Done { summary: String, commits: Vec<String> },
    Paused { reason: String, commits: Vec<String> },
    Cancelled { commits: Vec<String> },
    Failed { error: String },
}
pub struct AgentQuestion {
    pub id: String,                  // UI question id (new on re-ask)
    pub tool_call_id: String,        // wire id of the ask_user call
    pub prompt: String,
    pub options: Vec<AgentOption>,   // 2..=5, safest first
    pub allow_free_text: bool,
}
pub struct AgentOption { pub label: String, pub description: Option<String> }
pub struct AgentAnswer { pub option: Option<String>, pub free_text: Option<String> }
pub enum AgentTaskMode { Fix, Feature, Tests, Refactor }
pub enum AgentTodoStatus { Pending, InProgress, Done }
pub struct AgentTodo { pub text: String, pub status: AgentTodoStatus }
pub struct AgentJob {
    pub id: String,
    pub mode: AgentTaskMode,
    pub state: AgentJobState,
    pub todos: Vec<AgentTodo>,
    pub commits: Vec<String>,
    pub resumable: bool,
    pub summary: Option<String>,
    pub diff_bytes: u64,
    pub diff_preview: String,      // bounded; full patch via AgentDiff
    pub error: Option<String>,
}
pub struct AgentCheckpoint {
    pub version: u32,                 // 1; refuse incompatible on resume
    pub step: usize,
    pub messages: Vec<ChatMessage>,   // post-prune wire history at the safe point
    pub llm_ms: u64,                  // spent, so a resume keeps the budget
    pub questions_asked: u32,
    pub capped_rounds: u32,           // hard budget: carries over too
    pub pending_question: Option<AgentQuestion>,
    pub todos: Vec<AgentTodo>,
    pub last_commit: Option<String>,
}
// run_agent_job takes AgentDeps { checkpoint: Option<AgentCheckpoint>, .. }
// so resume is the same loop with a restored checkpoint.
pub struct AgentLimits {
    max_rounds: u32,          // 512
    max_llm_ms: u64,          // 3600 min
    max_capped_rounds: u32,   // 3
    max_empty_searches: u32,  // 8
    max_typo_reads: u32,      // 4
    max_questions: u32,       // 12
}
pub async fn run_agent_job(deps: AgentDeps) -> AgentJobState;
```

`AwaitingInput` is a live status state, never a return value of
`run_agent_job` (which returns Done/Paused/Cancelled/Failed only); the manager holds
the live handle and publishes it while the loop is parked. A `Paused` job
is resumable when its checkpoint is present; `Done`/`Paused` report the
whole `commits` list, not just the last sha.

**Type placement**: the UI-facing types (`AgentJob`, `AgentJobState`,
`AgentQuestion`, `AgentOption`, `AgentAnswer`, `AgentTodo`,
`AgentTaskMode`, `AgentPromptStep`) live in
`crates/git-centola-types/src/agent.rs` so the UI and dispatcher can use
them, mirroring `types/review.rs`. `AgentPromptStep` mirrors
`ReviewPromptStep` (or generalize that type) so the existing prompt-journal
storage and model-log widget can be reused. Only `AgentCheckpoint` (which contains
the backend `ChatMessage`) stays in `agent_jobs.rs`. `AgentJob` carries
`mode`, `todos`, `commits`, `resumable`, `summary`, `diff_bytes`, a bounded
`diff_preview`, and `error`; the **full diff is fetched on demand**
(`AgentDiff` command) so status polling never streams a multi-megabyte
patch.

Loop = review's run_batch shape: query → execute tools (mixed structured +
docker bash) → clamp → append → prune to budget → **checkpoint** → guards
(checkpoint after prune, like review's `BatchCheckpoint`, so it is bounded
and is exactly what the next request would send):
- `finish` call → `workspace.snapshot(summary)` (the model's finish
  summary is the commit message), then Done with summary +
  `workspace.commits()`; the full diff is saved in the session artifact
  (`AgentDiff` reads it), not in the status. (Snapshot auto-commits dirty
  edits so the artifact is never empty by accident; an empty summary
  falls back to the default snapshot message.)
- `ask_user` → validate 2..=5 options, publish `AwaitingInput { question }`
  on the job handle, persist `job.state = "awaiting_input"` +
  `job.pendingQuestion` + checkpoint, then park the SAME loop in
  `tokio::select!` on (a) a oneshot answer channel filled by
  `AnswerAgentQuestion`, (b) pause/cancel, (c) the optional
  `question_timeout_ms` (default 0 = wait). The round is not complete while
  parked, so the checkpoint is the previous round's; on answer, append the
  assistant `tool_calls` and its tool result together, then run the normal
  prune/checkpoint step once and continue. On answer the result is
  `"selected: <label>"` (or the free text). A resume
  with a persisted `pending_question` re-asks it (new question id) before
  continuing; the re-ask does **not** increment `questions_asked` again and
  reuses the same wire `tool_call_id` (only the UI question `id` is new).
  The pending question is persisted *before* its assistant `tool_calls`
  message is appended: on answer/re-ask, append that assistant message
  (once) and its tool result together, so the wire history stays valid and
  the answer always has a matching `tool_call_id`. Each newly asked
  question counts against `MAX_QUESTIONS`; past it `ask_user` is refused
  with a tool result.
- `todo_write` → replace the todo list (1..=20 items), publish it on the
  live handle immediately (status/todos), include it in the next
  checkpoint, return "updated N items". No side effects. When `finish` is
  accepted, any remaining pending/in-progress items are marked done before
  the checkpoint and final state are saved; this also covers capped rounds,
  where `todo_write` is refused.
- round/LLM-time cap → **mirror review exactly**: capped rounds keep the
  tools and set `tool_choice: "required"`; **every tool except `finish` is
  refused** with an ordinary tool-result message (read/search/bash/
  write_file/edit_file/scratch_commit/todo_write/ask_user — never strand an
  assistant `tool_calls` message), so the forced call can only finish. After
  `MAX_CAPPED_ROUNDS` without a finish → Paused with the snapshot diff
  saved in the session artifact and the commit list in the status, so
  nothing is lost. (No separate "text report" mode.)
- repeat-signature + occurrence guards, empty-search budget, typo-read
  budget, question budget: identical semantics to review's, thresholds
  from AgentLimits, messages via `LoopVocabulary`.
- No write-side nudges beyond review's proven texts; duplicate
  write/edit/bash calls feed the same seen-calls hint (forbid repeat AND
  rephrase; point at finish).
3. Persist trajectory via the `sessions.rs` pattern in a new
   `AgentManager` (journal the wire prompts like reviews do; use the agent
   manager's `log(id, n)` in tests). Write sessions with an explicit
   `"kind": "agent"` discriminator. **Freeze the run config at start** in
   the session (`mode`, `base_ref`, `dockerfile`, effective
   `network_allowed`, `mount_git`, `exec_timeout_ms`, `test_command`,
   `worktree_root`, provider id) and use
   that on resume — changing global settings or the provider dialog while a
   job is paused must not silently change an in-flight run. Persist the
   `AgentCheckpoint` at every round boundary and on pause. While parked,
   persist `job.state = "awaiting_input"` and `job.pendingQuestion` so a UI
   reload re-renders the options.
4. **Stop/resume (checkpoint), in scope** — mirrors review's
   `BatchCheckpoint` + `ResumeReviewAtStep`:
   - `AgentManager::pause(id)` sets the handle's pause flag; the loop
     notices it at the next **safe point** (after tool results are
     appended, never mid-message) and returns `Paused` with the checkpoint
     persisted, the diff saved in the session artifact, and commits in the
     status. It stops the docker sandbox (worktree stays). A pause during
     an in-flight LLM request cancels that request and keeps the previous
     checkpoint.
   - `AgentManager::resume(id, provider, api_key, frozen_run_config)`
     verifies the worktree and branch still exist, starts a fresh
     `DockerSandbox` from the **frozen run config** on the same worktree,
     restores `messages`/`step`/`llm_ms`/`questions_asked`/
     `capped_rounds`/`todos`/`last_commit`, and re-enters the same loop
     (`AgentDeps.checkpoint`). The dispatcher resolves the saved
     `provider_id` and fails clearly if it was deleted; it does not silently
     switch models. Hard budgets carry over (spent rounds, LLM ms, capped
     rounds, questions asked — no free reset); the soft guard counters
     (recent signatures, empty searches, typo reads) are deliberately not
     checkpointed and start fresh so a guard-paused job can make progress;
     the round/time caps still bound it. A pending question is re-asked
     rather than lost.
   - `cancel(id)` stops as `Cancelled`, snapshots dirty work (like pause)
     but persists no resumable checkpoint; `discard(id)` removes the
     worktree/branch. Only one live/resuming handle per job (generation
     counter like review), and the manager keeps the same
     `MAX_LIVE_JOBS`-style cap as review.
   - After a backend restart, `mark_interrupted` converts a persisted
     `running`/`awaiting_input` agent session to `Paused` **with its
     checkpoint intact**, so Resume works across restarts (no longer
     YAGNI).
   - A checkpoint `version` bump or a missing/invalid checkpoint makes
     Resume fail with an actionable "start a new run" error, never a
     half-restored loop.

`sessions.rs` / types changes required:
- Add a `kind` discriminator to the session envelope (or a helper that
  returns `Review | Agent | Other`). Agent sessions must not be counted
  in the review bucket and must not be pruned by the generic bucket at 12
  without their own cap. Update `prune` and `list` filtering.
- Add `AwaitingInput` to `SessionState` in
  `git-centola-types/src/sessions.rs` (with `as_str`/`from_wire`); do not
  overload `Paused` + `pendingQuestion`, which makes "paused by the user"
  and "waiting for an answer" indistinguishable. `mark_interrupted` maps
  `running -> paused` via `job.state`; map the agent's `Failed` to wire
  `"error"` and `Done` to `"done"`. A live `running`/`awaiting_input`
  session on startup becomes `paused` **keeping** its checkpoint and
  pending question, so Resume can restore it.
- Persist the agent `AgentCheckpoint` inside the session content (like
  review's batch checkpoint) and **never prune a Paused session that still
  has a resumable checkpoint** (the generic 12-session cap must skip it and
  count agent sessions in their own bucket). Prune only Done/Failed/
  non-resumable agent sessions past the cap.

Tests (scripted SSE server harness from review_jobs tests:
`spawn_scripted_server(vec![SSE…])`, `wait_done`, `manager.log`):
- `writes_edit_and_finishes`: write_file → edit_file → scratch_commit →
  finish; assert Done, commit sha present, and `AgentDiff` contains the
  edit.
- `finish_snapshots_dirty_edits`: write_file → finish with NO
  scratch_commit; assert Done and `AgentDiff` contains the edit.
- `write_rejected_outside_worktree`: write_file {path:"../evil.txt"} →
  tool result contains "outside", files outside root unchanged; also a
  symlinked-path escape is rejected.
- `reads_see_uncommitted_edits`: write_file then read_file returns the new
  bytes (the ref-based-tool regression).
- `ask_user_pauses_and_resumes`: script `ask_user` with two options →
  assert `AwaitingInput` + persisted `pendingQuestion`; call
  `manager.answer(id, question_id, option)` → assert the loop continues,
  the tool result is `"selected: <label>"`, and `finish` then yields Done.
- `ask_user_rejects_bad_options`: 0, 1, or 6 options is a tool error, not a
  park; `allow_free_text` answer is fed back verbatim.
- `ask_user_capped_round_refused`: after the round cap, `ask_user` returns
  a refusal tool result (no park) and only `finish` is executable.
- `ask_user_budget`: the 13th question (`MAX_QUESTIONS`) is refused.
- `answer_wrong_job_rejected`: `AnswerAgentQuestion` for another repo/job
  or a stale question id is rejected without touching the job.
- `bash_runs_in_container_and_is_clamped`: bash {command:"seq 1 50000"} →
  output contains head+tail markers, length ≤ tool_result_chars+overhead.
- `cap_round_wraps_up_with_finish`: script MAX rounds of read_file with
  UNIQUE args then a capped round; assert `tool_choice:"required"`, a
  refused bash call still produces a tool-result message, and finish ends
  Done (positive incident shape, per centola TDD discipline).
- `repeat_signature_pauses`: identical tool signature ×MAX rounds →
  Paused before the cap; negative control with ever-fresh signatures
  still terminates within budget.
- `finish_requires_no_write_tools_after_cap`: capped round attempt to
  bash does NOT exec (assert via a stubbed sandbox), and the refusal is
  appended as a tool result.
- `feature_mode_plans_commits_and_finishes`: mode `Feature`; script
  todo_write (3 items) → write_file → bash("cargo test") →
  scratch_commit ×2 → todo_write (all done) → finish; assert Done,
  `commits.len() == 2`, the todo list persisted in the session/checkpoint,
  and `AgentDiff` contains both changes.
- `pause_then_resume_finishes`: script a few rounds, call `pause` from the
  test after a round boundary; assert Paused with a checkpoint; `resume`
  with the remaining scripted responses, assert Done and that the journal
  continued from the checkpoint (no repeated prompts).
- `resume_after_restart_finishes`: drop the manager, construct a new one
  over the same sessions dir, `mark_interrupted`, assert the job is Paused
  and resumable, `resume` → Done.
- `resume_keeps_spent_budget`: checkpoint at step N with llm_ms near the
  cap; resume must still hit the cap on schedule (budget not reset).
- `resume_missing_worktree_fails_clearly`: delete the worktree, `resume`
  → actionable error, no half-run.
- `pause_while_awaiting_resume_reasks`: pause while `AwaitingInput`;
  resume re-emits the question (new id) and answering it continues the run.
- `cancel_is_not_resumable`: `cancel` yields `Cancelled`, leaves no
  resumable checkpoint, and `resume` is refused.
- `resume_schema_mismatch_fails`: checkpoint with a different `version`
  refuses to resume with a "start a new run" error.
- `resume_keeps_capped_rounds`: pause during the capped report rounds;
  resume does not get a fresh set of report rounds.
- `answer_not_in_options_rejected`: `AnswerAgentQuestion` with an option
  label not in the question, or empty free text when free text is off, is
  rejected without leaving the job parked on a bad state.
- `status_is_lean_and_diff_is_on_demand`: `AgentStatus` carries
  `diff_bytes`/preview only; `AgentDiff` returns the full patch.

### T5 — config + provider profile (40 min)

`config.rs`: keep ONE provider store (`StoredProvider`). Add a new
**global** `AgentSettings` beside the other settings structs (not a second
provider copy): `dockerfile` default `DEFAULT_DOCKERFILE`
(Debian slim with `git` and `ripgrep`); `docker_network:
bool` default false (the per-run `StartAgentJob.network_allowed` overrides
it); `mount_git_in_container: bool` default **false** (per-run override
too; enables the read-only `.git` mount and its credential-exposure
caveat); `exec_timeout_ms` default 120_000; `question_timeout_ms` default
0 (wait indefinitely for an answer; a positive value pauses the job when
it expires); `worktree_root: Option<PathBuf>`
(default `temp_dir`). Container CPU/MEM/PID and `MAX_QUESTIONS` constants
stay in code, not config.

There is no separate image setting: the coder always writes `dockerfile` to
a temporary directory, builds it with an **empty build context**, tags the
result by a SHA-256 prefix (`centola-coder-build:<hex>`), and runs that
image. Identical contents reuse the tag and the Docker layer cache. The
build runs on the host docker daemon and needs network access for package
installs even when the agent container has networking off. Because the
context is empty, `COPY`/`ADD` are unavailable; install toolchains with
`RUN apt-get`/`curl`/`rustup`.

Because the UI edits settings through patches, add the matching
`AgentSettingsPatch` / `PublicAgentSettings` (and `AgentSettings` field) in
`crates/git-centola-types/src/settings.rs`, exactly like
`AiSettingsPatch`/`PublicSettings`. In the AI-settings tab put these in a
dedicated **Agent** section, not inside the per-provider dialog — they are
global, not provider fields (same field_row/hint helpers; text-only copy
per the 2026-12-08 convention — show proposed copy in chat before
implementing UI).

The agent job targets a repo entry + the active `StoredProvider` +
`AgentSettings` + an `AgentTaskMode`; the model profile (context 131072
from server meta, max_tokens 8192) mirrors review's auto-fill. There is no
temperature setting: it was removed from providers in `82d5621`, so
requests carry the provider/server defaults.

Task modes are prompt presets, not separate engines:
- `Fix` — diagnose, minimally repair, run the relevant check, commit.
- `Feature` — implement the requested functionality: follow existing repo
  patterns, keep a `todo_write` plan, add/update tests, run the relevant
  check, commit in logical steps, then finish with a summary of
  what changed and which checks passed.
- `Tests` — add or repair tests; prove them red/green where practical.
- `Refactor` — behavior-preserving changes; run the existing suite.
The preset text lives in `agent_jobs.rs` (one place); checks are run
through `bash`.

### T6 — job dispatch + minimal UI (90 min)

- `git-centola-types/src/commands.rs` + `events.rs`: add agent command
  variants and results (`StartAgentJob { mode, task, base_ref: Option<String>,
  provider_id, network_allowed: Option<bool>, mount_git: Option<bool>,
  test_command: Option<String>, ... }`, `AgentStatus`, `AgentLog`,
  `AgentDiff`, `PauseAgent`, `ResumeAgent`, `AnswerAgentQuestion`,
  `CancelAgent`, `DiscardAgent`, `MergeAgentResult`, `ListAgentSessions`,
  maybe `LoadAgentSession`) and `AgentQuestionAsked`/`AgentPaused`/
  `AgentResumed` events (or include the pending question and lean status
  in the status payload; one of the two, so the UI need not poll a separate
  log).
- `dispatcher.rs`: arms for those commands, holding an `AgentManager`
  beside `reviews` in `Backend`; enforce repo ownership of job ids the way
  review does. `PauseAgent` is a flag (safe-point stop); `ResumeAgent`
  resolves the saved `provider_id` from settings and passes
  provider/api-key plus the frozen run config to `resume` (clear error if
  the provider is deleted);
  `AnswerAgentQuestion` validates job id, repo, `question_id`, and that the
  chosen option is one of the question's options (or that free text is
  allowed and non-empty); stale/duplicate answers are rejected
  idempotently. `AgentStatus` returns the lean `AgentJob`; `AgentDiff`
  returns the full artifact patch on demand. `registry.rs` is NOT touched
  (it is the repo registry).
- Job list shows agent jobs with state + elapsed; on AwaitingInput show a
  "needs answer" badge; on Paused show "Resume" driven by the status
  `resumable` flag (checkpoint + worktree exist) plus reason; on
  Paused/Failed show "discard worktree".
- UI (git-centola-ui, egui): agent tasks live in the Centola Coder window,
  one tab per job; the repo sidebar "Agent" panel was removed. A draft tab
  shows the task mode selector (Build/Plan) + task
  multiline input → start; live log (reuse the review model log widget,
  generalized to a shared prompt-step shape or fed by `AgentPromptStep`); a
  **Stop (Pause) /
  Resume** control (Resume greyed out without a checkpoint; a
  restart-reloaded paused job offers Resume); the **todo list** from
  `todo_write` rendered
  as a checklist; **when AwaitingInput, render a question card with one
  button per option (label + description) plus an optional free-text field
  and Submit**; answering sends `AnswerAgentQuestion` and the card is
  replaced by the tool result in the log. The card must survive tab
  switches/reloads (driven by persisted `pendingQuestion`), and options are
  keyboard reachable. On Done/Paused/Cancelled: fetch `AgentDiff` once and render it
  with the existing diff renderer (status carries only the preview/size),
  plus buttons [Merge...] / [Discard]. v1 merges by
  `git merge --ff-only centola/coder-<run>` on the user's branch after an
  explicit confirm dialog (verified: ff-only works even while the scratch
  worktree still holds the branch; after a successful merge, discard the
  worktree/branch) / [Discard] calls `workspace.discard()`.
- kittest smoke: panel opens, start a scripted-server job, Done + diff
  panel renders; a scripted `ask_user` renders the option buttons, a click
  emits `AnswerAgentQuestion`, and the job then reaches Done; a scripted
  pause renders Paused + Resume, clicking Resume continues to Done; the
  todo checklist and mode selector render (mirror key_screens.rs patterns;
  insta snapshots).

### T6b — "Attempt fix" from review comments (45 min)

Secondary entry point wiring the agent INTO the review flow: on a banked
review comment, an "Attempt fix" action starts an agent job seeded with:
the comment text + the diff hunk it refers to + the file paths the
comment touches (all already in the review session — no new plumbing);
the agent's base ref = the reviewed ref, so its diff fixes exactly what
the comment flags. Result surfaces as a linked agent job on that comment
(state chip + Done → open diff). Guard: only one live fix attempt per
comment at a time.

### T7 — live end-to-end smoke (45 min)

Scratch repo in /tmp with a deliberately failing `cargo test` + TODO
comment; task: "make the failing test in this repo pass, commit with a
message". Run against the ai/ service. Acceptance: Done state, 1+ commits,
`git -C $WORKTREE status` clean (finish snapshotted), test green inside
the worktree (`cd $WORKTREE && cargo test` host-side), container stopped
after Done (verify with `docker ps -a | grep centola-coder` empty), git
behavior matches `mount_git` (unavailable by default; read-only when
enabled), review engine untouched and green.

Add three more live smokes:

1. **Build mode**: scratch repo with an existing small function and its
   test; task mode `Build`, task "add a `--dry-run` flag to the CLI";
   confirm the model writes a todo list, edits code + tests, runs the test
   command through bash, makes 1+ commits, and finishes with a summary.
   `cargo test` green host-side; diff shows both code and test changes.
2. **Interactive question**: an ambiguous task ("add the missing feature")
   that makes the model call `ask_user`; answer an option from the UI,
   confirm the run continues and reaches Done, and that closing/reopening
   the panel while parked still shows the question card.
3. **Stop/resume across restart**: start a job, click Pause after the first
   round, confirm Paused + Resume; restart the backend, confirm the job
   reloads as resumable Paused, click Resume, confirm it continues (no
   repeated prompt at the same step) and reaches Done. Separately pause
   while `AwaitingInput`, restart, resume, and confirm the question is
   re-asked (not lost).

## Tests / validation

Per task above. Whole-plan gate, in order:

```
cargo fmt --all
cargo clippy -p git-centola-backend --all-targets -- -D warnings
cargo test -p git-centola-backend           # full suite (currently 179) must stay green
cargo test -p git-centola-backend -- --ignored docker   # docker unit tests (names contain "docker")
cargo test -p git-centola-backend -- --ignored apple    # macOS 26+ Apple silicon with the container service running
cargo test -p git-centola-backend -- --ignored wsl      # Windows 11 + WSL 2.9.3 (wslc.exe)
cargo test -p git-centola-ui                # kittest + insta snapshots
```

Goal check = T7 acceptance list. Commit per task (T1/T2/T3/T5 each, T4
split: loop_utils extraction commit + agent_jobs commit + checkpoint/
resume commit), messages reference this plan path; never stage
centola-model-log-*.json or .hermes/.

## Risks, tradeoffs, open questions

- **`/tmp` may be `noexec`** (host-side `cargo test` in T7 would fail):
  make the worktree root configurable (`AgentSettings.worktree_root`) and
  verify at T0.
- **Git in the container is off by default** to avoid exposing repo
  `.git/config` (remote URLs can carry tokens) and hooks to bash. When
  `mount_git=true`, `.git` is read-only (read commands work, commits do
  not — host-side `scratch_commit`) but its config is still readable in
  the container; mask credential helpers/global config and document the
  residual exposure, or leave it off. The bash description must match the
  run's setting, or the model burns rounds on failed git calls.
- **A run freezes its own config**: mode, dockerfile, network/mount-git
  choices, timeout, test command, worktree root, provider/model are saved
  at start and used on resume. Changing settings mid-pause must not mutate
  the in-flight run (T4 item 3).
- **Network off by default breaks `cargo test` on repos with unchecked
  deps.** Accept: config toggle per session (codewhale pattern), surfaced
  in the UI start form; images with prewarmed caches are phase 2.
- **First container start builds and pulls the image** (can be minutes). Mitigation:
  pull at job start with progress in the log; document in settings hint.
- **container dependency on the desktop app**: a missing or unhealthy
  runtime produces a Failed state with the CLI's error. Automatic selection
  keeps the existing structured-tools-only fallback (no bash tool) when Docker
  is the resolved runtime; an explicitly pinned runtime fails instead of
  silently running the agent on the host.
- **Resource caps**: 2g/2cpu/512 pids may be tight for `cargo test`; bump
  constants if builds are OOM/pids-limited.
- **Global agent settings vs per-repo toolchains**: `dockerfile` is
  global; a Rust repo and a JS repo need different images. v1 allows the
  start form to override `network_allowed`; per-repo agent profiles are
  phase 2.
- **A configurable Dockerfile must provide `bash` and `timeout`**: preflight at
  start and fail clearly; otherwise every `bash` call fails after the job
  began.
- **Pause snapshots create commits**: pausing snapshots dirty work into a
  "centola agent: paused snapshot" commit, so repeated pauses can add noise
  to the commits list. Keep one message and, if noisy, hide snapshot
  commits from the summary while keeping them in the diff.
- **Podman**: docker CLI-compatible mostly (`podman-docker` shim); not a
  target, note only.
- **macOS/Windows hosts**: Docker Desktop, Apple container, and WSL
  containers have different uid/path semantics. Apple container runs as the
  host user; Windows sandboxes omit `--user` because Windows bind mounts have
  no POSIX owner. WSL containers lack a read-only root filesystem. Validate
  bind-mount ownership on each host before claiming parity.
- **Watcher events**: the scratch worktree lives in `worktree_root` (not
  watched), but commits write `<repo>/.git/worktrees/<name>/...` inside the
  watched repo worktree/`.git`, so expect ordinary repo-refresh events;
  verify no fsnotify subscriptions on the scratch root and no event storm.
- **Loop-utils extraction touches proven review code**: done as an
  isolated mechanical commit with the full review suite as gate; nudge
  text stays out of the shared module.
- **Thinking tokens** (`-rea on`) + long tool outputs consume budget
  fast: prune policy identical to review; if window refills within two
  steps after compaction, stop with the codewhale-style message (ported
  as part of T4 guards).
- **Sessions schema change**: adding a `kind` discriminator must keep
  existing review sessions loading (default missing kind to review), and
  adding `awaiting_input` must keep old sessions loading.
- **Waiting on a human holds a live job**: parked jobs sit outside the
  LLM/round budget, so cap how many can be parked and show them clearly;
  `question_timeout_ms` and Cancel bound the wait. `MAX_QUESTIONS` stops a
  model that asks instead of working. Options must be validated (2–5,
  non-empty labels, unique) before parking.
- **Question UI is the resume surface**: a dropped answer channel must
  never leave the job falsely Running after a restart (mark
  `awaiting_input -> paused` on startup) and the UI must render from
  persisted `pendingQuestion`; Resume re-asks the question rather than
  assuming an answer.
- **Answers are untrusted input**: the free-text answer becomes a tool
  result in the prompt; clamp its length and treat it as model-facing text
  like any tool output (no command execution from the answer).
- **`ask_user` can be abused as a stall**: after the round cap and past
  `MAX_QUESTIONS` it is refused; the model must finish with what it has.
- **Stop/resume is safe-point only**: never resume mid-message. Pause
  takes effect after tool results are appended; an in-flight LLM request
  is cancelled and the previous checkpoint kept. A generation counter
  prevents two concurrent resumes of one job, and a checkpoint `version`
  mismatch refuses to resume.
- **Worktree lifetime vs resume**: a resumable Paused job must keep its
  worktree and branch. `discard`/`cancel` remove them deliberately; a tmp
  cleaner or manual deletion makes Resume fail with a clear "worktree
  missing" error. If `/tmp` is cleaned aggressively, point
  `worktree_root` at a persistent app cache dir.
- **Checkpoint size/retention**: each safe point rewrites the full message
  list (post-prune, so bounded by the context budget). Persist
  replace-in-place (like review's batch checkpoint). Never silently delete
  a resumable Paused session: count them in their own bucket; if it
  exceeds its cap, prune Done/Failed/non-resumable first, then surface the
  rest and refuse new paused runs rather than dropping checkpoints. A
  resumed run keeps spent rounds/LLM ms, so it cannot get a fresh budget
  by pausing.
- **Provider/model drift on resume**: resume resolves the saved
  `provider_id` (and the same model/profile); if it was deleted or the
  context window shrank, fail with an actionable error instead of silently
  switching models.
- **Build mode is a prompt, not a guarantee**: it asks the model to plan,
  test, and make logical commits, but the 512-round/3600-min caps and human
  diff review remain the real guardrails. Multi-commit runs merge as a
  whole (ff-only), so the human reviews the base..HEAD artifact, not each
  scratch commit.
- **The optional per-run `test_command` is a hint, not an allowlist**: the
  model runs it through `bash`, so the container/network policy still applies
  (a network-off session can fail a test command that needs to fetch
  dependencies).

YAGNI (explicitly NOT in this plan): resuming in the middle of a tool call
or a partially-received model response; subagents/fleets; MCP; exec-policy
shell analyzer (allowlist-free bash stays container-scoped); per-repo
command allowlists (superseded by the docker decision — the container IS
the policy); memory store; auto-push of scratch branches; multi-container
sessions. Stop/resume at round boundaries, including after a process
restart, is now in scope (rev 4).

## Decision provenance

Entry point = general agent tab (with "attempt fix" as later add-on), tool
surface = structured edits + dockerized bash, autonomy = scratch-worktree +
human merge, model = Qwen4-35B-A3B via ai/ service — all from the
2026-12-11 exploration + Alberto's 2026-12-12 "only repo files or tmp +
docker shell" instruction. Codewhale study
(`.hermes/refs/codewhale-study.md`) contributed: side-repo snapshots →
not needed because the scratch worktree already isolates (YAGNI'd),
network-default-off, honest sandbox labeling in UI copy. Rev 3–5 came from
user requests on 2026-12-12: ask the user with options, use the job for new
feature work, and stop/resume runs; rev 5 is the code recheck.

## Audit corrections (rev 2)

The original draft was checked against the code on 2026-12-12. Corrected:

1. T3 read/list/search now worktree-based (review's are ref-based and
   would hide uncommitted edits).
2. New head+tail clamp; `review_tools::truncate` is head-only.
3. Docker timeout uses in-container `timeout`, not `docker kill` on an
   exec; container survives a timeout.
4. Docker isolation test no longer asserts `ls /etc/passwd` fails; adds
   `--read-only` rootfs.
5. `.git` mounted read-only at its host path + `GIT_OPTIONAL_LOCKS=0`
   so git/cargo build scripts work; git writes stay host-side.
6. Finish/pause snapshot dirty work before diffing (no lost artifact).
7. `write_file` validates the parent before writing and rejects symlinks.
8. T6 targets `commands.rs`/`events.rs`/`dispatcher.rs`, not `registry.rs`.
9. Sessions get an explicit agent discriminator; `Failed` maps to wire
   `"error"`.
10. Guard/nudge copy parameterized (`LoopVocabulary`); capped-round
    behavior mirrors review instead of a contradictory text-report mode.
11. Watcher wording corrected; test-gate count corrected to the current
    suite; worktree root made configurable for `noexec` `/tmp`.

## Rev 3 addition — `ask_user`

Added so the agent can ask the human to choose between options instead of
guessing or stalling:

- Tool `ask_user {question, options[2..5], allow_free_text?}` in T3.
- Live `AwaitingInput` state, `AgentQuestion`/`AgentAnswer`,
  `MAX_QUESTIONS`, persisted `pendingQuestion`, and parking on a oneshot
  answer channel in T4 (rev 4 makes the parked state checkpoint-resumable).
- `question_timeout_ms` in `AgentSettings` (T5).
- `AnswerAgentQuestion` command/result + `AgentQuestionAsked` event and a
  keyboard-accessible question card in the agent panel (T6).
- Scripted tests for park/answer/continue, invalid options, caps, budget
  and stale answers (T4), plus an interactive live smoke (T7).
- Risks for parked-job count, restart, untrusted free text, and stall
  abuse.

## Rev 4 addition — feature work + stop/resume

Requested after rev 3: use the harness to implement new functionality, and
be able to stop and resume runs.

**Feature work**
- `AgentTaskMode { Fix, Feature, Tests, Refactor }` in the start command;
  modes are prompt presets in `agent_jobs.rs`.
- `Feature` asks for: follow repo patterns, maintain a `todo_write` plan,
  add/update tests, run the project check via `bash`, commit in
  logical steps, finish with a summary of changes and checks.
- New `todo_write` tool (1..=20 items, persisted in the checkpoint, shown
  as a checklist in the agent panel).
- `Done`/`Paused` now carry `commits: Vec<String>` (all scratch commits);
  the artifact remains the full `base..HEAD` diff. `AgentWorkspace::commits()`
  added.

**Stop/resume**
- `AgentCheckpoint { version, step, messages, llm_ms, questions_asked,
  capped_rounds, pending_question, todos, last_commit }`, persisted at
  every round boundary (post-prune) and on pause (review's
  `BatchCheckpoint` pattern).
- `pause` stops at the next safe point and keeps the worktree; `resume`
  restores messages/step/budget/todos and continues; `cancel` stops
  without a resumable checkpoint; `discard` removes the worktree/branch.
- Resume works after a backend restart because `mark_interrupted` keeps
  the checkpoint; a pending question is re-asked on resume.
- Budget is not reset by pausing (spent rounds and `llm_ms` carry over);
  checkpoint `version` mismatch and missing worktree/provider fail with
  actionable errors.
- Commands `PauseAgent`/`ResumeAgent` and Pause/Resume controls in the
  agent panel; tests for pause/resume, restart-resume, budget carry-over,
  missing worktree, awaiting-input re-ask, cancel, and schema mismatch.
- YAGNI updated: round-boundary stop/resume (including restart) is in
  scope; resuming mid-tool-call or mid-response is still out.

## Rev 5 — recheck of rev 4

Re-read the code and the rev 4 plan on 2026-12-12. Corrected:

1. **Types split**: UI-facing agent types (`AgentJob`, `AgentJobState`,
   `AgentQuestion`, `AgentOption`, `AgentAnswer`, `AgentTodo`,
   `AgentTaskMode`, `AgentPromptStep`) go in
   `git-centola-types/src/agent.rs`; only `AgentCheckpoint` (with the
   backend `ChatMessage`) stays in `agent_jobs.rs`. `AgentJob` is lean
   (`diff_bytes` + preview + `resumable`); the full diff is fetched with
   `AgentDiff`.
2. **Settings patch**: `AgentSettings` is global and needs a matching
   `AgentSettingsPatch`/`PublicAgentSettings` in `types/settings.rs`; the
   UI edits it in an **Agent** section of AI settings, not in the
   per-provider dialog.
3. **`git grep` fix**: `--no-index` and `--untracked` are mutually
   exclusive (verified). Use `git -C <worktree> grep --untracked ...`
   without a ref for working-tree search.
4. **`list_files` fix**: use `git ls-files --cached --others
   --exclude-standard` (verified) instead of a new `.gitignore` walker; no
   new dependency.
5. **Checkpoint order**: `append → prune → checkpoint → guards` (matches
   review's post-prune `BatchCheckpoint` and bounds checkpoint size).
6. **Checkpoint carries hard budgets**: `capped_rounds` added; resume
   keeps it so a pause cannot buy fresh report rounds.
7. **Resume entry**: `AgentDeps.checkpoint: Option<AgentCheckpoint>` makes
   resume the same loop; `resume` takes the dispatcher-resolved provider
   and the frozen run config, and never silently switches models.
8. **Cap refusal**: every tool except `finish` is refused during capped
   rounds (including writes/commits/todo_write), so the job converges.
9. **Question counting**: a resume re-ask does not increment
   `questions_asked`; `AnswerAgentQuestion` validates the option label (or
   allowed free text).
10. **Session state**: add `AwaitingInput` to `SessionState` instead of
    overloading `Paused`; startup converts a live await to resumable
    `Paused`.
11. **Docker preflight**: configurable images must provide `bash` and
    `timeout`; fail before the loop. The isolation test accounts for the
    optional `.git` mount and the git test is conditional on `mount_git`.
12. **Per-run network override**: `StartAgentJob.network_allowed`
    overrides the global `AgentSettings.docker_network`; pass the
    effective value to `DockerSandbox`.
13. **Pause-commit noise** documented; per-repo toolchain profiles are
    deferred.
14. **Git-in-container is opt-in (default off)**: mounting the user's
    `.git` exposes `config` (possible tokens) and hooks to bash. The
    default is no mount (git unavailable); enabling it is read-only and
    documented, with credential-helper/global-config hardening.
15. **Host-side reads must not follow symlinks out of the worktree**:
    `read_file` canonicalizes under the root (or `O_NOFOLLOW`), because
    host file tools bypass the docker sandbox.
16. **Status carries no full diff**: `Done`/`Paused` carry commits only;
    the diff lives in the session artifact and is fetched with
    `AgentDiff`. `AgentJob` gives `diff_bytes`/preview.
17. **`Cancelled` state**: `cancel` returns `Cancelled` (not a resumable
    `Paused`) and maps to the existing `SessionState::Cancelled`.
18. **Awaiting-input wire validity**: `AgentQuestion` carries the wire
    `tool_call_id`; the pending assistant `tool_calls` message is appended
    only when answered/re-asked, so the message history never contains a
    tool call without a result.
19. **Run config is frozen at start** (mode/dockerfile/network/mount_git/
    timeout/test command/worktree root/provider) and reused on resume.

## Rev 6 — reconciliation with the tree and the .hermes plan

This document is now the single canonical plan. The rev-1 copy at
`.hermes/plans/2026-12-12_045600-centola-coding-agent-harness.md` is a stub
that points here; do not maintain two versions.

Checked against the working tree on 2026-12-12:

1. **One plan**: the .hermes copy conflicted with rev 5 on read tools
   (ref- vs worktree-based), bash timeout handling, the optional `.git`
   mount, checkpoint/resume scope, the provider/settings shape
   (`StoredAgentProvider` vs the one `StoredProvider` + global
   `AgentSettings`), and job wiring (`registry.rs` vs
   `commands.rs`/`events.rs`/`dispatcher.rs`). Rev 5's decisions stand and
   the duplicate is stubbed.
2. **No provider temperature**: `StoredProvider` has no `temperature` field
   (removed in `82d5621`), so the profile is context + max_tokens only;
   requests carry provider/server defaults. The old "temp 0.2" line is
   removed.
3. **Watcher wording**: `watch_targets` watches the repo worktree and git
   dir (collapsing to the worktree when `.git` is inside it), so scratch
   commits fire repo-refresh events even though the scratch worktree itself
   is not subscribed.
4. **Test count re-verified**: `cargo test -p git-centola-backend -- --list`
   reports 179 tests (128 lib + 3 conformance + 48 walking-skeleton), so the
   "179" gate is correct; `cargo` 1.100.1 still lives at `~/.cargo/bin` and
   is not always on `PATH`.
5. **T0 bind-mount probe**: probing `$PWD` is not enough. This box's
   `/tmp` was not visible to the docker daemon while the workspace was, so
   the T0 check now creates the probe under the configured
   `worktree_root`; a root the daemon cannot see forces a different
   `worktree_root` before T2.
6. **Read-only git probe verified**: with the worktree at `/workspace`, the
   repo `.git` mounted read-only at its host path, and `--user
   "$(id -u):$(id -g)"`, `git status` is clean inside the container.
   Without `--user`, git rejects the directory as "dubious ownership"; the
   T0 command now includes it.
7. **ff-only merge re-verified**: `git merge --ff-only centola/coder-<run>`
   fast-forwards the user's branch while the scratch worktree still holds
   that branch.
8. **CLI invocation fixed**: the package is `git-centola-cli` but its binary
   is `centola-cli`, so T0 uses `cargo run -p git-centola-cli --` (the old
   `--bin git-centola-cli` does not exist).


## Rev 7 — follow-up prompts, transcripts and session subtabs

Requested after rev 6: any running or finished implementation session should
accept more prompts, and the tab should show the prompt/response history next
to the diff.

- Wire types: `AgentTurn` / `AgentTurnRole`; `AgentJob.history_count` keeps the
  polled status lean while the transcript is fetched separately.
- Commands: `SendAgentPrompt` (queue while running/awaiting input, continue
  paused/done jobs) and `AgentHistory` (transcript on demand). Results:
  `AgentPromptQueued`, `AgentHistory`.
- Persistence: the session stores `history` and `pendingPrompts`, so a
  backend restart keeps both the visible transcript and queued follow-ups.
  Legacy sessions rebuild a transcript from their checkpoint messages.
- Continue semantics: Running/AwaitingInput jobs queue the prompt; Paused/Done
  jobs re-enter the loop from their checkpoint and worktree. Cancelled/Failed
  jobs are rejected and need a new run.
- Per-prompt budgets: `AgentCheckpoint` records the turn's starting step and
  LLM time (`turn_start_step`, `turn_start_llm_ms`), so a follow-up gets a
  fresh round/time budget while prompt step ids stay monotonic. Soft loop
  guards are reset at the turn boundary.
- Finish handling: a finish round appends its tool result before the job can
  complete, and a prompt queued during finish keeps the loop running instead
  of losing the prompt.
- Model log: agent prompt steps now carry reasoning/content segments, so the
  existing log can show model output as well as input.
- Question history: `ask_user` questions and their answers are transcript
  turns too (`Question` / `Answer`), including the offered options. Legacy
  sessions rebuild them from the checkpoint's `ask_user` tool call and tool
  result.
- UI: implementation sessions gain **Conversation** and **Diff** subtabs.
  Above the tabs, a single session header row shows the task title on the
  left and the model-log/status button on the right.
  Conversation renders the finish summary, user prompts, assistant replies,
  questions, answers and every tool call with its identifying argument, but
  not the call's result (the model log holds those), with the todo list
  beneath it. The pending question card and the task/follow-up composer both
  live inside the conversation tab. The diff tab reuses the review layout,
  with the file list on the left and the selected file's diff on the right.
  Pause/resume, cancel, discard and merge sit in the dialog footer beside the
  status text.

## Rev 8 — read-only Plan mode

- `AgentTaskMode::Plan` is a new task preset. It exposes only read-only tools:
  `list_files`, `read_file`, `search_code`, `git_log`, `show_commit`,
  `todo_write`, `ask_user`, and `finish`.
- `write_file`, `edit_file`, `bash`, and `scratch_commit` are removed from the
  request's tool list and are refused if a model hallucinates them anyway.
- The system prompt tells the model not to modify files, run shell commands, or
  commit, and to finish with a concrete plan: affected files and symbols,
  approach, risks, and checks to run.
- The start form lists Plan beside Fix, Feature, Tests, and Refactor.
- A finished Plan session can continue in the same tab: the follow-up
  composer defaults to Feature for a Done/Paused Plan job, shows an
  **Implement plan** action, and can switch the next turn back to Plan or to
  any other mode. Changing mode refreshes the stored system prompt and tool
  list before the next request.

## Rev 9 — combined Build mode

- `AgentTaskMode::Build` is a single end-to-end preset: diagnose the defect,
  implement the feature, add or update tests, refactor where it reduces risk,
  run the project check, and commit in logical steps.
- Build exposes the same full tool set as Fix, Feature, Tests, and Refactor.
  `Plan` remains the only mode that removes write, shell, and commit tools.
- The start form and follow-up composer offer Build and Plan. Fix, Feature,
  Tests, and Refactor are no longer selectable but remain accepted for saved
  sessions and external start commands.
