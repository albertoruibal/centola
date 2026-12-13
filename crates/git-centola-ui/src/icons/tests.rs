use super::agent_button::{
    AGENT_ICON_GAP, AGENT_SPINNER_SIZE, LOGO_BUTTON_PADDING, LOGO_SESSION_GAP, MARK_BUTTON_HEIGHT,
    MARK_BUTTON_WIDTH, MARK_SIZE, WORDMARK_GAP, agent_button_layout, agent_button_rect,
    logo_layout,
};
use super::svg::{PathToken, tokenize_path};
use super::*;

#[test]
fn derives_initials_from_names() {
    assert_eq!(initials("Ada Lovelace"), "AL");
    assert_eq!(initials("Grace"), "G");
    assert_eq!(initials(""), "?");
}

#[test]
fn avatar_colors_are_deterministic() {
    assert_eq!(avatar_color("Ada Lovelace"), avatar_color("Ada Lovelace"));
    assert_ne!(avatar_color("Ada Lovelace"), avatar_color("Grace Hopper"));
}

#[test]
fn classifies_and_shortens_ref_decorations() {
    assert_eq!(ref_icon("HEAD"), None);
    assert_eq!(ref_icon("main"), Some(RefIcon::Local));
    assert_eq!(ref_icon("HEAD -> main"), Some(RefIcon::Local));
    assert_eq!(ref_icon("origin/main"), Some(RefIcon::Remote));
    assert_eq!(
        ref_icon("origin/HEAD -> origin/main"),
        Some(RefIcon::Remote)
    );
    assert_eq!(ref_icon("tag: v1"), Some(RefIcon::Tag));
    assert_eq!(ref_icon("refs/heads/main"), Some(RefIcon::Local));
    assert_eq!(ref_icon("stash@{0}"), Some(RefIcon::Stash));

    assert_eq!(ref_label("HEAD -> main"), "main");
    assert_eq!(ref_label("tag: v1"), "v1");
    assert_eq!(ref_label("refs/remotes/origin/main"), "origin/main");

    assert_eq!(ref_chip_label("origin/main"), "main");
    assert_eq!(ref_chip_label("refs/remotes/origin/main"), "main");
    assert_eq!(ref_chip_label("HEAD -> main"), "main");
    assert_eq!(ref_chip_label("upstream/main"), "upstream/main");

    assert!(is_current_branch("HEAD -> main"));
    assert!(is_current_branch(" HEAD -> feature/x "));
    assert!(!is_current_branch("main"));
    assert!(!is_current_branch("origin/main"));
    assert!(!is_current_branch("origin/HEAD -> origin/main"));
}

#[test]
fn agent_button_keeps_the_mark_beside_the_spinner() {
    let rect = Rect::from_min_size(
        pos2(0.0, 0.0),
        vec2(
            MARK_BUTTON_WIDTH + AGENT_ICON_GAP + AGENT_SPINNER_SIZE,
            MARK_BUTTON_HEIGHT,
        ),
    );

    let button = agent_button_rect(rect);
    assert_eq!(button.width(), MARK_BUTTON_WIDTH);

    let (logo, spinner) = agent_button_layout(rect, true);
    let spinner = spinner.expect("spinner while busy");
    assert!(logo.left() >= button.left() && logo.right() <= button.right());
    assert!(spinner.left() >= button.right());
    assert!(spinner.right() <= rect.right());
    assert!(logo.right() <= spinner.left());

    let (idle_logo, idle_spinner) = agent_button_layout(rect, false);
    assert_eq!(idle_logo, logo);
    assert!(idle_spinner.is_none());
}

#[test]
fn logo_button_places_wordmark_before_the_mark() {
    let text = vec2(56.0, 16.0);
    let width = LOGO_BUTTON_PADDING * 2.0 + text.x + WORDMARK_GAP + MARK_SIZE;
    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, MARK_BUTTON_HEIGHT));

    let (text_rect, mark_rect) = logo_layout(rect, text);
    assert!(text_rect.left() >= rect.left());
    assert!((text_rect.right() + WORDMARK_GAP - mark_rect.left()).abs() < 0.01);
    assert!((mark_rect.width() - MARK_SIZE).abs() < 0.01);
    assert!(mark_rect.right() <= rect.right());
    assert!((text_rect.center().y - rect.center().y).abs() < 0.01);
    assert!((mark_rect.center().y - rect.center().y).abs() < 0.01);
}

#[test]
fn logo_lead_in_keeps_the_marks_evenly_spaced() {
    let session_step = MARK_BUTTON_WIDTH + AGENT_ICON_GAP + AGENT_SPINNER_SIZE;
    let logo_mark_to_button_right = LOGO_BUTTON_PADDING + MARK_SIZE / 2.0;
    let session_mark_to_button_left = MARK_BUTTON_WIDTH / 2.0;

    let logo_to_session =
        logo_mark_to_button_right + LOGO_SESSION_GAP + session_mark_to_button_left;
    assert!((logo_to_session - session_step).abs() < 0.01);
}

#[test]
fn path_tokens_cover_svg_commands_and_numbers() {
    let tokens = tokenize_path("M4.9 4.4 V11.6 A3.1 3.1 0 0 1 8 9.2");
    assert!(matches!(tokens[0], PathToken::Command('M')));
    assert!(matches!(tokens[1], PathToken::Number(value) if (value - 4.9).abs() < 0.001));
    assert!(matches!(tokens[3], PathToken::Command('V')));
    assert!(
        matches!(tokens.last(), Some(PathToken::Number(value)) if (*value - 9.2).abs() < 0.001)
    );
}
