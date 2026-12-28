use super::*;

#[test]
fn settings_save_emits_a_patch_and_keeps_the_dialog_open() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    harness.get_by_label("Save").click();
    harness.run();

    assert!(harness.state().0.open);
    assert!(matches!(
        harness.state().1.as_slice(),
        [DialogAction::UpdateSettings { .. }]
    ));
}

#[test]
fn settings_save_stays_enabled_when_firecrawl_needs_setup() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.firecrawl_enabled = true;
    dialog.docker_network = false;
    dialog.firecrawl_api_key.clear();
    dialog.dockerfile = "FROM custom-image\n".to_owned();
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    harness.get_by_label("Save").click();
    harness.run();

    let [DialogAction::UpdateSettings { patch }] = harness.state().1.as_slice() else {
        panic!("expected one settings patch");
    };
    assert_eq!(patch.dockerfile.as_deref(), Some("FROM custom-image\n"));
    assert_eq!(
        patch
            .function_plugins
            .as_ref()
            .and_then(|plugins| plugins.firecrawl.as_ref())
            .and_then(|firecrawl| firecrawl.enabled),
        Some(true)
    );
}

#[test]
fn settings_toggle_hides_ai_tabs_and_disables_ai() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut (SettingsDialog, Vec<DialogAction>)| {
                state.1.extend(state.0.show(ui.ctx()));
            },
            (dialog, Vec::new()),
        );
    harness.run();

    assert!(harness.query_by_label("AI providers").is_some());
    harness.get_by_label("Enable AI features").click();
    harness.run();

    assert!(harness.query_by_label("AI providers").is_none());
    assert!(harness.query_by_label("AI reviewer").is_none());
    assert!(harness.query_by_label("AI commit").is_none());
    assert!(
        harness.query_by_label("Plugins").is_some(),
        "Plugins tab stays available when AI is disabled"
    );

    harness.get_by_label("Save").click();
    harness.run();

    let [DialogAction::UpdateSettings { patch }] = harness.state().1.as_slice() else {
        panic!("expected one settings patch");
    };
    assert_eq!(patch.ai.as_ref().and_then(|ai| ai.enabled), Some(false));
}

#[test]
fn settings_dialog_keeps_its_footer_at_the_bottom_right_across_tabs() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let area = |harness: &Harness<'_, SettingsDialog>| {
        harness
            .ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("settings-dialog")))
            .expect("settings dialog area")
    };
    let first = area(&harness);
    for tab in [
        "General",
        "Theme",
        "Git hosting",
        "AI providers",
        "AI reviewer",
        "AI commit",
    ] {
        harness.get_by_label(tab).click();
        harness.run();

        assert_eq!(area(&harness), first);
        let save = harness.get_by_label("Save").rect();
        assert!((first.right() - save.right()).abs() <= 24.0);
        assert!((first.bottom() - save.bottom()).abs() <= 24.0);
    }
}

#[test]
fn settings_status_sits_at_the_bottom_left_of_the_buttons() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.status = "Saved.".to_owned();
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let status = harness.get_by_label("Saved.").rect();
    let save = harness.get_by_label("Save").rect();
    assert!(
        status.right() < save.left(),
        "status is not left of the buttons: status={status:?} save={save:?}"
    );
    assert!(
        (status.center().y - save.center().y).abs() <= 8.0,
        "status is not on the button row: status={status:?} save={save:?}"
    );
}

#[test]
fn commit_status_sits_at_the_bottom_left_of_the_buttons() {
    let mut dialog = CommitDialog::default();
    dialog.open(None, Vec::new());
    dialog.message = "message".to_owned();
    dialog.status = "Generating…".to_owned();
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut CommitDialog| {
                dialog.show(ui.ctx(), true);
            },
            dialog,
        );
    harness.run();

    let status = harness.get_by_label("Generating…").rect();
    let commit = harness.get_by_label("Commit").rect();
    let cancel = harness.get_by_label("Cancel").rect();
    assert!(
        status.right() < cancel.left(),
        "status is not left of the buttons: status={status:?} cancel={cancel:?}"
    );
    assert!(
        (status.center().y - commit.center().y).abs() <= 8.0,
        "status is not on the button row: status={status:?} commit={commit:?}"
    );
}

