//! Map focus and camera targeting for the map model.

use super::{MapObjectInfo, web_mercator_resolution_for_zoom, web_mercator_to_lat_lon};
use crate::ui_profile::compact_ui;
use galileo::Map;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2, Size},
    geo::{NewGeoPoint as _, impls::GeoPoint2d},
};
use web_time::Duration;

const PANEL_FOCUS_DURATION: Duration = Duration::from_millis(350);
const DESKTOP_PANEL_WIDTH: f64 = 572.0;
const DESKTOP_PORTRAIT_PANEL_FRACTION: f64 = 0.55;
const ANDROID_PANEL_WIDTH_FRACTION: f64 = 0.55;
const ANDROID_PORTRAIT_PANEL_FRACTION: f64 = 0.50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapFocusViewport {
    Full,
    Panel,
}

pub fn map_focus_screen_center(width: f64, height: f64, viewport: MapFocusViewport) -> Point2 {
    let visible = visible_map_dimensions(width, height, viewport);
    Point2::new(visible.x() * 0.5, visible.y() * 0.5)
}

pub fn focus_map_position(
    map: &mut Map,
    lat: f64,
    lon: f64,
    zoom_level: Option<f64>,
    viewport: MapFocusViewport,
) {
    let mut target = map
        .target_view()
        .clone()
        .with_position(&GeoPoint2d::latlon(lat, lon));

    if let Some(zoom) = zoom_level {
        let dpi = target.dpi_scale_factor().max(1.0) as f64;
        let resolution = web_mercator_resolution_for_zoom(zoom, dpi);
        target = target.with_resolution(target.resolution().min(resolution));
    }

    target = translate_to_visible_center(target, viewport);
    map.animate_to(target, PANEL_FOCUS_DURATION);
    map.redraw();
}

pub fn focus_map_object(
    map: &mut Map,
    info: &MapObjectInfo,
    max_zoom: Option<f64>,
    viewport: MapFocusViewport,
) {
    let Some((min, max)) = info.projected_bounds() else {
        if let Some((lat, lon)) = info.position() {
            focus_map_position(map, lat, lon, max_zoom, viewport);
        }
        return;
    };

    let bounds_width = (max.x() - min.x()).abs();
    let bounds_height = (max.y() - min.y()).abs();
    if bounds_width <= f64::EPSILON && bounds_height <= f64::EPSILON {
        if let Some((lat, lon)) = info.position() {
            focus_map_position(map, lat, lon, max_zoom, viewport);
        }
        return;
    }

    let center = Point2::new((min.x() + max.x()) * 0.5, (min.y() + max.y()) * 0.5);
    let (lat, lon) = web_mercator_to_lat_lon(center);
    let mut target = map
        .target_view()
        .clone()
        .with_position(&GeoPoint2d::latlon(lat, lon));
    let visible_size = visible_map_size(target.size(), viewport);
    let dpi = target.dpi_scale_factor().max(1.0) as f64;
    let fit_resolution = (bounds_width / (visible_size.x() * 0.78).max(1.0))
        .max(bounds_height / (visible_size.y() * 0.78).max(1.0))
        * dpi;
    let threshold_resolution =
        max_zoom.map_or(0.0, |zoom| web_mercator_resolution_for_zoom(zoom, dpi));

    target = target.with_resolution(
        target
            .resolution()
            .min(fit_resolution.max(threshold_resolution)),
    );
    target = translate_to_visible_center(target, viewport);
    map.animate_to(target, PANEL_FOCUS_DURATION);
    map.redraw();
}

fn translate_to_visible_center(
    target: galileo::MapView,
    viewport: MapFocusViewport,
) -> galileo::MapView {
    let size = target.size();
    let visible = visible_map_size(size, viewport);
    let view_center = Point2::new(size.half_width(), size.half_height());
    let visible_center = Point2::new(visible.x() * 0.5, visible.y() * 0.5);
    target.translate_by_pixels(view_center, visible_center)
}

fn visible_map_size(size: Size, viewport: MapFocusViewport) -> Point2 {
    visible_map_dimensions(size.width(), size.height(), viewport)
}

fn visible_map_dimensions(width: f64, height: f64, viewport: MapFocusViewport) -> Point2 {
    if viewport == MapFocusViewport::Full {
        return Point2::new(width, height);
    }

    if height > width {
        let panel_fraction = if compact_ui() {
            ANDROID_PORTRAIT_PANEL_FRACTION
        } else {
            DESKTOP_PORTRAIT_PANEL_FRACTION
        };

        return Point2::new(width, height * (1.0 - panel_fraction));
    }

    let visible_width = if compact_ui() {
        width * (1.0 - ANDROID_PANEL_WIDTH_FRACTION)
    } else {
        (width - DESKTOP_PANEL_WIDTH.min(width)).max(0.0)
    };

    Point2::new(visible_width, height)
}

#[cfg(test)]
mod tests {
    use super::{
        DESKTOP_PANEL_WIDTH, GeoPoint2d, MapFocusViewport, MapObjectInfo, Size, focus_map_object,
    };
    use crate::felrax_message::{Pli, Point};
    use galileo::MapBuilder;
    use galileo_types::cartesian::CartesianPoint2d as _;
    use galileo_types::geo::GeoPoint;
    use galileo_types::geo::NewGeoPoint as _;

    fn pli(uid: &str, callsign: &str, lat: f64, lon: f64) -> MapObjectInfo {
        MapObjectInfo::pli(
            Pli {
                uid: uid.to_owned(),
                callsign: callsign.to_owned(),
                pos: Some(Point { lat, lon }),
                ts: 1,
                ..Default::default()
            },
            1,
            "test".to_owned(),
            Vec::new(),
            false,
            0,
        )
    }

    #[test]
    fn selecting_one_of_three_objects_focuses_and_zooms_to_that_object() {
        let objects = [
            pli("a1", "A1", 59.40, 24.70),
            pli("a4", "A4", 59.45, 24.75),
            pli("a7", "A7", 59.50, 24.80),
        ];
        let selected = objects
            .iter()
            .find(|object| object.object_id == "a4")
            .expect("three-object selection must contain A4");

        let mut map = MapBuilder::default()
            .with_latlon(59.40, 24.70)
            .with_resolution(100_000.0)
            .build();
        map.set_size(Size::new(1200.0, 800.0));
        let initial_resolution = map.target_view().resolution();

        focus_map_object(&mut map, selected, Some(16.0), MapFocusViewport::Panel);

        let target = map.target_view();
        let target_position = target.position().expect("focused map has a position");
        assert!(
            target.resolution() < initial_resolution,
            "selecting A4 did not zoom: initial={}, target={}",
            initial_resolution,
            target.resolution()
        );
        assert!((target_position.lat() - 59.45).abs() < 1e-6);
        let selected_screen = target
            .map_geo_to_screen(&GeoPoint2d::latlon(59.45, 24.75))
            .expect("selected object remains on the map");
        let visible_width = 1200.0 - DESKTOP_PANEL_WIDTH;
        assert!(selected_screen.x() > 0.0 && selected_screen.x() < visible_width);
        assert!(selected_screen.y() > 0.0 && selected_screen.y() < 800.0);
    }
}
