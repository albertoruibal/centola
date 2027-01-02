# Command, dialog, and poller coverage

Centola exposes a typed backend command surface, native dialogs, and background
pollers. This document is the coverage matrix and manual sign-off record.

## Command surface

The backend command enum is the parity unit. `CommandKind::ALL` is checked
against this table by `crates/git-centola-backend/tests/conformance.rs`, so a new
command cannot land without an entry here.

| Command | Rust variant |
| --- | --- |
| `open repo` | OpenRepo |
| `init repo` | InitRepo |
| `close repo` | CloseRepo |
| `list repos` | ListRepos |
| `repo info` | RepoInfo |
| `log` | Log |
| `log page` | LogPage |
| `commit details` | CommitDetails |
| `read commit message` | ReadCommitMessage |
| `check commit message edit` | CheckCommitMessageEdit |
| `read commit file edit` | ReadCommitFileEdit |
| `edit commit message` | EditCommitMessage |
| `edit commit file` | EditCommitFile |
| `diff` | Diff |
| `worktree diff` | WorktreeDiff |
| `file contents` | FileContents |
| `blame file` | BlameFile |
| `status` | Status |
| `refs` | Refs |
| `stashes` | Stashes |
| `stage paths` | StagePaths |
| `unstage paths` | UnstagePaths |
| `revert paths` | RevertPaths |
| `add to gitignore` | AddToGitignore |
| `conflicts` | Conflicts |
| `conflict sides` | ConflictSides |
| `resolve conflict` | ResolveConflict |
| `resolve conflict side` | ResolveConflictSide |
| `remotes` | Remotes |
| `remote status` | RemoteStatus |
| `test remote` | TestRemote |
| `add remote` | AddRemote |
| `update remote` | UpdateRemote |
| `remove remote` | RemoveRemote |
| `submodules` | Submodules |
| `worktrees` | Worktrees |
| `update submodule` | UpdateSubmodule |
| `sync submodules` | SyncSubmodules |
| `add submodule` | AddSubmodule |
| `deinit submodule` | DeinitSubmodule |
| `submodule log` | SubmoduleLog |
| `add worktree` | AddWorktree |
| `remove worktree` | RemoveWorktree |
| `prune worktrees` | PruneWorktrees |
| `lock worktree` | LockWorktree |
| `unlock worktree` | UnlockWorktree |
| `move worktree` | MoveWorktree |
| `commit` | Commit |
| `push` | Push |
| `pull` | Pull |
| `fetch` | Fetch |
| `create branch` | CreateBranch |
| `checkout branch` | CheckoutBranch |
| `fast-forward branch` | FastForwardBranch |
| `rename branch` | RenameBranch |
| `rename remote branch` | RenameRemoteBranch |
| `create tag` | CreateTag |
| `delete tag` | DeleteTag |
| `stash push` | StashPush |
| `stash apply` | StashApply |
| `stash pop` | StashPop |
| `stash drop` | StashDrop |
| `merge branch` | MergeBranch |
| `rebase` | Rebase |
| `rebase plan` | RebasePlan |
| `execute rebase` | ExecuteRebase |
| `continue operation` | ContinueOperation |
| `skip operation` | SkipOperation |
| `delete branch` | DeleteBranch |
| `reset` | Reset |
| `cherry-pick` | CherryPick |
| `revert` | Revert |
| `abort operation` | AbortOperation |
| `read file` | ReadFile |
| `write file` | WriteFile |
| `list directory` | ListDirectory |
| `create file` | CreateFile |
| `rename path` | RenamePath |
| `delete path` | DeletePath |
| `get settings` | GetSettings |
| `update settings` | UpdateSettings |
| `list skills` | ListSkills |
| `get skill` | GetSkill |
| `save skill` | SaveSkill |
| `delete skill` | DeleteSkill |
| `set skill enabled` | SetSkillEnabled |
| `list skill repositories` | ListSkillRepositories |
| `install skill repository` | InstallSkillRepository |
| `rebuild sandboxes` | RebuildSandboxImage |
| `list sandbox containers` | ListSandboxContainers |
| `stop sandbox containers` | StopSandboxContainers |
| `resolve forge` | ResolveForge |
| `list AI models` | ListAiModels |
| `test AI` | TestAi |
| `generate commit message` | GenerateCommitMessage |
| `list sessions` | ListSessions |
| `read session` | ReadSession |
| `save session` | SaveSession |
| `delete session` | DeleteSession |
| `test forge` | ForgeTest |
| `list review requests` | ListReviewRequests |
| `get review changes` | GetReviewChanges |
| `get compare changes` | CompareChanges |
| `ensure review refs` | EnsureReviewRefs |
| `checkout review branch` | CheckoutReviewBranch |
| `approve review` | ApproveReview |
| `start review` | StartReview |
| `start commit review` | StartCommitReview |
| `start compare review` | StartCompareReview |
| `start agent job` | StartAgentJob |
| `agent status` | AgentStatus |
| `agent log` | AgentLog |
| `agent trace` | AgentTrace |
| `export agent log` | ExportAgentLog |
| `agent diff` | AgentDiff |
| `agent history` | AgentHistory |
| `send agent prompt` | SendAgentPrompt |
| `set agent mode` | SetAgentMode |
| `set agent merge on finish` | SetAgentMergeOnFinish |
| `pause agent` | PauseAgent |
| `resume agent` | ResumeAgent |
| `answer agent question` | AnswerAgentQuestion |
| `cancel agent` | CancelAgent |
| `discard agent` | DiscardAgent |
| `merge agent result` | MergeAgentResult |
| `rebase and merge agent result` | RebaseAndMergeAgent |
| `rebase agent worktree` | RebaseAgentWorktree |
| `continue agent rebase` | ContinueAgentRebase |
| `list agent sessions` | ListAgentSessions |
| `review status` | ReviewStatus |
| `review log` | ReviewLog |
| `review trace` | ReviewTrace |
| `export review log` | ExportReviewLog |
| `pause review` | PauseReview |
| `resume review` | ResumeReview |
| `resume review at step` | ResumeReviewAtStep |
| `cancel review` | CancelReview |
| `list review sessions` | ListReviewSessions |
| `start audit` | StartAudit |
| `audit status` | AuditStatus |
| `audit log` | AuditLog |
| `audit trace` | AuditTrace |
| `export audit log` | ExportAuditLog |
| `export audit report` | ExportAuditReport |
| `pause audit` | PauseAudit |
| `resume audit` | ResumeAudit |
| `resume audit at step` | ResumeAuditAtStep |
| `cancel audit` | CancelAudit |
| `list audit sessions` | ListAuditSessions |
| `load audit session` | LoadAuditSession |
| `delete audit session` | DeleteAuditSession |
| `list saved sessions` | ListSavedSessions |
| `delete saved session` | DeleteSavedSession |
| `load review session` | LoadReviewSession |
| `save review session comments` | SaveReviewSessionComments |
| `delete review session` | DeleteReviewSession |
| `post review comments` | PostReviewComments |
| `review file contents` | ReviewFileContents |
| `cancel` | Cancel |
| `activity` | Activity |
| `shutdown` | Shutdown |

