//! Map layers and symbols drawn from runtime state.

mod draft_points;
mod events;
#[cfg(all(test, feature = "milgraphics", not(target_arch = "wasm32")))]
mod gpu_tests;
mod hit_test;
mod layers;
#[cfg(all(test, feature = "milgraphics", not(target_arch = "wasm32")))]
mod perf_tests;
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
    felrax_message::{Feature as FeatureProto, feature::Geom as FeatureGeom},
    map::{
        MapError, MapObjectPayload,
        feature::{ShapeFeatureBuilder, feature_layer_kind},
        pli::PliLocationUpdate,
        state::MapStateHandle,
    },
    platform::location::GpsLocation,
};
pub use draft_points::DraftPointRenderer;
pub use events::{DraftGraphic, FeatureSource, RenderEvent, RenderResult};
use galileo::{Color, Map, Messenger, layer::FeatureId};
use galileo_types::{cartesian::Point2, geometry::Geom};
use layers::DrawLayer;
pub use layers::LayerRegistry;
use parking_lot::RwLock;
pub use pli::PliRenderer;
#[cfg(feature = "milgraphics")]
pub(crate) use raster::rasterize_point_graphic;
pub use raster::{
    RasterizedMilSymbol, rasterize_milsymbol, rasterize_milsymbol_with_outline,
    rasterize_milsymbol_with_outline_stale, rasterize_phosphor_icon_with_outline,
    rasterize_phosphor_unread_icon, rasterize_symbol_rgba, rasterize_symbol_rgba_contained,
    rasterize_symbol_rgba_with_outline, rasterize_symbol_svg, rasterize_vehicle_model_with_outline,
};
pub use registry::FeatureRegistry;
pub use self_marker::SelfMarkerRenderer;
pub use shape::{LayerType, ShapeFeature, ShapeStyle};
#[cfg(feature = "milgraphics")]
pub use shape::{MilGraphicRenderSource, milgraphic_resolution};
use std::{
    collections::{HashMap, HashSet, VecDeque},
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

type TextBounds = Arc<HashMap<String, [f32; 4]>>;

#[derive(Default)]
struct RouteMotion {
    baseline: Option<(u64, (f64, f64))>,
    speed_kmh: Option<u32>,
}

impl RouteMotion {
    fn observe(&mut self, now_ms: u64, sample: Option<(u64, (f64, f64))>) {
        let Some((time, position)) =
            sample.filter(|(time, _)| now_ms.checked_sub(*time).is_some_and(|age| age <= 5_000))
        else {
            *self = Self::default();
            return;
        };
        if let Some((previous, start)) = self.baseline {
            let elapsed = time.saturating_sub(previous);
            if elapsed < 1_000 {
                return;
            }
            let speed = shape::distance_km(start, position) * 3_600_000.0 / elapsed as f64;
            self.speed_kmh =
                (elapsed <= 5_000 && (1.0..=500.0).contains(&speed)).then(|| speed.round() as u32);
        }
        self.baseline = Some((time, position));
    }
}

pub struct MapRenderer {
    pub layers: LayerRegistry,
    pub self_marker: SelfMarkerRenderer,
    pub pli: PliRenderer,
    pub registry: FeatureRegistry,
    marker_destinations: HashMap<String, (String, u32, Color)>,
    motion: HashMap<String, RouteMotion>,
    marker_revision: u64,
    pub draft_points: DraftPointRenderer,
    // Last painted text bounds in logical points relative to each map anchor.
    text_bounds: RwLock<Option<TextBounds>>,
    marker_sizes: super::MarkerSizes,
    display_scale: Option<DisplayScale>,
    display_scale_feature_uids: HashSet<String>,
    display_scale_refresh_order: VecDeque<String>,
    display_scale_refresh_pending: HashSet<String>,
    #[cfg(feature = "milgraphics")]
    milgraphics: MilGraphicRefresh,
}

#[cfg(feature = "milgraphics")]
const MILGRAPHICS_PER_REFRESH_STEP: usize = 8;

#[cfg(feature = "milgraphics")]
#[derive(Default)]
struct MilGraphicRefresh {
    sources: HashMap<String, Arc<MilGraphicRenderSource>>,
    resolution: Option<f64>,
    pending: VecDeque<String>,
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
            FeatureGeom::Dot(_)
            | FeatureGeom::Milsymbol(_)
            | FeatureGeom::PhosphorIcon(_)
            | FeatureGeom::Milgraphic(_),
        ) => true,
        Some(FeatureGeom::Image(image)) => !image.show_on_map,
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
    /// Bind by UID so either endpoint can arrive first or be replaced by a later update.
    pub fn set_marker_destination(&mut self, marker: &str, destination: Option<(&str, u32)>) {
        self.set_marker_destination_color(marker, destination, Color::from_hex("#7EDCFF"));
    }

    /// Set the link and its shared line and badge accent. Speed is in km/h.
    pub fn set_marker_destination_color(
        &mut self,
        marker: &str,
        destination: Option<(&str, u32)>,
        color: Color,
    ) {
        let previous = self.marker_destinations.get(marker).map(|d| d.0.clone());
        if let Some((destination, speed_kmh)) = destination {
            self.marker_destinations.insert(
                marker.to_owned(),
                (destination.to_owned(), speed_kmh.max(1), color),
            );
        } else {
            self.marker_destinations.remove(marker);
            self.motion.remove(marker);
        }
        if let Some(uid) = previous
            && destination.is_none_or(|(next, _)| next != uid)
        {
            self.refresh_destination_group(&uid);
        }
        if let Some((uid, _)) = destination {
            self.refresh_destination_group(uid);
        }
        self.refresh_marker_route(marker);
        self.marker_revision = self.marker_revision.wrapping_add(1);
    }

    /// Update ground speed from a timestamped (latitude, longitude) fix.
    /// Missing, stale or stationary fixes restore the configured estimate.
    pub fn observe_route_fix(
        &mut self,
        marker: &str,
        now_ms: u64,
        sample: Option<(u64, (f64, f64))>,
    ) {
        if !self.marker_destinations.contains_key(marker) {
            return;
        }
        let motion = match self.motion.get_mut(marker) {
            Some(motion) => motion,
            None => self.motion.entry(marker.to_owned()).or_default(),
        };
        let previous = motion.speed_kmh;
        motion.observe(now_ms, sample);
        if previous != motion.speed_kmh {
            self.refresh_marker_route(marker);
            self.marker_revision = self.marker_revision.wrapping_add(1);
        }
    }

    pub(crate) fn markers_routed_to(&self, uid: &str) -> Vec<String> {
        self.marker_destinations
            .iter()
            .filter(|(_, (destination, ..))| destination == uid)
            .map(|(marker, _)| marker.clone())
            .collect()
    }

    pub fn route_speed(&self, marker: &str) -> Option<u32> {
        self.motion.get(marker).and_then(|motion| motion.speed_kmh)
    }

    fn route_end(&self, marker: &str) -> Option<(Point2, u32, Color, Arc<str>)> {
        let (uid, speed_kmh, color) = self.marker_destinations.get(marker)?;
        let speed = self
            .motion
            .get(marker)
            .and_then(|motion| motion.speed_kmh)
            .unwrap_or(*speed_kmh);
        let target = self.registry.get(uid)?;
        let layer = match target.layer {
            LayerType::Draw => self.layers.get_draw_layer()?,
            LayerType::Marker => self.layers.state().read().marker.clone()?,
            LayerType::BackgroundImage => return None,
        };
        let layer = layer.read();
        match &layer.features().get(target.feature_id)?.geom {
            Geom::Point(point) => Some((*point, speed, *color, Arc::from(uid.as_str()))),
            _ => None,
        }
    }

    fn refresh_destination_group(&self, uid: &str) {
        let Some(target) = self
            .registry
            .get(uid)
            .filter(|f| f.layer == LayerType::Draw)
        else {
            return;
        };
        let Some(layer) = self.layers.get_draw_layer() else {
            return;
        };
        let group = self
            .marker_destinations
            .values()
            .any(|d| d.0 == uid)
            .then(|| Arc::<str>::from(uid));
        let mut layer = layer.write();
        if let Some(shape) = layer.features_mut().get_mut(target.feature_id)
            && let ShapeStyle::ScreenImage {
                destination_group, ..
            } = &mut shape.style
            && *destination_group != group
        {
            *destination_group = group;
            layer.update_feature(target.feature_id);
        }
    }

    fn refresh_marker_route(&self, marker: &str) {
        let Some(source) = self
            .registry
            .get(marker)
            .filter(|f| f.layer == LayerType::Marker)
        else {
            return;
        };
        let Some(layer) = self.layers.state().read().marker.clone() else {
            return;
        };
        let end = self.route_end(marker);
        let mut layer = layer.write();
        if let Some(shape) = layer.features_mut().get_mut(source.feature_id)
            && let ShapeStyle::ScreenImage { route_end, .. } = &mut shape.style
            && *route_end != end
        {
            *route_end = end;
            layer.update_feature(source.feature_id);
        }
    }

    fn refresh_destination(&mut self, uid: &str, layer: LayerType) {
        let mut changed = layer == LayerType::Marker;
        for (marker, (destination, _, _)) in &self.marker_destinations {
            if destination == uid {
                self.refresh_marker_route(marker);
                changed = true;
            }
        }
        if changed {
            self.marker_revision = self.marker_revision.wrapping_add(1);
        }
    }

    /// Independent views can cache a texture until a marker or its route changes.
    pub fn marker_revision(&self) -> u64 {
        self.marker_revision
    }

    pub fn new() -> Self {
        Self {
            layers: LayerRegistry::new(),
            self_marker: SelfMarkerRenderer::new(),
            pli: PliRenderer::new(),
            registry: FeatureRegistry::new(),
            marker_destinations: HashMap::new(),
            motion: HashMap::new(),
            marker_revision: 0,
            draft_points: DraftPointRenderer::default(),
            text_bounds: RwLock::default(),
            marker_sizes: Default::default(),
            display_scale: None,
            display_scale_feature_uids: HashSet::new(),
            display_scale_refresh_order: VecDeque::new(),
            display_scale_refresh_pending: HashSet::new(),
            #[cfg(feature = "milgraphics")]
            milgraphics: MilGraphicRefresh::default(),
        }
    }

    pub fn set_text_bounds(&self, bounds: TextBounds) {
        *self.text_bounds.write() = Some(bounds);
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

    pub(super) fn set_marker_sizes(&mut self, sizes: super::MarkerSizes) {
        if self.marker_sizes != sizes {
            self.marker_sizes = sizes;
            self.pli.scale = sizes.scale(sizes.team);
            self.self_marker.scale = sizes.scale(sizes.own);
            self.display_scale = None;
        }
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
        #[cfg(feature = "milgraphics")]
        if !self.milgraphics.pending.is_empty() {
            return true;
        }
        self.display_scale.is_none() || !self.display_scale_refresh_order.is_empty()
    }

    #[cfg(feature = "milgraphics")]
    fn queue_milgraphic_refresh(&mut self, map: &Map) -> bool {
        let resolution = milgraphic_resolution(map.view());
        if self.milgraphics.resolution == Some(resolution) {
            return false;
        }
        self.milgraphics.resolution = Some(resolution);
        let area = map.view().get_bbox();
        let waiting = std::mem::take(&mut self.milgraphics.pending);
        let known: HashSet<_> = waiting.iter().cloned().collect();
        let sources = &self.milgraphics.sources;
        let added = sources.keys().filter(|uid| !known.contains(*uid)).cloned();
        let (visible, hidden): (Vec<_>, Vec<_>) =
            waiting.into_iter().chain(added).partition(|uid| {
                area.is_none_or(|area| {
                    sources
                        .get(uid)
                        .is_some_and(|source| source.is_within(&area))
                })
            });
        self.milgraphics.pending.extend(visible);
        self.milgraphics.pending.extend(hidden);
        self.draft_points
            .refresh_resolution(resolution, &self.layers)
    }

    #[cfg(feature = "milgraphics")]
    fn refresh_milgraphics(&mut self, map: &mut Map, limit: usize) -> bool {
        let resolution = milgraphic_resolution(map.view());
        let mut changed = false;
        for _ in 0..limit {
            let Some(uid) = self.milgraphics.pending.pop_front() else {
                break;
            };
            if let Some(source) = self.milgraphics.sources.get(&uid)
                && source.set_resolution(resolution)
                && let Some(entry) = self.registry.get(&uid)
                && let Some(layer) = self.layers.get_draw_layer()
            {
                layer.read().update_feature(entry.feature_id);
                changed = true;
            }
        }
        if changed {
            map.redraw();
        }
        changed
    }

    pub fn render_display_scale_refresh_step(
        &mut self,
        map: &mut Map,
        map_state: &MapStateHandle,
        limit: usize,
    ) -> Result<RenderResult, MapError> {
        let mut processed = 0;
        let mut changed =
            self.display_scale.is_none() && self.refresh_display_scale(map)?.map_changed;
        #[cfg(feature = "milgraphics")]
        {
            changed |= self.refresh_milgraphics(map, limit * MILGRAPHICS_PER_REFRESH_STEP);
        }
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

        #[cfg(feature = "milgraphics")]
        let milgraphics_changed = self.queue_milgraphic_refresh(map);
        #[cfg(not(feature = "milgraphics"))]
        let milgraphics_changed = false;

        if changed {
            let mut result = self.refresh_display_scale(map)?;
            result.map_changed |= milgraphics_changed;
            Ok(result)
        } else {
            Ok(RenderResult {
                map_changed: milgraphics_changed,
            })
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

        let mut shape = ShapeFeatureBuilder::from_proto(feature.clone(), map, self.marker_sizes)?;
        if kind == LayerType::Marker
            && let ShapeStyle::ScreenImage { route_end, .. } = &mut shape.style
        {
            *route_end = self.route_end(&feature.uid);
        }
        if kind == LayerType::Draw
            && self
                .marker_destinations
                .values()
                .any(|d| d.0 == feature.uid)
            && let ShapeStyle::ScreenImage {
                destination_group, ..
            } = &mut shape.style
        {
            *destination_group = Some(Arc::from(feature.uid.as_str()));
        }
        if feature_uses_display_scale(&feature) {
            self.display_scale_feature_uids.insert(feature.uid.clone());
        } else {
            self.display_scale_feature_uids.remove(&feature.uid);
        }

        let existing = self.registry.remove(&feature.uid);

        #[cfg(feature = "milgraphics")]
        match &shape.style {
            ShapeStyle::MilGraphic { source, .. } if source.follows_resolution() => {
                self.milgraphics
                    .sources
                    .insert(feature.uid.clone(), Arc::clone(source));
            }
            _ => {
                self.milgraphics.sources.remove(&feature.uid);
            }
        }
        let id = match existing {
            Some(existing) if existing.layer == kind => {
                self.replace_shape(map, kind, existing.feature_id, shape)
            }
            Some(existing) => {
                self.remove_shape(map, existing.layer, existing.feature_id);
                self.add_shape(map, kind, shape)
            }
            None => self.add_shape(map, kind, shape),
        };

        self.registry.insert(feature.uid.clone(), registry_kind, id);
        self.refresh_destination(&feature.uid, kind);

        log::trace!("Rendered feature: {:?}", feature);

        Ok(RenderResult::map_changed())
    }

    fn render_pli_location(
        &mut self,
        overlay: &MapStateHandle,
        update: PliLocationUpdate,
    ) -> Result<RenderResult, MapError> {
        let record = {
            let overlay = overlay.read();
            let mut pli = overlay.pli.write();

            pli.upsert_location(&update)
        };

        overlay.read().record_route(&update);

        let changed = self.pli.upsert_location(&update, &record);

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
        #[cfg(feature = "milgraphics")]
        self.milgraphics.sources.remove(&uid);
        for marker in self.markers_routed_to(&uid) {
            self.set_marker_destination(&marker, None);
        }
        let Some(feature) = self.registry.remove(&uid) else {
            return Ok(RenderResult::unchanged());
        };

        let changed = self.remove_shape(map, feature.layer, feature.feature_id);
        self.refresh_destination(&uid, feature.layer);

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
        let layer = self.shape_layer(map, kind);

        let id = {
            let mut layer = layer.write();

            layer.features_mut().add(feature)
        };

        layer.read().update_feature(id);
        map.redraw();

        id
    }

    pub fn set_messenger(&self, messenger: Arc<dyn Messenger>) {
        self.layers.set_messenger(messenger);
    }

    fn replace_shape(
        &mut self,
        map: &mut Map,
        kind: LayerType,
        id: FeatureId,
        feature: ShapeFeature,
    ) -> FeatureId {
        let layer = self.shape_layer(map, kind);
        let mut layer = layer.write();
        let Some(existing) = layer.features_mut().get_mut(id) else {
            drop(layer);
            return self.add_shape(map, kind, feature);
        };
        *existing = feature;
        layer.update_feature(id);
        map.redraw();
        id
    }

    fn shape_layer(&self, map: &mut Map, kind: LayerType) -> DrawLayer {
        match kind {
            LayerType::Marker => self.layers.ensure_marker_layer(map),
            LayerType::Draw => self.layers.ensure_draw_layer(map),
            LayerType::BackgroundImage => self.layers.ensure_background_image_layer(map),
        }
    }

    pub fn remove_shape(&mut self, map: &mut Map, kind: LayerType, id: FeatureId) -> bool {
        let layer = self.shape_layer(map, kind);

        let mut layer = layer.write();

        layer.features_mut().remove(id);
        layer.update_feature(id);

        map.redraw();

        true
    }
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

            RenderEvent::PliLocation(update) => self.render_pli_location(map_state, update),

            RenderEvent::SetPliUnread { uid, unread } => {
                self.set_pli_unread(map_state, uid, unread)
            }

            RenderEvent::TickPli => self.tick_pli(map_state),

            RenderEvent::SetDraftPoints {
                points,
                connect_draft_points,
                graphic,
                ..
            } => {
                let changed = self.draft_points.set_points(
                    map,
                    &mut self.layers,
                    points,
                    connect_draft_points,
                    graphic.as_ref(),
                );

                Ok(RenderResult {
                    map_changed: changed,
                })
            }

            RenderEvent::SetDraftPreview { feature } => {
                let changed = self.draft_points.set_preview(
                    map,
                    &mut self.layers,
                    feature,
                    self.marker_sizes,
                );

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
    use super::RenderReceiver as _;
    use super::{Arc, DisplayScale, MapRenderer, RenderEvent, RwLock};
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
        assert!(changed_scale.map_changed);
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

    #[cfg(feature = "milgraphics")]
    #[test]
    fn zooming_redraws_graphics_and_keeps_numeric_codes() {
        use crate::felrax_message::{Feature, MilGraphic, Point, feature::Geom};
        use crate::map::renderer::FeatureSource;

        let mut map = MapBuilder::default().build();
        map.set_view(map.view().clone().with_resolution(100.0));
        let state = Arc::new(RwLock::new(MapState::default()));
        let mut renderer = MapRenderer::new();
        renderer
            .render(&mut map, &state, RenderEvent::InitLayers)
            .unwrap();
        let code = "130625000029090000000000000000";
        for (uid, sidc) in [("name", "TG:FortifiedLine"), ("code", code)] {
            let feature = Feature {
                uid: uid.to_owned(),
                pos: Some(Point {
                    lat: 58.0,
                    lon: 25.0,
                }),
                geom: Some(Geom::Milgraphic(MilGraphic {
                    route: None,
                    drawing_resolution: 0.0,
                    width: 0.0,
                    sidc: sidc.to_owned(),
                    control_points: vec![
                        Point {
                            lat: 58.0,
                            lon: 25.0,
                        },
                        Point {
                            lat: 58.2,
                            lon: 25.6,
                        },
                    ],
                })),
                ..Default::default()
            };
            renderer
                .render(
                    &mut map,
                    &state,
                    RenderEvent::AddFeature {
                        feature,
                        source: FeatureSource::Local,
                    },
                )
                .unwrap();
        }
        let segments = |renderer: &MapRenderer| -> Vec<usize> {
            let mut uids: Vec<_> = renderer.milgraphics.sources.keys().collect();
            uids.sort();
            uids.into_iter()
                .map(|uid| {
                    let graphic = renderer.milgraphics.sources[uid].drawn().graphic;
                    let points = |path: &crate::milgraphics::VectorPath| -> usize {
                        path.contours.iter().map(|line| line.points.len()).sum()
                    };
                    graphic.paths.iter().map(points).sum()
                })
                .collect()
        };
        let far = segments(&renderer);
        assert_eq!(far.len(), 2);

        map.set_view(map.view().clone().with_resolution(25.0));
        renderer
            .render(&mut map, &state, RenderEvent::RefreshDisplayScale)
            .unwrap();
        while renderer.has_pending_display_scale_refresh() {
            renderer
                .render_display_scale_refresh_step(&mut map, &state, 1)
                .unwrap();
        }
        let near = segments(&renderer);
        assert!(near.iter().zip(&far).all(|(near, far)| near > far));

        renderer
            .render(
                &mut map,
                &state,
                RenderEvent::RemoveFeature {
                    uid: "code".to_owned(),
                },
            )
            .unwrap();
        assert_eq!(segments(&renderer).len(), 1);
    }

    #[cfg(feature = "milgraphics")]
    fn graphic_at(uid: &str, sidc: &str, lon: f64) -> crate::felrax_message::Feature {
        use crate::felrax_message::{Feature, MilGraphic, Point, feature::Geom};

        let control_points = vec![
            Point { lat: 0.0, lon },
            Point {
                lat: 0.05,
                lon: lon + 0.05,
            },
        ];
        Feature {
            uid: uid.to_owned(),
            pos: control_points.first().copied(),
            geom: Some(Geom::Milgraphic(MilGraphic {
                route: None,
                drawing_resolution: 100.0,
                width: 0.0,
                sidc: sidc.to_owned(),
                control_points,
            })),
            ..Default::default()
        }
    }

    #[cfg(feature = "milgraphics")]
    fn renderer_with(
        features: impl IntoIterator<Item = crate::felrax_message::Feature>,
    ) -> (galileo::Map, MapRenderer) {
        use galileo_types::cartesian::{Point2, Size};

        let mut map = MapBuilder::default()
            .with_projected_position(Point2::new(0.0, 0.0))
            .with_resolution(100.0)
            .build();
        map.set_size(Size::new(400.0, 400.0));
        let mut renderer = MapRenderer::new();
        for feature in features {
            renderer
                .render_feature(&mut map, feature, super::FeatureSource::Local)
                .unwrap();
        }
        renderer.queue_milgraphic_refresh(&map);
        renderer.refresh_milgraphics(&mut map, usize::MAX);
        (map, renderer)
    }

    #[cfg(feature = "milgraphics")]
    #[test]
    fn editing_a_drawing_keeps_its_place_and_its_only_copy() {
        let uids = ["first", "second", "third"];
        let graphics = uids.map(|uid| graphic_at(uid, "TG:FortifiedLine", 0.0));
        let (mut map, mut renderer) = renderer_with(graphics);
        let ids =
            |renderer: &MapRenderer| uids.map(|uid| renderer.registry.get(uid).unwrap().feature_id);
        let before = ids(&renderer);

        let edited = graphic_at("second", "TG:FortifiedLine", 0.02);
        renderer
            .render_feature(&mut map, edited, super::FeatureSource::Local)
            .unwrap();

        assert_eq!(ids(&renderer), before);
        let layer = renderer.layers.get_draw_layer().unwrap();
        let layer = layer.read();
        assert_eq!(layer.features().iter().count(), 3);
        let crate::map::renderer::ShapeStyle::MilGraphic { source, .. } =
            &layer.features().get(before[1]).unwrap().style
        else {
            panic!("the drawing must stay a graphic");
        };
        assert!(Arc::ptr_eq(source, &renderer.milgraphics.sources["second"]));
    }

    #[cfg(feature = "milgraphics")]
    #[test]
    fn zooming_only_redraws_graphics_whose_look_changes() {
        let (mut map, mut renderer) = renderer_with([
            graphic_at("plain", "TG:Bridge", 0.0),
            graphic_at("marked", "TG:FortifiedLine", 0.0),
        ]);
        let mut resolution_after = |uid: &str, resolution: f64| {
            map.set_view(map.view().clone().with_resolution(resolution));
            renderer.queue_milgraphic_refresh(&map);
            renderer.refresh_milgraphics(&mut map, usize::MAX);
            renderer.milgraphics.sources[uid].drawn().resolution
        };

        assert_eq!(resolution_after("plain", 90.0), 100.0);
        assert_eq!(resolution_after("marked", 80.0), 80.0);
        assert_eq!(resolution_after("plain", 72.0), 100.0);
        assert_eq!(resolution_after("plain", 60.0), 60.0);
    }

    #[cfg(feature = "milgraphics")]
    #[test]
    fn graphics_on_the_screen_are_refreshed_first() {
        let graphics = (0..40).map(|index| {
            let lon = if index % 4 == 0 { 0.0 } else { 20.0 };
            graphic_at(&format!("{index}-{lon}"), "TG:FortifiedLine", lon)
        });
        let (mut map, mut renderer) = renderer_with(graphics);
        for resolution in [90.0, 80.0] {
            map.set_view(map.view().clone().with_resolution(resolution));
            renderer.queue_milgraphic_refresh(&map);
            let order: Vec<_> = renderer.milgraphics.pending.iter().collect();
            assert_eq!(order.len(), 40);
            assert!(order[..10].iter().all(|uid| uid.ends_with("-0")));
            renderer.refresh_milgraphics(&mut map, 4);
        }
    }
}
