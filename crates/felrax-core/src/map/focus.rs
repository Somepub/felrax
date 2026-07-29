use super::{MapObjectInfo, web_mercator_resolution_for_zoom, web_mercator_to_lat_lon};
use galileo::Map;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geo::{NewGeoPoint as _, impls::GeoPoint2d},
};
use std::time::Duration;

const PANEL_FOCUS_DURATION: Duration = Duration::from_millis(350);
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
const DESKTOP_PANEL_WIDTH: f64 = 572.0;
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
const DESKTOP_PORTRAIT_PANEL_FRACTION: f64 = 0.55;
#[cfg(any(target_os = "android", feature = "android-preview"))]
const ANDROID_PANEL_WIDTH_FRACTION: f64 = 0.55;
#[cfg(any(target_os = "android", feature = "android-preview"))]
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

fn visible_map_size(size: galileo_types::cartesian::Size, viewport: MapFocusViewport) -> Point2 {
    visible_map_dimensions(size.width(), size.height(), viewport)
}

fn visible_map_dimensions(width: f64, height: f64, viewport: MapFocusViewport) -> Point2 {
    if viewport == MapFocusViewport::Full {
        return Point2::new(width, height);
    }

    if height > width {
        #[cfg(any(target_os = "android", feature = "android-preview"))]
        let panel_fraction = ANDROID_PORTRAIT_PANEL_FRACTION;
        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        let panel_fraction = DESKTOP_PORTRAIT_PANEL_FRACTION;

        return Point2::new(width, height * (1.0 - panel_fraction));
    }

    #[cfg(any(target_os = "android", feature = "android-preview"))]
    let visible_width = width * (1.0 - ANDROID_PANEL_WIDTH_FRACTION);
    #[cfg(not(any(target_os = "android", feature = "android-preview")))]
    let visible_width = (width - DESKTOP_PANEL_WIDTH.min(width)).max(0.0);

    Point2::new(visible_width, height)
}
