use crate::ai::ContextOverflowDetails;
use crate::config::StoredProvider;

pub const BATCH_BUDGET_FRACTION: f64 = 0.5;
pub const OUTPUT_RESERVE_FRACTION: f64 = 0.25;
pub const SAFETY_MARGIN_TOKENS: usize = 512;
pub const REQUEST_OVERHEAD_TOKENS: usize = 256;
pub const TOOL_RESULT_CONTEXT_FRACTION: f64 = 0.15;
pub const CHARS_PER_TOKEN: f64 = 3.5;
/// Context window assumed when a provider has none configured (matching the
/// settings dialog default), so unset local models are not limited to the
/// 1024-token floor.
pub const DEFAULT_CONTEXT_WINDOW: usize = 8192;
/// Floor for the context-sized tool-result cap used when the model leaves the
/// result limit unlimited.
pub const MIN_TOOL_RESULT_CHARS: usize = 1024;
/// Ceiling for the automatic context-sized tool-result cap so one result does
/// not dominate a large-context prompt.
pub const MAX_AUTO_TOOL_RESULT_CHARS: usize = 16 * 1024;
pub const MAX_NUDGES: u32 = 2;
pub const MAX_CONTEXT_RETRIES: usize = 3;
pub const MAX_STREAM_RETRIES: usize = 3;
pub const STREAM_RETRY_BASE_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// Resolve a configured context window, falling back to the default when the
/// provider has not reported or configured one.
pub fn resolve_context_window(window: usize) -> usize {
    if window == 0 {
        DEFAULT_CONTEXT_WINDOW
    } else {
        window
    }
}

pub fn effective_context_window(provider: &StoredProvider) -> usize {
    resolve_context_window(provider.context_window as usize)
}

/// The resolved context window as recorded on a job for status display.
pub fn provider_context_window(provider: &StoredProvider) -> u32 {
    effective_context_window(provider).min(u32::MAX as usize) as u32
}

pub fn output_reserve_for(window: usize, provider: &StoredProvider) -> usize {
    let window = resolve_context_window(window);
    if provider.max_tokens > 0 {
        provider.max_tokens as usize
    } else {
        ((window as f64) * OUTPUT_RESERVE_FRACTION).floor() as usize
    }
}

/// Message-token budget for a prompt: the context window minus the output
/// reserve, the serialized tool schema, and the safety margin.
pub fn prompt_budget(window: usize, provider: &StoredProvider, tools_tokens: usize) -> usize {
    let window = resolve_context_window(window);
    let output_reserve = output_reserve_for(window, provider);
    window
        .saturating_sub(output_reserve)
        .saturating_sub(tools_tokens)
        .saturating_sub(SAFETY_MARGIN_TOKENS)
        .max(1024)
}

/// Character cap for one tool result fed back to the model. A configured limit
/// wins; an unlimited model (`0`, the default) still gets a context-sized cap so
/// a single result cannot crowd the conversation out of the window.
pub fn tool_result_chars_for(provider: &StoredProvider) -> usize {
    if provider.tool_result_chars > 0 {
        return provider.tool_result_chars as usize;
    }
    let context_chars = effective_context_window(provider) as f64 * TOOL_RESULT_CONTEXT_FRACTION;
    ((context_chars * CHARS_PER_TOKEN).floor() as usize)
        .clamp(MIN_TOOL_RESULT_CHARS, MAX_AUTO_TOOL_RESULT_CHARS)
}

/// Remaining per-message budget for the system prompt after accounting for the
/// rest of the conversation.
pub fn system_prompt_budget(messages: &[crate::agent::tools::ChatMessage], budget: usize) -> usize {
    let non_system = messages
        .iter()
        .filter(|message| message.role != "system")
        .map(crate::agent::tools::message_tokens)
        .sum::<usize>();
    budget.saturating_sub(non_system).max(512)
}

