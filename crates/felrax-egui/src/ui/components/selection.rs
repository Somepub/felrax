use super::tokens::*;
use super::{UiIcon, UiTheme, phosphor_icon};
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
        id: impl std::hash::Hash,
        value: &mut T,
        segments: &[Segment<T>],
    ) -> bool
    where
        T: Copy + PartialEq + std::hash::Hash,
    {
        Self::segmented_control_with_style(ui, theme, id, value, segments, SegmentStyle::Filled)
    }

    pub fn segmented_control_with_style<T>(
        ui: &mut Ui,
        theme: UiTheme,
        id: impl std::hash::Hash,
        value: &mut T,
        segments: &[Segment<T>],
        style: SegmentStyle,
    ) -> bool
    where
        T: Copy + PartialEq + std::hash::Hash,
    {
        if segments.is_empty() {
            return false;
        }

        let base_id = Id::new(id);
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
        id: impl std::hash::Hash,
        chip: ChoiceChip,
        label: &str,
        icon: UiIcon,
        active: bool,
    ) -> bool {
        let (rect, _) = ui.allocate_exact_size(vec2(chip.width, chip.height), Sense::hover());
        let response = ui.interact(rect, Id::new(id), Sense::click());

        let fill = if active {
            theme.primary
        } else if response.hovered() {
            theme.secondary_hover
        } else {
            theme.secondary
        };

        let text = if active {
            theme.primary_text
        } else {
            theme.text
        };

        let stroke = if active {
            Stroke::new(SW, theme.primary)
        } else {
            Stroke::new(SW, theme.border)
        };

        ui.painter().rect_filled(rect, R8, fill);

        ui.painter()
            .rect_stroke(rect, R8, stroke, eframe::egui::StrokeKind::Inside);

        let icon_color = if icon == UiIcon::MilSymbolInfantry {
            if active {
                theme.primary_text
            } else {
                theme.text
            }
        } else {
            text
        };
        phosphor_icon(
            ui,
            pos2(rect.left() + S16, rect.center().y),
            icon,
            icon_color,
            FS,
        );

        let text_rect = Rect::from_min_max(
            pos2(rect.left() + 36.0, rect.top()),
            pos2(rect.right() - S8, rect.bottom()),
        );

        if text_rect.width() > 0.0 {
            let galley = ui.painter().layout(
                label.to_owned(),
                FontId::proportional(FS),
                text,
                text_rect.width(),
            );

            let text_pos = pos2(
                text_rect.left(),
                text_rect.center().y - galley.size().y * 0.5,
            );

            ui.painter()
                .with_clip_rect(text_rect)
                .galley(text_pos, galley, text);
        }

        response.clicked()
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
        let response = ui.interact(rect, id, Sense::click());

        let fill = if active {
            theme.primary
        } else if response.hovered() {
            theme.secondary_hover
        } else {
            Color32::TRANSPARENT
        };

        let text = if active {
            theme.primary_text
        } else {
            theme.text_muted
        };

        ui.painter().rect_filled(rect, R7, fill);

        let text_pos = pos2(rect.center().x - S8, rect.center().y);
        let icon_pos = pos2(text_pos.x - 24.0, rect.center().y);

        phosphor_icon(ui, icon_pos, icon, text, FM);

        ui.painter().text(
            text_pos,
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(FM),
            text,
        );

        response.clicked()
    }
}
