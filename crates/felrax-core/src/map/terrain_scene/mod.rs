//! View-dependent terrain and OpenMapTiles geometry for the desktop map.
mod drone;
mod imagery;
mod mesh;
mod source;
mod stream;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod vector_tests;

use galileo::{
    Map, MapDimension, MapView, Messenger,
    layer::{
        Layer,
        attribution::Attribution,
        scene_layer::{SceneLayer, TerrainSurface},
    },
    render::Canvas,
    tile_schema::{TileIndex, TileSchema, TileSchemaBuilder},
};
use galileo_types::{
    cartesian::{CartesianPoint2d, CartesianPoint3d},
    geo::Crs,
};
use parking_lot::Mutex;
use std::{
    any::Any,
    collections::HashMap,
    path::Path,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

/// Configures the persistent cache before the terrain layer first downloads tiles.
pub fn configure_terrain_cache(path: &Path) {
    source::configure_cache(path);
}

struct Entry {
    scene: Option<SceneLayer>,
    request: Option<stream::Request>,
    models_loaded: bool,
    retry: Option<Instant>,
    last_seen: Instant,
}

struct DronePreview {
    anchor: [f64; 2],
    started: Instant,
    models: [Arc<galileo::layer::scene_layer::SceneModel>; 2],
    tile: Option<TileIndex>,
    frame: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SceneDetail {
    Terrain,
    Buildings,
    Vegetation,
}

struct State {
    details: [bool; 3],
    active: bool,
    next_request: u64,
    drone: Option<DronePreview>,
    drone_redraw_pending: bool,
    entries: HashMap<TileIndex, Entry>,
    surface: Option<Arc<TerrainSurface>>,
    imagery: Option<Arc<imagery::ImagerySource>>,
    vector_base: bool,
    messenger: Option<Arc<dyn Messenger>>,
}

struct TerrainScene {
    schema: TileSchema,
    state: Arc<Mutex<State>>,
}

impl State {
    fn update_surface(&mut self) {
        let mut grids: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(index, entry)| Some((*index, entry.scene.as_ref()?.terrain_surface()?)))
            .collect();
        grids.sort_unstable_by_key(|(index, _)| (index.z, index.y, index.x));
        let grids: Vec<_> = grids
            .iter()
            .flat_map(|(_, surface)| surface.grids().iter().cloned())
            .collect();
        self.surface = (!grids.is_empty()).then(|| Arc::new(TerrainSurface::new(grids)));
    }
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("terrain runtime")
    })
}

impl TerrainScene {
    fn new() -> Self {
        Self {
            schema: TileSchemaBuilder::web_mercator(12..=14)
                .build()
                .expect("Web Mercator schema"),
            state: Arc::new(Mutex::new(State {
                details: [true; 3],
                active: false,
                next_request: 0,
                drone: None,
                drone_redraw_pending: false,
                entries: HashMap::new(),
                surface: None,
                imagery: None,
                vector_base: false,
                messenger: None,
            })),
        }
    }

    fn visible(&self, view: &MapView) -> Vec<TileIndex> {
        if view.dimension() != MapDimension::ThreeD
            || view.resolution() > 40.0
            || view.crs() != &Crs::EPSG3857
        {
            return Vec::new();
        }
        let Some(center) = view.projected_position() else {
            return Vec::new();
        };
        let mut tiles: Vec<_> = self
            .schema
            .iter_tiles(view)
            .into_iter()
            .flatten()
            .map(TileIndex::from)
            .filter_map(|index| {
                let bounds = self.schema.tile_bbox(index.into_wrapping())?;
                let midpoint = bounds.center();
                let distance = (midpoint.x() - center.x()).hypot(midpoint.y() - center.y());
                Some((index, distance))
            })
            .collect();
        tiles.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
        tiles.truncate(if cfg!(target_os = "android") { 25 } else { 49 });
        tiles.into_iter().map(|(index, _)| index).collect()
    }
}

impl Drop for TerrainScene {
    fn drop(&mut self) {
        stream::cancel_all(&mut self.state.lock());
    }
}

impl Layer for TerrainScene {
    fn prepare(&self, view: &MapView) {
        stream::prepare(self, view);
    }