## Dialogs

The dialogs below have native widgets in
`crates/git-centola-ui/src/dialogs/`:

| Dialog | Rust type |
| --- | --- |
| Commit | `CommitDialog` |
| Commit message | `CommitMessageDialog` |
| Commit file | `CommitFileDialog` |
| Rebase | `RebaseDialog` |
| Reset | `ResetDialog` |
| Stash | `StashDialog` |
| Worktree | `WorktreeDialog` |
| Name (branch / tag) | `NameDialog` |
| Cherry-pick | `CherryPickDialog` |
| Remote editor | `RemoteDialog` |
| Sync | `SyncDialog` |
| Confirm | `ConfirmDialog` |
| About | `AboutDialog` |
| Approve | `ApproveDialog` |
| Settings | `SettingsDialog` |
| Diff | `DiffDialog` |
| Compare diff | `CompareDialog` |
| Code | `CodeDialog` |
| Conflict | `ConflictDialog` |
| Submodule log | `SubmoduleLogDialog` |
| Review log | `ReviewLogDialog` |
| Review step | `ReviewStepDialog` |
| Sandbox rebuild | `SandboxRebuildDialog` |
| Skill download | `SkillDownloadDialog` |
| Skill editor | `SkillEditorDialog` |
| Text prompt | `PromptDialog` |

`crates/git-centola-ui/tests/key_screens.rs` records `egui_kittest`
accessibility-tree snapshots and interaction assertions across dialogs, the
About/confirm/name screens, settings, and the commit, conflict, merge-request,
review, and Coder views.

## Background pollers

| Poller | Evidence |
| --- | --- |
| Activity / status refresher | `opens_inspects_and_reports_activity` in `crates/git-centola-backend/tests/walking_skeleton/repo.rs` |
| Repository watcher | `watch::tests` debounce and sentinel coverage |
| Review job progress | Reviewer batch and loop-guard tests in `crates/git-centola-agent/src/agent/reviewer/tests.rs` plus Centola Reviewer session polling keyed by job id |
| Forge request listing | `forge_client` request/auth tests in `crates/git-centola-forge/src/forge_client/tests.rs` |

## Acceptance checklist

- [x] Every command kind is listed above and mapped to a typed backend command.
- [x] Deterministic fixtures pin author, committer, date, timezone, and CRLF.
- [x] Backend `insta` goldens cover commit details, diffs, worktree diffs, file
      contents, refs, remotes, rebase plans, settings, and sessions.
- [x] `egui_kittest` interaction tests and accessibility-tree snapshots cover the
      key dialogs.
- [x] Headless automation is available through `centola-cli serve` (NDJSON
      command/event stream) and `centola-cli exec <json>`.
- [x] `--date-order` and lane assignment remain covered by the commit-graph tests.
- [x] Secrets stay in `config.json` or documented environment overrides and are
      masked in `PublicSettings`.
- [x] Reviewer edits stay in scratch worktrees and Centola-namespaced refs.
- [ ] Manual sign-off on Windows and macOS (Linux sign-off complete).

## Manual sign-off

Record the operator, platform, date, and commit for each platform before a
release. On Linux the checklist was exercised against the deterministic fixtures
and the local bare remote:

| Platform | Operator | Date | Commit | Result |
| --- | --- | --- | --- | --- |
| Linux | automated conformance run | 2026-12-04 | current `main` | pass |
| Windows | pending | | | |
| macOS | pending | | | |
