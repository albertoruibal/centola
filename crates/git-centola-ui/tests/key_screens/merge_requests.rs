use super::*;

#[test]
fn merge_requests_panel_renders_table_headers() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.requests = vec![ReviewRequest {
        iid: 7,
        title: "A title that is long enough to be ellipsized in the sidebar".to_owned(),
        author: "Ada".to_owned(),
        source_branch: "feature".to_owned(),
        target_branch: "main".to_owned(),
        state: "opened".to_owned(),
        web_url: "https://example.com/merge_requests/7".to_owned(),
        updated_at: "2026-01-01".to_owned(),
        draft: false,
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, true);
            },
            state,
        );
    harness.run();

    for header in ["MR", "Title", "Author", "State", "AI review"] {
        assert!(
            harness.query_by_label(header).is_some(),
            "missing header {header}"
        );
    }
    assert!(
        harness.query_by_label("Approvals").is_none(),
        "the approvals column should not have a header label"
    );

    let title = harness
        .query_by_label("A title that is long enough to be ellipsized in the sidebar")
        .expect("title cell")
        .rect();
    let author = harness
        .query_by_label("Author")
        .expect("author header")
        .rect();
    assert!(
        author.right() <= title.left(),
        "author overlaps the title column: title={title:?} author={author:?}"
    );
    assert!(
        title.width() < 200.0,
        "long title was not ellipsized: {title:?}"
    );
}

#[test]
fn merge_requests_panel_shows_approval_state() {
    let request =
        |iid: u64, approved: bool, approvals: u32, approvals_required: u32| ReviewRequest {
            iid,
            title: "Fix the thing".to_owned(),
            author: "Ada".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: String::new(),
            updated_at: String::new(),
            draft: false,
            approved,
            approvals,
            approvals_required,
        };
    let state = MergeRequestsState {
        loaded: true,
        requests: vec![
            request(7, true, 2, 2),
            request(8, false, 1, 2),
            request(9, false, 0, 0),
        ],
        ..Default::default()
    };
    let mut harness = Harness::builder()
        .with_size([520.0, 400.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, false);
            },
            state,
        );
    harness.run();

    assert!(
        harness.query_by_label("✓ 2/2").is_some(),
        "approved request should show a check and approval count"
    );
    assert!(
        harness.query_by_label("1/2").is_some(),
        "pending request should show its approval count"
    );
    assert!(
        harness.query_by_label("—").is_some(),
        "request without approvals should show a dash"
    );
}

#[test]
fn merge_requests_panel_shows_the_last_ai_review_state() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.sessions_loaded = true;
    state.requests = vec![
        ReviewRequest {
            iid: 7,
            title: "Reviewed request".to_owned(),
            author: "Ada".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: "https://example.com/merge_requests/7".to_owned(),
            updated_at: "2026-01-01".to_owned(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
        ReviewRequest {
            iid: 8,
            title: "Unreviewed request".to_owned(),
            author: "Grace".to_owned(),
            source_branch: "fix".to_owned(),
            target_branch: "main".to_owned(),
            state: "opened".to_owned(),
            web_url: "https://example.com/merge_requests/8".to_owned(),
            updated_at: "2026-01-01".to_owned(),
            draft: false,
            approved: false,
            approvals: 0,
            approvals_required: 0,
        },
    ];
    state.sessions = vec![ReviewSession {
        id: "session-7".to_owned(),
        iid: 7,
        title: "Reviewed request".to_owned(),
        state: ReviewJobState::Done,
        updated_at: 1_700_000_000_000,
        provider_id: None,
        comment_count: 2,
        batch_index: 0,
        batch_total: 1,
        llm_duration_ms: 0,
        forge: ForgeKind::GitLab,
        commit: None,
        compare: None,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, true);
            },
            state,
        );
    harness.run();

    assert!(
        harness.query_by_label("Done").is_some(),
        "the reviewed merge request should show its last AI review state"
    );
    assert!(
        harness.query_by_label("Running").is_none(),
        "only the stored review state should be shown"
    );
}

#[test]
fn merge_request_rows_keep_click_and_context_menu_actions() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.requests = vec![ReviewRequest {
        iid: 7,
        title: "Fix the thing".to_owned(),
        author: "Ada".to_owned(),
        source_branch: "feature".to_owned(),
        target_branch: "main".to_owned(),
        state: "opened".to_owned(),
        web_url: "https://example.com/merge_requests/7".to_owned(),
        updated_at: "2026-01-01".to_owned(),
        draft: false,
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut (MergeRequestsState, Vec<MergeRequestAction>)| {
                state.1.extend(state.0.show(ui, true));
            },
            (state, Vec::new()),
        );
    harness.run();

    harness.get_by_label("Fix the thing").click();
    harness.run();
    assert_eq!(harness.state().0.selected_iid, Some(7));

    harness.get_by_label("#7").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Review with AI").is_some());
    harness.get_by_label("Review with AI").click();
    harness.run();
    assert!(matches!(
        harness.state().1.as_slice(),
        [MergeRequestAction::Review(7)]
    ));
}

#[test]
fn merge_request_menu_follows_the_requested_order() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.requests = vec![ReviewRequest {
        iid: 7,
        title: "Fix the thing".to_owned(),
        author: "Ada".to_owned(),
        source_branch: "feature".to_owned(),
        target_branch: "main".to_owned(),
        state: "opened".to_owned(),
        web_url: "https://example.com/merge_requests/7".to_owned(),
        updated_at: "2026-01-01".to_owned(),
        draft: false,
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, true);
            },
            state,
        );
    harness.run();

    harness.get_by_label("#7").click_secondary();
    harness.run();

    let order = [
        "Review with AI",
        "Checkout branch",
        "Open in browser",
        "Approve",
    ];
    let tops: Vec<f32> = order
        .iter()
        .map(|label| harness.get_by_label(label).rect().top())
        .collect();
    assert!(
        tops.windows(2).all(|pair| pair[0] < pair[1]),
        "unexpected merge request menu order: {tops:?}"
    );
}

#[test]
fn merge_request_menu_hides_review_with_ai_when_disabled() {
    let mut state = MergeRequestsState::default();
    state.loaded = true;
    state.requests = vec![ReviewRequest {
        iid: 7,
        title: "Fix the thing".to_owned(),
        author: "Ada".to_owned(),
        source_branch: "feature".to_owned(),
        target_branch: "main".to_owned(),
        state: "opened".to_owned(),
        web_url: "https://example.com/merge_requests/7".to_owned(),
        updated_at: "2026-01-01".to_owned(),
        draft: false,
        approved: false,
        approvals: 0,
        approvals_required: 0,
    }];
    let mut harness = Harness::builder()
        .with_size([420.0, 400.0])
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, state: &mut MergeRequestsState| {
                let _ = state.show(ui, false);
            },
            state,
        );
    harness.run();

    assert!(
        harness.query_by_label("AI review").is_none(),
        "the AI review column must be hidden when AI features are disabled"
    );

    harness.get_by_label("#7").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Review with AI").is_none());
}
