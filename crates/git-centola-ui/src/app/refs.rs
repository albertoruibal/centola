use super::*;

pub(super) fn paint_ref_kind_icon(ui: &mut egui::Ui, kind: RefKind) {
    let Some(icon) = icons::RefIcon::from_ref_kind(kind) else {
        return;
    };
    let palette = theme::active_palette(ui);
    let color = match icon {
        icons::RefIcon::Local => palette.accent,
        icons::RefIcon::Remote => palette.success,
        icons::RefIcon::Tag => palette.warning,
        icons::RefIcon::Stash => palette.danger,
    };
    icons::ref_icon_widget(ui, icon, 12.0, color);
}

/// Branch and tag row shared by the sidebar lists.
///
/// The row owns the click target so the whole width opens the context menu and
/// the hover highlight covers the row instead of only the label.
pub(super) fn ref_row(
    ui: &mut egui::Ui,
    kind: RefKind,
    name: &str,
    selected: bool,
) -> egui::Response {
    let height = ui.spacing().interact_size.y.max(22.0);
    let text_color = if selected {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    };
    table_row(ui, height, false, selected, egui::Sense::click(), |row| {
        row.spacing_mut().item_spacing.x = 6.0;
        paint_ref_kind_icon(row, kind);
        row.add(
            egui::Label::new(egui::RichText::new(name).monospace().color(text_color))
                .truncate()
                .selectable(false),
        );
    })
}

pub(super) fn icon_label(icon: Icon) -> &'static str {
    match icon {
        Icon::History => "📜",
        Icon::Detail => "📋",
        Icon::Document => "📄",
        Icon::Code => "</>",
        Icon::Review => "✅",
        Icon::Compare => "🔀",
        Icon::Save => "💾",
        Icon::Replace => "🔁",
        Icon::Blame => "👤",
        Icon::Theme => "🎨",
        Icon::Globe => "🌐",
        Icon::Sparkles => "✨",
        Icon::Puzzle => "🧩",
        Icon::Book => "📘",
        Icon::Box => "📦",
        Icon::Commit => "⚫",
        Icon::Branch => "🌿",
        Icon::Push => "⬆",
        Icon::Folder => "📁",
        Icon::Open => "📂",
        Icon::Stash => "📥",
        Icon::Refresh => "🔄",
        Icon::Terminal => "💻",
        Icon::Tag => "🔖",
        Icon::Pull => "⬇",
        Icon::Close => "✖",
        Icon::Search => "🔍",
        Icon::Settings => "⚙",
        Icon::Info => "ℹ",
        Icon::Git => "⎇",
        Icon::ChevronDown => "v",
        Icon::ChevronLeft => "<",
        Icon::ChevronRight => ">",
        Icon::Plus => "➕",
        Icon::Play => "▶",
        Icon::Pause => "⏸",
        Icon::WindowMinimize => "−",
        Icon::WindowMaximize => "□",
        Icon::WindowRestore => "❐",
        Icon::Image => "▣",
    }
}
