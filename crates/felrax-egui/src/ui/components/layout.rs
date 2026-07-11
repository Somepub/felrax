use super::tokens::*;
use super::{UiIcon, UiTheme, phosphor_icon};
use eframe::egui::{Frame, Margin, RichText, Sense, Stroke, Ui, vec2};

#[derive(Clone, Copy, Debug)]
pub struct SectionHeader {
    pub icon: UiIcon,
    pub title: &'static str,
}

pub struct ComponentLayout;

impl ComponentLayout {
    pub fn card(ui: &mut Ui, theme: UiTheme, add_contents: impl FnOnce(&mut Ui)) {
        let outer_width = ui.available_width();

        Frame::new()
            .fill(theme.card)
            .stroke(Stroke::new(SW, theme.border))
            .corner_radius(R10)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                let width = (outer_width - 32.0).max(0.0);

                ui.set_min_width(width);
                ui.set_max_width(width);

                add_contents(ui);
            });
    }

    pub fn section_title(ui: &mut Ui, theme: UiTheme, title: &str) {
        ui.label(
            RichText::new(title)
                .size(FS)
                .strong()
                .color(theme.section),
        );
    }

    pub fn section_header(ui: &mut Ui, theme: UiTheme, header: SectionHeader) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());

            phosphor_icon(ui, rect.center(), header.icon, theme.text_muted, 14.0);

            ui.add_space(4.0);

            Self::section_title(ui, theme, header.title);
        });
    }
}
