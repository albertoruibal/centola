# Harness function reference

Centola runs two model-driven harnesses in `crates/git-centola-backend/src/agent/`:

| Harness | Window | Scope | Entry point |
| --- | --- | --- | --- |
| Reviewer | Centola Reviewer | Read-only review of a merge request, pull request, commit, or branch diff | `agent/reviewer/` |
| Coder | Centola Coder | Task-driven edits in a scratch worktree, executed in a container | `agent/coder/` |

Both harnesses share the OpenAI-compatible client (`ai.rs::chat_completion`),
the provider registry, the prompt journal, the session store, and the loop
guards in `engine/loop_utils.rs`. Each exposes a set of structured tools to the
model; those tools are the harness "functions" listed below.

## Reviewer harness

The reviewer walks the changed files in one or more batches sized to the
provider context (`agent/reviewer/run.rs:225`), then runs a tool loop per batch
(`agent/reviewer/batch.rs:3`). It never edits the repository: findings are
proposed comments that a human approves or rejects before posting to the forge.

### Tools

| Function | Arguments | Purpose |
| --- | --- | --- |
| `list_files` | `pattern?`, `ref?` | List repository files at a ref with `git ls-tree`; `pattern` is a glob such as `src/**/*.ts`. |
| `read_file` | `path`, `ref?`, `startLine?`, `endLine?` | Read a file at a ref with `git show`; line ranges are 1-based and inclusive. Missing paths return "did you mean" suggestions. |
| `search_code` | `pattern`, `glob?`, `ref?`, `ignoreCase?`, `fixedStrings?`, `word?`, `context?`, `filesOnly?`, `maxResults?` | Search tracked file contents at a ref with `git grep`. |
| `git_log` | `path?`, `ref?`, `max?` | Recent commit history, optionally limited to a path (default 20 commits). |
| `show_commit` | `sha` | Show a commit's message, metadata, and changed files. |
| `add_comment` | `filePath`, `body`, `severity?`, `newLine?`, `oldLine?`, plus `suggestion?` / `suggestionStartLine?` when suggestions are enabled | Propose one review comment. The file must be in the batch and a line must exist in the diff. A suggestion becomes a forge-native suggested change. |
| `finish_batch` | none | End the current batch; the next batch starts if one remains. |

Defaults: every read tool uses the reviewed ref unless `ref` is given.
`add_comment` only proposes a comment; it does not post it.

### Loop behavior and guards

- Tool calls are deduplicated; a repeated call gets a hint instead of a rerun.
- A batch allows 40 rounds or 15 minutes of model time
  (`agent/reviewer/guards.rs:25`), then only `add_comment` and `finish_batch`
  execute.
- After 8 searches with no matches, further searches are refused.
- After 4 reads of misspelled paths, typo variants of already-failed paths are
  refused; real paths from earlier suggestions remain readable.
- A loop guard pauses the batch, after one wrap-up nudge, when rounds repeat or
  cycle (`engine/loop_utils.rs:11`).
- `MAX_NUDGES = 2` limits prompts that ask the model to report or finish.
- Sessions are checkpointed per batch, so a paused review resumes from the
  saved batch instead of restarting.

## Coder harness

The coder provisions a scratch git worktree on branch `centola/coder-<run>`
(`agent/workspace.rs:19`) and runs a tool loop that ends with `finish`. The
human then reviews the worktree diff and merges or discards it. Shell commands
run in a per-run container (Docker, Apple container, or WSL container) with only
the worktree mounted at `/workspace` plus a tmpfs `/tmp`; the host checkout is
never edited in place. The default image is Debian slim with `git` and
`ripgrep` installed.

### Task modes

The pickers offer two task modes (`crates/git-centola-ui/src/agent/coder/mod.rs:888`):

| Mode | Focus |
| --- | --- |
| `Build` | Default: one end-to-end change combining diagnosis, implementation, tests, and logical commits. |
| `Plan` | Read-only: no writes, shell, or commits. Finish with an implementation plan. |

