//! Radial menu interaction for reusable UI widgets.

use crate::ui::components::{
    ComponentIcons, UiIcon, UiTheme,
    tokens::{
        FMONO, MAP_RADIAL_DOT_RADIUS, MAP_RADIAL_RING_RADIUS, MAP_RADIAL_RING_W, R6, S2, S12, SW,
    },
};
use eframe::egui::{
    Align2, Area, Color32, FontId, Id, Key, Order, Pos2, Rect, Response, Sense, Shape, Stroke, Ui,
    Vec2, pos2, vec2,
};
use felrax_core::ui_profile;
use felrax_core::{coordinates::format_coordinates, profile::CoordinateFormat};
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialAction {
    Info,
    Chat,
    Delete,
    Send,
    AddItems,
    Task,
    SidebarShortcut,
    Edit,
    Move,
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
    pub clicked_action: Option<RadialAction>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapRadialMode {
    AddObject,
    SelectObject,
}

#[derive(Debug, Default)]
pub struct MapRadialResponse {
    pub clicked_action: Option<RadialAction>,
    pub menu_clicked: bool,
    pub close: bool,
}

pub struct MapRadialMenu<'a> {
    id: Id,
    mode: MapRadialMode,
    map_rect: Rect,
    center: Pos2,
    items: &'a [RadialItem],
    rotation: f32,
    chat_unread: bool,
    coordinates: Option<(f64, f64)>,
    coordinate_format: CoordinateFormat,
}

impl<'a> MapRadialMenu<'a> {
    pub fn new(
        id: impl std::hash::Hash + std::fmt::Debug,
        mode: MapRadialMode,
        map_rect: Rect,
        center: Pos2,
        items: &'a [RadialItem],
        coordinates: Option<(f64, f64)>,
        coordinate_format: CoordinateFormat,
    ) -> Self {
        Self {
            id: Id::unique(id),
            mode,
            map_rect,
            center,
            items,
            rotation: 0.0,
            chat_unread: false,
            coordinates,
            coordinate_format,
        }
    }

    pub(super) fn rotated(mut self, rotation: f32) -> Self {
        self.rotation = rotation;
        self
    }

    fn with_chat_unread(mut self, unread: bool) -> Self {
        self.chat_unread = unread;
        self
    }

    pub fn show(self, ui: &mut Ui) -> MapRadialResponse {
        let theme = UiTheme::tactical_dark();
        let backdrop_clicked = Area::new(self.id.with("backdrop"))
            .order(Order::Middle)
            .fixed_pos(self.map_rect.min)
            .movable(false)
            .interactable(true)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(self.map_rect.size());
                let rect = Rect::from_min_size(ui.min_rect().min, self.map_rect.size());
                ui.painter().rect_filled(rect, 0.0, theme.radial.backdrop);
                ui.interact(rect, self.id.with("backdrop_click"), Sense::click())
                    .clicked()
            })
            .inner;

        let style = RadialMenuStyle {
            center_fill: Color32::TRANSPARENT,
            center_stroke: Stroke::NONE,
            ..RadialMenuStyle::default()
        };
        let menu_size = style.outer_radius * 2.0 + 8.0;
        let menu_origin = self.center - Vec2::splat(menu_size * 0.5);
        let result = Area::new(self.id.with("foreground"))
            .order(Order::Foreground)
            .fixed_pos(menu_origin)
            .constrain(self.mode != MapRadialMode::AddObject)
            .movable(false)
            .interactable(true)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(Vec2::splat(menu_size));
                let result = RadialMenu::new(self.id.with("radial"), self.center, self.items)
                    .style(style)
                    .rotated(self.rotation)
                    .with_chat_unread(self.chat_unread)
                    .show(ui);
                if self.mode == MapRadialMode::AddObject {
                    let theme = UiTheme::tactical_dark();
                    ui.painter().circle_filled(
                        self.center,
                        MAP_RADIAL_DOT_RADIUS,
                        theme.map.placement,
                    );
                    ui.painter().circle_stroke(
                        self.center,
                        MAP_RADIAL_RING_RADIUS,
                        Stroke::new(MAP_RADIAL_RING_W, theme.text),
                    );
                }
                result
            })
            .inner;

        if let Some((latitude, longitude)) = self.coordinates {
            let mut offset = style.outer_radius + 17.0;
            if self.mode == MapRadialMode::AddObject
                && self.center.y + offset + 12.0 > self.map_rect.bottom()
                && self.center.y > self.map_rect.center().y
            {
                offset = -offset;
            }
            MapCoordinateBadge::new(
                self.id.with("coordinates"),
                self.center + vec2(0.0, offset),
                latitude,
                longitude,
                self.coordinate_format,
            )
            .show(ui);
        }

        MapRadialResponse {
            clicked_action: result.clicked_action,
            menu_clicked: result.response.clicked(),
            close: backdrop_clicked || ui.input(|input| input.key_pressed(Key::Escape)),
        }
    }
}

