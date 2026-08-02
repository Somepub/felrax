use super::tokens::*;
use super::{ComponentIcons, UiIcon, UiTheme};
use eframe::egui::{Id, Layout, Rect, Sense, Stroke, Ui, UiBuilder, vec2};

pub const PANEL_CONTROL_SIZE: f32 = 36.0;
pub const PANEL_CONTROL_GAP: f32 = 6.0;

#[derive(Clone, Copy, Debug)]
pub struct PanelControlItem<T> {
    pub value: T,
    pub icon: UiIcon,
    pub label: &'static str,
}

pub struct ComponentPanelControls;

impl ComponentPanelControls {
    pub fn selection<T>(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash,
        selected: &mut T,
        items: &[PanelControlItem<T>],
    ) -> bool
    where
        T: Copy + PartialEq + std::hash::Hash,
    {
        if items.is_empty() {
            return false;
        }

        let width = items.len() as f32 * PANEL_CONTROL_SIZE
            + items.len().saturating_sub(1) as f32 * PANEL_CONTROL_GAP;
        let (rect, _) = ui.allocate_exact_size(vec2(width, PANEL_CONTROL_SIZE), Sense::hover());
        let mut controls_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(eframe::egui::Align::Center)),
        );
        controls_ui.spacing_mut().item_spacing.x = PANEL_CONTROL_GAP;

        let base_id = Id::new(id);
        let mut changed = false;
        for item in items {
            if Self::button(
                &mut controls_ui,
                theme,
                base_id.with(item.value),
                item.icon,
                *selected == item.value,
                item.label,
            ) {
                *selected = item.value;
                changed = true;
            }
        }
        changed
    }

    pub fn button(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash,
        icon: UiIcon,
        active: bool,
        tooltip: &str,
    ) -> bool {
        let (rect, _) =
            ui.allocate_exact_size(vec2(PANEL_CONTROL_SIZE, PANEL_CONTROL_SIZE), Sense::hover());
        let response = ui.interact(rect, Id::new(id), Sense::click());
        Self::paint(ui, rect, theme, icon, active, response.hovered());

        response.on_hover_text(tooltip).clicked()
    }

    pub fn indicator(ui: &mut Ui, theme: UiTheme, icon: UiIcon, active: bool, tooltip: &str) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(PANEL_CONTROL_SIZE, PANEL_CONTROL_SIZE), Sense::hover());
        Self::paint(ui, rect, theme, icon, active, response.hovered());
        response.on_hover_text(tooltip);
    }

    fn paint(ui: &mut Ui, rect: Rect, theme: UiTheme, icon: UiIcon, active: bool, hovered: bool) {
        let fill = if active {
            theme.primary_soft
        } else if hovered {
            theme.card_hover
        } else {
            theme.card
        };

        ui.painter().rect_filled(rect, R8, fill);
        ui.painter().rect_stroke(
            rect,
            R8,
            Stroke::new(SW, theme.border),
            eframe::egui::StrokeKind::Inside,
        );
        ComponentIcons::paint(
            ui,
            rect.center(),
            icon,
            if active {
                theme.primary
            } else {
                theme.text_muted
            },
            15.0,
        );
    }
}