#[test]
fn settings_fields_stay_clear_of_the_scrollbar() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    harness.get_by_label("AI providers").click();
    harness.run();
    for _ in 0..3 {
        harness.get_by_label("Add provider").click();
        harness.run();
    }
    for _ in 0..3 {
        harness.run();
    }

    let scrollbar = harness
        .query_all_by_role(egui::accesskit::Role::ScrollBar)
        .map(|node| node.rect())
        .find(|rect| rect.height() > rect.width())
        .expect("settings body scrollbar");
    let fields: Vec<_> = harness
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .map(|node| node.rect())
        .collect();
    assert!(!fields.is_empty(), "expected provider text fields");
    for field in fields {
        assert!(
            !field.intersects(scrollbar),
            "field {field:?} overlaps scrollbar {scrollbar:?}"
        );
    }
}

#[test]
fn coder_web_url_buttons_align_to_the_right() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.coder_web_enabled = true;
    dialog.coder_web_bind_ip = "127.0.0.1".to_owned();
    dialog.coder_web_url = "http://127.0.0.1:9090?token=abc".to_owned();
    dialog.coder_web_runtime_status = "Web interface is running".to_owned();
    dialog.tab = Some(git_centola_ui::dialogs::settings::SettingsTab::Coder);
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let open = harness.get_by_label("Open").rect();
    let copy = harness.get_by_label("Copy URL").rect();
    let bind_ip = harness
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .map(|node| node.rect())
        .fold(None::<egui::Rect>, |best, rect| match best {
            Some(best) if best.top() <= rect.top() => Some(best),
            _ => Some(rect),
        })
        .expect("bind IP field");
    assert!(
        (open.right() - bind_ip.right()).abs() <= 12.0,
        "Open button is not right-aligned with the fields: open={open:?} bind_ip={bind_ip:?}"
    );
    assert!(
        copy.right() < open.left(),
        "Copy URL should sit left of Open: copy={copy:?} open={open:?}"
    );
}

#[test]
fn regenerate_token_button_aligns_to_the_right() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.coder_web_enabled = true;
    dialog.coder_web_bind_ip = "127.0.0.1".to_owned();
    dialog.tab = Some(git_centola_ui::dialogs::settings::SettingsTab::Coder);
    let mut harness = Harness::builder()
        .with_size([1000.0, 900.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| {
                dialog.show(ui.ctx());
            },
            dialog,
        );
    harness.run();

    let regenerate = harness.get_by_label("Regenerate token").rect();
    let token_field = harness
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .map(|node| node.rect())
        .fold(None::<egui::Rect>, |best, rect| match best {
            Some(best) if best.top() <= rect.top() => Some(best),
            _ => Some(rect),
        })
        .expect("access token field");
    assert!(
        (regenerate.right() - token_field.right()).abs() <= 12.0,
        "Regenerate token is not right-aligned with the fields: \
         regenerate={regenerate:?} token_field={token_field:?}"
    );
}

#[test]
fn settings_page_renders_inline_and_close_leaves_the_page() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, dialog: &mut SettingsDialog| {
                dialog.show_page(ui);
            },
            dialog,
        );
    harness.run();

    assert!(
        harness
            .query_by_role(egui::accesskit::Role::Window)
            .is_none()
    );
    assert!(harness.query_by_label("Settings").is_none());
    assert!(harness.query_by_label("Save").is_some());
    assert!(harness.query_by_label("Close").is_none());
    assert!(harness.state().open);
}

#[test]
fn settings_plugins_tab_exposes_skills_and_firecrawl_from_one_place() {
    let mut dialog = SettingsDialog::default();
    dialog.start(Theme::Dark);
    dialog.loaded = true;
    dialog.firecrawl_has_api_key = true;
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
    harness.get_by_label("Plugins").click();
    harness.run();
    assert!(
        harness
            .query_by_label("Enable Firecrawl LLM functions")
            .is_some()
    );
    assert!(
        harness
            .query_by_label("Enable skills for the agents")
            .is_some()
    );
    assert!(harness.query_by_label("Enable browser tool").is_some());

    // Only part of the Plugins tab fits in the dialog body, so scroll the
    // Firecrawl toggle into view before clicking it.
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
    assert!(firecrawl.api_key.is_none());
}