    fn render(&self, view: &MapView, canvas: &mut dyn Canvas) {
        let visible = self.visible(view);
        let mut state = self.state.lock();
        if let Some(mut drone) = state.drone.take() {
            let frame = (drone.started.elapsed().as_millis() / 33) as u64;
            if drone.frame != Some(frame) {
                let mut next = None;
                let t = frame as f64 * 0.033 * 0.18;
                let scale = (drone.anchor[1] / 6_378_137.0).cosh();
                let x = drone.anchor[0] + 110.0 * scale * t.cos();
                let y = drone.anchor[1] + 75.0 * scale * t.sin();
                for index in &visible {
                    if let Some(scene) = state
                        .entries
                        .get(index)
                        .and_then(|entry| entry.scene.as_ref())
                        && let Some(ground) = scene.elevation_at(x, y)
                    {
                        let pose = galileo::layer::scene_layer::ScenePose {
                            position: [x, y, f64::from(ground) + 70.0 * scale],
                            roll: 0.15 * (t * 2.0).cos(),
                            pitch: 0.12,
                            yaw: (75.0 * t.cos()).atan2(-110.0 * t.sin()),
                        };
                        if drone.tile == Some(*index) {
                            let _ = scene.set_pose(u64::MAX - 1, pose);
                            let _ = scene.set_pose(u64::MAX, pose);
                        } else {
                            let _ = scene.set_model(u64::MAX - 1, drone.models[0].clone(), pose);
                            let _ = scene.set_model(u64::MAX, drone.models[1].clone(), pose);
                        }
                        next = Some(*index);
                        break;
                    }
                }
                if drone.tile != next {
                    if let Some(scene) = drone
                        .tile
                        .and_then(|tile| state.entries.get(&tile))
                        .and_then(|entry| entry.scene.as_ref())
                    {
                        scene.remove_model(u64::MAX - 1);
                        scene.remove_model(u64::MAX);
                    }
                    drone.tile = next;
                }
                drone.frame = next.map(|_| frame);
            }
            if drone.tile.is_some() && !state.drone_redraw_pending && state.messenger.is_some() {
                state.drone_redraw_pending = true;
                let shared = self.state.clone();
                runtime().spawn(async move {
                    tokio::time::sleep(Duration::from_millis(33)).await;
                    let messenger = {
                        let mut state = shared.lock();
                        state.drone_redraw_pending = false;
                        state.drone.as_ref().and(state.messenger.clone())
                    };
                    if let Some(messenger) = messenger {
                        messenger.request_redraw();
                    }
                });
            }
            state.drone = Some(drone);
        }
        let scenes: Vec<_> = visible
            .iter()
            .filter_map(|index| state.entries.get(index)?.scene.as_ref())
            .collect();
        if SceneLayer::render_many(&scenes, view, canvas)
            && let Some(messenger) = &state.messenger
        {
            messenger.request_redraw();
        }
    }

    fn elevation_at(&self, x: f64, y: f64) -> Option<f32> {
        let state = self.state.lock();
        if !state.active || !state.details[0] {
            return None;
        }
        state.surface.as_ref()?.elevation_at(x, y)
    }

    fn terrain_surface(&self, crs: &Crs) -> Option<Arc<TerrainSurface>> {
        let state = self.state.lock();
        (crs == &Crs::EPSG3857 && state.active && state.details[0])
            .then(|| state.surface.clone())
            .flatten()
    }

    fn set_messenger(&mut self, messenger: Arc<dyn Messenger>) {
        self.state.lock().messenger = Some(messenger);
    }

    fn reset_renderer_cache(&mut self) {
        for entry in self.state.lock().entries.values_mut() {
            if let Some(scene) = &mut entry.scene {
                scene.reset_renderer_cache();
            }
        }
    }

