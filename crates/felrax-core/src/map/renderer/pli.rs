//! PLI state and updates for map renderer.

use crate::map;
use crate::map::pli::PliSymbolAppearance;
use crate::map::{
    MapSymbolSize,
    pli::{PliLocationUpdate, PliRecord, display_callsign},
    renderer::{
        hit_test::distance_to_screen_polygon,
        layers::{LayerRegistry, PliLayer},
        symbols::pli_point::{PliArrowSymbol, PliArrowSymbolSizes, course_arrow_shape},
    },
};
use crate::milsymbol::{MilSymbol, MilSymbolOptions};
use crate::profile::PliSymbolStyle;
use ahash::{HashMap, HashMapExt as _};
use galileo::{
    Map as GalileoMap,
    layer::{FeatureId, feature_layer::Feature},
};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geometry::Geom,
};
use web_time::Instant;

#[derive(Debug, Clone)]
pub struct PliRenderFeature {
    pub uid: String,
    pub callsign: String,
    pub geom: Geom<Point2>,
    pub stale: bool,
    pub ts: u64,
    pub has_unread: bool,
    pub symbol: Option<PliSymbolAppearance>,
    pub course_degrees: Option<f64>,
}

impl Feature for PliRenderFeature {
    type Geom = Geom<Point2>;

    fn geometry(&self) -> &Self::Geom {
        &self.geom
    }
}

pub struct PliRenderer {
    pub(super) scale: f32,
    layer: Option<PliLayer>,
    features: HashMap<String, FeatureId>,
    playback_positions: HashMap<String, Geom<Point2>>,
}

impl PliRenderer {
    pub fn new() -> Self {
        Self {
            scale: 1.0,
            layer: None,
            features: HashMap::new(),
            playback_positions: HashMap::new(),
        }
    }

    pub fn init_layer(&mut self, map: &mut GalileoMap, layers: &LayerRegistry) -> bool {
        if self.layer.is_some() {
            return false;
        }

        let symbol = self.symbol_for_map(map);
        let layer = layers.ensure_pli_layer(map, symbol);

        self.layer = Some(layer);

        true
    }

