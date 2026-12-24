//! Map camera persistence for the Felrax UI.

use crate::ui::app::FelraxUi;
use eframe::egui::Context;
use felrax_core::{
    map::{
        CameraStartupAction, web_mercator_resolution_for_zoom, web_mercator_zoom_for_resolution,
    },
    profile::{LocationMode, MapCamera},
};
use galileo_types::geo::{GeoPoint as _, NewGeoPoint as _, impls::GeoPoint2d};
use web_time::{Duration, Instant};

#[cfg(not(target_arch = "wasm32"))]
use felrax_core::profile::ProfileStoreHandle;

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
        if let Some(camera) = self.pending_startup_camera {
            if self.animate_camera(camera) {
                self.pending_startup_camera = None;
            } else {
                ctx.request_repaint();
            }
            return;
        }
        if !self.camera_startup.is_pending() {
            return;
        }
        let map_handle = self.runtime.map();
        let map_ready = map_handle.try_read().is_some_and(|map| {
            let size = map.view().size();
            size.width() > 1.0 && size.height() > 1.0
        });
        let current_camera = map_ready.then(|| self.current_map_camera()).flatten();
        let location_enabled = {
            let profile = self.runtime.profile();
            let Some(profile) = profile.try_read() else {
                ctx.request_repaint_after(Duration::from_millis(16));
                return;
            };
            profile.settings.location_enabled
                && profile.settings.location_mode != LocationMode::Manual
        };
        let map_state = self.runtime.map_state();
        let Some(state) = map_state.try_read() else {
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        };
        let Some(current_gps) = state.current_gps.try_read().map(|gps| gps.clone()) else {
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        };
        let current_gps_cached = state.is_current_gps_cached();
        drop(state);
        let action = self.camera_startup.advance(
            Instant::now(),
            map_ready,
            current_camera,
            location_enabled,
            current_gps,
            current_gps_cached,
        );
        match action {
            CameraStartupAction::Restore(camera) => {
                log::debug!(
                    "Restoring map camera lat={} lon={} zoom={}",
                    camera.latitude,
                    camera.longitude,
                    camera.zoom
                );
                if !self.animate_camera(camera) {
                    self.pending_startup_camera = Some(camera);
                    ctx.request_repaint();
                }
            }
            CameraStartupAction::Center(camera) => {
                log::info!("Centered first map view on an available location fix");
                if !self.animate_camera(camera) {
                    self.pending_startup_camera = Some(camera);
                    ctx.request_repaint();
                }
            }
            CameraStartupAction::Retry(delay) => ctx.request_repaint_after(delay),
            CameraStartupAction::KeepCurrent => {
                log::debug!("Keeping the initial map view");
            }
        }
    }

    fn animate_camera(&mut self, camera: MapCamera) -> bool {
        let shared_map = self.map_state.shared_map();
        let Some(mut map) = shared_map.try_write() else {
            return false;
        };
        let dpi = map.view().dpi_scale_factor().max(1.0) as f64;
        let resolution = web_mercator_resolution_for_zoom(camera.zoom, dpi);
        let target = map
            .view()
            .clone()
            .with_position(&GeoPoint2d::latlon(camera.latitude, camera.longitude))
            .with_resolution(resolution);
        map.animate_to(target, Duration::from_millis(650));
        map.redraw();
        true
    }

    pub(crate) fn save_map_camera(&mut self) {
        self.persist_map_camera(true);
    }

    pub(crate) fn persist_map_camera(&mut self, force: bool) {
        if self.camera_startup.is_pending() {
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
