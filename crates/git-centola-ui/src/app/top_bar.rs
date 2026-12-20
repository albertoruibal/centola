use super::*;

/// Shared context handed to a section so it can place elements on the app
/// top bar. The bar is laid out right-to-left, so elements added through
/// [`TopBar::ui`] appear to the left of the window controls.
pub(in crate::app) struct TopBar<'a> {
    ui: &'a mut egui::Ui,
    palette: theme::Palette,
    compact: bool,
    bar_rect: egui::Rect,
}

impl<'a> TopBar<'a> {
    pub(in crate::app) fn new(
        ui: &'a mut egui::Ui,
        palette: theme::Palette,
        compact: bool,
        bar_rect: egui::Rect,
    ) -> Self {
        Self {
            ui,
            palette,
            compact,
            bar_rect,
        }
    }

    pub(in crate::app) fn ui(&mut self) -> &mut egui::Ui {
        self.ui
    }

    pub(in crate::app) fn palette(&self) -> theme::Palette {
        self.palette
    }

    pub(in crate::app) fn compact(&self) -> bool {
        self.compact
    }

    pub(in crate::app) fn bar_rect(&self) -> egui::Rect {
        self.bar_rect
    }
}
