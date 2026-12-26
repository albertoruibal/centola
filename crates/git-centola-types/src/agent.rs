use serde::{Deserialize, Serialize};

/// Context-window occupancy for a model-log status line: the latest model
/// call's input plus output tokens against the model's total context window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u32>,
    pub window: u32,
    #[serde(default)]
    pub estimated: bool,
}

impl ContextUsage {
    pub fn new(window: u32) -> Self {
        Self {
            tokens: None,
            window,
            estimated: false,
        }
    }

    /// Refresh from the newest prompt that reported token usage. Failed
    /// requests without usage leave the previous context reading in place.
    pub fn refresh_from_prompts(&mut self, prompts: &[crate::agent::reviewer::ReviewPromptStep]) {
        let Some(prompt) = prompts
            .iter()
            .rev()
            .find(|prompt| prompt.prompt_tokens.is_some())
        else {
            self.tokens = None;
            self.estimated = false;
            return;
        };
        self.tokens = Some(
            prompt
                .prompt_tokens
                .unwrap_or(0)
                .saturating_add(prompt.completion_tokens.unwrap_or(0)),
        );
        self.estimated = prompt.usage_estimated;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunJobState {
    Running,
    Paused,
    Done,
    Error,
    Cancelled,
}

pub mod auditor;
pub mod coder;
pub mod reviewer;

pub use auditor::*;
pub use coder::*;
pub use reviewer::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::reviewer::ReviewPromptStep;

    fn prompt(
        prompt_tokens: Option<u32>,
        completion_tokens: Option<u32>,
        estimated: bool,
    ) -> ReviewPromptStep {
        ReviewPromptStep {
            batch_index: 1,
            step: 1,
            text: String::new(),
            chars: 0,
            truncated: false,
            duration_ms: 0,
            started_at_ms: 0,
            prompt_tokens,
            completion_tokens,
            usage_estimated: estimated,
            nudges: 0,
            segments: Vec::new(),
            error: None,
        }
    }

    #[test]
    fn context_usage_sums_latest_input_and_output() {
        let mut usage = ContextUsage::new(8192);
        usage.refresh_from_prompts(&[
            prompt(Some(100), Some(20), false),
            prompt(Some(300), Some(40), true),
            prompt(None, None, false),
        ]);
        assert_eq!(usage.tokens, Some(340));
        assert!(usage.estimated);
    }

    #[test]
    fn context_usage_clears_without_reported_tokens() {
        let mut usage = ContextUsage::new(8192);
        usage.refresh_from_prompts(&[prompt(None, None, true)]);
        assert_eq!(usage.tokens, None);
        assert!(!usage.estimated);
    }
}