/// Shrink a persisted message budget (and record observed token-estimation
/// drift) after a context-overflow error. The fallback scale applies when the
/// provider did not report a context size or prompt-token count.
///
/// `estimated_tokens` is the message-only estimate; the tool schema and request
/// overhead are added here because provider prompt-token counts include them.
#[allow(clippy::too_many_arguments)]
pub fn adjust_budget_for_overflow(
    current_budget: usize,
    current_drift: f64,
    provider: &StoredProvider,
    details: ContextOverflowDetails,
    estimated_tokens: usize,
    attempt: usize,
    tools_tokens: usize,
    fallback_scale: f64,
) -> (usize, f64) {
    let estimate = estimated_tokens
        .saturating_add(tools_tokens)
        .saturating_add(REQUEST_OVERHEAD_TOKENS)
        .max(1) as f64;
    let mut drift = current_drift;
    if let Some(prompt_tokens) = details.prompt_tokens
        && prompt_tokens > 0
    {
        let observed = f64::from(prompt_tokens) / estimate;
        if observed.is_finite() && observed > drift {
            drift = observed.clamp(1.0, crate::agent::tools::MAX_TOKEN_DRIFT);
        }
    }
    let mut budget = current_budget;
    if let Some(context_size) = details.context_size
        && context_size > 0
    {
        let context_size = context_size as usize;
        let output_reserve = output_reserve_for(context_size, provider);
        let next = prompt_budget(context_size, provider, tools_tokens);
        budget = budget.min(next);
        if let Some(prompt_tokens) = details.prompt_tokens
            && prompt_tokens > 0
        {
            let target = context_size
                .saturating_sub(output_reserve)
                .saturating_sub(SAFETY_MARGIN_TOKENS)
                .max(1024);
            let scale = (target as f64 / f64::from(prompt_tokens)).clamp(0.05, 0.95);
            budget = ((budget as f64) * scale).floor().max(1024.0) as usize;
        }
    } else {
        budget = ((budget as f64) * fallback_scale).floor().max(1024.0) as usize;
    }
    if attempt > 0 {
        budget = ((budget as f64) * 0.85).floor() as usize;
        budget = budget.max(1024);
    }
    (budget, drift)
}

