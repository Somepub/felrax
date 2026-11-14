//! Map camera persistence for the Felrax UI.

use crate::ui::app::FelraxUi;
use eframe::egui::Context;
#[cfg(not(target_arch = "wasm32"))]
use felrax_core::profile::ProfileStoreHandle;
use felrax_core::{
    map::{web_mercator_resolution_for_zoom, web_mercator_zoom_for_resolution},
    platform::gps::GpsOrigin,
    profile::{LocationMode, MapCamera},
};
use galileo_types::geo::{GeoPoint as _, NewGeoPoint as _, impls::GeoPoint2d};
use web_time::Duration;

const INITIAL_WORLD_LATITUDE: f64 = 20.0;
const INITIAL_WORLD_LONGITUDE: f64 = 0.0;
const INITIAL_WORLD_ZOOM: f64 = 2.0;
const INITIAL_LOCATION_ZOOM: f64 = 8.0;
const INITIAL_LOCATION_WAIT: Duration = Duration::from_secs(1);

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_camera_save_worker(
    profile_store: ProfileStoreHandle,
) -> std::sync::mpsc::Sender<MapCamera> {
    let (sender, receiver) = std::sync::mpsc::channel();
    if let Err(error) = std::thread::Builder::new()
        .name("felrax-camera-save".to_owned())
        .spawn(move || {
            while let Ok(mut camera) = receiver.recv() {
                while let Ok(next) = receiver.try_recv() {
                    camera = next;
                }
                profile_store.edit_without_save(|profile| {
                    profile.map_camera = Some(camera);
                });
                profile_store.save();
            }
        })
    {
        log::error!("Unable to start map camera save worker: {error}");
    }
    sender
}

impl FelraxUi {
    pub(crate) fn restore_saved_camera(&mut self, ctx: &Context) {
        if let Some(camera) = self.pending_camera_restore.take() {
            let map_handle = self.runtime.map();
            let mut map = map_handle.write();
            let size = map.view().size();
            if size.width() <= 1.0 || size.height() <= 1.0 {
                self.pending_camera_restore = Some(camera);
                ctx.request_repaint_after(Duration::from_millis(250));
                return;
            }

            let dpi = map.view().dpi_scale_factor().max(1.0) as f64;
            let resolution = web_mercator_resolution_for_zoom(camera.zoom, dpi);
            let target = map
                .view()
                .clone()
                .with_position(&GeoPoint2d::latlon(camera.latitude, camera.longitude))
                .with_resolution(resolution);
            log::debug!(
                "Restoring map camera lat={} lon={} zoom={}",
                camera.latitude,
                camera.longitude,
                camera.zoom
            );
            map.animate_to(target, Duration::from_millis(650));
            map.redraw();
            return;
        }

        let Some(started_at) = self.pending_initial_location else {
            return;
        };

        let map_handle = self.runtime.map();
        let Some(map) = map_handle.try_read() else {
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        };
        let size = map.view().size();
        if size.width() <= 1.0 || size.height() <= 1.0 {
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        }
        drop(map);

        let Some(camera) = self.current_map_camera() else {
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        };
        let still_at_initial_world = (camera.latitude - INITIAL_WORLD_LATITUDE).abs() < 0.00001
            && (camera.longitude - INITIAL_WORLD_LONGITUDE).abs() < 0.00001
            && (camera.zoom - INITIAL_WORLD_ZOOM).abs() < 0.001;
        if !still_at_initial_world {
            self.pending_initial_location = None;
            return;
        }

        let location_enabled = {
            let profile = self.runtime.profile();
            let profile = profile.read();
            profile.settings.location_enabled
                && profile.settings.location_mode != LocationMode::Manual
        };
        if !location_enabled {
            self.pending_initial_location = None;
            return;
        }

        let map_state = self.runtime.map_state();
        let state = map_state.read();
        let current_gps = state.current_gps.read().clone();
        let current_gps_cached = state.is_current_gps_cached();
        drop(state);
        if let Some(location) = current_gps.filter(|location| {
            !current_gps_cached
                && location.origin == GpsOrigin::Device
                && (MapCamera {
                    latitude: location.latitude,
                    longitude: location.longitude,
                    zoom: INITIAL_LOCATION_ZOOM,
                })
                .is_valid()
        }) {
            let mut map = map_handle.write();
            let dpi = map.view().dpi_scale_factor().max(1.0) as f64;
            let resolution = web_mercator_resolution_for_zoom(INITIAL_LOCATION_ZOOM, dpi);
            let target = map
                .view()
                .clone()
                .with_position(&GeoPoint2d::latlon(location.latitude, location.longitude))
                .with_resolution(resolution);
            map.animate_to(target, Duration::from_millis(650));
            map.redraw();
            log::info!("Centered first map view on an available location fix");
            self.pending_initial_location = None;
            return;
        }

        if started_at.elapsed() >= INITIAL_LOCATION_WAIT {
            log::debug!("No location fix available for first map view; keeping world view");
            self.pending_initial_location = None;
            return;
        }

        ctx.request_repaint_after(Duration::from_millis(250));
    }

    pub(crate) fn save_map_camera(&mut self) {
        self.persist_map_camera(true);
    }

    pub(crate) fn persist_map_camera(&mut self, force: bool) {
        if self.pending_initial_location.is_some() || self.pending_camera_restore.is_some() {
            return;
        }
        if !force && self.last_camera_save_at.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_camera_save_at = web_time::Instant::now();

        let Some(camera) = self.current_map_camera() else {
            return;
        };

        let unchanged = self.last_saved_camera.is_some_and(|saved| {
            (saved.latitude - camera.latitude).abs() < 1e-7
                && (saved.longitude - camera.longitude).abs() < 1e-7
                && (saved.zoom - camera.zoom).abs() < 0.001
        });
        if unchanged {
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        if self.camera_save_tx.send(camera).is_err() {
            log::error!("Map camera save worker has stopped; saving on the UI thread");
            self.profile_store.edit(|profile| {
                profile.map_camera = Some(camera);
            });
        }
        #[cfg(target_arch = "wasm32")]
        self.profile_store.edit(|profile| {
            profile.map_camera = Some(camera);
        });
        self.last_saved_camera = Some(camera);
    }

    fn current_map_camera(&self) -> Option<MapCamera> {
        let map_handle = self.runtime.map();
        let map = map_handle.try_read()?;
        let view = map.target_view();
        let position = view.position()?;
        let dpi = view.dpi_scale_factor().max(1.0) as f64;
        let zoom = web_mercator_zoom_for_resolution(view.resolution(), dpi);
        let camera = MapCamera {
            latitude: position.lat(),
            longitude: position.lon(),
            zoom,
        };
        camera.is_valid().then_some(camera)
    }
}
