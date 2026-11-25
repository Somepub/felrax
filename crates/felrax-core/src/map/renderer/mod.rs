//! Map layers and symbols drawn from runtime state.

mod draft_points;
mod events;
mod layers;
mod pli;
mod raster;
mod registry;
mod self_marker;
mod shape;
mod symbols;
mod vehicle_model;

use crate::ui_profile::{
    embedded_map_render_scale, map_drawing_stroke_scale, map_render_target_scale,
};
use crate::{
    felrax_message::{self, Feature as FeatureProto},
    map::{
        MapError, MapObjectPayload, MapSymbolSize,
        feature::{ShapeFeatureBuilder, feature_layer_kind},
        pli::PliLocationUpdate,
        state::MapStateHandle,
    },
    platform::gps::GpsLocation,
};
pub use draft_points::DraftPointRenderer;
pub use events::{FeatureSource, RenderEvent, RenderResult};
use galileo::{Map, layer::FeatureId};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geometry::Geom,
};
pub use layers::LayerRegistry;
use parking_lot::RwLock;
pub use pli::PliRenderer;
pub use raster::{
    RasterizedMilSymbol, rasterize_milsymbol, rasterize_milsymbol_with_outline,
    rasterize_milsymbol_with_outline_stale, rasterize_phosphor_icon,
    rasterize_phosphor_icon_with_outline, rasterize_phosphor_unread_icon, rasterize_symbol_rgba,
    rasterize_symbol_rgba_contained, rasterize_symbol_rgba_with_outline, rasterize_symbol_svg,
    rasterize_vehicle_model_with_outline,
};
pub use registry::FeatureRegistry;
pub use self_marker::SelfMarkerRenderer;
pub use shape::{LayerType, ShapeFeature, ShapeStyle};
use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
};
pub use vehicle_model::{
    VEHICLE_MODEL_ASSET_PACK_BYTES, VehicleModelCategory, VehicleModelIdentity, vehicle_model_svg,
};

pub trait RenderReceiver {
    fn render(
        &mut self,
        map: &mut Map,
        overlay: &MapStateHandle,
        event: RenderEvent,
    ) -> Result<RenderResult, MapError>;
}

pub struct MapRenderer {
    pub layers: LayerRegistry,
    pub self_marker: SelfMarkerRenderer,
    pub pli: PliRenderer,
    pub registry: FeatureRegistry,
    pub draft_points: DraftPointRenderer,
    display_scale: Option<DisplayScale>,
    display_scale_feature_uids: HashSet<String>,
    display_scale_refresh_order: VecDeque<String>,
    display_scale_refresh_pending: HashSet<String>,
}

#[derive(Clone, Copy)]
struct DisplayScale {
    dpi: f32,
    embedded: f32,
    target: f32,
    stroke: f32,
}

impl DisplayScale {
    fn current(map: &Map) -> Self {
        Self {
            dpi: map.view().dpi_scale_factor(),
            embedded: embedded_map_render_scale(),
            target: map_render_target_scale(),
            stroke: map_drawing_stroke_scale(),
        }
    }

    fn approximately_eq(self, other: Self) -> bool {
        (self.dpi - other.dpi).abs() <= 0.01
            && (self.embedded - other.embedded).abs() <= 0.01
            && (self.target - other.target).abs() <= 0.01
            && (self.stroke - other.stroke).abs() <= 0.01
    }
}

fn feature_uses_display_scale(feature: &FeatureProto) -> bool {
    match feature.geom.as_ref() {
        Some(
            felrax_message::feature::Geom::Dot(_)
            | felrax_message::feature::Geom::Milsymbol(_)
            | felrax_message::feature::Geom::PhosphorIcon(_),
        ) => true,
        Some(felrax_message::feature::Geom::Image(image)) => !image.show_on_map,
        _ => false,
    }
}

pub type RendererHandle = Arc<RwLock<MapRenderer>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapObjectLayer {
    Pli,
    Markers,
    Drawings,
}

impl Default for MapRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl MapRenderer {
    pub fn new() -> Self {
        Self {
            layers: LayerRegistry::new(),
            self_marker: SelfMarkerRenderer::new(),
            pli: PliRenderer::new(),
            registry: FeatureRegistry::new(),
            draft_points: DraftPointRenderer::default(),
            display_scale: None,
            display_scale_feature_uids: HashSet::new(),
            display_scale_refresh_order: VecDeque::new(),
            display_scale_refresh_pending: HashSet::new(),
        }
    }

    pub fn set_object_layer_visible(
        &mut self,
        map: &mut Map,
        object_layer: MapObjectLayer,
        visible: bool,
    ) -> bool {
        let layer_indices = self.object_layer_indices(map, object_layer);

        let mut changed = false;
        for index in layer_indices {
            if map.layers().is_visible(index) != visible {
                if visible {
                    map.layers_mut().show(index);
                } else {
                    map.layers_mut().hide(index);
                }
                changed = true;
            }
        }

        if changed {
            map.redraw();
        }
        changed
    }

