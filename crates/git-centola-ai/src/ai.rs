use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use git_centola_types::{AiModelInfo, CommitRule};

use crate::config::StoredProvider;
use crate::error::BackendError;
use git_centola_core::protocol::ToolCall;

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(not(test))]
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(60 * 60);
#[cfg(test)]
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(2);

fn completion_timeout_error(reason: &str) -> ChatError {
    BackendError::Upstream(format!(
        "AI request timed out after {}s ({reason})",
        COMPLETION_TIMEOUT.as_secs()
    ))
    .into()
}

mod anthropic;
mod commit;
mod completion;
mod http;
mod models;
mod provider_test;
#[cfg(test)]
mod tests;

pub use commit::{chat_completion_text, generate_commit_message};
pub use completion::{
    ChatError, CompletionResult, CompletionUsage, ContextOverflowDetails, chat_completion,
};
pub use models::list_provider_models;
pub use provider_test::test_provider;

use http::*;
