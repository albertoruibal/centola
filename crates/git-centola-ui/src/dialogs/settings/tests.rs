use super::*;

#[test]
fn coder_instruction_file_setting_loads_renders_and_patches() {
    use egui_kittest::{Harness, kittest::Queryable};

    let settings = git_centola_backend::Settings::default();
    assert!(settings.agent.include_instructions);
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.load(settings.public());
    assert!(dialog.coder_include_instructions);
    let agent = dialog.patch().agent.clone().expect("agent patch");
    assert_eq!(agent.include_instructions, Some(true));
    assert!(
        dialog
            .patch()
            .reviewer
            .as_ref()
            .is_some_and(|agent| agent.include_instructions.is_none())
    );
    assert!(
        dialog
            .patch()
            .auditor
            .as_ref()
            .is_some_and(|agent| agent.include_instructions.is_none())
    );

    dialog.tab = Some(SettingsTab::Coder);
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();
    assert!(
        harness
            .query_by_label("Include repository instruction files")
            .is_some()
    );
    harness
        .get_by_label("Include repository instruction files")
        .click();
    harness.run();
    assert!(!harness.state().0.coder_include_instructions);
    assert_eq!(
        harness
            .state()
            .0
            .patch()
            .agent
            .as_ref()
            .and_then(|agent| agent.include_instructions),
        Some(false)
    );
}

#[test]
fn coder_context_budget_percent_is_part_of_the_coder_patch() {
    let mut dialog = SettingsDialog::default();
    dialog.loaded = true;
    dialog.coder_context_budget_percent = 75;
    let patch = dialog.patch();
    assert_eq!(
        patch
            .agent
            .as_ref()
            .and_then(|agent| agent.context_budget_percent),
        Some(75)
    );
    assert!(
        patch
            .reviewer
            .as_ref()
            .is_some_and(|agent| agent.context_budget_percent.is_none())
    );
}

#[test]
fn coder_vnc_setting_loads_renders_and_patches() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut settings = git_centola_backend::Settings::default();
    settings.agent.vnc_enabled = true;
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.load(settings.public());
    assert!(dialog.coder_vnc_enabled);
    assert_eq!(
        dialog
            .patch()
            .agent
            .as_ref()
            .and_then(|agent| agent.vnc_enabled),
        Some(true)
    );

    dialog.tab = Some(SettingsTab::Coder);
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();
    assert!(harness.query_by_label("Enable VNC viewer tab").is_some());
    harness.get_by_label("Enable VNC viewer tab").click();
    harness.run();
    assert!(!harness.state().0.coder_vnc_enabled);
    assert_eq!(
        harness
            .state()
            .0
            .patch()
            .agent
            .as_ref()
            .and_then(|agent| agent.vnc_enabled),
        Some(false)
    );
    // The reviewer and auditor patches leave the VNC field untouched.
    assert!(
        harness
            .state()
            .0
            .patch()
            .reviewer
            .as_ref()
            .is_some_and(|agent| agent.vnc_enabled.is_none())
    );
}