pub struct SelectObjectRadialMenu<'a>(MapRadialMenu<'a>);

impl<'a> SelectObjectRadialMenu<'a> {
    pub fn new(
        id: impl std::hash::Hash + std::fmt::Debug,
        map_rect: Rect,
        center: Pos2,
        items: &'a [RadialItem],
        coordinates: Option<(f64, f64)>,
        coordinate_format: CoordinateFormat,
    ) -> Self {
        Self(MapRadialMenu::new(
            id,
            MapRadialMode::SelectObject,
            map_rect,
            center,
            items,
            coordinates,
            coordinate_format,
        ))
    }

    pub(crate) fn with_chat_unread(mut self, unread: bool) -> Self {
        self.0 = self.0.with_chat_unread(unread);
        self
    }

    pub fn show(self, ui: &mut Ui) -> MapRadialResponse {
        self.0.show(ui)
    }
}

struct MapCoordinateBadge {
    id: Id,
    center: Pos2,
    latitude: f64,
    longitude: f64,
    coordinate_format: CoordinateFormat,
}

impl MapCoordinateBadge {
    fn new(
        id: Id,
        center: Pos2,
        latitude: f64,
        longitude: f64,
        coordinate_format: CoordinateFormat,
    ) -> Self {
        Self {
            id,
            center,
            latitude,
            longitude,
            coordinate_format,
        }
    }

    fn show(self, ui: &mut Ui) {
        let theme = UiTheme::tactical_dark();
        let size = vec2(190.0, 24.0);
        Area::new(self.id)
            .order(Order::Foreground)
            .fixed_pos(self.center - size * 0.5)
            .show(ui.ctx(), |ui| {
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                ui.painter().rect_filled(rect, R6, theme.radial.badge_bg);
                ui.painter().rect_stroke(
                    rect,
                    R6,
                    Stroke::new(SW, theme.radial.badge_border),
                    eframe::egui::StrokeKind::Inside,
                );
                let coordinates =
                    format_coordinates(self.coordinate_format, self.latitude, self.longitude);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    &coordinates,
                    FontId::monospace(FMONO),
                    theme.radial.badge_text,
                );
                if response.clicked() {
                    ui.ctx().copy_text(coordinates);
                }
            });
    }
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
        let theme = UiTheme::tactical_dark();
        let (inner_radius, outer_radius, icon_size) = if ui_profile::compact_ui() {
            (34.0, 72.0, 18.0)
        } else {
            (48.0, 98.0, 22.0)
        };

        Self {
            inner_radius,
            outer_radius,
            sector_gap: 0.035,
            arc_segments: 16,
            normal_fill: theme.radial.fill,
            hovered_fill: theme.radial.hover,
            disabled_fill: theme.radial.disabled,
            normal_stroke: Stroke::new(SW, theme.radial.stroke),
            hovered_stroke: Stroke::new(S2, theme.radial.hover_stroke),
            normal_icon_color: theme.radial.icon,
            hovered_icon_color: theme.radial.hover_icon,
            disabled_icon_color: theme.radial.disabled_icon,
            icon_size,
            center_fill: theme.radial.center,
            center_stroke: Stroke::new(MAP_RADIAL_RING_W, theme.radial.center_stroke),
        }
    }
}

pub struct RadialMenu<'a> {
    id: Id,
    center: Pos2,
    items: &'a [RadialItem],
    style: RadialMenuStyle,
    rotation: f32,
    chat_unread: bool,
}

