use std::collections::BTreeSet;
use std::path::PathBuf;

use super::*;
use crate::commands::Command;
use crate::models::RepoId;

fn sample_commands() -> Vec<Command> {
    vec![
        Command::OpenRepo {
            path: PathBuf::from("/tmp/repo"),
        },
        Command::InitRepo {
            path: PathBuf::from("/tmp/new-repo"),
        },
        Command::CloseRepo { repo: RepoId(1) },
        Command::ListRepos,
        Command::RepoInfo { repo: RepoId(1) },
        Command::Log {
            repo: RepoId(1),
            limit: 50,
        },
        Command::LogPage {
            repo: RepoId(1),
            skip: 0,
            limit: 50,
        },
        Command::CommitDetails {
            repo: RepoId(1),
            id: "abc".to_owned(),
        },
        Command::ReadCommitMessage {
            repo: RepoId(1),
            id: "abc".to_owned(),
        },
        Command::CheckCommitMessageEdit {
            repo: RepoId(1),
            id: "abc".to_owned(),
        },
        Command::ReadCommitFileEdit {
            repo: RepoId(1),
            id: "abc".to_owned(),
            path: "README.md".to_owned(),
        },
        Command::EditCommitMessage {
            repo: RepoId(1),
            id: "abc".to_owned(),
            message: "new message".to_owned(),
        },
        Command::EditCommitFile {
            repo: RepoId(1),
            id: "abc".to_owned(),
            path: "README.md".to_owned(),
            content: "new content".to_owned(),
        },
        Command::Diff {
            repo: RepoId(1),
            id: "abc".to_owned(),
            path: "README.md".to_owned(),
        },
        Command::WorktreeDiff {
            repo: RepoId(1),
            path: "README.md".to_owned(),
            old_path: None,
        },
        Command::FileContents {
            repo: RepoId(1),
            hash: Some("abc".to_owned()),
            path: "README.md".to_owned(),
            old_path: None,
        },
        Command::BlameFile {
            repo: RepoId(1),
            hash: Some("abc".to_owned()),
            path: "README.md".to_owned(),
        },
        Command::Status { repo: RepoId(1) },
        Command::Refs { repo: RepoId(1) },
        Command::Stashes { repo: RepoId(1) },
        Command::StagePaths {
            repo: RepoId(1),
            paths: vec!["README.md".to_owned()],
        },
        Command::UnstagePaths {
            repo: RepoId(1),
            paths: vec!["README.md".to_owned()],
        },
        Command::RevertPaths {
            repo: RepoId(1),
            paths: vec!["README.md".to_owned()],
        },
        Command::AddToGitignore {
            repo: RepoId(1),
            paths: vec!["README.md".to_owned()],
        },
        Command::Conflicts { repo: RepoId(1) },
        Command::ConflictSides {
            repo: RepoId(1),
            path: "README.md".to_owned(),
        },
        Command::ResolveConflict {
            repo: RepoId(1),
            path: "README.md".to_owned(),
            content: "resolved".to_owned(),
        },
        Command::ResolveConflictSide {
            repo: RepoId(1),
            path: "README.md".to_owned(),
            side: crate::models::ConflictResolution::Ours,
        },
        Command::Remotes { repo: RepoId(1) },
        Command::RemoteStatus { repo: RepoId(1) },
        Command::TestRemote {
            repo: RepoId(1),
            remote: "origin".to_owned(),
        },
        Command::AddRemote {
            repo: RepoId(1),
            name: "upstream".to_owned(),
            fetch_url: "https://example.com/repo.git".to_owned(),
            push_url: None,
        },
        Command::UpdateRemote {
            repo: RepoId(1),
            name: "origin".to_owned(),
            new_name: "upstream".to_owned(),
            fetch_url: "https://example.com/repo.git".to_owned(),
            push_url: None,
        },
        Command::RemoveRemote {
            repo: RepoId(1),
            name: "upstream".to_owned(),
        },
        Command::Submodules { repo: RepoId(1) },
        Command::Worktrees { repo: RepoId(1) },
        Command::UpdateSubmodule {
            repo: RepoId(1),
            path: Some("vendor/lib".to_owned()),
            remote: false,
            init: true,
        },
        Command::SyncSubmodules { repo: RepoId(1) },
        Command::AddSubmodule {
            repo: RepoId(1),
            url: "https://example.com/lib.git".to_owned(),
            path: Some("vendor/lib".to_owned()),
            branch: None,
        },
        Command::DeinitSubmodule {
            repo: RepoId(1),
            path: "vendor/lib".to_owned(),
            force: true,
        },
        Command::SubmoduleLog {
            repo: RepoId(1),
            path: "vendor/lib".to_owned(),
            limit: 10,
        },
        Command::AddWorktree {
            repo: RepoId(1),
            path: PathBuf::from("/tmp/worktree"),
            branch: "topic".to_owned(),
            create_branch: false,
            start_point: None,
        },
        Command::RemoveWorktree {
            repo: RepoId(1),
            path: PathBuf::from("/tmp/worktree"),
            force: false,
        },
        Command::PruneWorktrees { repo: RepoId(1) },
        Command::LockWorktree {
            repo: RepoId(1),
            path: PathBuf::from("/tmp/worktree"),
            reason: Some("busy".to_owned()),
        },
        Command::UnlockWorktree {
            repo: RepoId(1),
            path: PathBuf::from("/tmp/worktree"),
        },
        Command::MoveWorktree {
            repo: RepoId(1),
            path: PathBuf::from("/tmp/worktree"),
            to: PathBuf::from("/tmp/worktree-moved"),
        },
        Command::Commit {
            repo: RepoId(1),
            message: "message".to_owned(),
            all: true,
        },
        Command::Push {
            repo: RepoId(1),
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
            set_upstream: true,
            force_with_lease: false,
        },
        Command::Pull {
            repo: RepoId(1),
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
        },
        Command::Fetch { repo: RepoId(1) },
        Command::CreateBranch {
            repo: RepoId(1),
            name: "topic".to_owned(),
            start_point: None,
        },
        Command::CheckoutBranch {
            repo: RepoId(1),
            name: "topic".to_owned(),
            remote: false,
            update: false,
        },
        Command::FastForwardBranch {
            repo: RepoId(1),
            name: "topic".to_owned(),
            target: "origin/topic".to_owned(),
        },
        Command::RenameBranch {
            repo: RepoId(1),
            name: "topic".to_owned(),
            new_name: "renamed".to_owned(),
        },
        Command::RenameRemoteBranch {
            repo: RepoId(1),
            remote: "origin".to_owned(),
            name: "topic".to_owned(),
            new_name: "renamed".to_owned(),
        },
        Command::CreateTag {
            repo: RepoId(1),
            name: "v1".to_owned(),
            target: None,
        },
        Command::DeleteTag {
            repo: RepoId(1),
            name: "v1".to_owned(),
        },
        Command::StashPush {
            repo: RepoId(1),
            message: "WIP".to_owned(),
            include_untracked: true,
        },
        Command::StashApply {
            repo: RepoId(1),
            selector: "stash@{0}".to_owned(),
        },
        Command::StashPop {
            repo: RepoId(1),
            selector: "stash@{0}".to_owned(),
        },
        Command::StashDrop {
            repo: RepoId(1),
            selector: "stash@{0}".to_owned(),
        },
        Command::MergeBranch {
            repo: RepoId(1),
            branch: "topic".to_owned(),
            no_ff: true,
        },
        Command::Rebase {
            repo: RepoId(1),
            upstream: "main".to_owned(),
        },
        Command::RebasePlan {
            repo: RepoId(1),
            onto: "main".to_owned(),
        },
        Command::ExecuteRebase {
            repo: RepoId(1),
            onto: "main".to_owned(),
            items: vec![crate::models::RebaseTodoItem {
                hash: "abc".to_owned(),
                subject: "Commit".to_owned(),
                author: "Ada".to_owned(),
                timestamp: 1,
                action: crate::models::RebaseAction::Pick,
                message: None,
            }],
        },
        Command::ContinueOperation { repo: RepoId(1) },
        Command::SkipOperation { repo: RepoId(1) },
        Command::DeleteBranch {
            repo: RepoId(1),
            name: "topic".to_owned(),
            force: false,
            remote: false,
        },
        Command::Reset {
            repo: RepoId(1),
            target: "HEAD~1".to_owned(),
            mode: ResetMode::Mixed,
        },
        Command::CherryPick {
            repo: RepoId(1),
            id: "abc".to_owned(),
            mainline: None,
            record: false,
        },
        Command::Revert {
            repo: RepoId(1),
            id: "abc".to_owned(),
            mainline: None,
        },
        Command::AbortOperation { repo: RepoId(1) },
        Command::ReadFile {
            repo: RepoId(1),
            path: "README.md".to_owned(),
        },
        Command::WriteFile {
            repo: RepoId(1),
            path: "README.md".to_owned(),
            content: "hello".to_owned(),
        },
        Command::ListDirectory {
            repo: RepoId(1),
            worktree: std::path::PathBuf::from("/tmp/repo"),
            path: String::new(),
        },
        Command::CreateFile {
            repo: RepoId(1),
            worktree: std::path::PathBuf::from("/tmp/repo"),
            path: "notes.txt".to_owned(),
            is_dir: false,
        },
        Command::RenamePath {
            repo: RepoId(1),
            worktree: std::path::PathBuf::from("/tmp/repo"),
            path: "notes.txt".to_owned(),
            new_name: "todo.txt".to_owned(),
        },
        Command::DeletePath {
            repo: RepoId(1),
            worktree: std::path::PathBuf::from("/tmp/repo"),
            path: "notes.txt".to_owned(),
            recursive: false,
        },
        Command::GetSettings,
        Command::UpdateSettings {
            patch: Box::new(crate::settings::SettingsPatch::default()),
        },
        Command::ListSkills,
        Command::GetSkill {
            id: "code-review".to_owned(),
        },
        Command::SaveSkill {
            id: Some("code-review".to_owned()),
            name: "Code review".to_owned(),
            description: "Review code".to_owned(),
            body: "# Skill\n".to_owned(),
        },
        Command::DeleteSkill {
            id: "code-review".to_owned(),
        },
        Command::SetSkillEnabled {
            id: "code-review".to_owned(),
            enabled: true,
        },
        Command::ListSkillRepositories,
        Command::InstallSkillRepository {
            repo: "anthropics/skills".to_owned(),
        },
        Command::RebuildSandboxImage { clean: false },
        Command::ListSandboxContainers,
        Command::StopSandboxContainers { remove: false },
        Command::ResolveForge { repo: RepoId(1) },
        Command::ListAiModels { provider_id: None },
        Command::TestAi {
            provider_id: Some("p1".to_owned()),
        },
        Command::GenerateCommitMessage {
            repo: RepoId(1),
            paths: vec!["README.md".to_owned()],
            provider_id: None,
        },
        Command::ListSessions { repo: RepoId(1) },
        Command::ReadSession {
            repo: None,
            id: "s1".to_owned(),
        },
        Command::SaveSession {
            repo: RepoId(1),
            session: crate::sessions::StoredSession {
                id: "s1".to_owned(),
                repo_path: PathBuf::from("/tmp/repo"),
                created_at: 1,
                updated_at: 2,
                content: serde_json::Map::new(),
            },
        },
        Command::DeleteSession {
            repo: None,
            id: "s1".to_owned(),
        },
        Command::ForgeTest { forge: None },
        Command::ListReviewRequests { repo: RepoId(1) },
        Command::GetReviewChanges {
            repo: RepoId(1),
            iid: 1,
        },
        Command::CompareChanges {
            repo: RepoId(1),
            base: "main".to_owned(),
            head: "topic".to_owned(),
        },
        Command::EnsureReviewRefs {
            repo: RepoId(1),
            changes: Box::new(crate::agent::reviewer::ReviewChanges {
                forge: crate::settings::ForgeKind::GitLab,
                mr: crate::agent::reviewer::ReviewRequest {
                    iid: 1,
                    title: String::new(),
                    author: String::new(),
                    source_branch: "topic".to_owned(),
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
                diff_refs: crate::agent::reviewer::DiffRefs {
                    base_sha: String::new(),
                    head_sha: String::new(),
                    start_sha: String::new(),
                },
                commit: None,
                compare: None,
            }),
        },
        Command::CheckoutReviewBranch {
            repo: RepoId(1),
            iid: 1,
            kind: None,
            branch: "topic".to_owned(),
        },
        Command::ApproveReview {
            repo: RepoId(1),
            iid: 1,
            forge: None,
        },
        Command::StartReview {
            repo: RepoId(1),
            changes: Box::new(sample_review_changes()),
            provider_id: None,
            model: None,
            rule: None,
        },
        Command::StartCommitReview {
            repo: RepoId(1),
            hash: "abc".to_owned(),
            provider_id: None,
            model: None,
            rule: None,
        },
        Command::StartCompareReview {
            repo: RepoId(1),
            base: "main".to_owned(),
            head: "topic".to_owned(),
            provider_id: None,
            model: None,
            rule: None,
        },
        Command::ReviewStatus {
            repo: RepoId(1),
            job_id: "rev1".to_owned(),
        },
        Command::ReviewLog {
            repo: RepoId(1),
            job_id: "rev1".to_owned(),
            index: 0,
        },
        Command::ExportReviewLog {
            repo: RepoId(1),
            job_id: "rev1".to_owned(),
            path: "review-log.json".into(),
        },
        Command::PauseReview {
            repo: RepoId(1),
            job_id: "rev1".to_owned(),
        },
        Command::ResumeReview {
            repo: RepoId(1),
            job_id: "rev1".to_owned(),
        },
        Command::ResumeReviewAtStep {
            repo: RepoId(1),
            job_id: "rev1".to_owned(),
            index: 0,
        },
        Command::CancelReview {
            repo: RepoId(1),
            job_id: "rev1".to_owned(),
        },
        Command::ListReviewSessions { repo: RepoId(1) },
        Command::ListSavedSessions { repo: RepoId(1) },
        Command::DeleteSavedSession {
            repo: RepoId(1),
            id: "saved".to_owned(),
        },
        Command::LoadReviewSession {
            repo: RepoId(1),
            session_id: "rev1".to_owned(),
        },
        Command::SaveReviewSessionComments {
            repo: RepoId(1),
            session_id: "rev1".to_owned(),
            comments: Vec::new(),
        },
        Command::DeleteReviewSession {
            repo: RepoId(1),
            session_id: "rev1".to_owned(),
        },
        Command::PostReviewComments {
            repo: RepoId(1),
            iid: 1,
            comments: Vec::new(),
            diff_refs: crate::agent::reviewer::DiffRefs {
                base_sha: String::new(),
                head_sha: String::new(),
                start_sha: String::new(),
            },
            forge: None,
        },
        Command::ReviewFileContents {
            repo: RepoId(1),
            base_sha: "base".to_owned(),
            head_sha: "head".to_owned(),
            path: "README.md".to_owned(),
            old_path: None,
        },
        Command::StartAgentJob {
            repo: RepoId(1),
            mode: crate::agent::AgentTaskMode::Build,
            task: "fix it".to_owned(),
            images: Vec::new(),
            base_ref: None,
            provider_id: None,
            model: None,
            network_allowed: None,
            test_command: None,
            merge_on_finish: false,
            fix_conflicts: false,
            main_worktree: false,
        },
        Command::AgentStatus {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::AgentLog {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
            index: 0,
        },
        Command::ExportAgentLog {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
            path: "agent-log.json".into(),
        },
        Command::AgentDiff {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::AgentHistory {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::SendAgentPrompt {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
            prompt: "keep going".to_owned(),
            images: Vec::new(),
            mode: None,
            merge_on_finish: None,
        },
        Command::SetAgentMode {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
            mode: crate::agent::AgentTaskMode::Plan,
        },
        Command::SetAgentMergeOnFinish {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
            merge_on_finish: true,
        },
        Command::PauseAgent {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::ResumeAgent {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::AnswerAgentQuestion {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
            question_id: "q1".to_owned(),
            answer: crate::agent::AgentAnswer {
                option: Some("a".to_owned()),
                free_text: None,
            },
        },
        Command::CancelAgent {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::DiscardAgent {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::MergeAgentResult {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::RebaseAndMergeAgent {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::RebaseAgentWorktree {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::ContinueAgentRebase {
            repo: RepoId(1),
            job_id: "agent".to_owned(),
        },
        Command::StartAudit {
            repo: RepoId(1),
            scope: crate::agent::AuditScope::default(),
            provider_id: None,
            model: None,
            rule: None,
        },
        Command::AuditStatus {
            repo: RepoId(1),
            job_id: "aud".to_owned(),
        },
        Command::AuditLog {
            repo: RepoId(1),
            job_id: "aud".to_owned(),
            index: 0,
        },
        Command::ExportAuditLog {
            repo: RepoId(1),
            job_id: "aud".to_owned(),
            path: "audit-log.json".into(),
        },
        Command::ExportAuditReport {
            repo: RepoId(1),
            job_id: "aud".to_owned(),
            format: crate::agent::AuditReportFormat::Json,
            path: "audit.json".into(),
        },
        Command::PauseAudit {
            repo: RepoId(1),
            job_id: "aud".to_owned(),
        },
        Command::ResumeAudit {
            repo: RepoId(1),
            job_id: "aud".to_owned(),
        },
        Command::ResumeAuditAtStep {
            repo: RepoId(1),
            job_id: "aud".to_owned(),
            index: 0,
        },
        Command::CancelAudit {
            repo: RepoId(1),
            job_id: "aud".to_owned(),
        },
        Command::ListAuditSessions { repo: RepoId(1) },
        Command::LoadAuditSession {
            repo: RepoId(1),
            session_id: "aud".to_owned(),
        },
        Command::DeleteAuditSession {
            repo: RepoId(1),
            session_id: "aud".to_owned(),
        },
        Command::ListAgentSessions { repo: RepoId(1) },
        Command::Activity,
        Command::Cancel {
            request_id: RequestId(1),
        },
        Command::Shutdown,
    ]
}

fn sample_review_changes() -> crate::agent::reviewer::ReviewChanges {
    crate::agent::reviewer::ReviewChanges {
        forge: crate::settings::ForgeKind::GitLab,
        mr: crate::agent::reviewer::ReviewRequest {
            iid: 1,
            title: String::new(),
            author: String::new(),
            source_branch: "topic".to_owned(),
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
        diff_refs: crate::agent::reviewer::DiffRefs {
            base_sha: String::new(),
            head_sha: String::new(),
            start_sha: String::new(),
        },
        commit: None,
        compare: None,
    }
}

fn expected_result_kind(command: &Command) -> ResultKind {
    match command {
        Command::OpenRepo { .. } | Command::InitRepo { .. } => ResultKind::RepoOpened,
        Command::CloseRepo { .. } => ResultKind::RepoClosed,
        Command::ListRepos => ResultKind::RepoList,
        Command::RepoInfo { .. } => ResultKind::RepoInfo,
        Command::Log { .. } => ResultKind::Log,
        Command::LogPage { .. } => ResultKind::LogPage,
        Command::CommitDetails { .. } => ResultKind::CommitDetails,
        Command::ReadCommitMessage { .. } => ResultKind::CommitMessageRead,
        Command::CheckCommitMessageEdit { .. } => ResultKind::CommitMessageEditChecked,
        Command::ReadCommitFileEdit { .. } => ResultKind::CommitFileEditLoaded,
        Command::EditCommitMessage { .. } => ResultKind::CommitMessageEdited,
        Command::EditCommitFile { .. } => ResultKind::CommitFileEdited,
        Command::Diff { .. } => ResultKind::Diff,
        Command::WorktreeDiff { .. } => ResultKind::WorktreeDiff,
        Command::FileContents { .. } => ResultKind::FileContents,
        Command::BlameFile { .. } => ResultKind::FileBlame,
        Command::Status { .. } => ResultKind::Status,
        Command::Refs { .. } => ResultKind::Refs,
        Command::Stashes { .. } => ResultKind::Stashes,
        Command::StagePaths { .. } => ResultKind::PathsStaged,
        Command::UnstagePaths { .. } => ResultKind::PathsUnstaged,
        Command::RevertPaths { .. } => ResultKind::PathsReverted,
        Command::AddToGitignore { .. } => ResultKind::GitignoreUpdated,
        Command::Conflicts { .. } => ResultKind::Conflicts,
        Command::ConflictSides { .. } => ResultKind::ConflictSides,
        Command::ResolveConflict { .. } => ResultKind::ConflictResolved,
        Command::ResolveConflictSide { .. } => ResultKind::ConflictSideResolved,
        Command::Remotes { .. } => ResultKind::Remotes,
        Command::RemoteStatus { .. } => ResultKind::RemoteStatus,
        Command::TestRemote { .. } => ResultKind::RemoteTested,
        Command::AddRemote { .. } => ResultKind::RemoteAdded,
        Command::UpdateRemote { .. } => ResultKind::RemoteUpdated,
        Command::RemoveRemote { .. } => ResultKind::RemoteRemoved,
        Command::Submodules { .. } => ResultKind::Submodules,
        Command::Worktrees { .. } => ResultKind::Worktrees,
        Command::UpdateSubmodule { .. } => ResultKind::SubmoduleUpdated,
        Command::SyncSubmodules { .. } => ResultKind::SubmodulesSynced,
        Command::AddSubmodule { .. } => ResultKind::SubmoduleAdded,
        Command::DeinitSubmodule { .. } => ResultKind::SubmoduleDeinitialized,
        Command::SubmoduleLog { .. } => ResultKind::SubmoduleLog,
        Command::AddWorktree { .. } => ResultKind::WorktreeAdded,
        Command::RemoveWorktree { .. } => ResultKind::WorktreeRemoved,
        Command::PruneWorktrees { .. } => ResultKind::WorktreesPruned,
        Command::LockWorktree { .. } => ResultKind::WorktreeLocked,
        Command::UnlockWorktree { .. } => ResultKind::WorktreeUnlocked,
        Command::MoveWorktree { .. } => ResultKind::WorktreeMoved,
        Command::Commit { .. } => ResultKind::CommitCreated,
        Command::Push { .. } => ResultKind::PushCompleted,
        Command::Pull { .. } => ResultKind::PullCompleted,
        Command::Fetch { .. } => ResultKind::FetchCompleted,
        Command::CreateBranch { .. } => ResultKind::BranchCreated,
        Command::CheckoutBranch { .. } => ResultKind::BranchCheckedOut,
        Command::FastForwardBranch { .. } => ResultKind::BranchFastForwarded,
        Command::RenameBranch { .. } => ResultKind::BranchRenamed,
        Command::RenameRemoteBranch { .. } => ResultKind::RemoteBranchRenamed,
        Command::CreateTag { .. } => ResultKind::TagCreated,
        Command::DeleteTag { .. } => ResultKind::TagDeleted,
        Command::StashPush { .. } => ResultKind::StashCreated,
        Command::StashApply { .. } => ResultKind::StashApplied,
        Command::StashPop { .. } => ResultKind::StashPopped,
        Command::StashDrop { .. } => ResultKind::StashDropped,
        Command::MergeBranch { .. } => ResultKind::MergeCompleted,
        Command::Rebase { .. } => ResultKind::RebaseStarted,
        Command::RebasePlan { .. } => ResultKind::RebasePlan,
        Command::ExecuteRebase { .. } => ResultKind::RebaseExecuted,
        Command::ContinueOperation { .. } => ResultKind::OperationContinued,
        Command::SkipOperation { .. } => ResultKind::OperationSkipped,
        Command::DeleteBranch { .. } => ResultKind::BranchDeleted,
        Command::Reset { .. } => ResultKind::ResetCompleted,
        Command::CherryPick { .. } => ResultKind::CherryPickCompleted,
        Command::Revert { .. } => ResultKind::RevertCompleted,
        Command::AbortOperation { .. } => ResultKind::OperationAborted,
        Command::ReadFile { .. } => ResultKind::FileContent,
        Command::WriteFile { .. } => ResultKind::FileSaved,
        Command::ListDirectory { .. } => ResultKind::DirectoryListing,
        Command::CreateFile { .. } => ResultKind::FileCreated,
        Command::RenamePath { .. } => ResultKind::PathRenamed,
        Command::DeletePath { .. } => ResultKind::PathDeleted,
        Command::GetSettings => ResultKind::SettingsLoaded,
        Command::UpdateSettings { .. } => ResultKind::SettingsUpdated,
        Command::ListSkills => ResultKind::Skills,
        Command::GetSkill { .. } => ResultKind::SkillLoaded,
        Command::SaveSkill { .. } | Command::SetSkillEnabled { .. } => ResultKind::SkillSaved,
        Command::DeleteSkill { .. } => ResultKind::SkillDeleted,
        Command::ListSkillRepositories => ResultKind::SkillRepositories,
        Command::InstallSkillRepository { .. } => ResultKind::SkillRepositoryInstalled,
        Command::RebuildSandboxImage { .. } => ResultKind::SandboxImageRebuilt,
        Command::ListSandboxContainers => ResultKind::SandboxContainers,
        Command::StopSandboxContainers { .. } => ResultKind::SandboxContainersStopped,
        Command::ResolveForge { .. } => ResultKind::ForgeResolved,
        Command::ListAiModels { .. } => ResultKind::AiModels,
        Command::TestAi { .. } => ResultKind::AiTested,
        Command::GenerateCommitMessage { .. } => ResultKind::CommitMessage,
        Command::ListSessions { .. } => ResultKind::Sessions,
        Command::ReadSession { .. } => ResultKind::SessionLoaded,
        Command::SaveSession { .. } => ResultKind::SessionSaved,
        Command::DeleteSession { .. } => ResultKind::SessionDeleted,
        Command::ForgeTest { .. } => ResultKind::ForgeTested,
        Command::ListReviewRequests { .. } => ResultKind::ReviewRequests,
        Command::GetReviewChanges { .. } => ResultKind::ReviewChanges,
        Command::CompareChanges { .. } => ResultKind::ReviewChanges,
        Command::EnsureReviewRefs { .. } => ResultKind::ReviewRefsEnsured,
        Command::CheckoutReviewBranch { .. } => ResultKind::ReviewBranchCheckedOut,
        Command::ApproveReview { .. } => ResultKind::ReviewApproved,
        Command::StartReview { .. } => ResultKind::ReviewStarted,
        Command::StartCommitReview { .. } => ResultKind::ReviewStartedWithChanges,
        Command::StartCompareReview { .. } => ResultKind::ReviewStartedWithChanges,
        Command::ReviewStatus { .. } => ResultKind::ReviewStatus,
        Command::ReviewLog { .. } => ResultKind::ReviewLog,
        Command::ExportReviewLog { .. } => ResultKind::ReviewLogExported,
        Command::PauseReview { .. } => ResultKind::ReviewPaused,
        Command::ResumeReview { .. } => ResultKind::ReviewResumed,
        Command::ResumeReviewAtStep { .. } => ResultKind::ReviewResumed,
        Command::CancelReview { .. } => ResultKind::ReviewCancelled,
        Command::ListReviewSessions { .. } => ResultKind::ReviewSessions,
        Command::ListSavedSessions { .. } => ResultKind::SavedSessions,
        Command::DeleteSavedSession { .. } => ResultKind::SavedSessionDeleted,
        Command::LoadReviewSession { .. } => ResultKind::ReviewSessionLoaded,
        Command::SaveReviewSessionComments { .. } => ResultKind::ReviewSessionSaved,
        Command::DeleteReviewSession { .. } => ResultKind::ReviewSessionDeleted,
        Command::PostReviewComments { .. } => ResultKind::ReviewPosted,
        Command::ReviewFileContents { .. } => ResultKind::ReviewFileContents,
        Command::StartAgentJob { .. } => ResultKind::AgentStarted,
        Command::AgentStatus { .. } => ResultKind::AgentStatus,
        Command::AgentLog { .. } => ResultKind::AgentLog,
        Command::ExportAgentLog { .. } => ResultKind::AgentLogExported,
        Command::AgentDiff { .. } => ResultKind::AgentDiff,
        Command::AgentHistory { .. } => ResultKind::AgentHistory,
        Command::SendAgentPrompt { .. } => ResultKind::AgentPromptQueued,
        Command::SetAgentMode { .. } | Command::SetAgentMergeOnFinish { .. } => {
            ResultKind::AgentStatus
        }
        Command::PauseAgent { .. } => ResultKind::AgentPaused,
        Command::ResumeAgent { .. } => ResultKind::AgentResumed,
        Command::AnswerAgentQuestion { .. } => ResultKind::AgentAnswered,
        Command::CancelAgent { .. } => ResultKind::AgentCancelled,
        Command::DiscardAgent { .. } => ResultKind::AgentDiscarded,
        Command::MergeAgentResult { .. } => ResultKind::AgentMerged,
        Command::RebaseAndMergeAgent { .. } => ResultKind::AgentMerged,
        Command::RebaseAgentWorktree { .. } => ResultKind::AgentRebased,
        Command::ContinueAgentRebase { .. } => ResultKind::AgentRebaseFixStarted,
        Command::ListAgentSessions { .. } => ResultKind::AgentSessions,
        Command::StartAudit { .. } => ResultKind::AuditStarted,
        Command::AuditStatus { .. } => ResultKind::AuditStatus,
        Command::AuditLog { .. } => ResultKind::AuditLog,
        Command::ExportAuditLog { .. } => ResultKind::AuditLogExported,
        Command::ExportAuditReport { .. } => ResultKind::AuditReportExported,
        Command::PauseAudit { .. } => ResultKind::AuditPaused,
        Command::ResumeAudit { .. } | Command::ResumeAuditAtStep { .. } => ResultKind::AuditResumed,
        Command::CancelAudit { .. } => ResultKind::AuditCancelled,
        Command::ListAuditSessions { .. } => ResultKind::AuditSessions,
        Command::LoadAuditSession { .. } => ResultKind::AuditSessionLoaded,
        Command::DeleteAuditSession { .. } => ResultKind::AuditSessionDeleted,
        Command::Cancel { .. } => ResultKind::Cancel,
        Command::Activity => ResultKind::Activity,
        Command::Shutdown => ResultKind::Shutdown,
    }
}

#[test]
fn every_command_has_a_result_event() {
    let commands = sample_commands();
    assert_eq!(
        commands.len(),
        CommandKind::ALL.len(),
        "every command variant needs a sample"
    );

    let mut seen_commands = BTreeSet::new();
    let mut seen_results = BTreeSet::new();
    for command in commands {
        let kind = command.kind();
        assert!(seen_commands.insert(kind), "duplicate sample for {kind:?}");
        let result = kind.result_kind();
        assert_eq!(result, expected_result_kind(&command));
        seen_results.insert(result);
    }

    assert_eq!(seen_commands.len(), CommandKind::ALL.len());
    assert_eq!(seen_results.len(), ResultKind::ALL.len());
    assert_eq!(
        seen_results.into_iter().collect::<Vec<_>>(),
        ResultKind::ALL.to_vec()
    );
}
