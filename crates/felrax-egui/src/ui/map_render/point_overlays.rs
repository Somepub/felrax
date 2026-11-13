//! Point and coordinate overlay rendering.

use felrax_core::text::ellipsize;

use felrax_core::felrax_message::Rgba;
use felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS;

use crate::ui::{
    app::FelraxUi,
    components::{UiTheme, paint_contrast_outlined_galley},
};
use eframe::egui::{Color32, FontId, Id, Pos2, Ui, vec2};
use felrax_core::{
    felrax_message::feature::Geom,
    map::{
        FEATURE_ICON_SIZE_POINTS, MapObjectPayload, MapSymbolSize, MarkerLabelSize,
        lat_lon_to_web_mercator,
    },
};
use galileo_types::cartesian::CartesianPoint2d as _;
use std::collections::HashSet;

const SELF_LABEL_HIDE_STATE: &str = "map_point_overlay_self_label_hide_state";
const SELF_LABEL_HIDE_RELEASE_PX: f32 = 8.0;
const POINT_LABEL_EDGE_GUTTER_PX: f32 = 5.0;

impl FelraxUi {
    pub(crate) fn paint_point_overlays(&self, ui: &mut Ui) {
        if !self.map_objects.markers_visible() {
            return;
        }

        let theme = UiTheme::tactical_dark();

        let overlays = {
            let state = self.runtime.map_state();
            let state = state.read();
            let hidden = state.hidden_feature_uids.read();
            let objects = state.object_info.read();
            objects
                .point_overlays()
                .filter(|info| !hidden.contains(&info.object_id))
                .filter_map(|info| {
                    let MapObjectPayload::Feature(feature) = &info.payload else {
                        return None;
                    };
                    let position = feature.pos.as_ref()?;
                    let color = feature
                        .style
                        .as_ref()
                        .and_then(|style| style.rgba.as_ref())
                        .map(|rgba| {
                            Color32::from_rgba_unmultiplied(
                                rgba.r as u8,
                                rgba.g as u8,
                                rgba.b as u8,
                                rgba.a as u8,
                            )
                        })
                        .unwrap_or(theme.text);
                    match feature.geom.as_ref()? {
                        Geom::PhosphorIcon(icon) => {
                            if icon.label.trim().is_empty() {
                                None
                            } else {
                                Some(PointOverlay::Text {
                                    object_id: info.object_id.clone(),
                                    latitude: position.lat,
                                    longitude: position.lon,
                                    value: icon.label.clone(),
                                    size: MarkerLabelSize::from_wire_value(icon.label_size),
                                    offset_y: -MapSymbolSize::render_points_at_points(
                                        MapSymbolSize::phosphor_icon_points(
                                            FEATURE_ICON_SIZE_POINTS,
                                        ),
                                    ) * 0.52,
                                    color: icon
                                        .label_rgba
                                        .as_ref()
                                        .map(rgba_color)
                                        .unwrap_or(theme.text),
                                })
                            }
                        }
                        Geom::Text(text) => Some(PointOverlay::Text {
                            object_id: info.object_id.clone(),
                            latitude: position.lat,
                            longitude: position.lon,
                            value: text.value.clone(),
                            size: MarkerLabelSize::from_wire_value(text.size),
                            offset_y: 0.0,
                            color,
                        }),
                        _ => None,
                    }
                })
                .collect::<Vec<_>>()
        };
        if overlays.is_empty() {
            return;
        }

        let hide_overlapping_map_objects = self
            .profile_store
            .profile()
            .read()
            .settings
            .hide_overlapping_map_objects;
        let map = self.map_state.map();
        let priority_marker_positions = self.priority_marker_positions(&map);
        let previous_self_hidden = ui.ctx().data(|data| {
            data.get_temp::<HashSet<String>>(Id::unique(SELF_LABEL_HIDE_STATE))
                .unwrap_or_default()
        });
        let mut current_self_hidden = HashSet::new();
        for overlay in overlays {
            let object_id = overlay.object_id().to_owned();
            let (latitude, longitude) = overlay.position();
            let Some(screen) = map
                .view()
                .map_to_screen(lat_lon_to_web_mercator(latitude, longitude))
            else {
                continue;
            };
            let center = self.map_rect.min + vec2(screen.x() as f32, screen.y() as f32);
            if !self.map_rect.contains(center) {
                continue;
            }
            let display = ellipsize(overlay.value(), MAP_TEXT_DISPLAY_MAX_CHARS);
            let font = FontId::proportional(overlay.size().points());
            let galley =
                ui.painter()
                    .layout_no_wrap(display.clone(), font.clone(), overlay.color());
            let glyph_bounds = galley.mesh_bounds;
            let min_label_left =
                self.map_rect.left() + POINT_LABEL_EDGE_GUTTER_PX - glyph_bounds.min.x;
            let max_label_left =
                (self.map_rect.right() - POINT_LABEL_EDGE_GUTTER_PX - glyph_bounds.max.x)
                    .max(min_label_left);
            let label_left =
                (center.x - galley.size().x * 0.5).clamp(min_label_left, max_label_left);
            let desired_label_top = center.y + overlay.offset_y() - galley.size().y;
            let min_label_top =
                self.map_rect.top() + POINT_LABEL_EDGE_GUTTER_PX - glyph_bounds.min.y;
            let max_label_top =
                (self.map_rect.bottom() - POINT_LABEL_EDGE_GUTTER_PX - glyph_bounds.max.y)
                    .max(min_label_top);
            let label_top = desired_label_top.clamp(min_label_top, max_label_top);
            let label_position = Pos2::new(label_left, label_top);
            let label_rect = eframe::egui::Rect::from_min_max(
                label_position + glyph_bounds.min.to_vec2(),
                label_position + glyph_bounds.max.to_vec2(),
            )
            .expand(POINT_LABEL_EDGE_GUTTER_PX);
            let self_marker_overlap = priority_marker_positions
                .iter()
                .find(|(_, _, is_self)| *is_self)
                .is_some_and(|(position, radius, _)| {
                    let distance = distance_to_rect(*position, label_rect);
                    let was_hidden = previous_self_hidden.contains(&object_id);
                    let overlaps = if was_hidden {
                        distance <= radius + SELF_LABEL_HIDE_RELEASE_PX
                    } else {
                        distance <= *radius
                    };
                    if overlaps {
                        current_self_hidden.insert(object_id.clone());
                    }
                    overlaps
                });
            if self_marker_overlap {
                continue;
            }
            let overlaps_priority_marker = priority_marker_positions
                .iter()
                .filter(|(_, _, is_self)| !is_self)
                .any(|(position, radius, _)| distance_to_rect(*position, label_rect) <= *radius);
            if hide_overlapping_map_objects && overlaps_priority_marker {
                continue;
            }
            match overlay {
                PointOverlay::Text { .. } if !display.trim().is_empty() => {
                    paint_contrast_outlined_galley(ui, label_position, galley, overlay.color());
                }
                PointOverlay::Text { .. } => {}
            }
        }
        ui.ctx().data_mut(|data| {
            data.insert_temp(Id::unique(SELF_LABEL_HIDE_STATE), current_self_hidden);
        });
    }