#[test]
fn coder_web_setting_loads_validates_renders_and_patches() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut settings = git_centola_backend::Settings::default();
    settings.agent.web_enabled = true;
    settings.agent.web_bind_ip = "0.0.0.0".parse().expect("ip");
    settings.agent.web_port = 9090;
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.load(settings.public());
    assert!(dialog.coder_web_enabled);
    assert_eq!(dialog.coder_web_bind_ip, "0.0.0.0");
    assert_eq!(dialog.coder_web_port, 9090);
    assert!(dialog.coder_web_input_valid());
    let agent = dialog.patch().agent.clone().expect("agent patch");
    assert_eq!(agent.web_enabled, Some(true));
    assert_eq!(agent.web_bind_ip, Some("0.0.0.0".parse().expect("ip")));
    assert_eq!(agent.web_port, Some(9090));
    assert_eq!(agent.web_token, None, "a blank field keeps the saved token");
    assert!(!dialog.coder_web_has_token);

    dialog.coder_web_token = "  manual-token  ".to_owned();
    let agent = dialog.patch().agent.clone().expect("agent patch");
    assert_eq!(agent.web_token.as_deref(), Some("manual-token"));
    dialog.coder_web_token.clear();

    settings.agent.web_token = "stored-token".to_owned();
    dialog.load(settings.public());
    assert!(dialog.coder_web_has_token);
    assert!(dialog.coder_web_token.is_empty());
    assert_eq!(
        dialog
            .patch()
            .agent
            .as_ref()
            .and_then(|agent| agent.web_token.clone()),
        None
    );
    assert!(
        dialog
            .patch()
            .reviewer
            .as_ref()
            .is_some_and(|agent| agent.web_enabled.is_none() && agent.web_port.is_none())
    );

    dialog.coder_web_bind_ip = "not-an-ip".to_owned();
    assert!(!dialog.coder_web_input_valid());
    assert!(
        dialog
            .patch()
            .agent
            .as_ref()
            .is_some_and(|agent| agent.web_bind_ip.is_none())
    );

    dialog.coder_web_bind_ip = "127.0.0.1".to_owned();
    dialog.coder_web_url = "http://127.0.0.1:9090?token=abc".to_owned();
    dialog.coder_web_runtime_status = "Web interface is running".to_owned();
    dialog.tab = Some(SettingsTab::Coder);
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();
    assert!(harness.query_by_label("Enable web interface").is_some());
    assert!(harness.query_by_label("Bind IP").is_some());
    assert!(harness.query_by_label("Port").is_some());
    assert!(harness.query_by_label("Access token").is_some());
    assert!(harness.query_by_label("Regenerate token").is_some());
    harness.get_by_label("Enable web interface").click();
    harness.run();
    assert!(!harness.state().0.coder_web_enabled);
    assert_eq!(
        harness
            .state()
            .0
            .patch()
            .agent
            .as_ref()
            .and_then(|agent| agent.web_enabled),
        Some(false)
    );
}

