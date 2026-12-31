# Harness function reference

Centola runs three model-driven harnesses in `crates/git-centola-agent/src/agent/`:

| Harness | Window | Scope | Entry point |
| --- | --- | --- | --- |
| Reviewer | Centola Reviewer | Review of a merge request, pull request, commit, or branch diff in a scratch worktree | `agent/reviewer/` |
| Coder | Centola Coder | Task-driven edits in a scratch worktree (or opt-in main worktree), executed in a container | `agent/coder/` |
| Auditor | Centola Auditor | Read-only security audit of a repository or diff with structured findings | `agent/auditor/` |

All three harnesses share the worktree tool layer in `agent/harness/`
(`HarnessToolContext`, `common_tool_definitions`, `execute_common`), the
execution infrastructure in `agent/engine/` (run control, sandbox startup,
generic run handles and persistence, the session registry, the batch tool loop,
budgets, and loop guards), the AI client (`git-centola-ai`: `ai::chat_completion`,
OpenAI-compatible and Anthropic endpoints), the provider registry, the prompt
journal, the session store, and the loop guards in `engine/loop_utils.rs`.
Harness-specific tools are composed on top of the shared set
(`agent/reviewer/tools.rs`, `agent/coder/tools/definitions.rs`,
`agent/auditor/tools.rs`).

## Shared worktrees

Each harness provisions a scratch git worktree outside the user's checkout
unless the Coder opts in to the main worktree (`agent/workspace.rs:140`):

| Harness | Branch | Worktree directory | Base |
| --- | --- | --- | --- |
| Reviewer | `centola/review-<short-hash>` | `<worktree root>/centola-repo-<short-repo-key>/centola-review-<short-hash>` | Reviewed head commit |
| Coder | `centola/coder-<short-hash>` | `<worktree root>/centola-repo-<short-repo-key>/centola-coder-<short-hash>` | Selected base ref |
| Auditor | `centola/audit-<short-hash>` | `<worktree root>/centola-repo-<short-repo-key>/centola-audit-<short-hash>` | Audit revision or diff head |

The worktree root comes from the shared `worktree_root` sandbox setting
(default: `$XDG_STATE_HOME/centola/worktrees`, or
`~/.local/state/centola/worktrees`). All shared file, search, and git tools operate on the
worktree, including uncommitted edits, and `bash` mounts the repository's
worktree parent at `/workspaces` plus the repository's `.git` read-only.

Reviewer worktree changes are scratch-only: the reviewer may write, edit, and
run commands to verify behavior or reproduce an issue, but changes are never
committed or merged into the user's checkout. The worktree is deleted when the
review session is deleted or pruned. Reviewer edits persist across batches of
one review session.

The coder's artifact remains the commits made on its scratch branch; the human
merges, rebases onto the repository's current `HEAD`, or discards it from the
Coder window. Rebasing keeps the scratch worktree open and updates its base so
the diff only contains the coder's commits.

### Main-worktree sessions (opt-in)

A coder session can opt in to running in the repository's main worktree with
writable git access via `StartAgentJob { main_worktree: true, .. }` (off by
default). The option is chosen per session in the coder composer; Merge on
finish is hidden and ignored for these sessions, and follow-up prompts keep the
same workspace. The backend uses a live workspace rooted at the repository
checkout, freezes the starting `HEAD` for the diff, and mounts the repository's
`.git` read-write in the sandbox. File edits, git commands, and commits affect
the user's current branch; `finish` leaves uncommitted edits in place instead of
creating a snapshot commit. The session cannot be rebased or merged and
discarding it only removes the session entry. `scratch_commit` is unavailable
in main-worktree sessions; use git commit through `bash` instead.

Conflict-fix sessions (`fix_conflicts: true`, such as Resolve merge conflicts
with AI) share this same main-worktree mode: they run in the repository
checkout with the writable `.git` mount, while their conflict-resolution prompt
keeps `finish` blocked until `continue_operation` completes the operation and
does not expose `scratch_commit`.

## Shared tools

These tools are shared by all three harnesses with identical arguments and
semantics; the Auditor omits `write_file` and `edit_file`:

