//! Point and coordinate overlay rendering.

use crate::ui::{
    app::FelraxUi,
    components::{UiTheme, paint_contrast_outlined_galley},
};
use eframe::egui::{Color32, FontId, Galley, Id, Pos2, Ui, vec2};
use felrax_core::felrax_message::Rgba;
use felrax_core::text::MAP_TEXT_DISPLAY_MAX_CHARS;
use felrax_core::text::ellipsize;
use felrax_core::{
    felrax_message::feature::Geom,
    map::{MapObjectPayload, MapSymbolSize, MarkerLabelSize, lat_lon_to_web_mercator},
};
use galileo_types::cartesian::CartesianPoint2d as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use web_time::{Duration, Instant};

const SELF_LABEL_HIDE_STATE: &str = "map_point_overlay_self_label_hide_state";
const POINT_OVERLAY_SNAPSHOT: &str = "map_point_overlay_snapshot";
const SELF_LABEL_HIDE_RELEASE_PX: f32 = 8.0;
const POINT_LABEL_EDGE_GUTTER_PX: f32 = 5.0;
const MARKER_GRID_CELL_PX: f32 = 64.0;
const MAX_MARKER_RADIUS_PX: f32 = 32.0;

impl FelraxUi {
    pub(crate) fn paint_point_overlays(&self, ui: &mut Ui) -> Arc<HashMap<String, [f32; 4]>> {
        let mut bounds = HashMap::new();
        self.draw_point_overlays(ui, &mut bounds);
        let bounds = Arc::new(bounds);
        if let Some(renderer) = self.runtime.renderer().try_read() {
            renderer.set_text_bounds(bounds.clone());
        } else {
            ui.ctx().request_repaint();
        }
        bounds
    }

    fn draw_point_overlays(&self, ui: &mut Ui, bounds: &mut HashMap<String, [f32; 4]>) {
        if !self.map_objects.markers_visible() {
            return;
        }

        let profile_startup = self.startup_started_at.elapsed() < Duration::from_secs(10);
        let theme = UiTheme::tactical_dark();
        let collection_started_at = Instant::now();
        let snapshot_id = Id::unique(POINT_OVERLAY_SNAPSHOT);
        let cached_snapshot = ui
            .ctx()
            .data(|data| data.get_temp::<Arc<PointOverlaySnapshot>>(snapshot_id));
        let updated_snapshot = self.collect_point_overlay_snapshot(theme).map(Arc::new);
        let collection_us = collection_started_at.elapsed().as_micros();
        if let Some(snapshot) = &updated_snapshot {
            ui.ctx()
                .data_mut(|data| data.insert_temp(snapshot_id, snapshot.clone()));
        } else {
            ui.ctx().request_repaint();
        }
        let Some(snapshot) = updated_snapshot.or(cached_snapshot) else {
            return;
        };
        let overlay_count = snapshot.overlays.len();
        if overlay_count == 0 {
            return;
        }

        let view = self.map_state.last_rendered_view().cloned();
        let Some(view) = view else {
            ui.ctx().request_repaint();
            return;
        };

        let index_started_at = Instant::now();
        let mut priority_marker_grid = HashMap::<(i32, i32), Vec<(Pos2, f32)>>::new();
        let mut self_marker = None;
        if snapshot.hide_overlapping_map_objects {
            for (latitude, longitude, is_self) in &snapshot.priority_marker_positions {
                let Some(screen) =
                    view.map_to_screen(lat_lon_to_web_mercator(*latitude, *longitude))
                else {
                    continue;
                };
                let position = self.map_rect.min + vec2(screen.x() as f32, screen.y() as f32);
                let radius = if *is_self {
                    MapSymbolSize::GpsMarker.render_points()
                        * self.marker_sizes.scale(self.marker_sizes.own)
                        * 1.5
                } else {
                    MapSymbolSize::PliHexagon.points()
                        * self.marker_sizes.scale(self.marker_sizes.team)
                        * 1.5
                };
                if *is_self {
                    self_marker = Some((position, radius));
                } else {
                    priority_marker_grid
                        .entry(marker_grid_cell(position, self.map_rect.min))
                        .or_default()
                        .push((position, radius));
                }
            }
        } else if let Some((latitude, longitude, _)) = snapshot
            .priority_marker_positions
            .iter()
            .find(|(_, _, is_self)| *is_self)
            && let Some(screen) = view.map_to_screen(lat_lon_to_web_mercator(*latitude, *longitude))
        {
            self_marker = Some((
                self.map_rect.min + vec2(screen.x() as f32, screen.y() as f32),
                MapSymbolSize::GpsMarker.render_points()
                    * self.marker_sizes.scale(self.marker_sizes.own)
                    * 1.5,
            ));
        }
        let index_us = index_started_at.elapsed().as_micros();
        let previous_self_hidden = ui.ctx().data(|data| {
            data.get_temp::<HashSet<String>>(Id::unique(SELF_LABEL_HIDE_STATE))
                .unwrap_or_default()
        });
        let mut current_self_hidden = HashSet::new();
        let drawing_started_at = Instant::now();
        for overlay in &snapshot.overlays {
            let object_id = overlay.object_id();
            let (latitude, longitude) = overlay.position();
            let Some(screen) = view.map_to_screen(lat_lon_to_web_mercator(latitude, longitude))
            else {
                continue;
            };
            let center = self.map_rect.min + vec2(screen.x() as f32, screen.y() as f32);
            if !self.map_rect.contains(center) {
                continue;
            }
            let Some(galley) = layout_label(
                ui,
                overlay.value(),
                FontId::proportional(overlay.size().points()),
                overlay.color(),
            ) else {
                continue;
            };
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
            let self_marker_overlap = self_marker.is_some_and(|(position, radius)| {
                let distance = distance_to_rect(position, label_rect);
                let was_hidden = previous_self_hidden.contains(object_id);
                let overlaps = if was_hidden {
                    distance <= radius + SELF_LABEL_HIDE_RELEASE_PX
                } else {
                    distance <= radius
                };
                if overlaps {
                    current_self_hidden.insert(object_id.to_owned());
                }
                overlaps
            });
            if self_marker_overlap {
                continue;
            }
            let overlaps_priority_marker = if snapshot.hide_overlapping_map_objects {
                nearby_priority_markers(&priority_marker_grid, label_rect, self.map_rect.min)
                    .any(|(position, radius)| distance_to_rect(*position, label_rect) <= *radius)
            } else {
                false
            };
            if snapshot.hide_overlapping_map_objects && overlaps_priority_marker {
                continue;
            }
            let min = label_rect.min - center;
            let max = label_rect.max - center;
            bounds.insert(object_id.to_owned(), [min.x, min.y, max.x, max.y]);
            paint_contrast_outlined_galley(ui, label_position, galley, overlay.color());
        }
        ui.ctx().data_mut(|data| {
            data.insert_temp(Id::unique(SELF_LABEL_HIDE_STATE), current_self_hidden)
        });
        let drawing_us = drawing_started_at.elapsed().as_micros();
        if profile_startup && collection_us + index_us + drawing_us >= 10_000 {
            log::warn!(
                "Felrax point-overlay startup stages overlays={} collect_us={} marker_index_us={} draw_us={}",
                overlay_count,
                collection_us,
                index_us,
                drawing_us
            );
        }
    }

