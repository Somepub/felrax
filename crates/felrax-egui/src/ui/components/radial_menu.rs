use super::tokens::*;
use super::{ComponentIcons, UiIcon, UiTheme, phosphor_icon};
use eframe::egui::{
    Align2, Color32, FontId, Id, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};
use std::f32::consts::{FRAC_PI_2, TAU};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialAction {
    Info,
    Chat,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialTarget {
    SelfMarker,
    Pli,
    Feature,
}

#[derive(Clone, Copy, Debug)]
pub enum RadialItem {
    Action {
        icon: UiIcon,
        action: RadialAction,
        enabled: bool,
    },
    Empty,
}

#[derive(Debug)]
pub struct RadialMenuResult {
    pub response: Response,
    pub hovered_index: Option<usize>,
    pub clicked_action: Option<RadialAction>,
}

#[derive(Clone, Copy, Debug)]
pub struct RadialMenuStyle {
    pub inner_radius: f32,
    pub outer_radius: f32,
    pub sector_gap: f32,
    pub arc_segments: usize,
    pub normal_fill: Color32,
    pub hovered_fill: Color32,
    pub disabled_fill: Color32,
    pub normal_stroke: Stroke,
    pub hovered_stroke: Stroke,
    pub normal_icon_color: Color32,
    pub hovered_icon_color: Color32,
    pub disabled_icon_color: Color32,
    pub icon_size: f32,
    pub center_fill: Color32,
    pub center_stroke: Stroke,
}

impl Default for RadialMenuStyle {
    fn default() -> Self {
        let (inner_radius, outer_radius, icon_size) =
            if cfg!(any(target_os = "android", feature = "android-preview")) {
                (42.0, 86.0, 22.0)
            } else {
                (48.0, 98.0, 22.0)
            };

        Self {
            inner_radius,
            outer_radius,
            sector_gap: 0.035,
            arc_segments: 16,
            normal_fill: Color32::from_rgba_unmultiplied(15, 15, 15, 225),
            hovered_fill: Color32::from_rgb(235, 205, 45),
            disabled_fill: Color32::from_rgba_unmultiplied(15, 15, 15, 110),
            normal_stroke: Stroke::new(1.0, Color32::from_gray(80)),
            hovered_stroke: Stroke::new(2.0, Color32::WHITE),
            normal_icon_color: Color32::WHITE,
            hovered_icon_color: Color32::BLACK,
            disabled_icon_color: Color32::from_gray(100),
            icon_size,
            center_fill: Color32::from_rgba_unmultiplied(10, 10, 10, 175),
            center_stroke: Stroke::new(1.5, Color32::from_gray(100)),
        }
    }
}

pub struct RadialMenu<'a> {
    id: Id,
    center: Pos2,
    items: &'a [RadialItem],
    style: RadialMenuStyle,
}

impl<'a> RadialMenu<'a> {
    pub fn new(id: impl std::hash::Hash, center: Pos2, items: &'a [RadialItem]) -> Self {
        Self {
            id: Id::new(id),
            center,
            items,
            style: RadialMenuStyle::default(),
        }
    }

    pub fn style(mut self, style: RadialMenuStyle) -> Self {
        self.style = style;
        self
    }

    pub fn show(self, ui: &mut Ui) -> RadialMenuResult {
        let menu_size = self.style.outer_radius * 2.0 + 8.0;
        let interaction_rect = Rect::from_center_size(self.center, Vec2::splat(menu_size));
        let response = ui.interact(interaction_rect, self.id, Sense::click());
        let pointer_position = ui.input(|input| {
            input
                .pointer
                .hover_pos()
                .or_else(|| input.pointer.interact_pos())
        });
        let hovered_index = pointer_position
            .and_then(|pointer| {
                radial_item_at(
                    pointer,
                    self.center,
                    self.style.inner_radius,
                    self.style.outer_radius,
                    self.items.len(),
                )
            })
            .filter(|index| {
                matches!(
                    self.items.get(*index),
                    Some(RadialItem::Action { enabled: true, .. })
                )
            });

        self.paint(ui, hovered_index);

        let clicked_action = response.clicked().then(|| {
            hovered_index.and_then(|index| match self.items.get(index) {
                Some(RadialItem::Action {
                    action,
                    enabled: true,
                    ..
                }) => Some(*action),
                _ => None,
            })
        });

        RadialMenuResult {
            response,
            hovered_index,
            clicked_action: clicked_action.flatten(),
        }
    }

