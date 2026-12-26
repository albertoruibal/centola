use super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_ai(
        &mut self,
        ui: &mut egui::Ui,
        actions: &mut Vec<DialogAction>,
    ) {
        hint(
            ui,
            "AI providers connect the assistant to an OpenAI-compatible or Anthropic endpoint. Each provider \
             can have several configured models. API keys are stored locally in a 0600 config \
             file and never shown again once saved.",
        );
        ui.add_space(4.0);
        if ui.button("Add provider").clicked() {
            let id = new_provider_id(&self.providers);
            self.providers.push(ProviderDraft {
                id: id.clone(),
                ..ProviderDraft::default()
            });
        }
        if self.providers.is_empty() {
            ui.weak("No providers yet. Add one to get started.");
        }

        let mut remove = None;
        let mut retrieve: Option<String> = None;
        let mut test: Option<String> = None;
        let models = std::mem::take(&mut self.models);
        let models_for = self.models_for.clone();
        let mut preferred = self.preferred_model.clone();
        for (index, provider) in self.providers.iter_mut().enumerate() {
            let provider_id = provider.id.clone();
            let provider_models =
                (models_for.as_deref() == Some(provider_id.as_str())).then_some(models.as_slice());
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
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
                    field_row(ui, "Endpoint", |ui| {
                        egui::ComboBox::from_id_salt(("provider-preset", provider_id.as_str()))
                            .selected_text(provider_preset_label(&provider.base_url))
                            .width(FIELD_WIDTH)
                            .show_ui(ui, |ui| {
                                for (label, url) in PROVIDER_PRESETS {
                                    let selected = provider.base_url.trim_end_matches('/') == *url;
                                    if ui.selectable_label(selected, *label).clicked() {
                                        provider.base_url = (*url).to_owned();
                                    }
                                }
                            });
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
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Models");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Add model").clicked() {
                                provider.models.push(ModelDraft::default());
                            }
                            if let Some(retrieved) = provider_models {
                                egui::ComboBox::from_id_salt((
                                    "provider-retrieved-model",
                                    provider_id.as_str(),
                                ))
                                .selected_text("Add from endpoint")
                                .show_ui(ui, |ui| {
                                    for model in retrieved {
                                        if ui.selectable_label(false, &model.id).clicked() {
                                            provider.adopt_endpoint_model(model);
                                        }
                                    }
                                });
                            }
                        });
                    });
                    ui.indent(("provider-models", provider_id.as_str()), |ui| {
                        let mut remove_model = None;
                        for (model_index, model) in provider.models.iter_mut().enumerate() {
                            let model_ref = ModelRef {
                                provider_id: provider_id.clone(),
                                model_id: model.id.clone(),
                            };
                            let was_preferred = preferred.as_ref() == Some(&model_ref);
                            ui.horizontal(|ui| {
                                let old_id = model.id.clone();
                                let response = ui.add(
                                    egui::TextEdit::singleline(&mut model.id)
                                        .hint_text("Model (e.g. qwen2.5-coder:7b)")
                                        .desired_width(FIELD_WIDTH),
                                );
                                if response.changed() {
                                    let old_ref = ModelRef {
                                        provider_id: provider_id.clone(),
                                        model_id: old_id,
                                    };
                                    if preferred.as_ref() == Some(&old_ref) || was_preferred {
                                        preferred = Some(ModelRef {
                                            provider_id: provider_id.clone(),
                                            model_id: model.id.clone(),
                                        });
                                    }
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Remove").clicked() {
                                            remove_model = Some(model_index);
                                        }
                                    },
                                );
                            });
                            let current_ref = ModelRef {
                                provider_id: provider_id.clone(),
                                model_id: model.id.clone(),
                            };
                            ui.indent(("model-fields", provider_id.as_str(), model_index), |ui| {
                                field_row(ui, "Default", |ui| {
                                    let mut is_default = preferred.as_ref() == Some(&current_ref);
                                    if ui
                                        .checkbox(&mut is_default, "")
                                        .on_hover_text("Use as the preferred model")
                                        .changed()
                                        && is_default
                                    {
                                        preferred = Some(current_ref.clone());
                                    }
                                });
                                field_row(ui, "Context (K)", |ui| {
                                    let mut context_k = to_k(model.context_window);
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut context_k)
                                                .range(0.5..=4_000_000.0)
                                                .speed(0.1)
                                                .suffix(" K"),
                                        )
                                        .changed()
                                    {
                                        model.context_window =
                                            from_k(context_k, model.context_window);
                                    }
                                });
                                limit_row(
                                    ui,
                                    "Max tokens (K)",
                                    &mut model.unlimited_tokens,
                                    &mut model.max_tokens,
                                    MAX_TOKENS_SEED,
                                    0.1,
                                );
                                limit_row(
                                    ui,
                                    "Result chars (K)",
                                    &mut model.unlimited_chars,
                                    &mut model.tool_result_chars,
                                    TOOL_RESULT_CHARS_SEED,
                                    0.2,
                                );
                                ui.add_space(2.0);
                            });
                        }
                        if let Some(model_index) = remove_model {
                            provider.models.remove(model_index);
                        }
                        if provider.models.is_empty() {
                            ui.weak("No models configured. Add one or retrieve from the endpoint.");
                        }
                    });
                });
            });
        }
        self.models = models;
        if let Some(index) = remove {
            self.providers.remove(index);
        }
        let preferred_valid = preferred.as_ref().is_some_and(|reference| {
            self.providers.iter().any(|provider| {
                provider.id == reference.provider_id
                    && provider
                        .models
                        .iter()
                        .any(|model| model.id == reference.model_id && !model.id.trim().is_empty())
            })
        });
        if !preferred_valid {
            preferred = self.providers.iter().find_map(|provider| {
                provider
                    .models
                    .iter()
                    .find(|model| !model.id.trim().is_empty())
                    .map(|model| ModelRef {
                        provider_id: provider.id.clone(),
                        model_id: model.id.clone(),
                    })
            });
        }
        self.preferred_model = preferred;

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
            "Pick an endpoint preset or enter any OpenAI-compatible, Claude, or Ollama URL \
             (llama.cpp, LM Studio, vLLM, …). The model must support native function calling \
             (tools / tool_calls). Use Retrieve to list the endpoint's models and add them to this \
             provider: the API-reported context window and max tokens are filled in automatically.",
        );
        hint(
            ui,
            "Context (K) must match what your server is actually running for each model \
             (llama.cpp --ctx-size); bigger than the server causes failed reviews, smaller just \
             splits the diff into more batches. Max tokens (K) is unlimited by default and leaves \
             the reply length to the endpoint; set a limit only to stop a looping model from \
             filling the whole context, which is how reviews stall. Result chars (K) is also \
             unlimited by default, where a single tool output (file reads, git log) is capped at a \
             quarter of the context instead of a fixed size.",
        );
        hint(
            ui,
            "The preferred model (Default checkbox) is the default used by every agent and AI action; \
             each agent's first prompt can pick another configured model.",
        );
    }
}