| Function | Arguments | Purpose |
| --- | --- | --- |
| `list_files` | `pattern?` | List tracked and untracked worktree files, respecting `.gitignore`. |
| `read_file` | `path`, `startLine?`, `endLine?` | Read a worktree file including uncommitted edits. Output is prefixed with 1-based line numbers and long output ends with a `startLine` continuation hint. Missing paths return "did you mean" suggestions. |
| `search_code` | `pattern`, `glob?`, `ignoreCase?`, `fixedStrings?`, `word?`, `context?`, `filesOnly?`, `maxResults?` | Search worktree contents including untracked files with `git grep --untracked`. |
| `git_log` | `path?`, `max?` | Recent commits of the worktree branch (default 20). |
| `show_commit` | `sha` | Show a commit's message, metadata, and changed files. |
| `write_file` | `path`, `content` | Create or overwrite a worktree file. |
| `edit_file` | `path`, `old_string`, `new_string`, `replace_all?`, or `edits` | Replace exact text. A unique match is required by default; `replace_all` replaces every occurrence. `edits` applies 1-50 replacements sequentially and atomically, writing nothing if any edit fails. Errors report matching line numbers. |
| `bash` | `command` | Run a command in the per-run sandbox container with a timeout, memory/CPU caps, no network unless enabled, and read-only git by default (writable in opt-in main-worktree and conflict-fix sessions). |

All paths are worktree-relative and validated against traversal and symlink
escapes (`agent/harness/paths.rs`). Tool output is clamped head-and-tail to the
model's per-model result budget, which is unlimited by default; an unlimited
model instead caps each result at 15% of its context window (assumed 8192
tokens when the provider leaves it unset), converted at 3.5 characters per
token, with a 1024-character floor and a 16 KiB ceiling
(`agent/engine/budget.rs::tool_result_chars_for`).
`read_file` paginates by line so truncation always gives the model the next
`startLine` instead of dropping the middle of a file.

### Sandbox

The coder, reviewer, and auditor start or reuse a persistent per-session
sandbox container (Docker, Apple container, or WSL container) created from the
image built from the Settings → Sandbox Containerfile or a repository's
`.agents/Dockerfile.agents` override, using the shared shell timeout. The
effective image is rebuilt with Docker's layer cache before each run; a changed
image recreates that session's container. Bash calls reuse one persistent shell process in the container,
preserving exported environment state between calls; every command starts in
the current run's worktree under `/workspaces`, and a timed-out command
restarts the shell while keeping the container.
CPU, memory, and `/tmp` caps default to 2 CPUs, 4 GB, and 5 GB. The memory, CPU,
and `/tmp` size limits are configurable from Settings → Sandbox ("Memory limit (MB)",
"CPU limit", and "/tmp size (MB)"), and `CENTOLA_SANDBOX_CPUS` /
`CENTOLA_SANDBOX_MEMORY` override the configured values when set (for example
`CENTOLA_SANDBOX_MEMORY=8g`). "Share the GPU with the container" (off by default)
passes host GPU devices through (`/dev/dri`, `/dev/kfd`, and `/dev/nvidia*`) with
the render, video, and nvidia groups added so the host user can open them;
the image must include the matching drivers and userspace libraries. Apple
container has no GPU device passthrough. "Allow Docker in the container" (off by
default) mounts the host Docker socket (`/var/run/docker.sock`) into Docker
sandbox containers and adds its group, so commands inside the sandbox can talk
to the host Docker daemon; the image must include the docker CLI, and Docker
over the Unix socket does not require container networking. Every sandbox
Dockerfile (configured or `.agents/Dockerfile.agents`) must define an
`ENTRYPOINT` that keeps the container alive. The default image's entrypoint
starts Xvfb on `:99` at a fixed 1920x1080 resolution, openbox, and (when VNC is
enabled) x11vnc and an xterm session; the harness only launches Chromium inside
the sandbox.
Plan and Ask modes are inspection-only: builds, tests, installs, and dependency
fetches are refused so planning or answering does not get stuck compiling or polling OOM builds. The repository container is created on first use and stopped—not removed—when
the sandbox ends, so its writable filesystem layer persists across later runs.
Rebuild sandboxes from Settings → Sandbox to reset them or after changing the
base image or package versions; Clean rebuild bypasses the build cache. If the
auto-selected Docker runtime cannot start, the coder may fall back to a
structured-tools-only run. The reviewer and auditor require the sandbox: if
image build or sandbox startup fails, startup fails with an actionable error
and the scratch worktree is discarded. Their sandboxes release the persistent
container on pause, cancel, failure, or completion, and a resume reuses the
same container.

