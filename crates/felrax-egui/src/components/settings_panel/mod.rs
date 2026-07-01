mod sections;
mod widgets;

use crate::components::UiStateHandle;
use eframe::egui::{Area, Color32, Frame, Id, Margin, Order, Rect, Ui, pos2, vec2};
use felrax_core::profile::ProfileStoreHandle;

pub(crate) const SETTINGS_PANEL_W: f32 = 430.0;
pub(crate) const HEADER_H: f32 = 76.0;
pub(crate) const FOOTER_H: f32 = 64.0;
pub(crate) const PORTRAIT_HEIGHT_FRACTION: f32 = 0.45;

#[derive(Clone, Copy)]
pub(crate) struct SettingsColors {
    pub bg: Color32,
    pub header: Color32,
    pub card: Color32,
    pub input: Color32,
    pub input_hover: Color32,
    pub border: Color32,
    pub border_soft: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub section: Color32,
    pub primary: Color32,
    pub primary_soft: Color32,
    pub primary_text: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_border: Color32,
    pub secondary: Color32,
    pub secondary_hover: Color32,
}

impl SettingsColors {
    pub fn v0() -> Self {
        Self {
            bg: Color32::from_rgb(18, 18, 18),
            header: Color32::from_rgb(18, 18, 18),
            card: Color32::from_rgb(23, 23, 23),
            input: Color32::from_rgb(64, 64, 64),
            input_hover: Color32::from_rgb(75, 75, 75),
            border: Color32::from_rgb(54, 54, 54),
            border_soft: Color32::from_rgba_premultiplied(255, 255, 255, 18),
            text: Color32::from_rgb(245, 245, 245),
            text_muted: Color32::from_rgb(161, 161, 170),
            section: Color32::from_rgb(176, 190, 204),
            primary: Color32::from_rgb(235, 236, 238),
            primary_soft: Color32::from_rgb(43, 45, 51),
            primary_text: Color32::from_rgb(18, 18, 18),
            danger: Color32::from_rgb(255, 132, 140),
            danger_bg: Color32::from_rgb(58, 21, 27),
            danger_border: Color32::from_rgb(140, 56, 64),
            secondary: Color32::from_rgb(34, 34, 34),
            secondary_hover: Color32::from_rgb(43, 43, 43),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum SettingsIcon {
    Settings,
    Radio,
    MapPin,
    Check,
    Close,
}

pub struct SettingsPanel {
    menu_state: UiStateHandle,
    profile_store: ProfileStoreHandle,
}

impl SettingsPanel {
    pub fn new(menu_state: UiStateHandle, profile_store: ProfileStoreHandle) -> Self {
        Self {
            menu_state,
            profile_store,
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        if !self.menu_state.read().show_settings {
            return;
        }

        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let colors = SettingsColors::v0();
        let portrait = screen.height() > screen.width();

        let panel_rect = if portrait {
            let height = (screen.height() * PORTRAIT_HEIGHT_FRACTION).clamp(300.0, screen.height());

            Rect::from_min_max(
                pos2(screen.left(), screen.bottom() - height),
                pos2(screen.right(), screen.bottom()),
            )
        } else {
            let width = SETTINGS_PANEL_W.min(screen.width());

            Rect::from_min_max(
                pos2(screen.right() - width, screen.top()),
                pos2(screen.right(), screen.bottom()),
            )
        };

        Area::new(Id::new("settings_panel"))
            .order(Order::Foreground)
            .fixed_pos(panel_rect.min)
            .show(&ctx, |ui| {
                ui.set_min_size(panel_rect.size());
                ui.set_max_size(panel_rect.size());

                Frame::new()
                    .fill(colors.bg)
                    .inner_margin(Margin::same(0))
                    .show(ui, |ui| {
                        ui.set_min_size(panel_rect.size());
                        ui.set_max_size(panel_rect.size());

                        let full = ui.max_rect();

                        if portrait {
                            let handle = Rect::from_center_size(
                                pos2(full.center().x, full.top() + 10.0),
                                vec2(42.0, 4.0),
                            );

                            ui.painter().rect_filled(
                                handle,
                                2.0,
                                Color32::from_rgba_premultiplied(255, 255, 255, 44),
                            );
                        }

                        self.show_main(ui, full, colors);
                    });
            });
    }

    fn show_main(&self, ui: &mut Ui, rect: Rect, colors: SettingsColors) {
        let header_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + HEADER_H));
        let footer_rect = Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - FOOTER_H),
            pos2(rect.right(), rect.bottom()),
        );
        let body_rect = Rect::from_min_max(
            pos2(rect.left(), header_rect.bottom()),
            pos2(rect.right(), footer_rect.top()),
        );

        self.show_header(ui, header_rect, colors);
        self.show_body(ui, body_rect, colors);
        self.show_footer(ui, footer_rect, colors);
    }
}
