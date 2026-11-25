//! Military graphic placement for reusable UI widgets.

use crate::ui::components::ActionButtonSpec;
use crate::ui::{
    components::{ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, UiIcon, UiTheme},
    widget_margin::MapWidget,
};
use eframe::egui::{
    Align, Area, CornerRadius, Frame, Id, Layout, Margin, Order, Rect, RichText, Stroke, Ui, pos2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MilGraphicPlacementAction {
    None,
    Undo,
    Finish,
    Cancel,
}

pub struct MilGraphicPlacementIndicator;

impl MilGraphicPlacementIndicator {
    pub fn show(
        ui: &mut Ui,
        name: &str,
        point_count: usize,
        min_points: usize,
        can_finish: bool,
        toolbar_rect: Rect,
    ) -> MilGraphicPlacementAction {
        let theme = UiTheme::tactical_dark();
        let margins = MapWidget::PlacementIndicator.margins(ui.ctx());
        let width = (toolbar_rect.width() - margins.left - margins.right).max(1.0);
        let mut action = MilGraphicPlacementAction::None;

        Area::new(Id::unique("milgraphic_placement_indicator"))
            .order(Order::Foreground)
            .fixed_pos(pos2(
                toolbar_rect.left() + margins.left,
                toolbar_rect.bottom() + margins.top,
            ))
            .show(ui.ctx(), |ui| {
                ui.set_width(width);
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    Frame::new()
                        .fill(theme.toolbar_bg)
                        .stroke(Stroke::new(1.0, theme.toolbar_border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(format!("PLACING {}", name.to_uppercase()))
                                            .size(10.0)
                                            .strong()
                                            .color(theme.text),
                                    );
                                    let status = if point_count < min_points {
                                        format!(
                                            "Tap map · {point_count}/{min_points} points required"
                                        )
                                    } else {
                                        format!("Tap to add points · {point_count} placed")
                                    };
                                    ui.label(
                                        RichText::new(status).size(9.0).color(theme.text_muted),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ComponentButtons::action_button(
                                        ui,
                                        ActionButtonSpec {
                                            theme,
                                            label: "Cancel",
                                            id: Id::unique("milgraphic_cancel"),
                                            variant: ButtonVariant::Secondary,
                                            content: ButtonContent::Text,
                                            size: ButtonSize::Compact,
                                            enabled: true,
                                        },
                                    ) {
                                        action = MilGraphicPlacementAction::Cancel;
                                    }
                                    if ComponentButtons::action_button(
                                        ui,
                                        ActionButtonSpec {
                                            theme,
                                            label: "Finish",
                                            id: Id::unique("milgraphic_finish"),
                                            variant: ButtonVariant::Primary,
                                            content: ButtonContent::IconLeading(UiIcon::Check),
                                            size: ButtonSize::Compact,
                                            enabled: can_finish,
                                        },
                                    ) {
                                        action = MilGraphicPlacementAction::Finish;
                                    }
                                    if ComponentButtons::action_button(
                                        ui,
                                        ActionButtonSpec {
                                            theme,
                                            label: "Undo",
                                            id: Id::unique("milgraphic_undo"),
                                            variant: ButtonVariant::Secondary,
                                            content: ButtonContent::Text,
                                            size: ButtonSize::Compact,
                                            enabled: point_count > 0,
                                        },
                                    ) {
                                        action = MilGraphicPlacementAction::Undo;
                                    }
                                });
                            });
                        });
                });
            });

        action
    }
}