    fn paint(&self, ui: &mut Ui, hovered_index: Option<usize>) {
        if self.items.is_empty() {
            return;
        }

        let sector_angle = TAU / self.items.len() as f32;
        let start_offset = -FRAC_PI_2 - sector_angle * 0.5;

        for (index, item) in self.items.iter().enumerate() {
            let angle_start = start_offset + index as f32 * sector_angle + self.style.sector_gap;
            let angle_end =
                start_offset + (index + 1) as f32 * sector_angle - self.style.sector_gap;
            let enabled = matches!(item, RadialItem::Action { enabled: true, .. });
            let hovered = enabled && hovered_index == Some(index);
            let fill = if hovered {
                self.style.hovered_fill
            } else if enabled {
                self.style.normal_fill
            } else {
                self.style.disabled_fill
            };
            let stroke = if hovered {
                self.style.hovered_stroke
            } else {
                self.style.normal_stroke
            };
            let points = annular_sector_points(
                self.center,
                self.style.inner_radius,
                self.style.outer_radius,
                angle_start,
                angle_end,
                self.style.arc_segments,
            );

            ui.painter()
                .add(Shape::convex_polygon(points, fill, stroke));

            if let RadialItem::Action { icon, enabled, .. } = item {
                let middle_angle = (angle_start + angle_end) * 0.5;
                let icon_radius = (self.style.inner_radius + self.style.outer_radius) * 0.5;
                let icon_position =
                    self.center + vec2(middle_angle.cos(), middle_angle.sin()) * icon_radius;
                let icon_color = if hovered {
                    self.style.hovered_icon_color
                } else if *enabled {
                    self.style.normal_icon_color
                } else {
                    self.style.disabled_icon_color
                };

                ComponentIcons::paint(ui, icon_position, *icon, icon_color, self.style.icon_size);
            }
        }

        ui.painter().circle_filled(
            self.center,
            self.style.inner_radius - 1.0,
            self.style.center_fill,
        );
        ui.painter().circle_stroke(
            self.center,
            self.style.inner_radius,
            self.style.center_stroke,
        );
    }
}

pub fn marker_radial_items(target: RadialTarget) -> [RadialItem; 6] {
    [
        RadialItem::Action {
            icon: UiIcon::Info,
            action: RadialAction::Info,
            enabled: true,
        },
        RadialItem::Action {
            icon: UiIcon::Chat,
            action: RadialAction::Chat,
            enabled: target == RadialTarget::Pli,
        },
        RadialItem::Action {
            icon: UiIcon::Trash,
            action: RadialAction::Delete,
            enabled: target != RadialTarget::SelfMarker,
        },
        RadialItem::Empty,
        RadialItem::Empty,
        RadialItem::Empty,
    ]
}

fn annular_sector_points(
    center: Pos2,
    inner_radius: f32,
    outer_radius: f32,
    start_angle: f32,
    end_angle: f32,
    segments: usize,
) -> Vec<Pos2> {
    let segments = segments.max(2);
    let mut points = Vec::with_capacity((segments + 1) * 2);

    for step in 0..=segments {
        let progress = step as f32 / segments as f32;
        let angle = start_angle + (end_angle - start_angle) * progress;
        points.push(pos2(
            center.x + angle.cos() * outer_radius,
            center.y + angle.sin() * outer_radius,
        ));
    }

    for step in (0..=segments).rev() {
        let progress = step as f32 / segments as f32;
        let angle = start_angle + (end_angle - start_angle) * progress;
        points.push(pos2(
            center.x + angle.cos() * inner_radius,
            center.y + angle.sin() * inner_radius,
        ));
    }

    points
}

fn radial_item_at(
    pointer: Pos2,
    center: Pos2,
    inner_radius: f32,
    outer_radius: f32,
    item_count: usize,
) -> Option<usize> {
    if item_count == 0 {
        return None;
    }

    let delta = pointer - center;
    let distance = delta.length();

    if distance < inner_radius || distance > outer_radius {
        return None;
    }

    let sector_angle = TAU / item_count as f32;
    let start_offset = -FRAC_PI_2 - sector_angle * 0.5;
    let pointer_angle = delta.y.atan2(delta.x);
    let normalized_angle = (pointer_angle - start_offset).rem_euclid(TAU);
    let index = (normalized_angle / sector_angle).floor() as usize;

    Some(index.min(item_count - 1))
}