    fn collect_point_overlay_snapshot(&self, theme: UiTheme) -> Option<PointOverlaySnapshot> {
        let profile_store = self.profile_store.profile();
        let profile = profile_store.try_read()?;
        let hide_overlapping_map_objects = profile.settings.hide_overlapping_map_objects;
        drop(profile);

        let state_handle = self.runtime.map_state();
        let state = state_handle.try_read()?;
        let hidden = state.hidden_feature_uids.try_read()?;
        let objects = state.object_info.try_read()?;
        let pli = state.pli.try_read()?;
        let current_gps = state.current_gps.try_read()?;
        let overlays = objects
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
                                    MapSymbolSize::phosphor_icon_points(icon.size_points),
                                ) * self.marker_sizes.icon_scale(&icon.name)
                                    * MapSymbolSize::FeatureLabelOffsetScale.points(),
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
            .collect::<Vec<_>>();
        let mut priority_marker_positions = pli
            .entries()
            .values()
            .map(|record| (record.lat, record.lon, false))
            .collect::<Vec<_>>();
        if let Some(gps) = current_gps.as_ref() {
            priority_marker_positions.push((gps.latitude, gps.longitude, true));
        }

        Some(PointOverlaySnapshot {
            overlays,
            priority_marker_positions,
            hide_overlapping_map_objects,
        })
    }
}

struct PointOverlaySnapshot {
    overlays: Vec<PointOverlay>,
    priority_marker_positions: Vec<(f64, f64, bool)>,
    hide_overlapping_map_objects: bool,
}

fn marker_grid_cell(position: Pos2, origin: Pos2) -> (i32, i32) {
    (
        ((position.x - origin.x) / MARKER_GRID_CELL_PX).floor() as i32,
        ((position.y - origin.y) / MARKER_GRID_CELL_PX).floor() as i32,
    )
}

fn nearby_priority_markers(
    grid: &HashMap<(i32, i32), Vec<(Pos2, f32)>>,
    rect: eframe::egui::Rect,
    origin: Pos2,
) -> impl Iterator<Item = &(Pos2, f32)> + '_ {
    let query = rect.expand(MAX_MARKER_RADIUS_PX);
    let (min_x, min_y) = marker_grid_cell(query.min, origin);
    let (max_x, max_y) = marker_grid_cell(query.max, origin);
    (min_x..=max_x).flat_map(move |x| {
        (min_y..=max_y).flat_map(move |y| grid.get(&(x, y)).into_iter().flatten())
    })
}

#[derive(Clone)]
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

fn layout_label(ui: &Ui, value: &str, font: FontId, color: Color32) -> Option<Arc<Galley>> {
    let display = ellipsize(value, MAP_TEXT_DISPLAY_MAX_CHARS);
    if display.trim().is_empty() {
        return None;
    }
    let galley = ui.painter().layout_no_wrap(display, font, color);
    // Text without visible glyphs can have Rect::NOTHING as its mesh bounds.
    let bounds = galley.mesh_bounds;
    (bounds.is_finite() && bounds.is_positive()).then_some(galley)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_map_text_skips_overlap_checks_until_visible() {
        let ctx = eframe::egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let layout = |text| layout_label(ui, text, FontId::proportional(16.0), Color32::WHITE);
            for text in ["", "  ", "\n", "\u{200b}"] {
                assert!(layout(text).is_none(), "{text:?}");
            }
            let bounds = layout("Marker").unwrap().mesh_bounds;
            assert_eq!(distance_to_rect(bounds.center(), bounds), 0.0);
            assert!(layout("").is_none());
        });
        output.textures_delta.clear();
    }
}
