use std::sync::Mutex;

use git_centola_types::{ReviewOutputKind, ReviewOutputSegment};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::LockExt;
use crate::agent::engine::budget::STREAM_RETRY_BASE_DELAY;
use crate::agent::engine::run::push_segment;
use crate::agent::tools::ChatMessage;
use crate::ai::{ChatError, CompletionResult, chat_completion};
use crate::config::StoredProvider;
use crate::engine::loop_utils::to_wire;
use crate::error::BackendError;

pub(crate) struct CompletionCall {
    pub(crate) result: CompletionResult,
    pub(crate) segments: Vec<ReviewOutputSegment>,
}

pub(crate) struct CompletionFailure {
    pub(crate) error: ChatError,
    pub(crate) segments: Vec<ReviewOutputSegment>,
}

/// Build one OpenAI-compatible chat request, including streaming options when
/// requested and the provider's output limit when configured.
pub(crate) fn chat_request(
    provider: &StoredProvider,
    messages: &[ChatMessage],
    tools: &[Value],
    limit_ask: bool,
    streaming: bool,
) -> Value {
    let mut request = json!({
        "model": provider.model,
        "messages": messages.iter().map(to_wire).collect::<Vec<_>>(),
        "tools": tools,
        "tool_choice": if limit_ask { "required" } else { "auto" },
    });
    if streaming {
        request["stream"] = json!(true);
        request["stream_options"] = json!({ "include_usage": true });
    }
    if provider.max_tokens > 0 {
        request["max_tokens"] = json!(provider.max_tokens);
    }
    request
}

/// Run one model call, collecting streamed content/reasoning segments and
/// falling back to the non-streamed result when the provider sent no deltas.
pub(crate) async fn complete_once(
    provider: &StoredProvider,
    api_key: &str,
    request: &Value,
    cancel: &CancellationToken,
) -> Result<CompletionCall, CompletionFailure> {
    let segments = Mutex::new(Vec::new());
    let response = {
        let mut content = |chunk: &str| {
            push_segment(
                &mut segments.lock_or_recover(),
                ReviewOutputKind::Content,
                chunk,
            );
        };
        let mut reasoning = |chunk: &str| {
            push_segment(
                &mut segments.lock_or_recover(),
                ReviewOutputKind::Reasoning,
                chunk,
            );
        };
        chat_completion(
            provider,
            api_key,
            request,
            cancel,
            &mut content,
            &mut reasoning,
        )
        .await
    };
    let mut segments = std::mem::take(&mut *segments.lock_or_recover());
    let result = match response {
        Ok(result) => result,
        Err(error) => return Err(CompletionFailure { error, segments }),
    };
    if segments.is_empty() {
        push_segment(
            &mut segments,
            ReviewOutputKind::Reasoning,
            &result.reasoning,
        );
        push_segment(&mut segments, ReviewOutputKind::Content, &result.content);
    }
    Ok(CompletionCall { result, segments })
}

/// Sleep before retrying a transient transport failure, aborting immediately
/// with `Cancelled` when the run is cancelled.
pub(crate) async fn wait_transient_retry(
    cancel: &CancellationToken,
    retry_index: usize,
) -> Result<(), BackendError> {
    let factor = 1u32 << retry_index.min(4);
    let delay = STREAM_RETRY_BASE_DELAY * factor;
    let interrupted = tokio::select! {
        () = cancel.cancelled() => true,
        () = tokio::time::sleep(delay) => false,
    };
    if interrupted {
        Err(BackendError::Cancelled)
    } else {
        Ok(())
    }
}