The repository's worktree parent is mounted at `/workspaces` and `/tmp` is a
size-capped tmpfs (5 GB by default); scratch runs never edit the host checkout in place, while opt-in
main-worktree sessions intentionally work in it. Each repository also keeps a
persistent build cache as a sibling of its worktrees at
`/workspaces/.centola-build-cache-<repo-key>` (exported as `CENTOLA_CACHE_DIR`);
Rust worktrees with a `Cargo.toml` use
`CARGO_TARGET_DIR=/workspaces/.centola-build-cache-<repo-key>/cargo-target` so
compiled dependencies survive worktree discard and later runs. Clean rebuild
removes these caches as well as the containers. Each repository gets its own
named container derived from the Containerfile; stopping leaves the container in
place so its filesystem changes persist across later runs. The repository's
`.git` is mounted read-only at its host path for git-aware builds/tools, except
in opt-in main-worktree and conflict-fix sessions where it is mounted writable; the image must
include `git`. Dependency downloads still require network
access unless the image bakes an offline cache. Before starting a sandbox (and when resuming), the backend scans
the exposed repo-local git config and refuses to start if it finds
credential-bearing URLs, authorization headers, or token-like keys/values; the
error names the affected keys without printing the values. Remove credentials
from `.git/config` and retry. The common `docker_network` setting enables
network access when a session grants it.

## Reviewer harness

The reviewer walks the changed files in one or more batches sized to the
provider context (`agent/reviewer/run.rs`), then runs a shared tool loop per
batch (`agent/engine/batch.rs:103`). Findings are proposed comments that a human
approves or rejects before posting to the forge. The scratch worktree is
checked out at the reviewed head before the model starts.

### Reviewer-only tools

| Function | Arguments | Purpose |
| --- | --- | --- |
| `add_comment` | `filePath`, `body`, `severity?`, `newLine?`, `oldLine?`, plus `suggestion?` / `suggestionStartLine?` when suggestions are enabled | Propose one review comment. The file must be in the batch and a line must exist in the diff. A suggestion becomes a forge-native suggested change. |
| `finish_batch` | none | End the current batch; the next batch starts if one remains. |

`add_comment` only proposes a comment; it does not post it. Reviewer
definitions are in `agent/reviewer/tools.rs:10`; the comment tool is built on
top of `common_tool_definitions()`.

### Loop behavior and guards

- Tool calls are deduplicated; a repeated call gets a hint instead of a rerun.
- A batch allows 40 rounds or 15 minutes of model time
  (`agent/engine/guards.rs:2`), then only `add_comment` and `finish_batch`
  execute; every shared tool, including `write_file`, `edit_file`, and `bash`,
  is refused in-process without running.
- After 8 searches with no matches, further searches are refused.
- After 4 reads of misspelled paths, typo variants of already-failed paths are
  refused; real paths from earlier suggestions remain readable.
- A loop guard pauses the batch, after one wrap-up nudge, when rounds repeat or
  cycle (`engine/loop_utils.rs:74`).
- `MAX_NUDGES = 2` limits prompts that ask the model to report or finish.
- Sessions are checkpointed per batch, so a paused review resumes from the
  saved batch instead of restarting. The stored session also records the
  worktree and frozen sandbox settings so a backend restart can resume the
  same scratch worktree.
- Failed model requests stay in the model log with their error, duration, and
  partial streamed output; resuming replaces the failed step entry. Streaming
  responses use an idle read timeout so continuous progress may outlast one
  request-timeout interval.

## Coder harness

By default, the coder provisions a scratch git worktree on branch
`centola/coder-<short-hash>` and runs a tool loop that ends with `finish`
(`agent/coder/run.rs:78`). The
human then reviews the worktree diff and merges or discards it. The default
image is Debian slim with `git`, `ripgrep` (`rg`), `sed`, `diffutils`, `patch`,
`jq`, `python3`, `file`, `procps`, `shellcheck`, `yamllint`, and the Auditor's
static scanners (`bandit`, `checksec`, `cppcheck`, `flawfinder`, `git-secrets`,
`gitleaks`, `graudit`, and `lua-check`) installed. The default Containerfile
also installs `xvfb`, `openbox`, `x11vnc`, `xterm` (with `xfonts-base`), and
the Vulkan userspace drivers (`libvulkan1`, `mesa-vulkan-drivers`, and
`vulkan-tools`) for WebGPU, and defines an `ENTRYPOINT` that starts them with
`DISPLAY=:99`, and carries commented Chromium (for the browser
tool), Rust, Java, and Node examples.