    pub fn refresh_display_scale(&mut self, map: &GalileoMap) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        layer.write().set_symbol(self.symbol_for_map(map));
        true
    }

    fn symbol_for_map(&self, map: &GalileoMap) -> PliArrowSymbol {
        let size_px = MapSymbolSize::PliHexagon.render_pixels(map) * self.scale;
        let dot_size_px = MapSymbolSize::PliDot.render_pixels(map) * self.scale;
        let milsymbol_size_px = MapSymbolSize::PliMilSymbol.render_pixels(map) * self.scale;
        let milsymbol_raster_scale = MapSymbolSize::PliMilSymbol.raster_scale(map);
        let icon_size_px = MapSymbolSize::PliPhosphorIcon.render_pixels(map) * self.scale;
        let vehicle_model_size_px = MapSymbolSize::PliVehicleModel.render_pixels(map) * self.scale;
        let chat_size_px = MapSymbolSize::PliChatBadge.render_pixels(map);
        let label_size_px = MapSymbolSize::PliLabel.render_pixels(map);
        let label_outline_px = MapSymbolSize::PliLabelOutline.render_pixels(map);
        PliArrowSymbol::new(PliArrowSymbolSizes {
            hexagon: size_px,
            dot: dot_size_px,
            milsymbol: milsymbol_size_px,
            milsymbol_raster_scale,
            icon: icon_size_px,
            vehicle_model: vehicle_model_size_px,
            chat: chat_size_px,
            label: label_size_px,
            label_outline: label_outline_px,
        })
    }

    pub fn upsert_location(&mut self, update: &PliLocationUpdate, record: &PliRecord) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let geom = self
            .playback_positions
            .get(&update.uid)
            .cloned()
            .unwrap_or_else(|| project_location(update.lat, update.lon));
        let callsign = display_callsign(&record.callsign, &record.uid);
        let symbol = update
            .symbol
            .as_ref()
            .map(|symbol| symbol.with_course_degrees(update.course_degrees));
        let course_degrees = update.course_degrees.filter(|course| course.is_finite());

        let mut layer = layer.write();

        match self.features.get(&update.uid).copied() {
            Some(id) => {
                if let Some(feature) = layer.features_mut().get_mut(id) {
                    // Even a subpixel move can span the viewport after zooming in.
                    let position_changed = feature.geom != geom;
                    let visual_changed = position_changed
                        || feature.callsign != callsign
                        || feature.stale != record.stale
                        || feature.has_unread != record.unread
                        || feature.symbol != symbol
                        || feature.course_degrees != course_degrees;
                    if position_changed {
                        feature.geom = geom;
                    }
                    feature.callsign.clone_from(&callsign);
                    feature.stale = record.stale;
                    feature.ts = record.ts;
                    feature.has_unread = record.unread;
                    feature.symbol.clone_from(&symbol);
                    feature.course_degrees = course_degrees;

                    if !visual_changed {
                        return false;
                    }
                }

                layer.update_feature(id);

                log::trace!("Updated PLI feature {:?}", id);
            }

            None => {
                let id = layer.features_mut().add(PliRenderFeature {
                    uid: record.uid.clone(),
                    callsign,
                    geom,
                    stale: record.stale,
                    ts: record.ts,
                    has_unread: record.unread,
                    symbol,
                    course_degrees,
                });

                layer.update_feature(id);
                self.features.insert(update.uid.clone(), id);

                log::trace!("Added PLI feature {:?}", id);
            }
        }

        true
    }

    pub fn set_unread(&mut self, uid: &str, unread: bool) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let Some(id) = self.features.get(uid).copied() else {
            return false;
        };

        let mut layer = layer.write();

        let Some(feature) = layer.features_mut().get_mut(id) else {
            return false;
        };

        if feature.has_unread == unread {
            return false;
        }

        feature.has_unread = unread;
        layer.update_feature(id);

        true
    }

    pub fn set_callsign(&mut self, uid: &str, callsign: &str) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };
        let Some(id) = self.features.get(uid).copied() else {
            return false;
        };
        let mut layer = layer.write();
        let Some(feature) = layer.features_mut().get_mut(id) else {
            return false;
        };
        if feature.callsign == callsign {
            return false;
        }
        feature.callsign = callsign.to_owned();
        layer.update_feature(id);
        true
    }

    pub fn set_position(&mut self, uid: &str, lat: f64, lon: f64) -> bool {
        let geom = project_location(lat, lon);
        self.playback_positions.insert(uid.to_owned(), geom.clone());
        let Some(layer) = &self.layer else {
            return false;
        };
        let Some(id) = self.features.get(uid).copied() else {
            return false;
        };
        let mut layer = layer.write();
        let Some(feature) = layer.features_mut().get_mut(id) else {
            return false;
        };
        if feature.geom == geom {
            return false;
        }
        feature.geom = geom;
        layer.update_feature(id);
        true
    }

    pub fn clear_position_override(&mut self, uid: &str, lat: f64, lon: f64) -> bool {
        self.playback_positions.remove(uid);
        let Some(layer) = &self.layer else {
            return false;
        };
        let Some(id) = self.features.get(uid).copied() else {
            return false;
        };
        let mut layer = layer.write();
        let Some(feature) = layer.features_mut().get_mut(id) else {
            return false;
        };
        let geom = project_location(lat, lon);
        if feature.geom == geom {
            return false;
        }
        feature.geom = geom;
        layer.update_feature(id);
        true
    }

    pub fn set_stale(&mut self, uid: &str, stale: bool) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let Some(id) = self.features.get(uid).copied() else {
            return false;
        };

        let mut layer = layer.write();

        let Some(feature) = layer.features_mut().get_mut(id) else {
            return false;
        };

        if feature.stale == stale {
            return false;
        }

        feature.stale = stale;
        layer.update_feature(id);

        true
    }

    pub fn remove(&mut self, uid: &str) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let Some(id) = self.features.remove(uid) else {
            return false;
        };
        self.playback_positions.remove(uid);

        let mut layer = layer.write();

        layer.features_mut().remove(id);
        layer.update_feature(id);

        true
    }

    /// Map anchor used by hit testing, including any track playback override.
    pub fn selection_point(&self, uid: &str) -> Option<Point2> {
        self.try_selection_point(uid).ok().flatten()
    }

    /// Returns an error while the layer is busy, and None when the point is absent.
    pub fn try_selection_point(&self, uid: &str) -> Result<Option<Point2>, &'static str> {
        let Some(id) = self.features.get(uid).copied() else {
            return Ok(None);
        };
        let Some(layer) = self.layer.as_ref() else {
            return Ok(None);
        };
        let layer = layer.try_read().ok_or("PLI layer is busy")?;
        let Some(feature) = layer.features().get(id) else {
            return Ok(None);
        };
        let Geom::Point(point) = feature.geom else {
            return Ok(None);
        };
        Ok(Some(point))
    }

    pub fn hit_test_all(&self, map: &mut GalileoMap, screen_pos: Point2<f64>) -> Vec<String> {
        let started_at = Instant::now();
        let feature_count = self.features.len();
        let mut candidate_count = 0;
        let mut milsymbol_layouts = HashMap::<String, MilSymbolHitLayout>::new();
        let Some(layer) = &self.layer else {
            log::trace!("PLI hit-test skipped because the PLI layer is not initialized");
            return Vec::new();
        };

        let layer = layer.read();
        let mut closest: Option<(&str, Point2, f64)> = None;
        let mut hits = Vec::new();

        for (uid, feature_id) in &self.features {
            let Some(feature) = layer.features().get(*feature_id) else {
                continue;
            };

            let Geom::Point(point) = feature.geom else {
                continue;
            };

            let Some(screen_anchor) = map.view().map_to_screen(point) else {
                continue;
            };
            let dx = screen_pos.x() - screen_anchor.x();
            let dy = screen_pos.y() - screen_anchor.y();
            let center_distance = (dx * dx + dy * dy).sqrt();
            let symbol = feature.symbol.as_ref();
            let style = symbol.map_or(PliSymbolStyle::Hexagon, |symbol| symbol.style);
            let marker_size = (match style {
                PliSymbolStyle::Hexagon => MapSymbolSize::PliHexagon.display_points(),
                PliSymbolStyle::Dot => MapSymbolSize::PliDot.display_points(),
                PliSymbolStyle::Milsymbol => MapSymbolSize::PliMilSymbol.display_points(),
                PliSymbolStyle::PhosphorIcon => MapSymbolSize::PliPhosphorIcon.display_points(),
                PliSymbolStyle::VehicleModel => MapSymbolSize::PliVehicleModel.display_points(),
            } * self.scale) as f64;

            if closest
                .as_ref()
                .is_none_or(|(_, _, closest_distance)| center_distance < *closest_distance)
            {
                closest = Some((uid, screen_anchor, center_distance));
            }

            let label_size = MapSymbolSize::PliLabel.display_points() as f64;
            let broad_phase_radius = marker_size * 4.0
                + feature.callsign.chars().count() as f64 * label_size
                + MapSymbolSize::PliCourseArrowLength.points() as f64
                + MapSymbolSize::PliHitTolerance.points() as f64
                + 16.0;
            if center_distance > broad_phase_radius {
                continue;
            }
            candidate_count += 1;

            let milsymbol_layout = (style == PliSymbolStyle::Milsymbol)
                .then(|| milsymbol_hit_layout(feature, marker_size, &mut milsymbol_layouts))
                .flatten();
            let marker_distance = match style {
                PliSymbolStyle::Dot => {
                    let dx = screen_pos.x() - screen_anchor.x();
                    let dy = screen_pos.y() - screen_anchor.y();
                    ((dx * dx + dy * dy).sqrt() - marker_size).max(0.0)
                }
                PliSymbolStyle::Hexagon => {
                    let marker_polygon = hexagon_polygon(screen_anchor, marker_size);
                    distance_to_screen_polygon(screen_pos, &marker_polygon)
                }
                PliSymbolStyle::Milsymbol => milsymbol_layout.map_or(marker_size, |layout| {
                    distance_to_rect(
                        screen_pos,
                        screen_anchor.x() - layout.anchor_x,
                        screen_anchor.y() - layout.anchor_y,
                        screen_anchor.x() - layout.anchor_x + layout.width,
                        screen_anchor.y() - layout.anchor_y + layout.height,
                    )
                }),
                PliSymbolStyle::PhosphorIcon | PliSymbolStyle::VehicleModel => distance_to_rect(
                    screen_pos,
                    screen_anchor.x() - marker_size * 0.5,
                    screen_anchor.y() - marker_size * 0.5,
                    screen_anchor.x() + marker_size * 0.5,
                    screen_anchor.y() + marker_size * 0.5,
                ),
            };

            let label_width = feature.callsign.chars().count() as f64 * label_size
                + MapSymbolSize::PliLabelWidthPadding.points() as f64;
            let label_height = label_size * MapSymbolSize::PliLabelHeightScale.points() as f64;
            let label_gap = (label_size * MapSymbolSize::PliLabelGapScale.points() as f64).clamp(
                MapSymbolSize::PliLabelGap.points() as f64,
                MapSymbolSize::PliLabelGapMax.points() as f64,
            );
            let label_offset = pli_symbol_top_extent(feature, marker_size, milsymbol_layout)
                + label_gap
                + label_height
                + pli_heading_label_clearance(feature, style);
            let label_distance = distance_to_rect(
                screen_pos,
                screen_anchor.x()
                    - label_width * 0.5
                    - MapSymbolSize::PliLabelHitPadding.points() as f64,
                screen_anchor.y()
                    - label_offset
                    - MapSymbolSize::PliLabelHitPadding.points() as f64,
                screen_anchor.x()
                    + label_width * 0.5
                    + MapSymbolSize::PliLabelHitPadding.points() as f64,
                screen_anchor.y() - label_offset
                    + label_height
                    + MapSymbolSize::PliLabelHitPadding.points() as f64,
            );

            let heading_arrow_distance = feature
                .course_degrees
                .filter(|course| course.is_finite())
                .filter(|_| style != PliSymbolStyle::VehicleModel)
                .map(|course| {
                    let start_distance = match style {
                        PliSymbolStyle::Hexagon | PliSymbolStyle::Dot => marker_size,
                        PliSymbolStyle::Milsymbol => {
                            marker_size * MapSymbolSize::PliMilSymbolArrowStartScale.points() as f64
                        }
                        PliSymbolStyle::PhosphorIcon => {
                            marker_size * MapSymbolSize::PliSymbolHalfSize.points() as f64
                        }
                        PliSymbolStyle::VehicleModel => 0.0,
                    };
                    let arrow = course_arrow_shape(course, start_distance as f32).map(|(x, y)| {
                        Point2::new(screen_anchor.x() + x as f64, screen_anchor.y() + y as f64)
                    });
                    distance_to_screen_polygon(screen_pos, &arrow)
                })
                .unwrap_or(f64::INFINITY);

            if marker_distance <= MapSymbolSize::PliHitTolerance.points() as f64
                || heading_arrow_distance <= MapSymbolSize::PliHitTolerance.points() as f64
                || label_distance <= 0.0
            {
                log::trace!(
                    "PLI hit-test matched uid={uid}, click={screen_pos:?}, anchor={screen_anchor:?}, marker_distance={marker_distance}, arrow_distance={heading_arrow_distance}, label_distance={label_distance}"
                );
                hits.push((
                    uid.clone(),
                    marker_distance
                        .min(heading_arrow_distance)
                        .min(label_distance),
                ));
            }
        }

        if hits.is_empty()
            && let Some((uid, anchor, distance)) = closest
        {
            log::trace!(
                "PLI hit-test missed; nearest uid={uid}, click={screen_pos:?}, anchor={anchor:?}, distance={distance}"
            );
        } else if hits.is_empty() {
            log::trace!("PLI hit-test found no rendered PLI features");
        }

        hits.sort_by(|left, right| left.1.total_cmp(&right.1));
        let elapsed = started_at.elapsed();
        if elapsed >= web_time::Duration::from_millis(20) {
            log::warn!(
                "Slow PLI selection hit-test features={feature_count} candidates={candidate_count} hits={} cached_milsymbol_layouts={} elapsed_ms={}",
                hits.len(),
                milsymbol_layouts.len(),
                elapsed.as_millis()
            );
        }
        hits.into_iter().map(|(uid, _)| uid).collect()
    }

    pub fn invalidate_all(&self) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let layer = layer.read();

        for id in self.features.values() {
            layer.update_feature(*id);
        }

        true
    }
}

