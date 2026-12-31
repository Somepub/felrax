use super::{LayerType, MapObjectLayer, MapRenderer, ShapeStyle};
use crate::{map::MapSymbolSize, ui_profile::map_render_target_scale};
use galileo::{Map, layer::FeatureId};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geometry::Geom,
};

impl MapRenderer {
    pub fn features_at_screen_position(
        &self,
        map: &mut Map,
        screen_position: Point2,
        self_uid: &str,
    ) -> Vec<String> {
        let mut hits = Vec::new();

        if self.object_layer_visible(map, MapObjectLayer::Pli) {
            if self.self_marker.hit_test(map, screen_position) {
                log::trace!("Selection hit-test matched self marker uid={self_uid}");
                hits.push(self_uid.to_owned());
            }

            for uid in self.pli.hit_test_all(map, screen_position) {
                log::trace!("Selection hit-test matched PLI uid={uid}");
                if !hits.contains(&uid) {
                    hits.push(uid);
                }
            }
        }

        let Some(position) = map.view().screen_to_map(screen_position) else {
            log::warn!(
                "Selection hit-test could not convert screen position {screen_position:?} to map coordinates"
            );
            return hits;
        };
        let geometry_tolerance = map.view().resolution() * 3.0;

        let screen_scale =
            (map.view().dpi_scale_factor() * map_render_target_scale()).max(0.01) as f64;
        if self.object_layer_visible(map, MapObjectLayer::Drawings)
            && let Some(draw_layer) = self.layers.get_draw_layer()
        {
            let read = draw_layer.read();

            for (feature_id, _) in read.get_features_at(&position, geometry_tolerance) {
                if let Some(uid) = self.feature_uid(feature_id, LayerType::Draw) {
                    log::trace!("Selection hit-test matched draw feature uid={uid}");
                    if !hits.contains(&uid) {
                        hits.push(uid);
                    }
                }
            }

            #[cfg(feature = "milgraphics")]
            for (feature_id, feature) in read.features().iter() {
                let corners = match &feature.style {
                    ShapeStyle::ScreenImage { size_px, .. } => {
                        if let Geom::Point(point) = &feature.geom
                            && let Some(center) = map.view().map_to_screen(*point)
                            && screen_distance(screen_position, center)
                                <= size_px.width() as f64 / (2.0 * screen_scale) + 2.0
                            && let Some(uid) = self.feature_uid(feature_id, LayerType::Draw)
                            && !hits.contains(&uid)
                        {
                            hits.push(uid);
                        }
                        continue;
                    }
                    ShapeStyle::MilGraphic { source, .. } => source.drawn().corners(),
                    _ => continue,
                };
                let screen_corners = corners
                    .iter()
                    .filter_map(|corner| map.view().map_to_screen(*corner))
                    .collect::<Vec<_>>();
                if screen_corners.len() == 4
                    && distance_to_screen_polygon(screen_position, &screen_corners) <= 2.0
                    && let Some(uid) = self.feature_uid(feature_id, LayerType::Draw)
                    && !hits.contains(&uid)
                {
                    log::trace!("Selection hit-test matched rendered milgraphic uid={uid}");
                    hits.push(uid);
                }
            }
        }

        if self.object_layer_visible(map, MapObjectLayer::Markers) {
            let marker_layers = [
                (self.layers.get_marker_layer(), LayerType::Marker),
                (
                    self.layers.get_background_image_layer(),
                    LayerType::BackgroundImage,
                ),
            ];
            let text_bounds = self.text_bounds.read().clone();
            let mut marker_hits = Vec::new();
            for (marker_layer, layer_type) in marker_layers {
                let Some(marker_layer) = marker_layer else {
                    continue;
                };
                let read = marker_layer.read();
                for (feature_id, feature) in read.features().iter() {
                    if let ShapeStyle::WorldImage { vertices, .. } = &feature.style {
                        let screen_corners = vertices
                            .iter()
                            .filter_map(|corner| map.view().map_to_screen(*corner))
                            .collect::<Vec<_>>();
                        if screen_corners.len() == 4
                            && distance_to_screen_polygon(screen_position, &screen_corners) <= 2.0
                            && let Some(uid) = self.feature_uid(feature_id, layer_type)
                        {
                            marker_hits.push((uid, 0.0));
                        }
                        continue;
                    }
                    let Geom::Point(point) = feature.geom else {
                        continue;
                    };
                    let Some(anchor) = map.view().map_to_screen(point) else {
                        continue;
                    };
                    let distance = match &feature.style {
                        ShapeStyle::TextAnchor(uid) => {
                            if let Some(bounds) = &text_bounds {
                                let Some(rect) = bounds.get(uid) else {
                                    continue;
                                };
                                text_hit_distance(screen_position, anchor, *rect)
                            } else {
                                screen_distance(screen_position, anchor)
                                    - f64::from(MapSymbolSize::FeatureTextAnchor.points()) * 0.5
                                    - 2.0
                            }
                        }
                        ShapeStyle::Point {
                            diameter_points, ..
                        } => {
                            let radius = diameter_points * 0.5 + 2.0;
                            screen_distance(screen_position, anchor) - radius
                        }
                        ShapeStyle::ScreenCircle { radius_px, .. } => {
                            screen_distance(screen_position, anchor)
                                - (*radius_px as f64 / screen_scale + 2.0)
                        }
                        ShapeStyle::ScreenImage {
                            anchor: image_anchor,
                            size_px,
                            ..
                        } => {
                            let width = size_px.width() as f64 / screen_scale;
                            let height = size_px.height() as f64 / screen_scale;
                            let left = anchor.x() - image_anchor.dx() as f64 * width;
                            let top = anchor.y() - image_anchor.dy() as f64 * height;
                            distance_to_screen_rect(
                                screen_position,
                                left - 2.0,
                                top - 2.0,
                                left + width + 2.0,
                                top + height + 2.0,
                            )
                        }
                        ShapeStyle::WorldImage { .. } => continue,
                        ShapeStyle::PhosphorIcon { size_points, image } => {
                            let radius = image.as_ref().map_or_else(
                                || {
                                    f64::from(MapSymbolSize::render_points_at_points(
                                        MapSymbolSize::phosphor_icon_points(*size_points),
                                    ))
                                },
                                |image| f64::from(image.width()) / screen_scale,
                            ) * 0.5
                                + MapSymbolSize::FeatureIconHitPadding.points() as f64;
                            screen_distance(screen_position, anchor) - radius
                        }
                        _ => screen_distance(screen_position, anchor) - 2.0,
                    };

                    if distance <= 0.0
                        && let Some(uid) = self.feature_uid(feature_id, layer_type)
                    {
                        marker_hits.push((uid, distance));
                    }
                }
            }
            marker_hits.sort_by(|left, right| left.1.total_cmp(&right.1));
            for (uid, _) in marker_hits {
                log::trace!("Selection hit-test matched rendered marker uid={uid}");
                if !hits.contains(&uid) {
                    hits.push(uid);
                }
            }
        }

        if hits.is_empty() {
            log::trace!(
                "Selection hit-test found no match at screen={screen_position:?}, map={position:?}, tolerance={geometry_tolerance}"
            );
        }

        hits
    }