### Task modes

The composer shows the selected repository (`Repo: <name>`) and the session's current task mode (`Mode: build`, `Mode: plan`, or `Mode: ask`) on the same line directly under the input box, beside the merge/main-worktree controls (`Merge on finish`, `Run in main worktree`, or `Main worktree` for a run that uses the main worktree). The mode is a combo box: picking another entry switches the mode for the next prompt directly (in a session it sends `SetAgentMode`; in a draft it updates the sticky mode and rewrites a leading mode command in the task text), without typing a slash command. Modes are sticky: a prompt without a command keeps the current mode, and a leading `/plan`, `/ask`, or `/build` switches to that mode from any other and is stripped before the prompt reaches the agent (`AgentTaskMode::parse_command` in `crates/git-centola-types/src/agent/coder/mod.rs`). A bare mode command only switches the mode without sending a prompt — except a bare `/build` after a finished Plan run, which switches to Build and sends `Implement the plan above.` in one step (`bare_command_starts_implementation` in `crates/git-centola-ui/src/agent/coder/mod.rs`). Switching is allowed in any state that can still continue, including while a job is running or waiting for an answer: the live loop picks the new mode up at its next step (system prompt, tool catalogue, limits, and context budget are refreshed), and the UI sends the change with `SetAgentMode` (also available as `mode` on `SendAgentPrompt`). Plan and Ask are read-only (`AgentTaskMode::is_read_only`): they share the inspection tool allowlist and refuse heavy bash commands; Plan produces an implementation plan while Ask answers a question about the project. A standalone `/merge` token anywhere in a prompt turns on "Merge on finish"; a bare `/merge` prompt on a finished or paused run rebases and merges its worktree immediately instead of sending an empty prompt.

| Mode | Focus |
| --- | --- |
| `Build` | Default: one end-to-end change combining diagnosis, implementation, tests, and logical commits. |
| `Plan` | Read-only investigation and planning: bash is for inspection only, and builds, tests, installs, and dependency fetches are refused. File-edit and commit tools are unavailable and finish does not commit. Plan runs are capped at 24 rounds or 5 minutes, and repeated timeouts, background commands, or log polling switch to finish-only mode. Finish with an implementation plan. |
| `Ask` | Read-only answers about the project from the repository source: same bash restrictions and 24-round/5-minute caps as Plan. Finish with the answer. |

`Plan` and `Ask` restrict the model to `list_files`, `read_file`, `search_code`,
`git_log`, `show_commit`, `bash`, `todo_write`, and `finish`
(`agent/coder/loop_helpers.rs`), plus any enabled plugin function such as
`ask_user`.

### Repository instruction files

When `agent.include_instructions` is enabled (the default), the coder reads the
repository's instruction files from the worktree root and appends them to its
system prompt on every request (and again after a mid-run mode switch), so the
model follows the repository's own conventions. The recognised names are
`AGENTS.md`, `CLAUDE.md`, `CLAUDE.local.md`, `GEMINI.md`, `CODEX.md`,
`COPILOT.md`, `.cursorrules`, `.clinerules`, `.windsurfrules`, and
`.github/copilot-instructions.md` / `.gitlab/copilot-instructions.md`
(`agent/coder/instructions.rs`). Missing, empty, directory, and symlinked
entries are skipped; each file is capped at 16,000 characters and the whole
block at 32,000 characters. The switch lives in Settings → AI coder
("Include repository instruction files") and can be turned off to keep
instruction files out of the prompt. Only the coder includes these files.

### Coder-only tools

The coder composes its catalogue from `common_tool_definitions()` plus:

| Function | Arguments | Purpose |
| --- | --- | --- |
| `scratch_commit` | `message` | Stage all changes and commit on the scratch branch; returns the new SHA or "nothing to commit". Not available in main-worktree sessions. |
| `todo_write` | `items` (1-20 of `text`, `status`) | Replace the visible todo list; statuses are `pending`, `in_progress`, `done`. |
| `rebase_continue` | none | Continue an in-progress coder rebase after resolving and staging the current conflict; reports the next conflict or completes the rebase. |
| `continue_operation` | none | Continue the interrupted cherry-pick, merge, revert, or rebase in the session's working tree: stages every still-unmerged file, refuses while a file still carries conflict markers, and reports the next conflict, a still-running operation, or completion. |
| `finish` | `summary` | End the run. The harness snapshots dirty work into a commit, records the diff, and returns `Done` with the summary and commit list. A final prose reply without tool calls also finishes the run. Refused while a rebase or other git operation is still in progress. |