#[test]
fn regenerate_token_button_asks_the_app_for_a_new_token() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut dialog = SettingsDialog::default();
    dialog.loaded = true;
    dialog.coder_web_enabled = true;
    dialog.coder_web_bind_ip = "127.0.0.1".to_owned();
    dialog.tab = Some(SettingsTab::Coder);
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.0.show_coder(ui, &mut state.1);
            },
            (dialog, Vec::new()),
        );
    harness.run();
    harness.get_by_label("Regenerate token").click();
    harness.run();
    assert!(
        harness
            .state()
            .1
            .iter()
            .any(|action| matches!(action, DialogAction::RegenerateWebToken)),
        "regenerating asks the app for a fresh token"
    );
}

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
fn firecrawl_patch_preserves_blank_key_and_sends_new_one() {
    let mut dialog = SettingsDialog::default();
    dialog.loaded = true;
    dialog.firecrawl_enabled = true;
    dialog.firecrawl_url = "https://api.firecrawl.dev/".to_owned();
    dialog.firecrawl_api_key.clear();
    let patch = dialog.patch();
    let firecrawl = patch
        .function_plugins
        .as_ref()
        .expect("plugins")
        .firecrawl
        .as_ref()
        .expect("firecrawl");
    assert_eq!(firecrawl.enabled, Some(true));
    assert_eq!(firecrawl.url.as_deref(), Some("https://api.firecrawl.dev/"));
    assert!(firecrawl.api_key.is_none());

    dialog.firecrawl_api_key = "fc-secret".to_owned();
    let patch = dialog.patch();
    let firecrawl = patch
        .function_plugins
        .as_ref()
        .expect("plugins")
        .firecrawl
        .as_ref()
        .expect("firecrawl");
    assert_eq!(firecrawl.api_key.as_deref(), Some("fc-secret"));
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
fn new_model_drafts_start_unlimited() {
    let draft = ModelDraft::default();
    assert!(draft.unlimited_tokens);
    assert!(draft.unlimited_chars);
    assert_eq!(draft.max_tokens, 0);
    assert_eq!(draft.tool_result_chars, 0);
}

#[test]
fn endpoint_models_without_a_reported_limit_stay_unlimited() {
    let draft = ModelDraft::from(&AiModelInfo {
        id: "llama3".to_owned(),
        context_window: Some(16384),
        max_tokens: None,
    });
    assert_eq!(draft.context_window, 16384);
    assert_eq!(draft.max_tokens, 0);
    assert!(draft.unlimited_tokens);

    // A model with no metadata at all falls back to the default context.
    let bare = ModelDraft::from(&AiModelInfo {
        id: "mystery".to_owned(),
        context_window: None,
        max_tokens: Some(0),
    });
    assert_eq!(bare.context_window, DEFAULT_CONTEXT_WINDOW);
    assert!(bare.unlimited_tokens);
}

#[test]
fn endpoint_models_with_a_reported_limit_become_limited() {
    let mut draft = ModelDraft::from(&AiModelInfo {
        id: "claude".to_owned(),
        context_window: None,
        max_tokens: Some(8192),
    });
    assert_eq!(draft.max_tokens, 8192);
    assert!(!draft.unlimited_tokens);
    // Endpoints never report a result-chars cap, so it stays unlimited.
    assert_eq!(draft.tool_result_chars, 0);
    assert!(draft.unlimited_chars);

    // Re-adding a model the user already limited keeps their value when the
    // endpoint stays silent.
    draft.context_window = 4096;
    draft.adopt_reported(&AiModelInfo {
        id: "claude".to_owned(),
        context_window: None,
        max_tokens: None,
    });
    assert_eq!(draft.context_window, 4096);
    assert_eq!(draft.max_tokens, 8192);
    assert!(!draft.unlimited_tokens);
}

#[test]
fn adding_an_endpoint_model_twice_refreshes_instead_of_duplicating() {
    let mut provider = ProviderDraft {
        models: Vec::new(),
        ..ProviderDraft::default()
    };
    provider.adopt_endpoint_model(&AiModelInfo {
        id: "qwen".to_owned(),
        context_window: Some(32768),
        max_tokens: None,
    });
    assert_eq!(provider.models.len(), 1);
    assert!(provider.models[0].unlimited_tokens);

    provider.adopt_endpoint_model(&AiModelInfo {
        id: "qwen".to_owned(),
        context_window: Some(65536),
        max_tokens: Some(4096),
    });
    assert_eq!(provider.models.len(), 1);
    assert_eq!(provider.models[0].context_window, 65_536);
    assert_eq!(provider.models[0].max_tokens, 4096);
    assert!(!provider.models[0].unlimited_tokens);
}

#[test]
fn saved_limits_survive_the_draft_round_trip() {
    let limited = ProviderModel {
        id: "m".to_owned(),
        context_window: 8192,
        max_tokens: 2048,
        tool_result_chars: 4096,
    };
    let draft = ModelDraft::from(&limited);
    assert!(!draft.unlimited_tokens);
    assert!(!draft.unlimited_chars);
    assert_eq!(draft.max_tokens, 2048);
    assert_eq!(draft.tool_result_chars, 4096);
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
fn sandbox_settings_page_does_not_list_containers() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut dialog = SettingsDialog::default();
    dialog.load(git_centola_backend::Settings::default().public());
    let mut harness = Harness::builder()
        .with_size([600.0, 1400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<crate::dialogs::DialogAction>)| {
                state.0.show_sandbox(ui, &mut state.1);
            },
            (dialog, Vec::new()),
        );
    harness.run_steps(1);
    for label in [
        "Sandbox containers",
        "Reload",
        "Stop inactive",
        "Remove inactive",
    ] {
        assert!(
            harness.query_by_label(label).is_none(),
            "sandbox containers moved out of settings: {label}"
        );
    }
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

#[test]
fn ignore_globs_round_trip_through_the_patch() {
    let mut settings = git_centola_backend::Settings::default();
    settings.ignore_globs = vec!["**/dist/**".to_owned(), "**/*.lock".to_owned()];
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    assert_eq!(dialog.ignore_globs, "**/dist/**\n**/*.lock");
    assert_eq!(
        dialog.patch().ignore_globs,
        Some(vec!["**/dist/**".to_owned(), "**/*.lock".to_owned()])
    );

    dialog.ignore_globs = "  src/gen/** \n\n**/*.min.js\n".to_owned();
    assert_eq!(
        dialog.patch().ignore_globs,
        Some(vec!["src/gen/**".to_owned(), "**/*.min.js".to_owned()])
    );
}

#[test]
fn loads_and_patches_the_agent_finish_sound_setting() {
    let mut settings = git_centola_backend::Settings::default();
    settings.ui.agent_finish_sound = true;
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    assert!(dialog.agent_finish_sound);
    assert_eq!(
        dialog.patch().ui.and_then(|ui| ui.agent_finish_sound),
        Some(true)
    );

    dialog.agent_finish_sound = false;
    assert_eq!(
        dialog.patch().ui.and_then(|ui| ui.agent_finish_sound),
        Some(false)
    );
}

#[test]
fn agent_finish_sound_is_only_shown_when_ai_is_enabled() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut dialog = SettingsDialog::default();
    dialog.loaded = true;
    dialog.ai_enabled = false;
    let mut harness = Harness::builder()
        .with_size([600.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| dialog.show_general(ui),
            dialog,
        );
    harness.run_steps(1);
    assert!(
        harness
            .query_by_label("Play a sound when an AI agent finishes")
            .is_none()
    );

    harness.state_mut().ai_enabled = true;
    harness.run_steps(1);
    assert!(
        harness
            .query_by_label("Play a sound when an AI agent finishes")
            .is_some()
    );
}

#[test]
fn shell_timeout_converts_between_seconds_and_milliseconds() {
    assert_eq!(timeout_seconds_from_ms(120_000), 120);
    assert_eq!(timeout_ms_from_seconds(120), 120_000);
    assert_eq!(timeout_seconds_from_ms(3_600), 4);
    assert_eq!(timeout_seconds_from_ms(0), 1);
    assert_eq!(timeout_ms_from_seconds(1), 1_000);
}

#[test]
fn loading_and_saving_shell_timeout_preserves_milliseconds() {
    let mut settings = git_centola_backend::Settings::default();
    settings.exec_timeout_ms = 120_000;
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    assert_eq!(dialog.exec_timeout_ms, 120_000);
    assert_eq!(dialog.patch().exec_timeout_ms, Some(120_000));
}

#[test]
fn very_short_shell_timeout_shows_a_warning() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut settings = git_centola_backend::Settings::default();
    settings.exec_timeout_ms = 4_000;
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    let mut harness = Harness::builder()
        .with_size([600.0, 1400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<crate::dialogs::DialogAction>)| {
                state.0.show_sandbox(ui, &mut state.1);
            },
            (dialog, Vec::new()),
        );
    harness.run_steps(1);
    assert!(
        harness
            .query_by_label_contains("Very short shell timeouts")
            .is_some()
    );
}

#[test]
fn rendering_sandbox_settings_does_not_clamp_the_shell_timeout() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut settings = git_centola_backend::Settings::default();
    settings.exec_timeout_ms = 120_000;
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    let mut harness = Harness::builder()
        .with_size([600.0, 1400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<crate::dialogs::DialogAction>)| {
                state.0.show_sandbox(ui, &mut state.1);
            },
            (dialog, Vec::new()),
        );
    harness.run_steps(1);
    assert_eq!(harness.state().0.exec_timeout_ms, 120_000);
    assert_eq!(harness.state().0.patch().exec_timeout_ms, Some(120_000));
    assert_eq!(
        harness.state().0.sandbox_memory_mb,
        git_centola_types::DEFAULT_SANDBOX_MEMORY_MB
    );
    assert_eq!(
        harness.state().0.patch().sandbox_memory_mb,
        Some(git_centola_types::DEFAULT_SANDBOX_MEMORY_MB)
    );
    assert_eq!(
        harness.state().0.sandbox_cpus,
        git_centola_types::DEFAULT_SANDBOX_CPUS
    );
    assert_eq!(
        harness.state().0.patch().sandbox_cpus,
        Some(git_centola_types::DEFAULT_SANDBOX_CPUS)
    );
    assert_eq!(
        harness.state().0.sandbox_tmpfs_mb,
        git_centola_types::DEFAULT_SANDBOX_TMPFS_MB
    );
    assert_eq!(
        harness.state().0.patch().sandbox_tmpfs_mb,
        Some(git_centola_types::DEFAULT_SANDBOX_TMPFS_MB)
    );
    assert_eq!(
        harness.state().0.sandbox_gpu,
        git_centola_backend::Settings::default().sandbox_gpu
    );
    assert_eq!(
        harness.state().0.patch().sandbox_gpu,
        Some(git_centola_backend::Settings::default().sandbox_gpu)
    );
    assert!(
        harness
            .query_by_label("Share the GPU with the container")
            .is_some(),
        "sandbox GPU toggle must be visible"
    );
    assert!(
        harness.query_by_label("Memory limit (MB)").is_some(),
        "sandbox memory field must be visible"
    );
    assert!(
        harness.query_by_label("CPU limit").is_some(),
        "sandbox CPU field must be visible"
    );
    assert!(
        harness.query_by_label("/tmp size (MB)").is_some(),
        "sandbox /tmp size field must be visible"
    );
    assert_eq!(
        harness.state().0.sandbox_display,
        git_centola_types::DEFAULT_SANDBOX_DISPLAY
    );
    assert_eq!(
        harness.state().0.patch().sandbox_display.as_deref(),
        Some(git_centola_types::DEFAULT_SANDBOX_DISPLAY)
    );
    assert!(
        harness.query_by_label("X11 display resolution").is_some(),
        "sandbox display resolution field must be visible"
    );
}

