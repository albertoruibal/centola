use std::collections::HashMap;
use std::time::Duration;

use reqwest::Method;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use git_centola_types::{
    DiffRefs, ForgeKind, ReviewChanges, ReviewComment, ReviewFile, ReviewRequest,
};

use crate::config::Settings;
use crate::error::BackendError;
use crate::exec::{run_git, run_git_checked};
use crate::forge::{hidden_head_ref, project_from_remote};
use crate::repo::validate_ref_name;

mod account;
mod approvals;
mod comments;
mod http;
mod mapping;
mod refs;
mod requests;
#[cfg(test)]
mod tests;

pub use account::ForgeAccount;
pub use approvals::approve;
pub use comments::post_comment;
pub use refs::{checkout_branch, ensure_refs, has_commit};
pub use requests::{get_changes, list_requests, test};

use account::*;
use approvals::*;
use http::*;
use mapping::*;