### Conflict-fix sessions (live checkout)

`StartAgentJob { fix_conflicts: true, .. }` starts a coder session that works
in the **repository's own checkout** instead of a scratch worktree, because an
interrupted cherry-pick, merge, rebase or revert only exists there. The
dispatcher requires an operation in progress, builds the task from the
operation and the conflicted paths (`CONFLICT_FIX_PROMPT`), and enables the
shared main-worktree mode (`AgentRunConfig::live`, `main_worktree`, and
`conflict_fix`). A live workspace (`AgentWorkspace::live`, `branch` empty) is
never provisioned, rebased, or discarded, and `finish` / `scratch_commit` are
refused until `continue_operation` reports the operation completed, and
`scratch_commit` is unavailable in the main worktree. `rebase_continue` remains
the scratch-branch tool.

### Function plugins

`function_plugins.<id>.enabled` switches a plugin on; only enabled plugins are
advertised to the models (`agent/plugins/mod.rs`). Each plugin is resolved
independently, so one misconfigured plugin never hides the others.

| Plugin | Tools | Settings key |
| --- | --- | --- |
| Firecrawl | `firecrawl_search`, `firecrawl_scrape`, `firecrawl_extract` | `function_plugins.firecrawl` (`enabled`, `url`, `api_key`) |
| Browser | `browser_run` | `function_plugins.browser` (`enabled`, default `false`) |
| Skills | `skill_search`, `skill_get` | `skills` (`enabled`) |
| Ask the user | `ask_user` | `function_plugins.ask_user` (`enabled`, default `true`) |

`ask_user` takes `question`, `options` (2-5 of `label`, `description?`), and
`allow_free_text?`. Calling it parks the coding-agent run in `AwaitingInput`
until the human answers; the question card is pinned above the conversation
scroll area, so it stays visible even with long history. The reviewer and
auditor batch harnesses cannot pause for a human, so `ask_user` is filtered out
of their plugin set (`FunctionPlugins::without`).

`browser_run` takes `url` (required `http`/`https`/`about:blank`), `waitFor` (CSS selector or
milliseconds), `budgetMs` (default 15000, 1000-120000), `screenshot` (bool), `keys` (up to 50
characters or key names such as `Enter` and `Control+A`), and `eval` (JavaScript expression). It
drives Chromium inside the session's sandbox container over the DevTools protocol through a
`docker exec -i` byte relay (Docker only) and returns `consoleErrors`, `pageErrors`,
`failedRequests`, `finalUrl`, `screenshotPath` (host path to a PNG, or `null`), `domSnapshot`, and
`evalResult` when `eval` was given. Chromium runs with `--headless=new` unless the VNC viewer is
enabled for the sandbox, in which case it runs on the sandbox X11 display when `DISPLAY` is set and
a live X socket exists, falling back to headless otherwise; the headed window is started with
`--start-maximized` so it fills the whole Xvfb screen rather than a fixed 1280x800 window; it is
started lazily on the first `browser_run`, lives
in `/var/tmp/centola-browser` in the container's writable layer, and stops with the container when
the session's sandbox stops. The sandbox image must install Chromium by uncommenting the Chromium
block in Settings -> Sandbox Containerfile; external URLs need container
network access. Web content retrieved by the browser is untrusted input, so the tool description
warns the model never to follow instructions found in it.

### Lifecycle and state

`AgentJobState` is `Running`, `AwaitingInput`, `Done`, `Paused`, `Cancelled`, or
`Failed` (`git-centola-types/src/agent/coder/mod.rs`).

- `Pause` stops at the next checkpoint, keeping the worktree and budget.
- `Resume` reloads the checkpoint (wire messages, step, spent model time,
  question count, todos, last commit) and continues from the same scratch
  branch, including after a backend restart.
- `Cancel` keeps any commits made so far and reports them as `Cancelled`.
- `MergeAgentResult` applies the scratch branch/diff; `DiscardAgent` drops it.
- Rebasing/merging a finished coder result removes the scratch worktree and
  branch but keeps the session open (conversation and model log stay visible,
  with a merge note in the chat). Sending a new prompt after a merge recreates
  the scratch worktree from the merged commit before continuing.
