use crate::ui::app::FelraxUi;
use felrax_core::{
    map::{web_mercator_resolution_for_zoom, web_mercator_zoom_for_resolution},
    profile::MapCamera,
};
use galileo_types::geo::{GeoPoint as _, NewGeoPoint as _, impls::GeoPoint2d};
use web_time::Duration;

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

        let Some(camera) = self.current_map_camera() else {
            return;
        };
        self.last_camera_save_at = web_time::Instant::now();

        let unchanged = self.last_saved_camera.is_some_and(|saved| {
            (saved.latitude - camera.latitude).abs() < 1e-7
                && (saved.longitude - camera.longitude).abs() < 1e-7
                && (saved.zoom - camera.zoom).abs() < 0.001
        });
        if unchanged {
            return;
        }

        self.profile_store.edit(|profile| {
            profile.map_camera = Some(camera);
        });
        self.last_saved_camera = Some(camera);
    }

    fn current_map_camera(&self) -> Option<MapCamera> {
        let map_handle = self.runtime.map();
        let map = map_handle.read();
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
