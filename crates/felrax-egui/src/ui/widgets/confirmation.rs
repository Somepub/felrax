use crate::ui::components::{ComponentIcons, UiIcon, UiTheme, tokens::*};
use eframe::egui::{
    Align2, Area, Color32, Context, Frame, Id, Margin, Order, RichText, Sense, Stroke, vec2,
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
        let theme = UiTheme::tactical_dark();
        let screen = ctx.content_rect();
        let mut result = None;

        Area::new(Id::new((self.id, "backdrop")))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(165));
                if response.clicked() {
                    result = Some(ConfirmationResult::Cancelled);
                }
            });

        Area::new(Id::new((self.id, "dialog")))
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
                        ui.add_space(S16);
                        ui.columns(2, |columns| {
                            if columns[0].button("Cancel").clicked() {
                                result = Some(ConfirmationResult::Cancelled);
                            }
                            let button = eframe::egui::Button::new(
                                RichText::new(self.confirm_label).color(Color32::WHITE),
                            )
                            .fill(if self.destructive {
                                theme.danger
                            } else {
                                theme.primary
                            });
                            if columns[1]
                                .add_sized([columns[1].available_width(), 36.0], button)
                                .clicked()
                            {
                                result = Some(ConfirmationResult::Confirmed);
                            }
                        });
                    });
            });

        result
    }
}
