use super::super::*;
use crate::widgets::code_editor::{show_editable_numbered, show_readonly_numbered};
use crate::widgets::diff::{
    LineKind, line_background_for, new_side_line_bounds, show_suggestion_targets,
};

#[derive(Default)]
pub(crate) struct CommentsOutcome {
    pub(crate) dirty: bool,
    pub(crate) send: Vec<ReviewComment>,
    pub(crate) fix: Vec<ReviewComment>,
}

pub(crate) fn comment_file<'a>(files: &'a [ReviewFile], path: &str) -> Option<&'a ReviewFile> {
    files
        .iter()
        .find(|file| file.new_path == path)
        .or_else(|| files.iter().find(|file| file.old_path == path))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn show_comments(
    ui: &mut egui::Ui,
    comments: &mut [ReviewComment],
    files: &[ReviewFile],
    editable: bool,
    can_post: bool,
    forge: Option<ForgeKind>,
    show_hidden: &mut bool,
    height: f32,
    id_salt: &str,
) -> CommentsOutcome {
    let mut outcome = CommentsOutcome::default();
    let hidden_count = comments.iter().filter(|comment| comment.hidden).count();
    let send_label = match forge {
        Some(ForgeKind::GitLab) => "Send to GitLab",
        Some(ForgeKind::GitHub) => "Send to GitHub",
        None => "Send",
    };
    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
        .max_height(height)
        .show(ui, |ui| {
            if hidden_count > 0 {
                ui.horizontal(|ui| {
                    ui.checkbox(show_hidden, format!("Show hidden ({hidden_count})"));
                });
            }
            for comment in comments.iter_mut() {
                if comment.hidden && !*show_hidden {
                    continue;
                }
                let posted = comment.status == ReviewCommentStatus::Posted;
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        severity_color(comment.severity),
                        format!("{:?}", comment.severity),
                    );
                    ui.monospace(&comment.file_path);
                    if let Some(line) = comment.new_line.or(comment.old_line) {
                        ui.weak(format!(":{line}"));
                    }
                    ui.weak(format!("{:?}", comment.status));
                    if comment.hidden {
                        ui.weak("hidden");
                    }
                });
                if let Some(file) = comment_file(files, &comment.file_path) {
                    show_code_excerpt(
                        ui,
                        &file.diff,
                        &file.new_path,
                        comment.old_line,
                        comment.new_line,
                    );
                }
                if editable {
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut comment.body)
                            .id_salt(("review-comment-body", id_salt, comment.id.as_str()))
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                    if response.changed() {
                        outcome.dirty = true;
                    }
                } else {
                    ui.label(&comment.body);
                }
                if editable {
                    let comment_id = comment.id.clone();
                    let mut new_line = comment.new_line;
                    let mut start_line = comment.suggestion_start_line;
                    let mut has_suggestion = comment.suggestion.is_some();
                    let suggestion_path = comment_file(files, &comment.file_path)
                        .map(|file| file.new_path.clone())
                        .unwrap_or_else(|| comment.file_path.clone());
                    let max_new_line = comment_file(files, &comment.file_path)
                        .and_then(|file| new_side_line_bounds(&file.diff))
                        .map(|(_, max)| max);
                    let draft_id =
                        egui::Id::unique(("review-suggestion-draft", id_salt, comment.id.as_str()));
                    let editor_salt = format!("review-suggestion-{comment_id}");
                    ui.horizontal(|ui| {
                        let toggle = ui.add_enabled(
                            new_line.is_some() || has_suggestion,
                            egui::Checkbox::new(&mut has_suggestion, "Suggest change"),
                        );
                        if toggle.changed() {
                            if has_suggestion {
                                let draft = ui.ctx().data_mut(|data| {
                                    data.remove_temp::<(String, Option<u32>)>(draft_id)
                                });
                                if let Some((text, start)) = draft {
                                    comment.suggestion = Some(text);
                                    start_line = start.or(new_line);
                                } else {
                                    comment.suggestion = Some(String::new());
                                    start_line = new_line;
                                }
                            } else {
                                if let Some(text) = comment.suggestion.take() {
                                    ui.ctx().data_mut(|data| {
                                        data.insert_temp(draft_id, (text, start_line));
                                    });
                                }
                                start_line = None;
                            }
                            outcome.dirty = true;
                        }
                        if has_suggestion && let Some(end) = new_line {
                            let mut start = start_line.unwrap_or(end).clamp(1, end);
                            let max_end = max_new_line.unwrap_or(end).max(end).max(1);
                            ui.label("From line");
                            if ui
                                .add(egui::DragValue::new(&mut start).range(1..=end))
                                .changed()
                            {
                                start_line = Some(start);
                                outcome.dirty = true;
                            }
                            ui.label("To line");
                            let mut edited_end = end;
                            if ui
                                .add(egui::DragValue::new(&mut edited_end).range(1..=max_end))
                                .changed()
                            {
                                if edited_end < start {
                                    start = edited_end;
                                }
                                start_line = Some(start);
                                new_line = Some(edited_end);
                                comment.new_line = Some(edited_end);
                                comment.old_line = None;
                                outcome.dirty = true;
                            }
                        }
                    });
                    if let Some(suggestion) = comment.suggestion.as_mut() {
                        let start = new_line
                            .map(|end| start_line.unwrap_or(end).clamp(1, end))
                            .unwrap_or(1);
                        if let Some(end) = new_line
                            && let Some(file) = comment_file(files, &comment.file_path)
                        {
                            show_suggestion_targets(ui, &file.diff, &suggestion_path, start, end);
                        }
                        let background = line_background_for(ui, LineKind::Add);
                        let response = show_editable_numbered(
                            ui,
                            &editor_salt,
                            &suggestion_path,
                            suggestion,
                            2,
                            start,
                            Some(background),
                        );
                        if response.changed() {
                            outcome.dirty = true;
                        }
                    }
                    if comment.suggestion.is_some() {
                        comment.suggestion_start_line = start_line;
                    } else {
                        comment.suggestion_start_line = None;
                    }
                } else if let Some(suggestion) = &comment.suggestion {
                    if let Some(end) = comment.new_line {
                        let start = comment.suggestion_start_line.unwrap_or(end).clamp(1, end);
                        let path = comment_file(files, &comment.file_path)
                            .map(|file| file.new_path.as_str())
                            .unwrap_or(comment.file_path.as_str());
                        if let Some(file) = comment_file(files, &comment.file_path) {
                            show_suggestion_targets(ui, &file.diff, path, start, end);
                        }
                        let background = line_background_for(ui, LineKind::Add);
                        show_readonly_numbered(
                            ui,
                            &format!("review-suggestion-{}", comment.id),
                            path,
                            suggestion,
                            start,
                            Some(background),
                        );
                    } else {
                        ui.monospace(suggestion);
                    }
                }
                if let Some(error) = &comment.error {
                    ui.colored_label(theme::DANGER, error);
                }
                if editable {
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new((
                                        crate::icons::coder_icon(16.0),
                                        "Fix with AI",
                                    ))
                                    .gap(6.0),
                                )
                                .on_hover_text("Start a coding agent session to fix this comment")
                                .clicked()
                            {
                                outcome.fix.push(comment.clone());
                            }
                            let mut approved = matches!(
                                comment.status,
                                ReviewCommentStatus::Approved | ReviewCommentStatus::Posted
                            );
                            if can_post
                                && !posted
                                && comment.status == ReviewCommentStatus::Approved
                                && ui.button(send_label).clicked()
                            {
                                outcome.send.push(comment.clone());
                            }
                            if !posted && ui.button("Reset").clicked() {
                                comment.status = ReviewCommentStatus::Pending;
                                outcome.dirty = true;
                            }
                            if !posted && ui.button("Reject").clicked() {
                                comment.status = ReviewCommentStatus::Rejected;
                                outcome.dirty = true;
                            }
                            if ui
                                .button(if comment.hidden { "Unhide" } else { "Hide" })
                                .clicked()
                            {
                                comment.hidden = !comment.hidden;
                                outcome.dirty = true;
                            }
                            if ui
                                .add_enabled(!posted, egui::Checkbox::new(&mut approved, "Approve"))
                                .changed()
                            {
                                comment.status = if approved {
                                    ReviewCommentStatus::Approved
                                } else {
                                    ReviewCommentStatus::Pending
                                };
                                outcome.dirty = true;
                            }
                        });
                    });
                }
                ui.add_space(8.0);
            }
        });
    outcome
}

pub(crate) fn severity_color(severity: ReviewSeverity) -> egui::Color32 {
    match severity {
        ReviewSeverity::Info => theme::ACCENT,
        ReviewSeverity::Warning => theme::WARNING,
        ReviewSeverity::Error => theme::DANGER,
    }
}
