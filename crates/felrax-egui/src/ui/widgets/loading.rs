use crate::ui::{
    components::{UiTheme, tokens::*},
    platform_margin::safe_insets,
};
use eframe::egui::{
    Align, Align2, Area, CornerRadius, Frame, Id, Layout, Margin, RichText, Spinner, Stroke, Ui,
    vec2,
};

pub struct LoadingIndicator;

impl LoadingIndicator {
    pub fn show(ui: &mut Ui, text: &str) {
        let theme = UiTheme::tactical_dark();
        let (top, _, _, _) = safe_insets();
        ui.ctx().request_repaint();

        Area::new(Id::new("map_loading_indicator"))
            .anchor(Align2::CENTER_TOP, [0.0, top + S10])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(theme.toolbar_bg)
                    .stroke(Stroke::new(SW, theme.toolbar_border))
                    .corner_radius(CornerRadius::same(R10 as u8))
                    .inner_margin(Margin::symmetric(S10 as i8, S6 as i8))
                    .show(ui, |ui| {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(Spinner::new().size(S14).color(theme.text));
                            ui.add_space(S6);
                            ui.label(RichText::new(text).size(S11).color(theme.text));
                        });
                        ui.set_min_size(vec2(0.0, S18));
                    });
            });
    }
}