    fn object_layer_visible(&self, map: &Map, object_layer: MapObjectLayer) -> bool {
        self.object_layer_indices(map, object_layer)
            .into_iter()
            .all(|index| map.layers().is_visible(index))
    }

    fn object_layer_indices(&self, map: &Map, object_layer: MapObjectLayer) -> Vec<usize> {
        map.layers()
            .iter()
            .enumerate()
            .filter_map(|(index, layer)| {
                let matches = match object_layer {
                    MapObjectLayer::Pli => {
                        self.layers.get_pli_layer().is_some_and(|target| {
                            layer
                                .as_any()
                                .downcast_ref::<layers::PliLayer>()
                                .is_some_and(|candidate| Arc::ptr_eq(candidate, &target))
                        }) || self.layers.get_self_marker_layer().is_some_and(|target| {
                            layer
                                .as_any()
                                .downcast_ref::<layers::SelfMarkerLayer>()
                                .is_some_and(|candidate| Arc::ptr_eq(candidate, &target))
                        })
                    }
                    MapObjectLayer::Markers => {
                        self.layers.get_marker_layer().is_some_and(|target| {
                            layer
                                .as_any()
                                .downcast_ref::<layers::MarkerLayer>()
                                .is_some_and(|candidate| Arc::ptr_eq(candidate, &target))
                        }) || self
                            .layers
                            .get_background_image_layer()
                            .is_some_and(|target| {
                                layer
                                    .as_any()
                                    .downcast_ref::<layers::BackgroundImageLayer>()
                                    .is_some_and(|candidate| Arc::ptr_eq(candidate, &target))
                            })
                    }
                    MapObjectLayer::Drawings => {
                        self.layers.get_draw_layer().is_some_and(|target| {
                            layer
                                .as_any()
                                .downcast_ref::<layers::DrawLayer>()
                                .is_some_and(|candidate| Arc::ptr_eq(candidate, &target))
                        })
                    }
                };

                matches.then_some(index)
            })
            .collect()
    }

    fn init_layers(&mut self, map: &mut Map) -> Result<RenderResult, MapError> {
        let mut result = RenderResult::unchanged();

        result.map_changed |= self.self_marker.init_layer(map, &self.layers);
        result.map_changed |= self.pli.init_layer(map, &self.layers);

        Ok(result)
    }

