use crate::ui::app::FelraxUi;
use felrax_core::{
    map::{web_mercator_resolution_for_zoom, web_mercator_zoom_for_resolution},
    profile::{MapCamera, ProfileStoreHandle},
};
use galileo_types::geo::{GeoPoint as _, NewGeoPoint as _, impls::GeoPoint2d};
use web_time::Duration;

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
    pub(crate) fn restore_saved_camera(&mut self) {
        let Some(camera) = self.pending_camera_restore.take() else {
            return;
        };

        let map_handle = self.runtime.map();
        let mut map = map_handle.write();
        let size = map.view().size();
        if size.width() <= 1.0 || size.height() <= 1.0 {
            self.pending_camera_restore = Some(camera);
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
    }

    pub(crate) fn save_map_camera(&mut self) {
        self.persist_map_camera(true);
    }

    pub(crate) fn persist_map_camera(&mut self, force: bool) {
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