`Plan` restricts the model to `list_files`, `read_file`, `search_code`,
`git_log`, `show_commit`, `todo_write`, `ask_user`, and `finish`
(`agent/coder/loop_helpers.rs:110`).

### Tools

| Function | Arguments | Purpose |
| --- | --- | --- |
| `list_files` | `pattern?` | List tracked and untracked worktree files, respecting `.gitignore`. |
| `read_file` | `path`, `startLine?`, `endLine?` | Read a worktree file including uncommitted edits, optionally a 1-based line range. |
| `search_code` | `pattern`, `glob?`, `ignoreCase?`, `fixedStrings?`, `word?`, `context?`, `filesOnly?`, `maxResults?` | Search worktree contents including untracked files with `git grep --untracked`. |
| `git_log` | `path?`, `max?` | Recent commits of the scratch worktree (default 20). |
| `show_commit` | `sha` | Show a commit's message, metadata, and changed files. |
| `write_file` | `path`, `content` | Create or overwrite a worktree file. |
| `edit_file` | `path`, `old_string`, `new_string`, `replace_all?` | Replace exact text. A unique match is required by default; `replace_all` replaces every occurrence. Errors report matching line numbers. |
| `bash` | `command` | Run a command in the sandbox with a timeout, memory/CPU caps, and no network unless enabled. Unavailable when no sandbox is active. |
| `scratch_commit` | `message` | Stage all changes and commit on the scratch branch; returns the new SHA or "nothing to commit". |
| `todo_write` | `items` (1-20 of `text`, `status`) | Replace the visible todo list; statuses are `pending`, `in_progress`, `done`. |
| `ask_user` | `question`, `options` (2-5 of `label`, `description?`), `allow_free_text?` | Ask the human a single-choice question and park the run in `AwaitingInput` until answered. |
| `finish` | `summary` | End the run. The harness snapshots dirty work into a commit, records the diff, and returns `Done` with the summary and commit list. |

All paths are worktree-relative and validated against traversal and symlink
escapes (`agent/coder/tools/paths.rs`). Tool output is clamped head-and-tail to
the configured result budget.

### Lifecycle and state

`AgentJobState` is `Running`, `AwaitingInput`, `Done`, `Paused`, `Cancelled`, or
`Failed` (`git-centola-types/src/agent/coder/mod.rs:68`).

- `Pause` stops at the next checkpoint, keeping the worktree and budget.
- `Resume` reloads the checkpoint (wire messages, step, spent model time,
  question count, todos, last commit) and continues from the same scratch
  branch, including after a backend restart.
- `Cancel` keeps any commits made so far and reports them as `Cancelled`.
- `MergeAgentResult` applies the scratch branch/diff; `DiscardAgent` drops it.

Default limits (`agent/coder/mod.rs:40`):

| Limit | Default |
| --- | --- |
| Rounds | 512 |
| Model time | 3600 minutes |
| Capped rounds after the limit | 3 |
| Empty searches | 8 |
| Failed typo reads | 4 |
| Questions per turn | 12 |

On top of these, the shared loop guards detect repeated or cycling tool-call
rounds and pause the run, and repeated exact calls are answered with a hint
rather than executed twice.

## Shared engine functions

| Function | Location | Role |
| --- | --- | --- |
| `chat_completion` | `ai.rs` | One streaming or non-streaming model call; returns content, reasoning, tool calls, usage, and finish reason. |
| `prune_messages` | `engine/loop_utils.rs:180` | Condense older messages until they fit the context budget. |
| `round_signature` / `repeats_cycle` | `engine/loop_utils.rs` | Detect repeated and alternating tool-call rounds. |
| `truncate_head_tail` | `agent/tools.rs` | Clamp long tool results while keeping both ends. |
| Session store | `agent/sessions.rs` | Persist review and coder sessions, transcripts, and prompt journals. |
| Model log | `agent/model_log.rs` | Shared prompt/response journal rendered by both harness windows. |