fn distance_to_rect(point: Point2, left: f64, top: f64, right: f64, bottom: f64) -> f64 {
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

#[derive(Clone, Copy)]
struct MilSymbolHitLayout {
    width: f64,
    height: f64,
    anchor_x: f64,
    anchor_y: f64,
}

fn milsymbol_hit_layout(
    feature: &PliRenderFeature,
    marker_size: f64,
    cache: &mut HashMap<String, MilSymbolHitLayout>,
) -> Option<MilSymbolHitLayout> {
    let symbol = feature.symbol.as_ref()?;
    if let Some(layout) = cache.get(&symbol.milsymbol_sidc) {
        return Some(*layout);
    }

    let milsymbol = MilSymbol::with_options(
        &symbol.milsymbol_sidc,
        MilSymbolOptions {
            size: marker_size,
            ..MilSymbolOptions::default()
        },
    );
    let (anchor_x, anchor_y) = milsymbol.anchor();
    let layout = MilSymbolHitLayout {
        width: milsymbol.width().ceil().max(1.0),
        height: milsymbol.height().ceil().max(1.0),
        anchor_x,
        anchor_y,
    };
    cache.insert(symbol.milsymbol_sidc.clone(), layout);
    Some(layout)
}

fn pli_symbol_top_extent(
    feature: &PliRenderFeature,
    marker_size: f64,
    milsymbol_layout: Option<MilSymbolHitLayout>,
) -> f64 {
    match feature
        .symbol
        .as_ref()
        .map_or(PliSymbolStyle::Hexagon, |symbol| symbol.style)
    {
        PliSymbolStyle::Hexagon => marker_size * 0.866_025_4,
        PliSymbolStyle::Dot => marker_size,
        PliSymbolStyle::PhosphorIcon | PliSymbolStyle::VehicleModel => {
            marker_size * MapSymbolSize::PliSymbolHalfSize.points() as f64
        }
        PliSymbolStyle::Milsymbol => milsymbol_layout
            .map(|layout| layout.anchor_y)
            .unwrap_or(marker_size * 0.5),
    }
}

fn pli_heading_label_clearance(feature: &PliRenderFeature, style: PliSymbolStyle) -> f64 {
    if style == PliSymbolStyle::VehicleModel {
        return 0.0;
    }
    feature
        .course_degrees
        .filter(|course| course.is_finite())
        .map(|course| {
            course.to_radians().cos().max(0.0) * MapSymbolSize::PliCourseArrowLength.points() as f64
        })
        .unwrap_or(0.0)
}

fn hexagon_polygon(center: Point2, radius: f64) -> [Point2; 6] {
    [
        Point2::new(center.x() + radius, center.y()),
        Point2::new(center.x() + radius * 0.5, center.y() + radius * 0.866_025_4),
        Point2::new(center.x() - radius * 0.5, center.y() + radius * 0.866_025_4),
        Point2::new(center.x() - radius, center.y()),
        Point2::new(center.x() - radius * 0.5, center.y() - radius * 0.866_025_4),
        Point2::new(center.x() + radius * 0.5, center.y() - radius * 0.866_025_4),
    ]
}

fn project_location(lat: f64, lon: f64) -> Geom<Point2> {
    Geom::Point(map::lat_lon_to_web_mercator(lat, lon))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::pli::PliState;
    use galileo_types::cartesian::Size;

    #[test]
    fn pli_selection_tracks_small_moves_after_zoom_and_playback() {
        let view = galileo::MapView::new_projected(&Point2::new(0., 0.), 1000.)
            .with_size(Size::new(800., 600.));
        let mut map = GalileoMap::new(view, Vec::new(), None);
        let mut renderer = PliRenderer::new();
        renderer.init_layer(&mut map, &LayerRegistry::new());
        let mut state = PliState::new();
        let mut fix = PliLocationUpdate {
            uid: "remote".into(),
            callsign: "Remote".into(),
            lat: 0.,
            lon: 0.,
            ts: 1,
            received_at: 1,
            accuracy: None,
            speed_mps: None,
            course_degrees: None,
            provider: None,
            elapsed_realtime_ns: None,
            symbol: None,
        };
        let record = state.upsert_location(&fix);
        renderer.upsert_location(&fix, &record);
        let old = Point2::new(400., 300.);
        assert_eq!(renderer.hit_test_all(&mut map, old), ["remote"]);
        // A 0.17 point move at this resolution becomes 167 points after zoom.
        fix.lon = 0.0015;
        fix.ts += 1;
        let record = state.upsert_location(&fix);
        renderer.upsert_location(&fix, &record);
        map.set_view(map.view().with_resolution(1.));
        let live = map
            .view()
            .map_to_screen(map::lat_lon_to_web_mercator(fix.lat, fix.lon))
            .unwrap();
        assert_eq!(
            renderer.selection_point("remote"),
            Some(map::lat_lon_to_web_mercator(fix.lat, fix.lon))
        );
        assert_eq!(renderer.hit_test_all(&mut map, live), ["remote"]);
        assert!(renderer.hit_test_all(&mut map, old).is_empty());
        renderer.set_position("remote", 0., 0.);
        assert_eq!(
            renderer.selection_point("remote"),
            Some(map::lat_lon_to_web_mercator(0., 0.))
        );
        assert_eq!(renderer.hit_test_all(&mut map, old), ["remote"]);
        assert!(renderer.hit_test_all(&mut map, live).is_empty());
        renderer.clear_position_override("remote", fix.lat, fix.lon);
        assert_eq!(
            renderer.selection_point("remote"),
            Some(map::lat_lon_to_web_mercator(fix.lat, fix.lon))
        );
        assert_eq!(renderer.hit_test_all(&mut map, live), ["remote"]);
    }
}
