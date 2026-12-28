//! Map focus and camera targeting for the map model.

use super::{
    MapObjectInfo, MapObjectInfoStore, web_mercator_resolution_for_zoom, web_mercator_to_lat_lon,
};
use crate::ui_profile::compact_ui;
use galileo::Map;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2, Size},
    geo::{GeoPoint as _, NewGeoPoint as _, impls::GeoPoint2d},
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

/// Center a map on a moving position, optionally zooming in to a minimum level.
/// Returns false when the coordinates cannot be shown on a Web Mercator map.
pub fn follow_map_position(map: &mut Map, lat: f64, lon: f64, minimum_zoom: Option<f64>) -> bool {
    if !(-85.05112878..=85.05112878).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return false;
    }
    if minimum_zoom.is_some_and(|zoom| !(0.0..=22.0).contains(&zoom)) {
        return false;
    }
    let view = map.target_view();
    let centered = view.position().is_some_and(|position| {
        (position.lat() - lat).abs() < 1e-8 && (position.lon() - lon).abs() < 1e-8
    });
    let resolution = minimum_zoom.map_or(view.resolution(), |zoom| {
        let dpi = view.dpi_scale_factor().max(1.0) as f64;
        view.resolution()
            .min(web_mercator_resolution_for_zoom(zoom, dpi))
    });
    if centered && resolution == view.resolution() {
        return true;
    }
    let target = view
        .clone()
        .with_position(&GeoPoint2d::latlon(lat, lon))
        .with_resolution(resolution);
    map.set_view(target);
    true
}

/// Limit an independent viewport to one destination and its associated route.
pub fn select_map_route(map: &mut Map, destination: Option<&str>) {
    map.set_view(map.target_view().with_screen_group(destination));
}

/// Keep both endpoints visible while following. Fall back to the source alone
/// when the destination has not reached the object store yet.
pub fn follow_map_route(
    map: &mut Map,
    objects: &MapObjectInfoStore,
    source: &str,
    destination: &str,
    initial_zoom: Option<f64>,
) -> bool {
    let Some((lat, lon)) = objects.get(source).and_then(MapObjectInfo::focus_position) else {
        return false;
    };
    let Some((end_lat, end_lon)) = objects.get(destination).and_then(MapObjectInfo::position)
    else {
        return follow_map_position(map, lat, lon, initial_zoom);
    };
    let a = super::lat_lon_to_web_mercator(lat, lon);
    let b = super::lat_lon_to_web_mercator(end_lat, end_lon);
    let (lat, lon) =
        web_mercator_to_lat_lon(Point2::new((a.x() + b.x()) * 0.5, (a.y() + b.y()) * 0.5));
    let view = map.target_view();
    let size = view.size();
    if size.width() <= 1.0 || size.height() <= 1.0 {
        return false;
    }
    let dpi = view.dpi_scale_factor().max(1.0) as f64;
    let (sin, cos) = view.rotation_z().sin_cos();
    let dx = a.x() - b.x();
    let dy = a.y() - b.y();
    let usable = |length: f64| (length - 112.0 * dpi).max(length * 0.5);
    let fit = ((dx * cos - dy * sin).abs() / usable(size.width()))
        .max((dx * sin + dy * cos).abs() / usable(size.height()));
    let resolution = (fit * dpi).max(web_mercator_resolution_for_zoom(17.0, dpi));
    if !resolution.is_finite() || !lat.is_finite() || !lon.is_finite() {
        return false;
    }
    let target = view
        .with_position(&GeoPoint2d::latlon(lat, lon))
        .with_resolution(resolution);
    if target.projected_position() != view.projected_position() || resolution != view.resolution() {
        map.set_view(target);
    }
    true
}

/// Center the view on the current position of an object in the map store.
/// Returns false when the object has no usable position.
pub fn follow_map_object(
    map: &mut Map,
    objects: &MapObjectInfoStore,
    id: &str,
    minimum_zoom: Option<f64>,
) -> bool {
    let Some((lat, lon)) = objects.get(id).and_then(MapObjectInfo::focus_position) else {
        return false;
    };
    follow_map_position(map, lat, lon, minimum_zoom)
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
        DESKTOP_PANEL_WIDTH, GeoPoint2d, MapFocusViewport, MapObjectInfo, MapObjectInfoStore, Size,
        focus_map_object, follow_map_object, follow_map_position,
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

    #[test]
    fn following_moves_the_center_and_preserves_zoom() {
        let mut map = MapBuilder::default()
            .with_latlon(59.40, 24.70)
            .with_resolution(120.0)
            .build();
        let resolution = map.target_view().resolution();
        for (lat, lon) in [(59.45, 24.75), (59.50, 24.80)] {
            assert!(follow_map_position(&mut map, lat, lon, None));
            let view = map.target_view();
            let position = view.position().expect("map has a center");
            assert!((position.lat() - lat).abs() < 1e-6);
            assert!((position.lon() - lon).abs() < 1e-6);
            assert_eq!(view.resolution(), resolution);
        }
        assert!(!follow_map_position(&mut map, f64::NAN, 0.0, None));
        assert!(!follow_map_position(&mut map, 90.0, 0.0, None));
        assert!(!follow_map_position(&mut map, 0.0, 181.0, None));
    }

    #[test]
    fn following_an_object_uses_its_latest_position() {
        let mut map = MapBuilder::default().with_resolution(120.0).build();
        let mut objects = MapObjectInfoStore::default();
        assert!(!follow_map_object(&mut map, &objects, "a1", Some(15.0)));
        for (lat, lon) in [(59.40, 24.70), (59.45, 24.75)] {
            objects.upsert(pli("a1", "A1", lat, lon));
            assert!(follow_map_object(&mut map, &objects, "a1", Some(15.0)));
            let position = map.target_view().position().expect("map has a center");
            assert!((position.lat() - lat).abs() < 1e-6);
            assert!((position.lon() - lon).abs() < 1e-6);
        }
    }

    #[test]
    fn following_can_zoom_in_without_zooming_out() {
        let mut map = MapBuilder::default().with_resolution(1_000.0).build();
        assert!(follow_map_position(&mut map, 59.4, 24.7, Some(15.0)));
        let focused = map.target_view().resolution();
        assert!(focused < 1_000.0);
        assert!(follow_map_position(&mut map, 59.5, 24.8, Some(10.0)));
        assert_eq!(map.target_view().resolution(), focused);
        assert!(!follow_map_position(&mut map, 59.5, 24.8, Some(f64::NAN)));
    }
}
