//! Map object selection for reusable UI components.

use super::tokens::{R8, SW};
use super::{ButtonContent, ButtonVariant, ComponentButtons, UiIcon, UiTheme, phosphor_icon};
use crate::ui::components::ButtonSpec;
use eframe::egui::{Align2, Color32, FontId, Id, Rect, Sense, Stroke, Ui, pos2, vec2};

#[derive(Clone, Copy, Debug)]
pub struct Segment<T> {
    pub value: T,
    pub icon: UiIcon,
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentStyle {
    Filled,
    Ghost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChoiceChip {
    pub width: f32,
    pub height: f32,
}

impl Default for ChoiceChip {
    fn default() -> Self {
        Self {
            width: 92.0,
            height: 38.0,
        }
    }
}

pub struct ComponentSelection;

impl ComponentSelection {
    pub fn segmented_control<T>(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash + std::fmt::Debug,
        value: &mut T,
        segments: &[Segment<T>],
    ) -> bool
    where
        T: Copy + PartialEq + std::hash::Hash + std::fmt::Debug,
    {
        Self::segmented_control_with_style(ui, theme, id, value, segments, SegmentStyle::Filled)
    }

    pub fn segmented_control_with_style<T>(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash + std::fmt::Debug,
        value: &mut T,
        segments: &[Segment<T>],
        style: SegmentStyle,
    ) -> bool
    where
        T: Copy + PartialEq + std::hash::Hash + std::fmt::Debug,
    {
        if segments.is_empty() {
            return false;
        }

        let base_id = Id::unique(id);
        let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());

        if style == SegmentStyle::Filled {
            ui.painter().rect_filled(outer, R8, theme.input);

            ui.painter().rect_stroke(
                outer,
                R8,
                Stroke::new(SW, theme.border),
                eframe::egui::StrokeKind::Inside,
            );
        }

        let inner = outer.shrink(4.0);
        let gap = 4.0;
        let count = segments.len() as f32;
        let item_w = (inner.width() - gap * (count - 1.0)) / count;

        let mut changed = false;

        for (index, segment) in segments.iter().enumerate() {
            let x = inner.left() + index as f32 * (item_w + gap);
            let rect = Rect::from_min_size(pos2(x, inner.top()), vec2(item_w, inner.height()));

            if Self::segment_button(
                ui,
                theme,
                rect,
                base_id.with(segment.value),
                segment.icon,
                segment.label,
                *value == segment.value,
            ) {
                *value = segment.value;
                changed = true;
            }
        }

        changed
    }

    pub fn choice_chip(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash + std::fmt::Debug,
        chip: ChoiceChip,
        label: &str,
        icon: UiIcon,
        active: bool,
    ) -> bool {
        let (_, rect) = ui.allocate_space(vec2(chip.width, chip.height));
        ComponentButtons::button(
            ui,
            ButtonSpec {
                rect,
                theme,
                label,
                id: Id::unique(id),
                variant: if active {
                    ButtonVariant::Selected
                } else {
                    ButtonVariant::Secondary
                },
                content: ButtonContent::IconLeading(icon),
                enabled: true,
            },
        )
    }

    fn segment_button(
        ui: &mut Ui,
        theme: UiTheme,
        rect: Rect,
        id: Id,
        icon: UiIcon,
        label: &str,
        active: bool,
    ) -> bool {
        ComponentButtons::button(
            ui,
            ButtonSpec {
                rect,
                theme,
                label,
                id,
                variant: if active {
                    ButtonVariant::Selected
                } else {
                    ButtonVariant::Ghost
                },
                content: ButtonContent::IconLeading(icon),
                enabled: true,
            },
        )
    }
}
