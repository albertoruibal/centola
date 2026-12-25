use super::*;

/// Context window assumed when the endpoint does not report one.
pub(super) const DEFAULT_CONTEXT_WINDOW: u32 = 8192;
/// Limit filled in when a model stops being unlimited and has none yet.
pub(super) const MAX_TOKENS_SEED: u32 = 8 * 1024;
pub(super) const TOOL_RESULT_CHARS_SEED: u32 = 4 * 1024;

#[derive(Debug, Clone)]
pub struct ModelDraft {
    pub id: String,
    pub context_window: u32,
    pub max_tokens: u32,
    pub unlimited_tokens: bool,
    pub tool_result_chars: u32,
    pub unlimited_chars: bool,
}

impl From<&ProviderModel> for ModelDraft {
    fn from(model: &ProviderModel) -> Self {
        Self {
            id: model.id.clone(),
            context_window: model.context_window,
            max_tokens: model.max_tokens,
            unlimited_tokens: model.max_tokens == 0,
            tool_result_chars: model.tool_result_chars,
            unlimited_chars: model.tool_result_chars == 0,
        }
    }
}

/// A model listed by the endpoint starts unlimited unless the endpoint reports
/// an output cap for it.
impl From<&AiModelInfo> for ModelDraft {
    fn from(model: &AiModelInfo) -> Self {
        let mut draft = Self {
            id: model.id.clone(),
            ..Self::default()
        };
        draft.adopt_reported(model);
        draft
    }
}

impl Default for ModelDraft {
    fn default() -> Self {
        Self {
            id: String::new(),
            context_window: DEFAULT_CONTEXT_WINDOW,
            // New models start unlimited: the endpoint decides the reply length
            // and tool results fall back to a context-sized cap.
            max_tokens: 0,
            unlimited_tokens: true,
            tool_result_chars: 0,
            unlimited_chars: true,
        }
    }
}

impl ModelDraft {
    /// Adopt the context window and, when the endpoint reports one, the output
    /// limit of a listed model. Anything the endpoint stays silent about keeps
    /// its current value, and a reported zero stays unlimited.
    pub(super) fn adopt_reported(&mut self, model: &AiModelInfo) {
        if let Some(context) = model.context_window.filter(|value| *value > 0) {
            self.context_window = context;
        }
        if let Some(max_tokens) = model.max_tokens.filter(|value| *value > 0) {
            self.max_tokens = max_tokens;
            self.unlimited_tokens = false;
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProviderDraft {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub models: Vec<ModelDraft>,
    pub new_key: String,
    pub has_key: bool,
}

impl From<&PublicProvider> for ProviderDraft {
    fn from(provider: &PublicProvider) -> Self {
        Self {
            id: provider.id.clone(),
            name: provider.name.clone(),
            base_url: provider.base_url.clone(),
            models: provider.models.iter().map(ModelDraft::from).collect(),
            new_key: String::new(),
            has_key: provider.has_key,
        }
    }
}

impl Default for ProviderDraft {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "New provider".to_owned(),
            base_url: "http://localhost:11434/v1".to_owned(),
            models: vec![ModelDraft::default()],
            new_key: String::new(),
            has_key: false,
        }
    }
}

impl ProviderDraft {
    /// Add a model listed by the endpoint, or refresh the matching row with
    /// what the endpoint reports about it.
    pub(super) fn adopt_endpoint_model(&mut self, model: &AiModelInfo) {
        if let Some(existing) = self.models.iter_mut().find(|draft| draft.id == model.id) {
            existing.adopt_reported(model);
        } else {
            self.models.push(ModelDraft::from(model));
        }
    }
}

pub(super) const PROVIDER_PRESETS: &[(&str, &str)] = &[
    ("Ollama Cloud", "https://ollama.com/api"),
    ("Ollama (local)", "http://localhost:11434/v1"),
    ("OpenAI", "https://api.openai.com/v1"),
    ("Claude (Anthropic)", "https://api.anthropic.com/v1"),
    ("OpenRouter", "https://openrouter.ai/api/v1"),
];

pub(super) fn provider_preset_label(base_url: &str) -> &'static str {
    let trimmed = base_url.trim_end_matches('/');
    PROVIDER_PRESETS
        .iter()
        .find(|(_, url)| *url == trimmed)
        .map(|(label, _)| *label)
        .unwrap_or("Custom")
}

/// Format a stored token/char count as a K input value (e.g. 8192 → 8).
pub(super) fn to_k(value: u32) -> f64 {
    (value as f64 / K * 10.0).round() / 10.0
}

/// Parse a K input value back to a stored count (rounding to whole units).
pub(super) fn from_k(value: f64, fallback: u32) -> u32 {
    if value.is_finite() && value > 0.0 {
        (value * K).round().clamp(1.0, u32::MAX as f64) as u32
    } else {
        fallback
    }
}

/// One per-model limit row: a K field plus an "Unlimited" toggle. Unlimited is
/// stored as `0`; the field shows `seed` while disabled so turning the toggle
/// off starts from a workable value.
pub(super) fn limit_row(
    ui: &mut egui::Ui,
    label: &str,
    unlimited: &mut bool,
    value: &mut u32,
    seed: u32,
    min_k: f64,
) {
    field_row(ui, label, |ui| {
        let mut k = to_k(if *value == 0 { seed } else { *value });
        if ui.checkbox(unlimited, "Unlimited").changed() && !*unlimited && *value == 0 {
            *value = seed;
        }
        if ui
            .add_enabled(
                !*unlimited,
                egui::DragValue::new(&mut k)
                    .range(min_k..=4_000_000.0)
                    .speed(0.1)
                    .suffix(" K"),
            )
            .changed()
        {
            *value = from_k(k, seed);
        }
    });
}

pub(super) fn new_provider_id(existing: &[ProviderDraft]) -> String {
    git_centola_types::settings::next_provider_id(
        existing.iter().map(|provider| provider.id.as_str()),
    )
}

pub(super) fn hint(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).small().weak()).wrap());
}

/// A form row with the label pinned left and the field flush to the right edge.
/// Widgets are added in the nested right-to-left layout, so pass composite
/// fields in reverse visual order.
pub(super) fn field_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
}

/// A boolean row with the label pinned left and the check flush to the right edge.
pub(super) fn toggle_row(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    toggle_row_inner(ui, label, value, true);
}

/// Like [`toggle_row`] but without the Centola icon.
pub(super) fn toggle_row_plain(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    toggle_row_inner(ui, label, value, false);
}

/// Like [`toggle_row_plain`] but the check and label are disabled when
/// `enabled` is false. Returns the checkbox response for hover text.
pub(super) fn toggle_row_plain_enabled(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut bool,
    enabled: bool,
) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| toggle_row_inner(ui, label, value, false))
        .inner
}

fn toggle_row_inner(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut bool,
    show_icon: bool,
) -> egui::Response {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        if show_icon {
            ui.add(egui::WidgetAtom::new(crate::icons::agent_icon(16.0)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.checkbox(value, "").labelled_by(label.id)
        })
        .inner
    })
    .inner
}
