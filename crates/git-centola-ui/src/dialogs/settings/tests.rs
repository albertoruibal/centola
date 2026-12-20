use super::*;

#[test]
fn builds_a_partial_patch_that_preserves_blank_secrets() {
    let mut dialog = SettingsDialog::default();
    dialog.loaded = true;
    dialog.reviewer_instructions = "review".to_owned();
    dialog.gitlab_token.clear();
    dialog.github_token.clear();
    let patch = dialog.patch();
    assert!(patch.gitlab.as_ref().expect("gitlab").token.is_none());
    assert!(patch.github.as_ref().expect("github").token.is_none());
}

#[test]
fn sends_newly_typed_secrets_once() {
    let mut dialog = SettingsDialog::default();
    dialog.loaded = true;
    dialog.gitlab_token = "glpat".to_owned();
    dialog.github_token = "ghp".to_owned();
    let patch = dialog.patch();
    assert_eq!(
        patch.gitlab.as_ref().expect("gitlab").token.as_deref(),
        Some("glpat")
    );
    assert_eq!(
        patch.github.as_ref().expect("github").token.as_deref(),
        Some("ghp")
    );
}

#[test]
fn provider_drafts_preserve_unlimited_zero_values() {
    let provider = PublicProvider {
        id: "p1".to_owned(),
        name: "Local".to_owned(),
        base_url: "http://localhost".to_owned(),
        has_key: false,
        models: vec![git_centola_types::ProviderModel {
            id: "m".to_owned(),
            context_window: 8192,
            max_tokens: 0,
            tool_result_chars: 0,
        }],
    };
    let mut dialog = SettingsDialog::default();
    dialog.loaded = true;
    dialog.providers = vec![ProviderDraft::from(&provider)];
    let patch = dialog.patch();
    let patch_provider = &patch
        .ai
        .as_ref()
        .expect("ai")
        .providers
        .as_ref()
        .expect("providers")[0];
    let models = patch_provider.models.as_ref().expect("models");
    assert_eq!(models[0].max_tokens, 0);
    assert_eq!(models[0].tool_result_chars, 0);
    assert!(patch_provider.api_key.is_none());
}

#[test]
fn provider_presets_match_known_endpoints() {
    assert_eq!(
        provider_preset_label("https://ollama.com/api"),
        "Ollama Cloud"
    );
    assert_eq!(
        provider_preset_label("https://api.openai.com/v1/"),
        "OpenAI"
    );
    assert_eq!(
        provider_preset_label("https://api.anthropic.com/v1"),
        "Claude (Anthropic)"
    );
    assert_eq!(
        provider_preset_label("https://openrouter.ai/api/v1"),
        "OpenRouter"
    );
    assert_eq!(provider_preset_label("https://example.com/v1"), "Custom");
}

#[test]
fn k_values_round_trip_whole_units() {
    assert_eq!(to_k(8192), 8.0);
    assert_eq!(from_k(8.0, 1024), 8192);
    assert_eq!(from_k(0.0, 2048), 2048);
}

#[test]
fn new_provider_ids_skip_existing_ones() {
    let mut dialog = SettingsDialog::default();
    dialog.providers.push(ProviderDraft {
        id: "p1".to_owned(),
        ..ProviderDraft::default()
    });
    dialog.providers.push(ProviderDraft {
        id: "p2".to_owned(),
        ..ProviderDraft::default()
    });
    assert_eq!(new_provider_id(&dialog.providers), "p3");
}

#[test]
fn forge_tested_status_names_the_forge() {
    let mut dialog = SettingsDialog::default();
    dialog.testing_forge = Some(ForgeKind::GitHub);
    dialog.set_forge_tested("octocat".to_owned());
    assert_eq!(dialog.status, "GitHub OK as octocat.");
    assert!(dialog.testing_forge.is_none());
}

#[test]
fn sandbox_rebuild_status_clears_the_pending_flag() {
    let mut dialog = SettingsDialog::default();
    dialog.rebuilding_sandbox = true;
    dialog.set_sandbox_rebuilt("centola-coder-build:abc".to_owned());
    assert!(!dialog.rebuilding_sandbox);
    assert!(dialog.status.contains("centola-coder-build:abc"));

    dialog.rebuilding_sandbox = true;
    dialog.fail_sandbox_rebuild("build failed".to_owned());
    assert!(!dialog.rebuilding_sandbox);
    assert!(dialog.status.contains("build failed"));
}

#[test]
fn suggestion_setting_round_trips_through_the_patch() {
    let mut dialog = SettingsDialog::default();
    dialog.loaded = true;
    dialog.reviewer_suggest_changes = true;
    let patch = dialog.patch();
    assert_eq!(
        patch.review.as_ref().expect("review").suggest_changes,
        Some(true)
    );
}