    fn priority_marker_positions(&self, map: &galileo::Map) -> Vec<(Pos2, f32, bool)> {
        let (pli_records, current_gps) = {
            let state = self.runtime.map_state();
            let state = state.read();
            (
                state
                    .pli
                    .read()
                    .entries()
                    .values()
                    .cloned()
                    .collect::<Vec<_>>(),
                state.current_gps.read().clone(),
            )
        };
        let mut positions =
            Vec::with_capacity(pli_records.len() + usize::from(current_gps.is_some()));

        for record in pli_records {
            if let Some(screen) = map
                .view()
                .map_to_screen(lat_lon_to_web_mercator(record.lat, record.lon))
            {
                positions.push((
                    self.map_rect.min + vec2(screen.x() as f32, screen.y() as f32),
                    MapSymbolSize::PliHexagon.points() * 1.5,
                    false,
                ));
            }
        }

        if let Some(gps) = current_gps
            && let Some(screen) = map
                .view()
                .map_to_screen(lat_lon_to_web_mercator(gps.latitude, gps.longitude))
        {
            positions.push((
                self.map_rect.min + vec2(screen.x() as f32, screen.y() as f32),
                MapSymbolSize::GpsMarker.render_points() * 1.5,
                true,
            ));
        }

        positions
    }
}

enum PointOverlay {
    Text {
        object_id: String,
        latitude: f64,
        longitude: f64,
        value: String,
        size: MarkerLabelSize,
        offset_y: f32,
        color: Color32,
    },
}

impl PointOverlay {
    fn object_id(&self) -> &str {
        match self {
            Self::Text { object_id, .. } => object_id,
        }
    }

    fn value(&self) -> &str {
        match self {
            Self::Text { value, .. } => value,
        }
    }

    fn size(&self) -> MarkerLabelSize {
        match self {
            Self::Text { size, .. } => *size,
        }
    }

    fn color(&self) -> Color32 {
        match self {
            Self::Text { color, .. } => *color,
        }
    }

    fn offset_y(&self) -> f32 {
        match self {
            Self::Text { offset_y, .. } => *offset_y,
        }
    }

    fn position(&self) -> (f64, f64) {
        match self {
            Self::Text {
                latitude,
                longitude,
                ..
            } => (*latitude, *longitude),
        }
    }
}

fn distance_to_rect(center: Pos2, rect: eframe::egui::Rect) -> f32 {
    let nearest = Pos2::new(
        center.x.clamp(rect.left(), rect.right()),
        center.y.clamp(rect.top(), rect.bottom()),
    );
    center.distance(nearest)
}

fn rgba_color(rgba: &Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba.r as u8, rgba.g as u8, rgba.b as u8, rgba.a as u8)
}
