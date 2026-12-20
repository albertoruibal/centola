use crate::config::StoredProvider;

pub const BATCH_BUDGET_FRACTION: f64 = 0.5;
pub const OUTPUT_RESERVE_FRACTION: f64 = 0.25;
pub const SAFETY_MARGIN_TOKENS: usize = 512;
pub const REQUEST_OVERHEAD_TOKENS: usize = 256;
pub const TOOL_RESULT_CONTEXT_FRACTION: f64 = 0.25;
pub const CHARS_PER_TOKEN: f64 = 3.5;
/// Floor for the context-sized tool-result cap used when the model leaves the
/// result limit unlimited.
pub const MIN_TOOL_RESULT_CHARS: usize = 1024;
/// Ceiling for the automatic context-sized tool-result cap so one result does
/// not dominate a large-context prompt.
pub const MAX_AUTO_TOOL_RESULT_CHARS: usize = 32 * 1024;
pub const MAX_NUDGES: u32 = 2;
pub const MAX_CONTEXT_RETRIES: usize = 3;
pub const MAX_STREAM_RETRIES: usize = 3;
pub const STREAM_RETRY_BASE_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

pub fn output_reserve_for(window: usize, provider: &StoredProvider) -> usize {
    if provider.max_tokens > 0 {
        provider.max_tokens as usize
    } else {
        ((window as f64) * OUTPUT_RESERVE_FRACTION).floor() as usize
    }
}

/// Message-token budget for a prompt: the context window minus the output
/// reserve, the serialized tool schema, and the safety margin.
pub fn prompt_budget(window: usize, provider: &StoredProvider, tools_tokens: usize) -> usize {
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
    let context_chars = provider.context_window as f64 * TOOL_RESULT_CONTEXT_FRACTION;
    ((context_chars * CHARS_PER_TOKEN).floor() as usize)
        .clamp(MIN_TOOL_RESULT_CHARS, MAX_AUTO_TOOL_RESULT_CHARS)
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

    #[test]
    fn unlimited_limits_are_the_provider_default() {
        let defaults = StoredProvider::default();
        assert_eq!(defaults.max_tokens, 0);
        assert_eq!(defaults.tool_result_chars, 0);
    }

    #[test]
    fn unlimited_tool_results_fall_back_to_a_context_sized_cap() {
        let mut unlimited = provider(8192, 0, 0);
        assert_eq!(unlimited.max_tokens, 0);
        assert_eq!(
            tool_result_chars_for(&unlimited),
            (8192.0 * TOOL_RESULT_CONTEXT_FRACTION * CHARS_PER_TOKEN) as usize
        );

        unlimited.context_window = 0;
        assert_eq!(tool_result_chars_for(&unlimited), MIN_TOOL_RESULT_CHARS);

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
        assert_eq!(prompt_budget(0, &provider, 300), 1024);
    }
}