    fn trim_memory(&mut self, _: bool) {
        let mut state = self.state.lock();
        stream::cancel_all(&mut state);
        state.entries.clear();
        state.update_surface();
        if let Some(drone) = &mut state.drone {
            drone.tile = None;
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn attribution(&self) -> Option<Attribution> {
        Some(Attribution::new(
            "Mapzen terrain credits".into(),
            Some("https://github.com/tilezen/joerd/blob/master/docs/attribution.md".into()),
        ))
    }

    fn attributions(&self) -> Vec<Attribution> {
        vec![
            self.attribution().expect("Mapzen attribution"),
            Attribution::new(
                "OpenFreeMap".into(),
                Some("https://openfreemap.org/".into()),
            ),
        ]
    }
}

/// Enables or removes the streamed 3D terrain layer.
pub fn toggle_terrain_scene(map: &mut Map) -> bool {
    let index = map.layers().iter().position(|layer| {
        layer
            .as_any()
            .is::<Arc<parking_lot::RwLock<TerrainScene>>>()
    });
    if let Some(index) = index {
        map.layers_mut().remove(index);
        configure_raster_overlay(map, false);
        map.redraw();
        false
    } else {
        let position = scene_position(map);
        let scene = TerrainScene::new();
        scene.state.lock().imagery = imagery::selected_source(map);
        scene.state.lock().vector_base = imagery::vector_base(map);
        configure_raster_overlay(map, true);
        map.add_layer(Arc::new(parking_lot::RwLock::new(scene)));
        let last = map.layers().len() - 1;
        map.layers_mut().move_layer(last, position);
        true
    }
}

pub(super) fn is_terrain_layer(layer: &dyn Layer) -> bool {
    layer
        .as_any()
        .is::<Arc<parking_lot::RwLock<TerrainScene>>>()
}

fn scene_position(map: &Map) -> usize {
    let base: Vec<_> = map
        .layers()
        .iter()
        .take_while(|layer| {
            layer.as_any().is::<galileo::layer::RasterTileLayer>()
                || layer.as_any().is::<galileo::layer::VectorTileLayer>()
        })
        .collect();
    if base.len() > 1 { 1 } else { base.len() }
}

fn configure_raster_overlay(map: &mut Map, enabled: bool) {
    let vector_first = map
        .layers()
        .iter()
        .next()
        .is_some_and(|layer| layer.as_any().is::<galileo::layer::VectorTileLayer>());
    for (index, layer) in map.layers_mut().iter_mut().enumerate() {
        if let Some(raster) = layer
            .as_any_mut()
            .downcast_mut::<galileo::layer::RasterTileLayer>()
        {
            raster.set_terrain_texture_only(enabled && vector_first && index == 1);
        }
    }
}

pub(super) fn refresh_terrain_imagery(map: &mut Map) {
    let source = imagery::selected_source(map);
    let vector_base = imagery::vector_base(map);
    let index = map.layers().iter().position(is_terrain_layer);
    if let Some(index) = index {
        let position = scene_position(map);
        map.layers_mut().move_layer(index, position);
    }
    let layer = map.layers().iter().find_map(|layer| {
        layer
            .as_any()
            .downcast_ref::<Arc<parking_lot::RwLock<TerrainScene>>>()
            .cloned()
    });
    let Some(layer) = layer else { return };
    let layer = layer.read();
    let mut state = layer.state.lock();
    configure_raster_overlay(map, state.details[0]);
    stream::cancel_all(&mut state);
    state.entries.clear();
    state.imagery = source;
    state.vector_base = vector_base;
    state.update_surface();
    if let Some(drone) = &mut state.drone {
        drone.tile = None;
        drone.frame = None;
    }
    map.redraw();
}

/// Reports whether streamed 3D terrain is enabled.
pub fn terrain_scene_enabled(map: &Map) -> bool {
    map.layers().iter().any(|layer| {
        layer
            .as_any()
            .is::<Arc<parking_lot::RwLock<TerrainScene>>>()
    })
}

/// Toggles a simulated civilian quadrotor around the current map center.
pub fn toggle_drone_preview(map: &mut Map) -> Result<bool, galileo::error::GalileoError> {
    let layer = map.layers().iter().find_map(|layer| {
        layer
            .as_any()
            .downcast_ref::<Arc<parking_lot::RwLock<TerrainScene>>>()
            .cloned()
    });
    let Some(layer) = layer else {
        return Ok(false);
    };
    let layer = layer.read();
    let mut state = layer.state.lock();
    if let Some(drone) = state.drone.take() {
        if let Some(scene) = drone
            .tile
            .and_then(|tile| state.entries.get(&tile))
            .and_then(|entry| entry.scene.as_ref())
        {
            scene.remove_model(u64::MAX - 1);
            scene.remove_model(u64::MAX);
        }
        map.redraw();
        return Ok(false);
    }
    let Some(center) = map.view().projected_position() else {
        return Ok(false);
    };
    let (body, detail) = drone::drone_models()?;
    state.drone = Some(DronePreview {
        anchor: [center.x(), center.y()],
        started: Instant::now(),
        models: [Arc::new(body), Arc::new(detail)],
        tile: None,
        frame: None,
    });
    map.redraw();
    Ok(true)
}

fn apply_details(scene: &SceneLayer, details: [bool; 3], vector_base: bool) {
    scene.set_terrain_visible(details[0] && !vector_base);
    scene.set_model_visible(0, details[1]);
    scene.set_model_visible(1, details[1]);
    scene.set_model_visible(3, details[1]);
    scene.set_model_visible(2, details[2]);
}

/// Returns the current terrain, building and vegetation visibility settings.
pub fn scene_details(map: &Map) -> Option<[bool; 3]> {
    let layer = map.layers().iter().find_map(|layer| {
        layer
            .as_any()
            .downcast_ref::<Arc<parking_lot::RwLock<TerrainScene>>>()
            .cloned()
    })?;
    Some(layer.read().state.lock().details)
}

/// Changes one detail setting for all loaded and future tiles.
pub fn toggle_scene_detail(map: &mut Map, detail: SceneDetail) {
    let layer = map.layers().iter().find_map(|layer| {
        layer
            .as_any()
            .downcast_ref::<Arc<parking_lot::RwLock<TerrainScene>>>()
            .cloned()
    });
    let Some(layer) = layer else { return };
    let layer = layer.read();
    let mut state = layer.state.lock();
    let index = match detail {
        SceneDetail::Terrain => 0,
        SceneDetail::Buildings => 1,
        SceneDetail::Vegetation => 2,
    };
    state.details[index] = !state.details[index];
    if index == 0 {
        configure_raster_overlay(map, state.details[0]);
    }
    for scene in state
        .entries
        .values()
        .filter_map(|entry| entry.scene.as_ref())
    {
        apply_details(scene, state.details, state.vector_base);
    }
    map.redraw();
}

#[cfg(test)]
mod tests {
    use super::{
        SceneDetail, TerrainScene, scene_details, toggle_scene_detail, toggle_terrain_scene,
    };
    use galileo::{MapBuilder, MapDimension};
    use galileo_types::{cartesian::Size, latlon};

    #[test]
    fn disabling_terrain_stops_draping_and_picking() {
        use galileo::layer::{
            Layer,
            scene_layer::{TerrainGrid, TerrainSurface},
        };
        use galileo_types::{cartesian::Rect, geo::Crs};
        use std::sync::Arc;

        let scene = TerrainScene::new();
        {
            let mut state = scene.state.lock();
            state.active = true;
            let grid =
                TerrainGrid::new(Rect::new(0.0, 0.0, 10.0, 10.0), 2, 2, vec![5.0; 4]).unwrap();
            state.surface = Some(Arc::new(TerrainSurface::new(vec![grid])));
        }
        assert_eq!(scene.elevation_at(5.0, 5.0), Some(5.0));
        assert!(scene.terrain_surface(&Crs::EPSG3857).is_some());
        scene.state.lock().details[0] = false;
        assert_eq!(scene.elevation_at(5.0, 5.0), None);
        assert!(scene.terrain_surface(&Crs::EPSG3857).is_none());
    }

    #[test]
    fn switches_between_vector_and_hybrid_bases_with_scene_enabled() {
        use super::{configure_raster_overlay, imagery, is_terrain_layer, refresh_terrain_imagery};
        use crate::map::tiles::remove_base_layers;
        use galileo::layer::{
            RasterTileLayer, VectorTileLayer, raster_tile_layer::RasterTileLayerBuilder,
            vector_tile_layer::VectorTileLayerBuilder,
        };

        let vector = || {
            VectorTileLayerBuilder::new_rest(|_| String::new())
                .build()
                .unwrap()
        };
        let raster = || RasterTileLayerBuilder::new_osm().build().unwrap();
        let mut map = MapBuilder::default().with_layer(vector()).build();
        assert!(imagery::vector_base(&map));
        assert!(toggle_terrain_scene(&mut map));
        assert!(is_terrain_layer(map.layers().iter().nth(1).unwrap()));

        remove_base_layers(map.layers_mut(), 1);
        map.layers_mut().insert(0, raster());
        map.layers_mut().insert(1, vector());
        refresh_terrain_imagery(&mut map);
        let layers: Vec<_> = map.layers().iter().collect();
        assert!(layers[0].as_any().is::<RasterTileLayer>());
        assert!(is_terrain_layer(layers[1]));
        assert!(layers[2].as_any().is::<VectorTileLayer>());
        assert!(!imagery::vector_base(&map));

        remove_base_layers(map.layers_mut(), 2);
        map.layers_mut().insert(0, vector());
        map.layers_mut().insert(1, raster());
        refresh_terrain_imagery(&mut map);
        configure_raster_overlay(&mut map, true);
        let layers: Vec<_> = map.layers().iter().collect();
        assert!(layers[0].as_any().is::<VectorTileLayer>());
        assert!(is_terrain_layer(layers[1]));
        assert!(layers[2].as_any().is::<RasterTileLayer>());
        assert!(!toggle_terrain_scene(&mut map));
        assert_eq!(map.layers().len(), 2);
    }

    #[test]
    fn prioritizes_the_center_and_preserves_detail_settings() {
        let view = galileo::MapView::new(&latlon!(59.437, 24.745), 8.0)
            .with_size(Size::new(1920.0, 1080.0))
            .with_dimension(MapDimension::ThreeD)
            .with_rotation(0.78, 0.0);
        let visible = TerrainScene::new().visible(&view);
        assert_eq!(
            visible.len(),
            if cfg!(target_os = "android") { 25 } else { 49 }
        );
        assert_eq!((visible[0].x, visible[0].y, visible[0].z), (9318, 4808, 14));

        let mut map = MapBuilder::default().build();
        assert!(toggle_terrain_scene(&mut map));
        toggle_scene_detail(&mut map, SceneDetail::Buildings);
        assert_eq!(scene_details(&map), Some([true, false, true]));
        assert!(!toggle_terrain_scene(&mut map));
        assert_eq!(scene_details(&map), None);
    }
}