    fn refresh_display_scale(&mut self, map: &mut Map) -> Result<RenderResult, MapError> {
        let mut changed = self.pli.refresh_display_scale(map);
        changed |= self.self_marker.refresh_display_scale(map);
        for uid in &self.display_scale_feature_uids {
            if self.display_scale_refresh_pending.insert(uid.clone()) {
                self.display_scale_refresh_order.push_back(uid.clone());
            }
        }

        log::trace!(
            "Feature display scale refresh queued dpi={:.2} features={}",
            map.view().dpi_scale_factor(),
            self.display_scale_refresh_pending.len()
        );

        self.display_scale = Some(DisplayScale::current(map));

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    pub fn has_pending_display_scale_refresh(&self) -> bool {
        !self.display_scale_refresh_order.is_empty()
    }

    pub fn render_display_scale_refresh_step(
        &mut self,
        map: &mut Map,
        map_state: &MapStateHandle,
        limit: usize,
    ) -> Result<RenderResult, MapError> {
        let mut processed = 0;
        let mut changed = false;
        while processed < limit {
            let Some(uid) = self.display_scale_refresh_order.pop_front() else {
                break;
            };
            processed += 1;
            if !self.display_scale_refresh_pending.remove(&uid)
                || !self.display_scale_feature_uids.contains(&uid)
            {
                continue;
            }
            let feature = {
                let Some(state) = map_state.try_read() else {
                    self.display_scale_refresh_pending.insert(uid.clone());
                    self.display_scale_refresh_order.push_front(uid);
                    break;
                };
                let Some(object_info) = state.object_info.try_read() else {
                    self.display_scale_refresh_pending.insert(uid.clone());
                    self.display_scale_refresh_order.push_front(uid);
                    break;
                };
                object_info.get(&uid).and_then(|info| match &info.payload {
                    MapObjectPayload::Feature(feature) => Some(feature.clone()),
                    MapObjectPayload::Pli(_) | MapObjectPayload::SelfMarker(_) => None,
                })
            };
            let Some(feature) = feature else {
                self.display_scale_feature_uids.remove(&uid);
                continue;
            };
            changed |= self
                .render_feature(map, feature, FeatureSource::Remote)?
                .map_changed;
        }
        Ok(RenderResult {
            map_changed: changed,
        })
    }

    fn refresh_display_scale_if_needed(&mut self, map: &mut Map) -> Result<RenderResult, MapError> {
        let current = DisplayScale::current(map);
        let changed = self
            .display_scale
            .is_none_or(|previous| !previous.approximately_eq(current));

        if changed {
            self.refresh_display_scale(map)
        } else {
            Ok(RenderResult::unchanged())
        }
    }

    fn render_self_location(
        &mut self,
        map: &Map,
        gps: GpsLocation,
    ) -> Result<RenderResult, MapError> {
        log::trace!(
            "render_self_location: lat={} lon={}",
            gps.latitude,
            gps.longitude
        );

        let marker_changed = self.self_marker.update_position(
            map,
            gps.latitude,
            gps.longitude,
            gps.heading_deg.map(f64::to_radians),
        );
        Ok(RenderResult {
            map_changed: marker_changed,
        })
    }

    fn render_feature(
        &mut self,
        map: &mut Map,
        feature: FeatureProto,
        _source: FeatureSource,
    ) -> Result<RenderResult, MapError> {
        let kind = feature_layer_kind(&feature)?;

        let registry_kind = match &kind {
            LayerType::Marker => LayerType::Marker,
            LayerType::Draw => LayerType::Draw,
            LayerType::BackgroundImage => LayerType::BackgroundImage,
        };

        let shape = ShapeFeatureBuilder::from_proto(feature.clone(), map)?;
        if feature_uses_display_scale(&feature) {
            self.display_scale_feature_uids.insert(feature.uid.clone());
        } else {
            self.display_scale_feature_uids.remove(&feature.uid);
        }

        if let Some(existing) = self.registry.remove(&feature.uid) {
            self.remove_shape(map, existing.layer, existing.feature_id);
        }

        let id = self.add_shape(map, kind, shape);

        self.registry.insert(feature.uid.clone(), registry_kind, id);

        log::trace!("Rendered feature: {:?}", feature);

        Ok(RenderResult::map_changed())
    }

    fn render_pli_location(
        &mut self,
        map: &Map,
        overlay: &MapStateHandle,
        update: PliLocationUpdate,
    ) -> Result<RenderResult, MapError> {
        let record = {
            let overlay = overlay.read();
            let mut pli = overlay.pli.write();

            pli.upsert_location(&update)
        };

        overlay.read().record_route(&update);

        let changed = self.pli.upsert_location(map, &update, &record);

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    fn set_pli_unread(
        &mut self,
        overlay: &MapStateHandle,
        uid: String,
        unread: bool,
    ) -> Result<RenderResult, MapError> {
        let state_changed = {
            let overlay = overlay.read();
            let mut pli = overlay.pli.write();

            pli.set_unread(&uid, unread)
        };

        let render_changed = self.pli.set_unread(&uid, unread);

        Ok(RenderResult {
            map_changed: state_changed || render_changed,
        })
    }

    fn tick_pli(&mut self, overlay: &MapStateHandle) -> Result<RenderResult, MapError> {
        let tick = {
            let overlay = overlay.read();
            let mut pli = overlay.pli.write();

            pli.tick()
        };

        let mut changed = false;

        for (uid, stale) in tick.stale_changed {
            changed |= self.pli.set_stale(&uid, stale);
        }

        for uid in tick.removed {
            changed |= self.pli.remove(&uid);
            overlay.read().object_info.write().remove(&uid);
        }

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    fn remove_feature(&mut self, map: &mut Map, uid: String) -> Result<RenderResult, MapError> {
        self.display_scale_feature_uids.remove(&uid);
        let Some(feature) = self.registry.remove(&uid) else {
            return Ok(RenderResult::unchanged());
        };

        let changed = self.remove_shape(map, feature.layer, feature.feature_id);

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    fn remove_pli(
        &mut self,
        overlay: &MapStateHandle,
        uid: String,
    ) -> Result<RenderResult, MapError> {
        let state_changed = overlay.read().pli.write().remove(&uid);
        let render_changed = self.pli.remove(&uid);

        Ok(RenderResult {
            map_changed: state_changed || render_changed,
        })
    }

    pub fn add_shape(
        &mut self,
        map: &mut Map,
        kind: LayerType,
        feature: ShapeFeature,
    ) -> FeatureId {
        let layer = match kind {
            LayerType::Marker => self.layers.ensure_marker_layer(map),
            LayerType::Draw => self.layers.ensure_draw_layer(map),
            LayerType::BackgroundImage => self.layers.ensure_background_image_layer(map),
        };

        let id = {
            let mut layer = layer.write();

            layer.features_mut().add(feature)
        };

        layer.read().update_feature(id);
        map.redraw();

        id
    }

    pub fn remove_shape(&mut self, map: &mut Map, kind: LayerType, id: FeatureId) -> bool {
        let layer = match kind {
            LayerType::Marker => self.layers.ensure_marker_layer(map),
            LayerType::Draw => self.layers.ensure_draw_layer(map),
            LayerType::BackgroundImage => self.layers.ensure_background_image_layer(map),
        };

        let mut layer = layer.write();

        layer.features_mut().remove(id);
        layer.update_feature(id);

        map.redraw();

        true
    }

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
                    ShapeStyle::MilGraphic { corners, .. } => corners,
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
            let screen_scale =
                (map.view().dpi_scale_factor() * map_render_target_scale()).max(0.01) as f64;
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
                        ShapeStyle::PhosphorIcon { size_points, .. } => {
                            let radius = MapSymbolSize::render_points_at_points(
                                MapSymbolSize::phosphor_icon_points(*size_points),
                            ) as f64
                                * 0.5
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

impl RenderReceiver for MapRenderer {
    fn render(
        &mut self,
        map: &mut Map,
        map_state: &MapStateHandle,
        event: RenderEvent,
    ) -> Result<RenderResult, MapError> {
        let mut result = if matches!(&event, RenderEvent::RefreshDisplayScale) {
            RenderResult::unchanged()
        } else {
            self.refresh_display_scale_if_needed(map)?
        };

        let current = match event {
            RenderEvent::InitLayers => self.init_layers(map),

            RenderEvent::RefreshDisplayScale => self.refresh_display_scale_if_needed(map),

            RenderEvent::SelfLocation(gps) => self.render_self_location(map, gps),

            RenderEvent::AddFeature { feature, source } => {
                self.render_feature(map, feature, source)
            }

            RenderEvent::RemoveFeature { uid } => self.remove_feature(map, uid),

            RenderEvent::RemovePli { uid } => self.remove_pli(map_state, uid),

            RenderEvent::PliLocation(update) => self.render_pli_location(map, map_state, update),

            RenderEvent::SetPliUnread { uid, unread } => {
                self.set_pli_unread(map_state, uid, unread)
            }

            RenderEvent::TickPli => self.tick_pli(map_state),

            RenderEvent::SetDraftPoints {
                points,
                connect_draft_points,
                draft_graphic_sidc,
                draft_graphic_label,
                draft_graphic_stroke,
                draft_graphic_fill,
                draft_graphic_stroke_width,
            } => {
                let changed = self.draft_points.set_points(
                    map,
                    &mut self.layers,
                    points,
                    connect_draft_points,
                    draft_graphic_sidc.as_deref(),
                    draft_graphic_label.as_deref(),
                    draft_graphic_stroke.as_deref(),
                    draft_graphic_fill.as_deref(),
                    draft_graphic_stroke_width,
                );

                Ok(RenderResult {
                    map_changed: changed,
                })
            }

            RenderEvent::SetDraftPreview { feature } => {
                let changed = self
                    .draft_points
                    .set_preview(map, &mut self.layers, feature);

                Ok(RenderResult {
                    map_changed: changed,
                })
            }

            RenderEvent::ClearDraftPoints => {
                let changed = self.draft_points.clear(map, &mut self.layers);

                Ok(RenderResult {
                    map_changed: changed,
                })
            }
        }?;

        result.map_changed |= current.map_changed;
        Ok(result)
    }
}

#[cfg(test)]
mod display_scale_tests {
    use super::*;
    use crate::map::state::MapState;
    use galileo::MapBuilder;

    #[test]
    fn repeated_scale_refresh_skips_work_but_dpi_change_updates_scale() {
        let mut map = MapBuilder::default().build();
        let state = Arc::new(RwLock::new(MapState::default()));
        let mut renderer = MapRenderer::new();
        renderer
            .render(&mut map, &state, RenderEvent::InitLayers)
            .unwrap();
        let same_scale = renderer
            .render(&mut map, &state, RenderEvent::RefreshDisplayScale)
            .unwrap();
        assert!(!same_scale.map_changed);
        map.set_view(map.view().clone().with_dpi_scale_factor(2.0));
        let changed_scale = renderer
            .render(&mut map, &state, RenderEvent::RefreshDisplayScale)
            .unwrap();
        assert!(!changed_scale.map_changed);
        assert!(
            renderer
                .display_scale
                .is_some_and(|scale| (scale.dpi - 2.0).abs() <= 0.01)
        );
    }

    #[test]
    fn display_scale_change_detects_embedded_host_scale() {
        let map = MapBuilder::default().build();
        let current = DisplayScale::current(&map);
        let embedded_host_change = DisplayScale {
            embedded: if current.embedded < 1.0 { 1.0 } else { 0.8 },
            ..current
        };
        assert!(!current.approximately_eq(embedded_host_change));
    }
}
