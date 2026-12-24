//! Moving object handling for reusable UI widgets.

use crate::ui::components::ActionButtonSpec;
use crate::ui::components::{
    ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentIcons, UiIcon, UiTheme,
    tokens::{F9, F10},
};
use crate::ui::widget_margin::MapWidget;
use eframe::egui::{
    Align, Area, CornerRadius, Frame, Id, Layout, Margin, Order, Rect, RichText, Sense, Stroke, Ui,
    pos2, vec2,
};

pub struct MovingObjectIndicator;

impl MovingObjectIndicator {
    pub fn show(ui: &mut Ui, object_name: &str, toolbar_rect: Rect) -> bool {
        let theme = UiTheme::tactical_dark();
        let margins = MapWidget::MovingIndicator.margins(ui.ctx());
        let indicator_width = (toolbar_rect.width() - margins.left - margins.right).max(1.0);
        let mut cancelled = false;

        Area::new(Id::unique("moving_object_indicator"))
            .order(Order::Foreground)
            .fixed_pos(pos2(
                toolbar_rect.left() + margins.left,
                toolbar_rect.bottom() + margins.top,
            ))
            .show(ui.ctx(), |ui| {
                ui.set_width(indicator_width);
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    Frame::new()
                        .fill(theme.toolbar_bg)
                        .stroke(Stroke::new(1.0, theme.toolbar_border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (icon_rect, _) =
                                    ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                                ui.painter().circle_filled(
                                    icon_rect.center(),
                                    12.0,
                                    theme.primary_soft,
                                );
                                ComponentIcons::paint(
                                    ui,
                                    icon_rect.center(),
                                    UiIcon::Move,
                                    theme.primary,
                                    13.0,
                                );
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(format!("MOVING {object_name}"))
                                            .size(F10)
                                            .strong()
                                            .color(theme.text),
                                    );
                                    ui.label(
                                        RichText::new("Click the map to place")
                                            .size(F9)
                                            .color(theme.text_muted),
                                    );
                                });
                                ui.add_space(8.0);
                                if ComponentButtons::action_button(
                                    ui,
                                    ActionButtonSpec {
                                        theme,
                                        label: "Cancel",
                                        id: Id::unique("moving_object_cancel"),
                                        variant: ButtonVariant::Secondary,
                                        content: ButtonContent::Text,
                                        size: ButtonSize::Compact,
                                        enabled: true,
                                    },
                                ) {
                                    cancelled = true;
                                }
                            });
                        });
                });
            });

        cancelled
    }
}