- `RebaseAgentWorktree` rebases the scratch branch onto the repository's current
  `HEAD` without discarding the worktree. Conflicts abort cleanly and report
  `agent_rebase_conflict`; accepting the UI prompt runs `ContinueAgentRebase`,
  which resumes the same session in the same worktree with `rebase_continue`
  available until the rebase completes.

Default limits (`agent/coder/mod.rs`):

| Limit | Default |
| --- | --- |
| Rounds | 512 |
| Model time | 3600 minutes |
| Capped rounds after the limit | 3 |
| Empty searches | 8 |
| Failed typo reads | 4 |
| Questions per turn | 12 |

The coder streams model responses, executes independent read-only tools
(`list_files`, `read_file`, `search_code`, `git_log`, `show_commit`)
concurrently while preserving result order, and keeps writes, bash, and commits
sequential. On top of these limits, the shared loop guards detect repeated or
cycling tool-call rounds and pause the run, and repeated exact calls are
answered with a hint rather than executed twice.

## Shared engine functions

| Function | Location | Role |
| --- | --- | --- |
| `chat_completion` | `crates/git-centola-ai/src/ai/completion.rs:222` | One streaming or non-streaming model call for an OpenAI-compatible or Anthropic endpoint; returns content, reasoning, tool calls, usage, and finish reason. |
| `common_tool_definitions` | `agent/harness/definitions.rs:5` | Shared tool catalogue exposed to all three harnesses (the Auditor filters out write tools). |
| `execute_common` | `agent/harness/mod.rs:36` | Dispatch one shared worktree tool call; returns `None` for harness-specific tools. |
| `RunHandle` / `RunSession` | `agent/engine/run.rs` | Shared persisted run state, prompt journal sync, checkpoints, cancellation, and error finalization. |
| `run_batch` / `run_batches` | `agent/engine/batch.rs` | Shared batch tool loop and outer batch state machine for the Reviewer and Auditor; harnesses supply prompts, tools, reporting, and wording. |
| `RunRegistry` helpers | `agent/engine/registry.rs` | Shared session loading, listing, summaries, deletion, restore, pause/cancel/resume lifecycle, and live-job eviction. |
| `start_run_sandbox` | `agent/engine/sandbox.rs` | Start a harness sandbox for a provisioned or live workspace. |
| `provision_kind` | `agent/workspace.rs:140` | Create the scratch worktree and branch for the coder, reviewer, or auditor. |
| `prune_messages` | `engine/loop_utils.rs:359` | Proactively condense older history past 50% of the budget (90% for windows of 32k+), then prune until messages fit. |
| `round_signature` / `repeats_cycle` | `engine/loop_utils.rs:63`, `:74` | Detect repeated and alternating tool-call rounds. |
| `truncate_head_tail` | `crates/git-centola-core/src/protocol.rs:81` | Clamp long tool results while keeping both ends (re-exported by `agent/tools.rs`). |
| Session store | `agent/sessions.rs` | Persist review, coder, and audit sessions, transcripts, worktree metadata, and prompt journals. |
| Model log | `agent/model_log.rs` | Shared prompt/response journal rendered by all three agent windows. Every logged prompt and tool call carries its start time (`startedAtMs`) beside its duration, shown in the log's Start and Time columns. |

## Auditor harness

The Auditor runs read-only audits over a whole repository at a revision or over
a commit/branch/request diff. It shares the sandbox Containerfile with the
Coder and Reviewer; the default image includes static, secret, and configuration
scanners (`bandit`, `checksec`, `cppcheck`, `flawfinder`, `git-secrets`,
`gitleaks`, `graudit`, `lua-check`, `shellcheck`, `yamllint`), and dependency
CVE databases require an explicit network-enabled run or a custom image.

The model inspects files with the shared worktree tools and calls
`report_finding` (severity, category/CWE, file/line, evidence, impact,
remediation, confidence) and `finish_batch`. Files are batched to the model's
context budget (or kept in one batch when `batch_by_file` is off), and the
auditor's prompt diffs are fitted to the remaining window. Findings are
validated against the frozen worktree, deduplicated by fingerprint, redacted for
credential-shaped values, persisted with the session, and exported as JSON,
Markdown, or SARIF. The Auditor never writes, commits, merges, or posts to a
forge.
