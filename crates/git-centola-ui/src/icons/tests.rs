use super::agent_button::{
    AGENT_SPINNER_SIZE, BUTTON_PADDING, LABEL_GAP, MARK_BUTTON_HEIGHT, MARK_SIZE,
    compact_button_layout, labeled_button_layout, spinner_rect,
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
    assert_eq!(
        ref_icon("refs/heads/centola/coder-run1"),
        Some(RefIcon::Local)
    );
    assert_eq!(
        ref_icon("refs/remotes/origin/centola/coder-run1"),
        Some(RefIcon::Remote)
    );
    assert_eq!(ref_icon("refs/stash"), Some(RefIcon::Stash));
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
fn labeled_button_places_the_mark_before_the_label() {
    let text = vec2(56.0, 16.0);
    let width = BUTTON_PADDING * 2.0 + MARK_SIZE + LABEL_GAP + text.x;
    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, MARK_BUTTON_HEIGHT));

    let (mark_rect, label_rect) = labeled_button_layout(rect, text);
    assert!((mark_rect.left() - (rect.left() + BUTTON_PADDING)).abs() < 0.01);
    assert!((mark_rect.width() - MARK_SIZE).abs() < 0.01);
    assert!((label_rect.left() - (mark_rect.right() + LABEL_GAP)).abs() < 0.01);
    assert!(label_rect.right() <= rect.right());
    assert!((mark_rect.center().y - rect.center().y).abs() < 0.01);
    assert!((label_rect.center().y - rect.center().y).abs() < 0.01);
}

#[test]
fn spinner_replaces_the_mark_in_place() {
    let text = vec2(56.0, 16.0);
    let width = BUTTON_PADDING * 2.0 + MARK_SIZE + LABEL_GAP + text.x;
    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, MARK_BUTTON_HEIGHT));

    let (mark_rect, label_rect) = labeled_button_layout(rect, text);
    let spinner = spinner_rect(mark_rect);
    assert_eq!(spinner.center(), mark_rect.center());
    assert_eq!(spinner.width(), AGENT_SPINNER_SIZE);
    assert!(spinner.width() <= mark_rect.width());
    assert!(spinner.right() <= label_rect.left());
}

#[test]
fn compact_button_centers_the_mark_without_a_label() {
    let width = BUTTON_PADDING * 2.0 + MARK_SIZE;
    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, MARK_BUTTON_HEIGHT));
    let mark_rect = compact_button_layout(rect);
    assert_eq!(mark_rect.center(), rect.center());
    assert!((mark_rect.width() - MARK_SIZE).abs() < 0.01);
    assert!((mark_rect.height() - MARK_SIZE).abs() < 0.01);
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
