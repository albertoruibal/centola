use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};

use tokio_util::sync::CancellationToken;

use git_centola_types::{
    ChangedFile, Commit, CommitDetails, ConflictEntry, ConflictResolution, ConflictSides,
    FileContents, OperationKind, RebaseAction, RebasePlan, RebasePlanItem, RebaseTodoItem, RefInfo,
    RefKind, RemoteInfo, RemoteStatus, RepoStatus, ResetMode, StashEntry, StatusEntry, StatusFile,
    SubmoduleInfo, SubmoduleState, WorktreeInfo,
};

use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked, run_git_with_env};

const COMMIT_FORMAT: &str = "%H%x1f%h%x1f%an%x1f%ae%x1f%aI%x1f%P%x1f%D%x1f%s%x1e";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredRepo {
    pub root: PathBuf,
    pub git_dir: PathBuf,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckoutOutcome {
    pub auto_stashed: bool,
    pub reapply_warning: Option<String>,
}

mod branches;
mod conflicts;
mod discover;
mod gitignore;
mod history;
mod operations;
mod parse;
mod refs;
mod remotes;
mod status;
mod submodules;
#[cfg(test)]
mod tests;
mod working_tree;
mod worktrees;

pub use branches::{
    checkout_branch, cherry_pick, commit, create_branch, create_tag, delete_branch, delete_tag,
    fast_forward_branch, fetch_all, merge_branch, pull, push, rename_branch, rename_remote_branch,
    reset, revert, stash_apply, stash_drop, stash_pop, stash_push,
};
pub use conflicts::{conflict_sides, conflicts, resolve_conflict, resolve_conflict_side};
pub use discover::{discover, init};
pub use gitignore::add_to_gitignore;
pub use history::{
    blame, commit_details, commit_message, diff, file_contents, log, log_page, recent_subjects,
    selected_worktree_diffs, worktree_patch,
};
pub use operations::{
    abort_operation, check_edit_commit_message, continue_operation, edit_commit_file,
    edit_commit_message, execute_rebase, load_rebase_plan, operation_state,
    read_commit_file_for_edit, rebase, skip_operation,
};
pub use parse::{
    parse_hunk_header, parse_log, parse_numstat, parse_refs, parse_remotes, parse_stashes,
    parse_status, parse_submodules, parse_worktrees,
};
pub use refs::{refs, revert_paths, stage_paths, stashes, unstage_paths};
pub use remotes::{add_remote, remote_status, remotes, remove_remote, test_remote, update_remote};
pub use status::{dirty_guard, status, status_with_stats};
pub use submodules::{
    add_submodule, deinit_submodule, submodule_log, submodules, sync_submodules, update_submodule,
};
pub use working_tree::{
    create_entry, current_branch, delete_entry, list_directory, origin_url, read_working_file,
    rename_entry, write_working_file,
};
pub use worktrees::{
    add_worktree, lock_worktree, move_worktree, prune_worktrees, remove_worktree, unlock_worktree,
    worktrees,
};

use history::EMPTY_TREE;
use parse::{
    validate_commit_id, validate_relative_path, validate_relative_paths, validate_revision,
    validate_stash_selector,
};
use refs::has_head;

pub(crate) use history::FULL_DIFF_CONTEXT;
pub(crate) use parse::validate_ref_name;
pub(crate) use working_tree::resolve_repo_path;
