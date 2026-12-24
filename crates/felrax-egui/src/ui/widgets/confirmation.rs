//! Confirmation dialogs shared by UI panels.

use crate::ui::components::{
    ComponentButtons, ComponentIcons, UiIcon, UiTheme,
    tokens::{FL, FM, R14, S8, S12, S16, SW},
};
use eframe::egui::{
    Align2, Area, Context, Frame, Id, Margin, Order, RichText, Sense, Stroke, pos2, vec2,
};

pub struct Confirmation<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub message: &'a str,
    pub confirm_label: &'a str,
    pub destructive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmationResult {
    Confirmed,
    Cancelled,
}

impl Confirmation<'_> {
    pub fn show(&self, ctx: &Context) -> Option<ConfirmationResult> {
        self.show_with_options(ctx, |_| {})
    }

    pub(crate) fn show_with_options(
        &self,
        ctx: &Context,
        options: impl FnOnce(&mut eframe::egui::Ui),
    ) -> Option<ConfirmationResult> {
        let theme = UiTheme::tactical_dark();
        let screen = ctx.content_rect();
        let mut result = None;

        Area::new(Id::unique((self.id, "backdrop")))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(rect, 0.0, theme.modal_scrim);
                if response.clicked() {
                    result = Some(ConfirmationResult::Cancelled);
                }
            });

        Area::new(Id::unique((self.id, "dialog")))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_width((screen.width() - 32.0).min(360.0));
                Frame::new()
                    .fill(theme.card)
                    .stroke(Stroke::new(SW, theme.border))
                    .corner_radius(R14)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                            ui.painter().circle_filled(
                                icon_rect.center(),
                                17.0,
                                if self.destructive {
                                    theme.danger_bg
                                } else {
                                    theme.primary_soft
                                },
                            );
                            ComponentIcons::paint(
                                ui,
                                icon_rect.center(),
                                if self.destructive {
                                    UiIcon::Alert
                                } else {
                                    UiIcon::Info
                                },
                                if self.destructive {
                                    theme.danger
                                } else {
                                    theme.primary
                                },
                                17.0,
                            );
                            ui.add_space(S8);
                            ui.label(
                                RichText::new(self.title)
                                    .size(FL)
                                    .strong()
                                    .color(theme.text),
                            );
                        });
                        ui.add_space(S12);
                        ui.label(RichText::new(self.message).size(FM).color(theme.text_muted));
                        options(ui);
                        ui.add_space(S16);
                        let width = ui.available_width();
                        let gap = S8;
                        let button_width = (width - gap) * 0.5;
                        let (row_rect, _) =
                            ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
                        let cancel_rect = eframe::egui::Rect::from_min_size(
                            row_rect.min,
                            vec2(button_width, 38.0),
                        );
                        let confirm_rect = eframe::egui::Rect::from_min_size(
                            pos2(cancel_rect.right() + gap, row_rect.top()),
                            vec2(button_width, 38.0),
                        );
                        if ComponentButtons::secondary_button(
                            ui,
                            cancel_rect,
                            theme,
                            "Cancel",
                            Id::unique((self.id, "cancel")),
                        ) {
                            result = Some(ConfirmationResult::Cancelled);
                        }
                        let confirmed = if self.destructive {
                            ComponentButtons::danger_button(
                                ui,
                                confirm_rect,
                                theme,
                                self.confirm_label,
                                Id::unique((self.id, "confirm")),
                            )
                        } else {
                            ComponentButtons::primary_button(
                                ui,
                                confirm_rect,
                                theme,
                                self.confirm_label,
                                Id::unique((self.id, "confirm")),
                            )
                        };
                        if confirmed {
                            result = Some(ConfirmationResult::Confirmed);
                        }
                    });
            });

        result
    }
}