#[test]
fn loads_and_patches_the_sandbox_memory_setting() {
    let mut settings = git_centola_backend::Settings::default();
    settings.sandbox_memory_mb = 8192;
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    assert_eq!(dialog.sandbox_memory_mb, 8192);
    assert_eq!(dialog.patch().sandbox_memory_mb, Some(8192));

    dialog.sandbox_memory_mb = 6144;
    assert_eq!(dialog.patch().sandbox_memory_mb, Some(6144));
}

#[test]
fn loads_and_patches_the_sandbox_cpu_setting() {
    let mut settings = git_centola_backend::Settings::default();
    settings.sandbox_cpus = 8;
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    assert_eq!(dialog.sandbox_cpus, 8);
    assert_eq!(dialog.patch().sandbox_cpus, Some(8));

    dialog.sandbox_cpus = 4;
    assert_eq!(dialog.patch().sandbox_cpus, Some(4));
}

#[test]
fn loads_and_patches_the_sandbox_tmpfs_setting() {
    let mut settings = git_centola_backend::Settings::default();
    settings.sandbox_tmpfs_mb = 1024;
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    assert_eq!(dialog.sandbox_tmpfs_mb, 1024);
    assert_eq!(dialog.patch().sandbox_tmpfs_mb, Some(1024));

    dialog.sandbox_tmpfs_mb = 256;
    assert_eq!(dialog.patch().sandbox_tmpfs_mb, Some(256));
}