pub fn apply_overflow_budget(
    budget: usize,
    token_drift: f64,
    provider: &StoredProvider,
    details: ContextOverflowDetails,
    messages: &[crate::agent::tools::ChatMessage],
    attempt: usize,
    tools_tokens: usize,
) -> (usize, f64) {
    let estimate = crate::agent::tools::messages_tokens(messages).max(1);
    let (next_budget, drift) = adjust_budget_for_overflow(
        budget,
        token_drift,
        provider,
        details,
        estimate,
        attempt,
        tools_tokens,
        0.5,
    );
    let drift = if drift.is_finite() && drift > token_drift {
        drift.min(crate::agent::tools::MAX_TOKEN_DRIFT)
    } else {
        token_drift
    };
    (next_budget, drift)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(context_window: u32, max_tokens: u32, chars: u32) -> StoredProvider {
        StoredProvider {
            context_window,
            max_tokens,
            tool_result_chars: chars,
            ..StoredProvider::default()
        }
    }

    fn overflow(prompt_tokens: Option<u32>, context_size: Option<u32>) -> ContextOverflowDetails {
        ContextOverflowDetails {
            status: 400,
            prompt_tokens,
            context_size,
        }
    }

    #[test]
    fn unlimited_limits_are_the_provider_default() {
        let defaults = StoredProvider::default();
        assert_eq!(defaults.max_tokens, 0);
        assert_eq!(defaults.tool_result_chars, 0);
    }

    #[test]
    fn unset_context_uses_the_shared_default_window() {
        let unset = provider(0, 0, 0);
        assert_eq!(effective_context_window(&unset), DEFAULT_CONTEXT_WINDOW);
        assert_eq!(
            provider_context_window(&unset),
            DEFAULT_CONTEXT_WINDOW as u32
        );
        assert_eq!(
            tool_result_chars_for(&unset),
            (DEFAULT_CONTEXT_WINDOW as f64 * TOOL_RESULT_CONTEXT_FRACTION * CHARS_PER_TOKEN)
                as usize
        );
        assert_eq!(
            prompt_budget(0, &unset, 300),
            DEFAULT_CONTEXT_WINDOW - 2048 - 300 - 512
        );
        assert_eq!(output_reserve_for(0, &unset), 2048);
    }

    #[test]
    fn unlimited_tool_results_fall_back_to_a_context_sized_cap() {
        let mut unlimited = provider(8192, 0, 0);
        assert_eq!(unlimited.max_tokens, 0);
        assert_eq!(
            tool_result_chars_for(&unlimited),
            (8192.0 * TOOL_RESULT_CONTEXT_FRACTION * CHARS_PER_TOKEN) as usize
        );

        unlimited.context_window = 128;
        assert_eq!(tool_result_chars_for(&unlimited), MIN_TOOL_RESULT_CHARS);

        unlimited.context_window = 16_384;
        assert_eq!(
            tool_result_chars_for(&unlimited),
            (16_384.0 * TOOL_RESULT_CONTEXT_FRACTION * CHARS_PER_TOKEN) as usize
        );

        unlimited.context_window = 32_768;
        assert_eq!(
            tool_result_chars_for(&unlimited),
            MAX_AUTO_TOOL_RESULT_CHARS
        );

        unlimited.context_window = 1_000_000;
        assert_eq!(
            tool_result_chars_for(&unlimited),
            MAX_AUTO_TOOL_RESULT_CHARS
        );

        let configured = provider(8192, 0, 4096);
        assert_eq!(tool_result_chars_for(&configured), 4096);
    }

    #[test]
    fn unlimited_output_reserves_a_quarter_of_the_window() {
        assert_eq!(output_reserve_for(8192, &provider(8192, 0, 0)), 2048);
        assert_eq!(output_reserve_for(8192, &provider(8192, 1024, 0)), 1024);
    }

    #[test]
    fn prompt_budget_subtracts_the_tool_schema_and_safety_margin() {
        let provider = provider(8192, 1024, 0);
        assert_eq!(prompt_budget(8192, &provider, 300), 8192 - 1024 - 300 - 512);
        assert_eq!(
            prompt_budget(0, &provider, 300),
            DEFAULT_CONTEXT_WINDOW - 1024 - 300 - 512
        );
    }

    #[test]
    fn overflow_uses_reported_context_and_prompt_tokens() {
        let provider = provider(8192, 512, 0);
        let (budget, drift) = adjust_budget_for_overflow(
            6000,
            1.0,
            &provider,
            overflow(Some(9000), Some(8192)),
            5000,
            0,
            1000,
            0.7,
        );
        let estimate = 5000 + 1000 + REQUEST_OVERHEAD_TOKENS;
        assert_eq!(
            drift,
            (9000.0 / estimate as f64).clamp(1.0, crate::agent::tools::MAX_TOKEN_DRIFT)
        );
        let ceiling = 8192 - 512 - 1000 - SAFETY_MARGIN_TOKENS;
        let target = 8192 - 512 - SAFETY_MARGIN_TOKENS;
        let scale = (target as f64 / 9000.0).clamp(0.05, 0.95);
        let expected = ((6000usize.min(ceiling) as f64 * scale).floor() as usize).max(1024);
        assert_eq!(budget, expected);
    }

    #[test]
    fn overflow_drift_accounts_for_tool_schema_overhead() {
        let provider = provider(8192, 512, 0);
        let (_, drift) = adjust_budget_for_overflow(
            6000,
            1.0,
            &provider,
            overflow(Some(4000), Some(8192)),
            3500,
            0,
            2000,
            0.7,
        );
        assert_eq!(drift, 1.0);
    }

    #[test]
    fn overflow_without_details_uses_the_requested_fallback() {
        let provider = provider(8192, 0, 0);
        let (budget, drift) =
            adjust_budget_for_overflow(4000, 1.0, &provider, overflow(None, None), 1000, 0, 0, 0.5);
        assert_eq!((budget, drift), (2000, 1.0));

        let (retry, _) =
            adjust_budget_for_overflow(4000, 1.0, &provider, overflow(None, None), 1000, 1, 0, 0.5);
        assert_eq!(retry, 1700);
    }
}