    fn feature_uid(&self, feature_id: FeatureId, layer: LayerType) -> Option<String> {
        self.registry.uid_from_layer_feature_id(feature_id, layer)
    }
}

fn text_hit_distance(point: Point2, anchor: Point2, [left, top, right, bottom]: [f32; 4]) -> f64 {
    // The painted rect includes the label gutter. Keep small labels easy to tap.
    let min_size = if crate::ui_profile::compact_ui() {
        44.0
    } else {
        26.0
    };
    let x = ((min_size - (right - left)) * 0.5).max(0.);
    let y = ((min_size - (bottom - top)) * 0.5).max(0.);
    distance_to_screen_rect(
        point,
        anchor.x() + f64::from(left - x),
        anchor.y() + f64::from(top - y),
        anchor.x() + f64::from(right + x),
        anchor.y() + f64::from(bottom + y),
    )
}

fn screen_distance(left: Point2, right: Point2) -> f64 {
    let dx = left.x() - right.x();
    let dy = left.y() - right.y();
    (dx * dx + dy * dy).sqrt()
}

fn distance_to_screen_rect(point: Point2, left: f64, top: f64, right: f64, bottom: f64) -> f64 {
    let dx = if point.x() < left {
        left - point.x()
    } else if point.x() > right {
        point.x() - right
    } else {
        0.0
    };
    let dy = if point.y() < top {
        top - point.y()
    } else if point.y() > bottom {
        point.y() - bottom
    } else {
        0.0
    };
    (dx * dx + dy * dy).sqrt()
}

pub(super) fn distance_to_screen_polygon(point: Point2, polygon: &[Point2]) -> f64 {
    let mut inside = false;
    let mut nearest = f64::INFINITY;
    for index in 0..polygon.len() {
        let current = polygon[index];
        let previous = polygon[(index + polygon.len() - 1) % polygon.len()];
        if (current.y() > point.y()) != (previous.y() > point.y())
            && point.x()
                < (previous.x() - current.x()) * (point.y() - current.y())
                    / (previous.y() - current.y())
                    + current.x()
        {
            inside = !inside;
        }
        nearest = nearest.min(distance_to_screen_segment(point, previous, current));
    }
    if inside { 0.0 } else { nearest }
}

fn distance_to_screen_segment(point: Point2, start: Point2, end: Point2) -> f64 {
    let dx = end.x() - start.x();
    let dy = end.y() - start.y();
    let length_sq = dx * dx + dy * dy;
    if length_sq <= f64::EPSILON {
        return screen_distance(point, start);
    }
    let t =
        (((point.x() - start.x()) * dx + (point.y() - start.y()) * dy) / length_sq).clamp(0.0, 1.0);
    let projection = Point2::new(start.x() + t * dx, start.y() + t * dy);
    screen_distance(point, projection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_hits_follow_clamped_glyphs_at_different_screen_positions() {
        for anchor in [Point2::new(4., 8.), Point2::new(250., 350.)] {
            let hit = |x, y| {
                text_hit_distance(
                    Point2::new(anchor.x() + x, anchor.y() + y),
                    anchor,
                    [0., -23., 150., 3.],
                )
            };
            assert_eq!(hit(145., -12.), 0.);
            assert!(hit(175., -12.) > 0.);
            assert!(hit(10., 55.) > 0.);
        }
    }
}