#[test]
fn loads_and_patches_the_sandbox_gpu_setting() {
    let mut settings = git_centola_backend::Settings::default();
    settings.sandbox_gpu = true;
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    assert!(dialog.sandbox_gpu);
    assert_eq!(dialog.patch().sandbox_gpu, Some(true));

    dialog.sandbox_gpu = false;
    assert_eq!(dialog.patch().sandbox_gpu, Some(false));
}

#[test]
fn loads_validates_and_patches_the_sandbox_display_setting() {
    let mut settings = git_centola_backend::Settings::default();
    settings.sandbox_display = "1280x720".to_owned();
    let mut dialog = SettingsDialog::default();
    dialog.load(settings.public());
    assert_eq!(dialog.sandbox_display, "1280x720");
    assert_eq!(dialog.patch().sandbox_display.as_deref(), Some("1280x720"));
    assert!(dialog.sandbox_display_valid());

    dialog.sandbox_display = "not-a-resolution".to_owned();
    assert!(!dialog.sandbox_display_valid());
    // Parsing failures fall back to the 1920x1080 default when saved.
    assert_eq!(
        dialog.patch().sandbox_display.as_deref(),
        Some(git_centola_types::DEFAULT_SANDBOX_DISPLAY)
    );

    dialog.sandbox_display = "2560x1440".to_owned();
    assert!(dialog.sandbox_display_valid());
    assert_eq!(dialog.patch().sandbox_display.as_deref(), Some("2560x1440"));
}

#[test]
fn plugins_tab_shows_skills_and_firecrawl_controls() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.tab = Some(SettingsTab::Plugins);
    dialog.skills_enabled = true;
    dialog.skills_allow_editing = true;
    let mut harness = Harness::builder()
        .with_size([900.0, 1200.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();
    for label in [
        "Enable skills for the agents",
        "Allow agents to edit skills",
        "Enable Firecrawl LLM functions",
    ] {
        assert!(
            harness.query_by_label(label).is_some(),
            "missing Plugins control: {label}"
        );
    }
    for label in [
        "New skill",
        "Download skill sets",
        "Reload",
        "Code review",
        "View / Edit",
        "Remove",
    ] {
        assert!(
            harness.query_by_label(label).is_none(),
            "Plugins should not show skill management control: {label}"
        );
    }
    let checkbox = harness
        .get_by_role_and_label(
            egui::accesskit::Role::CheckBox,
            "Allow agents to edit skills",
        )
        .rect();
    let label = harness
        .get_by_role_and_label(egui::accesskit::Role::Label, "Allow agents to edit skills")
        .rect();
    assert!(
        checkbox.left() >= label.right() - 1.0,
        "the edit-skills checkbox should sit to the right of its label: checkbox={checkbox:?} label={label:?}"
    );
}

#[test]
fn plugins_tab_firecrawl_save_preserves_blank_key() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.tab = Some(SettingsTab::Plugins);
    dialog.firecrawl_has_api_key = true;
    dialog.firecrawl_url = "https://api.firecrawl.dev/".to_owned();
    dialog.firecrawl_api_key.clear();
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();
    // Only part of the Plugins tab fits in the dialog body, so scroll the
    // control into view before clicking it.
    harness
        .get_by_label("Enable Firecrawl LLM functions")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Enable Firecrawl LLM functions")
        .click();
    harness.run();
    assert!(harness.state().0.firecrawl_enabled);
    harness.get_by_label("Save").click();
    harness.run();

    let patch = harness
        .state()
        .1
        .iter()
        .find_map(|action| match action {
            DialogAction::UpdateSettings { patch } => Some(patch.clone()),
            _ => None,
        })
        .expect("settings patch");
    let firecrawl = patch
        .function_plugins
        .as_ref()
        .and_then(|plugins| plugins.firecrawl.as_ref())
        .expect("firecrawl patch");
    assert_eq!(firecrawl.enabled, Some(true));
    assert_eq!(firecrawl.url.as_deref(), Some("https://api.firecrawl.dev/"));
    assert!(firecrawl.api_key.is_none());
}

