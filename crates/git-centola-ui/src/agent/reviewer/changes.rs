use super::super::*;
use super::*;

pub(crate) fn show_panel_tabs(ui: &mut egui::Ui, panel: &mut ReviewerPanelTab, comments: usize) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.selectable_value(panel, ReviewerPanelTab::Diff, "Diff");
        let label = if comments > 0 {
            format!("Comments ({comments})")
        } else {
            "Comments".to_owned()
        };
        ui.selectable_value(panel, ReviewerPanelTab::Comments, label);
    });
    ui.add_space(6.0);
}

/// Format a Unix timestamp in milliseconds as a UTC date and time.
pub(crate) fn format_timestamp(millis: u64) -> String {
    if millis == 0 {
        return "—".to_owned();
    }
    let seconds = (millis / 1000) as i64;
    let days = seconds.div_euclid(86_400);
    let secs = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs / 3_600;
    let minute = (secs % 3_600) / 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// Convert days since the Unix epoch into a civil `(year, month, day)`.
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

pub fn show_changes(
    ui: &mut egui::Ui,
    changes: &ReviewChanges,
    selected_file: &mut usize,
    diff: &mut DiffViewer,
    height: f32,
    panel_id: &str,
) {
    show_file_changes(ui, &changes.files, selected_file, diff, height, panel_id);
}

/// Render a file list beside the selected file's diff. This is the shared
/// layout used by review sessions and coding-agent sessions.
pub fn show_file_changes(
    ui: &mut egui::Ui,
    files: &[ReviewFile],
    selected_file: &mut usize,
    diff: &mut DiffViewer,
    height: f32,
    panel_id: &str,
) {
    if files.is_empty() {
        ui.label("No changed files.");
        return;
    }
    if *selected_file >= files.len() {
        *selected_file = files.len() - 1;
    }
    let mut clicked = None;
    let counts: Vec<ChangeCounts> = files
        .iter()
        .map(|file| {
            let (additions, deletions) = diff_line_counts(&file.diff);
            ChangeCounts {
                additions,
                deletions,
                binary: file.binary == Some(true),
            }
        })
        .collect();
    let widths = change_count_widths(&counts);
    let font = egui::FontId::new(
        egui::TextStyle::Body.resolve(ui.style()).size,
        egui::FontFamily::Monospace,
    );
    let palette = theme::active_palette(ui);
    let base = ui.visuals().text_color();
    let available_width = ui.available_width();
    let list_default = (available_width * 0.28).clamp(160.0, 300.0);
    let list_max = (available_width - 120.0).max(160.0);
    egui::Panel::left(panel_id)
        .resizable(true)
        .frame(egui::Frame::NONE)
        .default_size(list_default)
        .min_size(120.0)
        .max_size(list_max)
        .show(ui, |ui| {
            ui.strong(format!("Changes ({})", files.len()));
            egui::ScrollArea::vertical()
                .id_salt((panel_id, "review-files"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, file) in files.iter().enumerate() {
                        let status = if file.new_file {
                            "A"
                        } else if file.deleted_file {
                            "D"
                        } else if file.renamed_file {
                            "R"
                        } else {
                            "M"
                        };
                        let label = change_count_job_fitted(
                            ui,
                            &file.new_path,
                            &format!("{status} "),
                            counts[index],
                            widths,
                            &font,
                            base,
                            palette.success,
                            palette.danger,
                        );
                        if ui
                            .add(
                                egui::Button::selectable(*selected_file == index, label).truncate(),
                            )
                            .clicked()
                        {
                            clicked = Some(index);
                        }
                    }
                });
        });
    let diff_width = (ui.available_width() - 8.0).max(120.0);
    ui.allocate_ui_with_layout(
        egui::vec2(diff_width, height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            let file = &files[*selected_file];
            if file.binary == Some(true) {
                ui.monospace(&file.new_path);
                ui.weak("Binary file");
            } else if file.is_submodule == Some(true) {
                ui.monospace(&file.new_path);
                ui.weak("Submodule change");
            } else if file.diff.is_empty() {
                ui.monospace(&file.new_path);
                ui.weak("No diff available.");
            } else {
                diff.show(ui, &file.diff, &file.new_path);
            }
        },
    );
    if let Some(index) = clicked {
        *selected_file = index;
    }
}
