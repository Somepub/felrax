//! Display handling for reusable UI components.

use super::tokens::{FM, FS, R10, R12, S8, S14, S36, SW};
use super::{UiIcon, UiTheme, phosphor_icon};
use eframe::egui::{
    Align2, Color32, FontId, Frame, Id, Margin, Rect, Response, RichText, Sense, Stroke, Ui, vec2,
};
use felrax_core::ui_profile;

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
    pub fn hover_or_tap_tooltip(ui: &mut Ui, response: &Response, id: Id, text: &str) {
        Self::tooltip(ui, response, id, text, true);
    }

    pub fn tooltip(ui: &mut Ui, response: &Response, id: Id, text: &str, tap_enabled: bool) {
        let until_id = id.with("tooltip_until");
        let now = ui.input(|input| input.time);
        let touch_platform = ui_profile::compact_ui();
        if tap_enabled && touch_platform && response.clicked() {
            ui.ctx()
                .data_mut(|data| data.insert_temp(until_id, now + 3.0));
        }
        let tapped = tap_enabled
            && touch_platform
            && ui.ctx().data(|data| {
                data.get_temp::<f64>(until_id)
                    .is_some_and(|until| now < until)
            });
        response.clone().on_hover_text(text);
        if tapped {
            eframe::egui::Tooltip::for_widget(response).show(|ui| {
                ui.set_max_width(260.0);
                ui.label(text);
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    pub fn status_pill(ui: &Ui, rect: Rect, theme: UiTheme, text: &str, state: PillState) {
        let active = state == PillState::Active;

        let fill = if active {
            theme.pill_active_bg
        } else {
            theme.pill_inactive_bg
        };

        ui.painter().rect_filled(rect, R10, fill);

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

            ui.label(RichText::new(text).size(FS).color(theme.text_muted));
        });
    }

    pub fn empty_state(ui: &mut Ui, theme: UiTheme, content: EmptyStateContent) {
        ui.add_space(S36);

        ui.vertical_centered(|ui| {
            let (icon_rect, _) = ui.allocate_exact_size(vec2(58.0, 58.0), Sense::hover());

            ui.painter()
                .circle_filled(icon_rect.center(), 28.0, theme.primary_soft);

            phosphor_icon(ui, icon_rect.center(), content.icon, theme.text, 26.0);

            ui.add_space(S14);

            ui.label(
                RichText::new(content.title)
                    .size(FM)
                    .strong()
                    .color(theme.text),
            );

            ui.add_space(6.0);

            ui.label(RichText::new(content.body).size(FS).color(theme.text_muted));
        });
    }

    pub fn framed_empty_state(ui: &mut Ui, theme: UiTheme, content: EmptyStateContent) {
        Frame::new()
            .fill(theme.empty_frame_bg)
            .stroke(Stroke::new(SW, theme.border))
            .corner_radius(R12)
            .inner_margin(Margin::same(20))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());

                    ui.painter()
                        .circle_filled(icon_rect.center(), 20.0, theme.primary_soft);

                    phosphor_icon(ui, icon_rect.center(), content.icon, theme.text, 20.0);

                    ui.add_space(S8);

                    ui.label(
                        RichText::new(content.title)
                            .size(FM)
                            .strong()
                            .color(theme.text),
                    );

                    ui.add_space(4.0);

                    ui.label(RichText::new(content.body).size(FS).color(theme.text_muted));
                });
            });
    }
}
