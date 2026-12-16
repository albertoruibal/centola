use super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_ai(
        &mut self,
        ui: &mut egui::Ui,
        actions: &mut Vec<DialogAction>,
    ) {
        hint(
            ui,
            "AI providers connect the assistant to an OpenAI-compatible endpoint. API keys are \
             stored locally in a 0600 config file and never shown again once saved.",
        );
        ui.add_space(4.0);
        if ui.button("Add provider").clicked() {
            let id = new_provider_id(&self.providers);
            self.providers.push(ProviderDraft {
                id: id.clone(),
                ..ProviderDraft::default()
            });
            if self.active_provider.is_none() {
                self.active_provider = Some(id);
            }
        }
        if self.providers.is_empty() {
            ui.weak("No providers yet. Add one to get started.");
        }

        let mut remove = None;
        let mut retrieve: Option<String> = None;
        let mut test: Option<String> = None;
        let models = std::mem::take(&mut self.models);
        let models_for = self.models_for.clone();
        let mut active = self.active_provider.clone();
        for (index, provider) in self.providers.iter_mut().enumerate() {
            let provider_id = provider.id.clone();
            let provider_models =
                (models_for.as_deref() == Some(provider_id.as_str())).then_some(models.as_slice());
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .radio(active.as_deref() == Some(provider_id.as_str()), "")
                        .on_hover_text("Use this provider")
                        .clicked()
                    {
                        active = Some(provider_id.clone());
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut provider.name)
                            .hint_text("Name")
                            .desired_width(FIELD_WIDTH),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Remove").clicked() {
                            remove = Some(index);
                        }
                        if ui.small_button("Test").clicked() {
                            test = Some(provider_id.clone());
                        }
                        if ui.small_button("Retrieve").clicked() {
                            retrieve = Some(provider_id.clone());
                        }
                    });
                });
                ui.spacing_mut().indent = 32.0;
                ui.indent(("provider-fields", provider_id.as_str()), |ui| {
                    field_row(ui, "Model", |ui| {
                        if let Some(models) = provider_models {
                            egui::ComboBox::from_id_salt(("provider-model", provider_id.as_str()))
                                .selected_text("Retrieved")
                                .show_ui(ui, |ui| {
                                    for model in models {
                                        let selected = provider.model == model.id;
                                        if ui.selectable_label(selected, &model.id).clicked() {
                                            provider.model = model.id.clone();
                                            if let Some(context) =
                                                model.context_window.filter(|value| *value > 0)
                                            {
                                                provider.context_window = context;
                                            }
                                            if let Some(max_tokens) =
                                                model.max_tokens.filter(|value| *value > 0)
                                            {
                                                provider.max_tokens = max_tokens;
                                                provider.unlimited_tokens = false;
                                            }
                                        }
                                    }
                                });
                        }
                        ui.add(
                            egui::TextEdit::singleline(&mut provider.model)
                                .hint_text("Model (e.g. qwen2.5-coder:7b)")
                                .desired_width(FIELD_WIDTH),
                        );
                    });
                    field_row(ui, "Base URL", |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut provider.base_url)
                                .hint_text("Base URL (…/v1)")
                                .desired_width(FIELD_WIDTH),
                        );
                    });
                    field_row(ui, "API key", |ui| {
                        let hint_text = if provider.has_key {
                            "Token saved — leave blank to keep"
                        } else {
                            "API token (optional for local models)"
                        };
                        ui.add(
                            egui::TextEdit::singleline(&mut provider.new_key)
                                .password(true)
                                .hint_text(hint_text)
                                .desired_width(FIELD_WIDTH),
                        );
                    });
                    field_row(ui, "Context (K)", |ui| {
                        let mut context_k = to_k(provider.context_window);
                        if ui
                            .add(
                                egui::DragValue::new(&mut context_k)
                                    .range(0.5..=4_000_000.0)
                                    .speed(0.1)
                                    .suffix(" K"),
                            )
                            .changed()
                        {
                            provider.context_window = from_k(context_k, provider.context_window);
                        }
                    });
                    field_row(ui, "Max tokens (K)", |ui| {
                        let mut max_k = to_k(if provider.max_tokens == 0 {
                            1024
                        } else {
                            provider.max_tokens
                        });
                        if ui
                            .checkbox(&mut provider.unlimited_tokens, "Unlimited")
                            .changed()
                            && !provider.unlimited_tokens
                            && provider.max_tokens == 0
                        {
                            provider.max_tokens = 1024;
                        }
                        if ui
                            .add_enabled(
                                !provider.unlimited_tokens,
                                egui::DragValue::new(&mut max_k)
                                    .range(0.1..=4_000_000.0)
                                    .speed(0.1)
                                    .suffix(" K"),
                            )
                            .changed()
                        {
                            provider.max_tokens = from_k(max_k, 1024);
                        }
                    });
                    field_row(ui, "Result chars (K)", |ui| {
                        let mut chars_k = to_k(if provider.tool_result_chars == 0 {
                            2048
                        } else {
                            provider.tool_result_chars
                        });
                        if ui
                            .checkbox(&mut provider.unlimited_chars, "Unlimited")
                            .changed()
                            && !provider.unlimited_chars
                            && provider.tool_result_chars == 0
                        {
                            provider.tool_result_chars = 2048;
                        }
                        if ui
                            .add_enabled(
                                !provider.unlimited_chars,
                                egui::DragValue::new(&mut chars_k)
                                    .range(0.2..=4_000_000.0)
                                    .speed(0.1)
                                    .suffix(" K"),
                            )
                            .changed()
                        {
                            provider.tool_result_chars = from_k(chars_k, 2048);
                        }
                    });
                    toggle_row_plain(
                        ui,
                        "Neutralize repetition samplers",
                        &mut provider.sanitize_samplers,
                    );
                });
            });
        }
        self.models = models;
        self.active_provider = active;

        if let Some(index) = remove {
            let removed = self.providers.remove(index);
            if self.active_provider.as_deref() == Some(removed.id.as_str()) {
                self.active_provider = self.providers.first().map(|provider| provider.id.clone());
            }
        }
        if let Some(provider_id) = test {
            actions.push(DialogAction::UpdateSettings {
                patch: self.patch(),
            });
            actions.push(DialogAction::TestAi {
                provider_id: Some(provider_id),
            });
        }
        if let Some(provider_id) = retrieve {
            self.pending_models_for = Some(provider_id.clone());
            self.status = "Retrieving models…".to_owned();
            actions.push(DialogAction::UpdateSettings {
                patch: self.patch(),
            });
            actions.push(DialogAction::LoadAiModels {
                provider_id: Some(provider_id),
            });
        }

        hint(
            ui,
            "An OpenAI-compatible endpoint (llama.cpp, Ollama, LM Studio, vLLM, …). The model must \
             support native function calling (tools / tool_calls). Use Retrieve to list the \
             endpoint's models: the API-reported context window and max tokens are filled in \
             automatically.",
        );
        hint(
            ui,
            "Context (K) must match what your server is actually running (llama.cpp --ctx-size); \
             bigger than the server causes failed reviews, smaller just splits the diff into more \
             batches. Max tokens (K) caps each AI reply including any reasoning — 8 K is a \
             sensible default; Unlimited (0) lets a looping model run until the whole context is \
             filled, which is how reviews stall. Result \
             chars (K) limits how much of each tool output (file reads, git log) reaches the \
             model — 4 K is a good trade-off; Unlimited is capped at a quarter of the context.",
        );
        hint(
            ui,
            "Neutralize repetition samplers sends repeat_penalty 1.0 and dry_multiplier 0.0 with \
             every request so the server's anti-repetition samplers cannot mangle copied file \
             paths in tool calls (seen as reviews where every comment was rejected because the \
             path came out scrambled). Turn off only if your provider rejects the extra fields.",
        );
    }
}
