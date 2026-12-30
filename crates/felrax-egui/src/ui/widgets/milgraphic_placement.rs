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
        prompt: &str,
        can_undo: bool,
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
                            ui.label(
                                RichText::new(format!("PLACING {}", name.to_uppercase()))
                                    .size(10.0)
                                    .strong()
                                    .color(theme.text_muted),
                            );
                            ui.label(RichText::new(prompt).size(12.0).color(theme.text));
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                for (label, id, icon, enabled, pressed) in [
                                    (
                                        "Finish",
                                        "milgraphic_finish",
                                        Some(UiIcon::Check),
                                        can_finish,
                                        MilGraphicPlacementAction::Finish,
                                    ),
                                    (
                                        "Undo",
                                        "milgraphic_undo",
                                        None,
                                        can_undo,
                                        MilGraphicPlacementAction::Undo,
                                    ),
                                    (
                                        "Cancel",
                                        "milgraphic_cancel",
                                        None,
                                        true,
                                        MilGraphicPlacementAction::Cancel,
                                    ),
                                ] {
                                    let (variant, content) = match icon {
                                        Some(icon) => (
                                            ButtonVariant::Primary,
                                            ButtonContent::IconLeading(icon),
                                        ),
                                        None => (ButtonVariant::Secondary, ButtonContent::Text),
                                    };
                                    if ComponentButtons::action_button(
                                        ui,
                                        ActionButtonSpec {
                                            theme,
                                            label,
                                            id: Id::unique(id),
                                            variant,
                                            content,
                                            size: ButtonSize::Compact,
                                            enabled,
                                        },
                                    ) {
                                        action = pressed;
                                    }
                                }
                            });
                        });
                });
            });

        action
    }
}
