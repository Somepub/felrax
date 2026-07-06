#![allow(dead_code)]

use super::{UiIcon, UiTheme, phosphor_icon};
use eframe::egui::{
    Align2, Color32, FontId, Frame, Margin, Rect, RichText, Sense, Stroke, Ui, vec2,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillState {
    Active,
    Inactive,
}

#[derive(Clone, Copy, Debug)]
pub struct EmptyStateContent {
    pub icon: UiIcon,
    pub title: &'static str,
    pub body: &'static str,
}

pub struct ComponentDisplay;

impl ComponentDisplay {
    pub fn status_pill(ui: &Ui, rect: Rect, theme: UiTheme, text: &str, state: PillState) {
        let active = state == PillState::Active;

        let fill = if active {
            Color32::from_rgb(42, 42, 47)
        } else {
            Color32::from_rgb(28, 28, 28)
        };

        ui.painter().rect_filled(rect, 10.0, fill);

        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(10.0),
            if active {
                theme.primary
            } else {
                theme.text_muted
            },
        );
    }

    pub fn info_line(ui: &mut Ui, theme: UiTheme, icon: UiIcon, text: &str) {
        ui.horizontal(|ui| {
            let (icon_rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());

            phosphor_icon(ui, icon_rect.center(), icon, theme.primary, 13.0);

            ui.label(RichText::new(text).size(12.0).color(theme.text_muted));
        });
    }

    pub fn empty_state(ui: &mut Ui, theme: UiTheme, content: EmptyStateContent) {
        ui.add_space(36.0);

        ui.vertical_centered(|ui| {
            let (icon_rect, _) = ui.allocate_exact_size(vec2(58.0, 58.0), Sense::hover());

            ui.painter()
                .circle_filled(icon_rect.center(), 28.0, theme.primary_soft);

            phosphor_icon(ui, icon_rect.center(), content.icon, theme.text, 26.0);

            ui.add_space(14.0);

            ui.label(
                RichText::new(content.title)
                    .size(14.0)
                    .strong()
                    .color(theme.text),
            );

            ui.add_space(6.0);

            ui.label(
                RichText::new(content.body)
                    .size(12.0)
                    .color(theme.text_muted),
            );
        });
    }

    pub fn framed_empty_state(ui: &mut Ui, theme: UiTheme, content: EmptyStateContent) {
        Frame::new()
            .fill(Color32::from_rgba_premultiplied(34, 34, 34, 90))
            .stroke(Stroke::new(1.0, theme.border))
            .corner_radius(12.0)
            .inner_margin(Margin::same(20))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());

                    ui.painter()
                        .circle_filled(icon_rect.center(), 20.0, theme.primary_soft);

                    phosphor_icon(ui, icon_rect.center(), content.icon, theme.text, 20.0);

                    ui.add_space(8.0);

                    ui.label(
                        RichText::new(content.title)
                            .size(14.0)
                            .strong()
                            .color(theme.text),
                    );

                    ui.add_space(4.0);

                    ui.label(
                        RichText::new(content.body)
                            .size(12.0)
                            .color(theme.text_muted),
                    );
                });
            });
    }
}
