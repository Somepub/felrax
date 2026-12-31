//! Military graphic placement and editing panels for reusable UI widgets.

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MilGraphicEditAction {
    Done,
    Undo,
    RemovePoint,
    Cancel,
}

struct PanelButton<A> {
    label: &'static str,
    id: &'static str,
    icon: Option<UiIcon>,
    enabled: bool,
    action: A,
}

fn show_panel<A: Copy, const N: usize>(
    ui: &mut Ui,
    title: &str,
    prompt: &str,
    buttons: [PanelButton<A>; N],
    toolbar_rect: Rect,
) -> (Option<A>, Rect) {
    let theme = UiTheme::tactical_dark();
    let margins = MapWidget::PlacementIndicator.margins(ui.ctx());
    let width = (toolbar_rect.width() - margins.left - margins.right).max(1.0);
    let mut pressed = None;
    let mut panel = Rect::NOTHING;

    Area::new(Id::unique("milgraphic_placement_indicator"))
        .order(Order::Foreground)
        .fixed_pos(pos2(
            toolbar_rect.left() + margins.left,
            toolbar_rect.bottom() + margins.top,
        ))
        .show(ui.ctx(), |ui| {
            ui.set_width(width);
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                let frame = Frame::new()
                    .fill(theme.toolbar_bg)
                    .stroke(Stroke::new(1.0, theme.toolbar_border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(title)
                                .size(10.0)
                                .strong()
                                .color(theme.text_muted),
                        );
                        ui.label(RichText::new(prompt).size(12.0).color(theme.text));
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            for button in buttons {
                                let (variant, content) = match button.icon {
                                    Some(icon) => {
                                        (ButtonVariant::Primary, ButtonContent::IconLeading(icon))
                                    }
                                    None => (ButtonVariant::Secondary, ButtonContent::Text),
                                };
                                if ComponentButtons::action_button(
                                    ui,
                                    ActionButtonSpec {
                                        theme,
                                        label: button.label,
                                        id: Id::unique(button.id),
                                        variant,
                                        content,
                                        size: ButtonSize::Compact,
                                        enabled: button.enabled,
                                    },
                                ) {
                                    pressed = Some(button.action);
                                }
                            }
                        });
                    });
                panel = frame.response.rect;
            });
        });

    (pressed, panel)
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
        let (pressed, _) = show_panel(
            ui,
            &format!("PLACING {}", name.to_uppercase()),
            prompt,
            [
                PanelButton {
                    label: "Finish",
                    id: "milgraphic_finish",
                    icon: Some(UiIcon::Check),
                    enabled: can_finish,
                    action: MilGraphicPlacementAction::Finish,
                },
                PanelButton {
                    label: "Undo",
                    id: "milgraphic_undo",
                    icon: None,
                    enabled: can_undo,
                    action: MilGraphicPlacementAction::Undo,
                },
                PanelButton {
                    label: "Cancel",
                    id: "milgraphic_cancel",
                    icon: None,
                    enabled: true,
                    action: MilGraphicPlacementAction::Cancel,
                },
            ],
            toolbar_rect,
        );
        pressed.unwrap_or(MilGraphicPlacementAction::None)
    }
}

pub struct MilGraphicEditPanel;

impl MilGraphicEditPanel {
    pub fn show(
        ui: &mut Ui,
        name: &str,
        prompt: &str,
        can_undo: bool,
        can_remove: bool,
        toolbar_rect: Rect,
    ) -> (Option<MilGraphicEditAction>, Rect) {
        show_panel(
            ui,
            &format!("EDITING {}", name.to_uppercase()),
            prompt,
            [
                PanelButton {
                    label: "Done",
                    id: "milgraphic_edit_done",
                    icon: Some(UiIcon::Check),
                    enabled: true,
                    action: MilGraphicEditAction::Done,
                },
                PanelButton {
                    label: "Undo",
                    id: "milgraphic_edit_undo",
                    icon: None,
                    enabled: can_undo,
                    action: MilGraphicEditAction::Undo,
                },
                PanelButton {
                    label: "Remove",
                    id: "milgraphic_edit_remove",
                    icon: None,
                    enabled: can_remove,
                    action: MilGraphicEditAction::RemovePoint,
                },
                PanelButton {
                    label: "Cancel",
                    id: "milgraphic_edit_cancel",
                    icon: None,
                    enabled: true,
                    action: MilGraphicEditAction::Cancel,
                },
            ],
            toolbar_rect,
        )
    }
}