impl<'a> RadialMenu<'a> {
    pub fn new(
        id: impl std::hash::Hash + std::fmt::Debug,
        center: Pos2,
        items: &'a [RadialItem],
    ) -> Self {
        Self {
            id: Id::unique(id),
            center,
            items,
            style: RadialMenuStyle::default(),
            rotation: 0.0,
            chat_unread: false,
        }
    }

    pub fn style(mut self, style: RadialMenuStyle) -> Self {
        self.style = style;
        self
    }

    pub(super) fn rotated(mut self, rotation: f32) -> Self {
        self.rotation = rotation;
        self
    }

    fn with_chat_unread(mut self, unread: bool) -> Self {
        self.chat_unread = unread;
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
                    self.rotation,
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
            clicked_action: clicked_action.flatten(),
        }
    }

    fn paint(&self, ui: &mut Ui, hovered_index: Option<usize>) {
        if self.items.is_empty() {
            return;
        }

        let theme = UiTheme::tactical_dark();
        ui.painter().circle_stroke(
            self.center,
            self.style.outer_radius + 8.0,
            Stroke::new(S12, theme.radial.outer_glow),
        );
        ui.painter().circle_stroke(
            self.center,
            self.style.outer_radius + 3.0,
            Stroke::new(S2, theme.radial.inner_glow),
        );
        ui.painter().circle_stroke(
            self.center,
            self.style.outer_radius,
            Stroke::new(SW, theme.radial.edge),
        );

        let sector_angle = TAU / self.items.len() as f32;
        let start_offset = self.rotation - FRAC_PI_2 - sector_angle * 0.5;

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

            if let RadialItem::Action {
                icon,
                action,
                enabled,
            } = item
            {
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
                let icon_size = if *icon == UiIcon::Chat {
                    self.style.icon_size + 4.0
                } else {
                    self.style.icon_size
                };
                ComponentIcons::paint(ui, icon_position, *icon, icon_color, icon_size);
                if self.chat_unread && *action == RadialAction::Chat {
                    ui.painter().circle_filled(
                        icon_position + vec2(icon_size * 0.45, -icon_size * 0.45),
                        5.0,
                        theme.toolbar_badge,
                    );
                }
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

pub fn marker_radial_items(
    target: RadialTarget,
    can_send: bool,
    can_edit: bool,
    can_move: bool,
) -> [RadialItem; 6] {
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
        RadialItem::Action {
            icon: UiIcon::Send,
            action: RadialAction::Send,
            enabled: target == RadialTarget::Feature && can_send,
        },
        RadialItem::Action {
            icon: UiIcon::Pencil,
            action: RadialAction::Edit,
            enabled: can_edit,
        },
        RadialItem::Action {
            icon: UiIcon::Move,
            action: RadialAction::Move,
            enabled: can_move,
        },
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
    rotation: f32,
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
    let start_offset = rotation - FRAC_PI_2 - sector_angle * 0.5;
    let pointer_angle = delta.y.atan2(delta.x);
    let normalized_angle = (pointer_angle - start_offset).rem_euclid(TAU);
    let index = (normalized_angle / sector_angle).floor() as usize;

    Some(index.min(item_count - 1))
}

#[cfg(test)]
mod tests {
    use super::super::add_map_radial::inward_rotation;
    use super::*;

    #[test]
    fn add_actions_stay_inside_and_clickable_at_edges_and_corners() {
        let rect = Rect::from_min_size(pos2(12., 30.), vec2(210., 230.));
        for (inner, outer) in [(34., 72.), (48., 98.)] {
            assert_eq!(inward_rotation(rect.center(), rect, outer), None);
            for center in [
                rect.left_top(),
                rect.right_top(),
                rect.left_bottom(),
                rect.right_bottom(),
                rect.center_top(),
                rect.center_bottom(),
                rect.left_center(),
                rect.right_center(),
            ] {
                let rotation = inward_rotation(center, rect, outer).unwrap();
                for index in 0..2 {
                    let angle = rotation - FRAC_PI_2 + index as f32 * TAU / 6.;
                    let icon = center + Vec2::angled(angle) * ((inner + outer) * 0.5);
                    assert!(rect.shrink(12.).contains(icon));
                    assert_eq!(
                        radial_item_at(icon, center, inner, outer, 6, rotation),
                        Some(index)
                    );
                }
            }
        }
    }
}
