use super::super::*;

impl SettingsDialog {
    pub(in crate::dialogs::settings) fn show_auditor(&mut self, ui: &mut egui::Ui) {
        hint(
            ui,
            "The Auditor inspects a whole repository or a diff and reports structured security findings. \
             It is read-only and never commits or merges code.",
        );
        ui.add_space(4.0);
        ui.label("Audit instructions");
        ui.add(
            egui::TextEdit::multiline(&mut self.auditor_instructions)
                .desired_rows(8)
                .desired_width(f32::INFINITY)
                .hint_text("What should the security auditor focus on?"),
        );
        field_row(ui, "Minimum severity", |ui| {
            egui::ComboBox::from_id_salt("audit-severity")
                .selected_text(self.auditor_severity.label())
                .show_ui(ui, |ui| {
                    for severity in [
                        AuditSeverity::Info,
                        AuditSeverity::Low,
                        AuditSeverity::Medium,
                        AuditSeverity::High,
                        AuditSeverity::Critical,
                    ] {
                        ui.selectable_value(&mut self.auditor_severity, severity, severity.label());
                    }
                });
        });
        field_row(ui, "Max findings (0 = batch default)", |ui| {
            ui.add(egui::DragValue::new(&mut self.auditor_max_findings).range(0..=u32::MAX));
        });
        toggle_row_plain(
            ui,
            "Batch files to fit small context windows",
            &mut self.auditor_batch_by_file,
        );
        field_row(ui, "Shell timeout (seconds)", |ui| {
            ui.add(egui::DragValue::new(&mut self.auditor_exec_timeout_ms).range(1..=3600));
        });
    }
}
