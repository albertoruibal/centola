use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use git_centola_types::{AiModelInfo, CommitRule};

use crate::agent::tools::ToolCall;
use crate::config::StoredProvider;
use crate::error::BackendError;

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(10 * 60);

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

/// Sampling overrides that neutralize repetition-penalty samplers for one
/// request. Review/coder prompts are copy-heavy: paths and identifiers from
/// the prompt are echoed into tool arguments, and penalty samplers mutate
/// those echoes (rev1a27e0fc62e1: `add_comment` paths arrived as
/// `SceApiSrvce`/`sav.en.mcs` garbage and the review stalled with zero
/// comments). Both fields bind per request on llama.cpp servers (verified
/// against the running service, mirroring the quality-eval instrument);
/// `sanitize_samplers` is a per-provider opt-out for providers that reject
/// unknown body fields and for runs that want the server's own defaults.
pub fn sampler_overrides() -> [(&'static str, Value); 2] {
    [
        ("repeat_penalty", Value::from(1.0)),
        ("dry_multiplier", Value::from(0.0)),
    ]
}

/// Applies [`sampler_overrides`] when the provider has not opted out.
pub fn apply_sampler_overrides(provider: &StoredProvider, body: &mut Value) {
    let Some(object) = body.as_object_mut() else {
        return;
    };
    if provider.sanitize_samplers {
        for (key, value) in sampler_overrides() {
            object.insert(key.to_owned(), value);
        }
    }
}

use http::*;
