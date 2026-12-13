//! Panel controls handling for reusable UI components.

use super::tokens::{F8, F11, HEADER_ICON, R8, SW};
use super::{
    ButtonContent, ButtonVariant, ComponentButtons, ComponentDisplay, ComponentIcons, UiIcon,
    UiTheme,
};
use crate::ui::components::ButtonSpec;
use eframe::egui::{Align2, FontId, Id, Layout, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use felrax_core::text::ellipsize;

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
        id: impl std::hash::Hash + std::fmt::Debug,
        selected: &mut T,
        items: &[PanelControlItem<T>],
    ) -> bool
    where
        T: Copy + PartialEq + std::hash::Hash + std::fmt::Debug,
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

        let base_id = Id::unique(id);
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
        id: impl std::hash::Hash + std::fmt::Debug,
        icon: UiIcon,
        active: bool,
        tooltip: &str,
    ) -> bool {
        let (_, rect) = ui.allocate_space(vec2(PANEL_CONTROL_SIZE, PANEL_CONTROL_SIZE));
        let control_id = Id::unique(id);
        let response = ComponentButtons::button_response(
            ui,
            ButtonSpec {
                rect,
                theme,
                label: "",
                id: control_id,
                variant: if active {
                    ButtonVariant::Selected
                } else {
                    ButtonVariant::Secondary
                },
                content: ButtonContent::IconOnly(icon),
                enabled: true,
            },
        );
        response.on_hover_text(tooltip).clicked()
    }

    pub fn button_without_tooltip(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash + std::fmt::Debug,
        icon: UiIcon,
        active: bool,
    ) -> bool {
        let (_, rect) = ui.allocate_space(vec2(PANEL_CONTROL_SIZE, PANEL_CONTROL_SIZE));
        let response = ComponentButtons::button_response(
            ui,
            ButtonSpec {
                rect,
                theme,
                label: "",
                id: Id::unique(id),
                variant: if active {
                    ButtonVariant::Selected
                } else {
                    ButtonVariant::Secondary
                },
                content: ButtonContent::IconOnly(icon),
                enabled: true,
            },
        );
        response.clicked()
    }

    pub fn indicator(ui: &mut Ui, theme: UiTheme, icon: UiIcon, active: bool, tooltip: &str) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(PANEL_CONTROL_SIZE, PANEL_CONTROL_SIZE), Sense::hover());
        Self::paint(ui, rect, theme, icon, active, response.hovered());
        response.on_hover_text(tooltip);
    }

    pub fn labeled_indicator(
        ui: &mut Ui,
        theme: UiTheme,
        icon: UiIcon,
        eyebrow: &str,
        label: &str,
        tooltip: &str,
        width: f32,
    ) {
        let width = width.max(PANEL_CONTROL_SIZE);
        let (rect, response) =
            ui.allocate_exact_size(vec2(width, PANEL_CONTROL_SIZE), Sense::click());
        Self::paint_container(ui, rect, theme, true, response.hovered());

        if width < 72.0 {
            ComponentIcons::paint(ui, rect.center(), icon, theme.primary, HEADER_ICON);
            ComponentDisplay::hover_or_tap_tooltip(ui, &response, response.id, tooltip);
            return;
        }

        let icon_center = pos2(rect.left() + 20.0, rect.center().y);
        ComponentIcons::paint(ui, icon_center, icon, theme.primary, HEADER_ICON);

        let text_left = rect.left() + 38.0;
        let text_clip = Rect::from_min_max(
            pos2(text_left, rect.top() + 3.0),
            pos2(rect.right() - 8.0, rect.bottom() - 3.0),
        );
        let painter = ui.painter().with_clip_rect(text_clip);
        let display_label = ellipsize(label, ((text_clip.width() / 6.5).floor() as usize).max(2));
        if !eyebrow.is_empty() {
            painter.text(
                pos2(text_left, rect.center().y - 7.0),
                Align2::LEFT_CENTER,
                eyebrow.to_uppercase(),
                FontId::proportional(F8),
                theme.text_muted,
            );
        }
        painter.text(
            pos2(
                text_left,
                rect.center().y + if eyebrow.is_empty() { 0.0 } else { 7.0 },
            ),
            Align2::LEFT_CENTER,
            display_label,
            FontId::proportional(F11),
            theme.text,
        );

        ComponentDisplay::hover_or_tap_tooltip(ui, &response, response.id, tooltip);
    }

    fn paint(ui: &mut Ui, rect: Rect, theme: UiTheme, icon: UiIcon, active: bool, hovered: bool) {
        Self::paint_container(ui, rect, theme, active, hovered);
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

    fn paint_container(ui: &mut Ui, rect: Rect, theme: UiTheme, active: bool, hovered: bool) {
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
    }
}
