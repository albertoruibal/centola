use super::*;

use crate::agent::engine::batch::BatchHarness;
use crate::agent::plugins::FunctionPlugins;

pub(super) struct ReviewBatchHarness {
    pub(super) changes: ReviewChanges,
    pub(super) rule: ReviewRule,
    pub(super) batch: Vec<ReviewFile>,
    pub(super) worktree: AgentWorkspace,
    pub(super) batch_index: usize,
    pub(super) batch_total: usize,
    pub(super) system_prompt: std::sync::Mutex<Option<(usize, String)>>,
}

impl ReviewBatchHarness {
    fn fitted_system_prompt(&self, budget: usize) -> String {
        let mut cache = self
            .system_prompt
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((cached_budget, prompt)) = cache.as_ref()
            && *cached_budget == budget
        {
            return prompt.clone();
        }
        let prompt = fit_system_prompt(
            &self.rule,
            &self.changes,
            &self.batch,
            self.batch_index + 1,
            self.batch_total,
            budget,
        );
        *cache = Some((budget, prompt.clone()));
        prompt
    }
}

impl BatchHarness<StoredReviewSession> for ReviewBatchHarness {
    type State = Vec<ReviewComment>;

    fn worktree(&self) -> &AgentWorkspace {
        &self.worktree
    }

    fn tool_result_chars(&self, provider: &StoredProvider) -> usize {
        tool_result_chars_for(provider)
    }

    fn initial_messages(&self, handle: &JobHandle, _provider: &StoredProvider) -> Vec<ChatMessage> {
        let budget = handle.with_record(effective_budget);
        vec![
            ChatMessage::system(self.fitted_system_prompt(budget)),
            ChatMessage {
                role: "user".to_owned(),
                content: format!(
                    "Review the {} changes above. Report each issue by calling add_comment; only comment on the files listed above. When you are done, call finish_batch.",
                    if self.changes.commit.is_some() {
                        "commit"
                    } else if self.changes.compare.is_some() {
                        "branch comparison"
                    } else {
                        "merge request"
                    }
                ),
                tool_call_id: None,
                tool_calls: Vec::new(),
                images: Vec::new(),
            },
        ]
    }

    fn refresh_system_prompt(
        &self,
        _handle: &JobHandle,
        messages: &mut [ChatMessage],
        budget: usize,
    ) {
        let system_budget = system_prompt_budget(messages, budget);
        if let Some(system) = messages.first_mut()
            && system.role == "system"
        {
            system.content = self.fitted_system_prompt(system_budget);
        }
    }

    fn tools(&self) -> Vec<Value> {
        native_tools(self.rule.suggest_changes)
    }

    fn report_tool(&self) -> &'static str {
        "add_comment"
    }

    fn report(&self, handle: &JobHandle, args: &Value, state: &mut Vec<ReviewComment>) -> String {
        handle_add_comment(handle, &self.rule, &self.changes.files, args, state)
    }

    fn duplicate_hint(&self) -> &'static str {
        "\n(hint: this exact tool call already ran and returned the result above. Do not repeat it, and do not call it again with different arguments for the same purpose the earlier call already covered. Use the results you already have, or — when you are done and have reported what you found — call finish_batch to end the batch.)"
    }

    fn nudge_message(
        &self,
        repeated: bool,
        truncated: bool,
        state: &Vec<ReviewComment>,
        _handle: &JobHandle,
        max_tokens: Option<u32>,
    ) -> String {
        if truncated {
            truncated_nudge_message(max_tokens)
        } else {
            nudge_message(repeated, state.len())
        }
    }

    fn round_limit_nudge(&self) -> &'static str {
        ROUND_LIMIT_NUDGE
    }

    fn wrapup_nudge(&self) -> &'static str {
        WRAPUP_NUDGE
    }

    fn prompt_budget(
        &self,
        handle: &JobHandle,
        _provider: &StoredProvider,
        _plugins: &FunctionPlugins,
    ) -> usize {
        handle.with_record(effective_budget)
    }

    fn context_limit_error(
        &self,
        messages: &[ChatMessage],
        budget: usize,
        _tools_tokens: usize,
        plugins: &FunctionPlugins,
    ) -> BackendError {
        BackendError::InvalidInput(format!(
            "review prompt is too large for the model context ({} estimated tokens including the tool schema; message budget {budget}); increase Context (K) or review a smaller change.",
            request_tokens(messages, self.rule.suggest_changes, plugins)
        ))
    }

    fn adapt_context_budget(
        &self,
        handle: &JobHandle,
        provider: &StoredProvider,
        details: crate::ai::ContextOverflowDetails,
        messages: &[ChatMessage],
        attempt: usize,
        _tools_tokens: usize,
        plugins: &FunctionPlugins,
    ) -> bool {
        adapt_context_budget(handle, provider, details, messages, attempt, plugins);
        true
    }

    fn resume_step(&self, step: usize) -> usize {
        step.saturating_sub(1)
    }

    fn has_output(&self, state: &Vec<ReviewComment>, _handle: &JobHandle) -> bool {
        !state.is_empty()
    }
}
