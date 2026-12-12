use super::*;

pub(super) struct SubmoduleColumns {
    pub(super) path: f32,
    pub(super) commit: f32,
    pub(super) state: f32,
    pub(super) describe: f32,
}

impl SubmoduleColumns {
    pub(super) fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 3.0;
        let usable = (width - spacing).max(0.0);
        let commit = 90.0_f32.min(usable * 0.15);
        let state = 100.0_f32.min(usable * 0.18);
        let describe = 140.0_f32.min(usable * 0.24);
        let path = (usable - commit - state - describe).max(0.0);
        Self {
            path,
            commit,
            state,
            describe,
        }
    }
}

pub(super) fn submodules_header(ui: &mut egui::Ui, columns: &SubmoduleColumns, height: f32) {
    let response = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width) in [
            ("Path", columns.path),
            ("Commit", columns.commit),
            ("State", columns.state),
            ("Describe", columns.describe),
        ] {
            table_cell(row, width, height, egui::RichText::new(label).strong());
        }
    });
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom(),
        egui::Stroke::new(1.0, theme::active_palette(ui).border),
    );
}

pub(super) fn submodule_state_text(
    submodule: &git_centola_types::SubmoduleInfo,
    palette: &theme::Palette,
) -> egui::RichText {
    use git_centola_types::SubmoduleState;
    let color = match submodule.state {
        SubmoduleState::Current => palette.success,
        SubmoduleState::Modified => palette.warning,
        SubmoduleState::Conflict => palette.danger,
        SubmoduleState::Uninitialized | SubmoduleState::Unknown => palette.text_muted,
    };
    egui::RichText::new(format!("{:?}", submodule.state)).color(color)
}

pub(super) struct WorktreeColumns {
    pub(super) path: f32,
    pub(super) branch: f32,
    pub(super) head: f32,
    pub(super) state: f32,
}

impl WorktreeColumns {
    pub(super) fn for_width(width: f32) -> Self {
        let spacing = TABLE_SPACING * 3.0;
        let usable = (width - spacing).max(0.0);
        let branch = 140.0_f32.min(usable * 0.22);
        let head = 90.0_f32.min(usable * 0.14);
        let state = 110.0_f32.min(usable * 0.18);
        let path = (usable - branch - head - state).max(0.0);
        Self {
            path,
            branch,
            head,
            state,
        }
    }
}

pub(super) fn worktrees_header(ui: &mut egui::Ui, columns: &WorktreeColumns, height: f32) {
    let response = table_row(ui, height, false, false, egui::Sense::hover(), |row| {
        for (label, width) in [
            ("Path", columns.path),
            ("Branch", columns.branch),
            ("HEAD", columns.head),
            ("State", columns.state),
        ] {
            table_cell(row, width, height, egui::RichText::new(label).strong());
        }
    });
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom(),
        egui::Stroke::new(1.0, theme::active_palette(ui).border),
    );
}

pub(super) fn worktree_state_text(
    worktree: &WorktreeInfo,
    palette: &theme::Palette,
) -> egui::RichText {
    let mut parts = Vec::new();
    if worktree.bare {
        parts.push("bare");
    }
    if worktree.detached {
        parts.push("detached");
    }
    if worktree.locked.is_some() {
        parts.push("locked");
    }
    if worktree.prunable.is_some() {
        parts.push("prunable");
    }
    if parts.is_empty() {
        return egui::RichText::new("—").weak();
    }
    let text = parts.join(", ");
    let color = if worktree.prunable.is_some() {
        palette.danger
    } else if worktree.locked.is_some() || worktree.detached {
        palette.warning
    } else {
        palette.text_muted
    };
    egui::RichText::new(text).color(color)
}
