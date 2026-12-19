use crate::config::StoredProvider;

pub const BATCH_BUDGET_FRACTION: f64 = 0.5;
pub const OUTPUT_RESERVE_FRACTION: f64 = 0.25;
pub const SAFETY_MARGIN_TOKENS: usize = 512;
pub const REQUEST_OVERHEAD_TOKENS: usize = 256;
pub const TOOL_RESULT_CONTEXT_FRACTION: f64 = 0.25;
pub const CHARS_PER_TOKEN: f64 = 3.5;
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