#[test]
fn browser_plugin_defaults_off_and_patches_through_settings() {
    let settings = git_centola_backend::Settings::default();
    assert!(!settings.function_plugins.browser.enabled);
    assert!(!settings.public().function_plugins.browser.enabled);

    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.load(settings.public());
    assert!(!dialog.browser_enabled);
    dialog.browser_enabled = true;
    let browser = dialog
        .patch()
        .function_plugins
        .and_then(|plugins| plugins.browser)
        .expect("browser patch");
    assert_eq!(browser.enabled, Some(true));
}

#[test]
fn settings_dialog_loads_skills_plugin_switches_from_public_settings() {
    let mut settings = git_centola_backend::Settings::default();
    settings.skills.enabled = true;
    settings.skills.allow_editing = true;
    settings.function_plugins.ask_user.enabled = false;
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.load(settings.public());
    assert!(dialog.skills_enabled);
    assert!(dialog.skills_allow_editing);
    assert!(!dialog.ask_user_enabled);
}

#[test]
fn ask_user_plugin_defaults_on_and_patches_through_settings() {
    let settings = git_centola_backend::Settings::default();
    assert!(settings.function_plugins.ask_user.enabled);
    assert!(settings.public().function_plugins.ask_user.enabled);

    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.load(settings.public());
    assert!(dialog.ask_user_enabled);
    dialog.ask_user_enabled = false;
    let ask_user = dialog
        .patch()
        .function_plugins
        .and_then(|plugins| plugins.ask_user)
        .expect("ask_user patch");
    assert_eq!(ask_user.enabled, Some(false));
}

#[test]
fn plugins_tab_shows_a_separate_block_per_plugin() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.tab = Some(SettingsTab::Plugins);
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();
    for label in [
        "Firecrawl",
        "Browser",
        "Skills",
        "Ask the user",
        "Enable Firecrawl LLM functions",
        "Enable browser tool",
        "Enable skills for the agents",
        "Enable ask_user for the coder",
    ] {
        assert!(
            harness.query_by_label(label).is_some(),
            "missing Plugins control: {label}"
        );
    }
    // The ask_user block sits below the fold of the scrolled body, so the
    // toggle is exercised through the patch round-trip test above; here we only
    // assert each plugin renders its own block and switch.
    for title in ["Skills", "Firecrawl", "Ask the user", "Browser"] {
        assert!(
            harness
                .query_by_role_and_label(egui::accesskit::Role::CheckBox, title)
                .is_none(),
            "{title} is a block heading, not a toggle"
        );
    }
}

#[test]
fn plugins_tab_places_skills_above_firecrawl() {
    use egui_kittest::{Harness, kittest::Queryable};

    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.tab = Some(SettingsTab::Plugins);
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();
    let skills_top = harness.get_by_label("Skills").rect().top();
    let firecrawl_top = harness.get_by_label("Firecrawl").rect().top();
    let ask_user_top = harness.get_by_label("Ask the user").rect().top();
    let browser_top = harness.get_by_label("Browser").rect().top();
    assert!(
        skills_top < ask_user_top && ask_user_top < browser_top && browser_top < firecrawl_top,
        "expected Skills above Ask the user above Browser above Firecrawl, got {skills_top} / \
         {ask_user_top} / {browser_top} / {firecrawl_top}"
    );
}
