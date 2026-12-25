use super::*;

pub(super) const NAME_MEDIUM: &str = "inter-medium";
pub(super) const NAME_SEMIBOLD: &str = "inter-semibold";
pub(super) const NAME_MONO: &str = "jetbrains-mono";

pub fn medium_family() -> FontFamily {
    FontFamily::Name(NAME_MEDIUM.into())
}

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(NAME_SEMIBOLD.into())
}

pub fn monospace_family() -> FontFamily {
    FontFamily::Monospace
}

/// Font size shared by the top-bar controls: logo, menus, buttons, and search.
pub const CONTROL_FONT_SIZE: f32 = 13.0;

/// Font size shared by every status-bar message, chip, and control.
pub const STATUS_FONT_SIZE: f32 = 12.0;

/// Reading size for the conversation transcript: the user's own turns, the
/// agent's prose, and the composer. Slightly larger than the surrounding
/// chrome because these paragraphs are read rather than scanned.
pub const CONVERSATION_FONT_SIZE: f32 = 14.0;

/// Leading multiplier for conversation prose. egui defaults to the font's
/// natural row height, which leaves long agent answers feeling cramped.
pub const CONVERSATION_LINE_HEIGHT: f32 = 1.35;

/// Size of the compact text used for role labels, tool-call rows, todos and
/// other conversation furniture.
pub const CONVERSATION_LABEL_FONT_SIZE: f32 = 11.5;

/// Body font for the conversation transcript.
pub fn conversation_body_font() -> FontId {
    FontId::new(CONVERSATION_FONT_SIZE, FontFamily::Proportional)
}

/// Compact font for conversation furniture, in the medium weight so labels
/// carry their own emphasis instead of relying on `RichText::strong`, which
/// only recolours the text.
pub fn conversation_label_font() -> FontId {
    FontId::new(CONVERSATION_LABEL_FONT_SIZE, medium_family())
}

/// Explicit line box for conversation prose, keeping inline code and body text
/// on a shared baseline.
pub fn conversation_line_height(ui: &egui::Ui, font: &FontId) -> f32 {
    ui.ctx().fonts_mut(|fonts| fonts.row_height(font)) * CONVERSATION_LINE_HEIGHT
}

/// Font shared by the top-bar controls, so they render at one weight and size.
pub fn control_font() -> FontId {
    FontId::new(CONTROL_FONT_SIZE, medium_family())
}

pub(super) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let monospace = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    fonts.font_data.insert(
        "inter-regular".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter-medium".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Medium.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter-semibold".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        NAME_MONO.to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/JetBrainsMono-Regular.ttf"
        ))),
    );

    let mut body = vec!["inter-regular".to_owned()];
    body.extend(proportional.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Proportional, body.clone());

    let mut medium = vec!["inter-medium".to_owned()];
    medium.extend(proportional.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Name(NAME_MEDIUM.into()), medium);

    let mut semibold = vec!["inter-semibold".to_owned()];
    semibold.extend(proportional.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Name(NAME_SEMIBOLD.into()), semibold);

    let mut mono = vec![NAME_MONO.to_owned()];
    mono.extend(monospace.iter().cloned());
    fonts.families.insert(FontFamily::Monospace, mono);

    ctx.set_fonts(fonts);
}
