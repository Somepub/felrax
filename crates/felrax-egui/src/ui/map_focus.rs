use crate::ui::components::DEFAULT_PORTRAIT_HEIGHT_FRACTION;
use felrax_core::map::{MapObjectInfo, web_mercator_resolution_for_zoom, web_mercator_to_lat_lon};
use galileo::Map;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geo::{NewGeoPoint as _, impls::GeoPoint2d},
};
use std::time::Duration;

#[cfg(any(target_os = "android", feature = "android-preview"))]
use crate::ui::components::DEFAULT_LANDSCAPE_WIDTH_FRACTION;

#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use crate::ui::components::DEFAULT_PANEL_W;

pub(crate) fn animate_to_object(map: &mut Map, lat: f64, lon: f64, zoom_level: Option<f64>) {
    let mut centered = map
        .view()
        .clone()
        .with_position(&GeoPoint2d::latlon(lat, lon));

    if let Some(zoom) = zoom_level {
        let dpi = centered.dpi_scale_factor().max(1.0) as f64;
        let resolution = web_mercator_resolution_for_zoom(zoom, dpi);
        centered = centered.with_resolution(centered.resolution().min(resolution));
    }

    let size = centered.size();
    let view_center = Point2::new(size.half_width(), size.half_height());
    let visible_center = visible_map_center(size.width(), size.height());

    // Move the requested object from the physical viewport center to the
    // center of the map area that remains visible beside/above the panel.
    let target = centered.translate_by_pixels(view_center, visible_center);

    map.animate_to(target, Duration::from_millis(350));
    map.redraw();
}

pub(crate) fn animate_to_map_object(map: &mut Map, info: &MapObjectInfo, max_zoom: Option<f64>) {
    let Some((min, max)) = info.projected_bounds() else {
        if let Some((lat, lon)) = info.position() {
            animate_to_object(map, lat, lon, max_zoom);
        }
        return;
    };

    let bounds_width = (max.x() - min.x()).abs();
    let bounds_height = (max.y() - min.y()).abs();
    if bounds_width <= f64::EPSILON && bounds_height <= f64::EPSILON {
        if let Some((lat, lon)) = info.position() {
            animate_to_object(map, lat, lon, max_zoom);
        }
        return;
    }

    let center_point = Point2::new((min.x() + max.x()) * 0.5, (min.y() + max.y()) * 0.5);
    let (lat, lon) = web_mercator_to_lat_lon(center_point);
    let mut target = map
        .view()
        .clone()
        .with_position(&GeoPoint2d::latlon(lat, lon));
    let size = target.size();
    let visible_size = visible_map_size(size.width(), size.height());
    let dpi = target.dpi_scale_factor().max(1.0) as f64;
    let fit_resolution = (bounds_width / (visible_size.x() * 0.78).max(1.0))
        .max(bounds_height / (visible_size.y() * 0.78).max(1.0))
        * dpi;
    let threshold_resolution =
        max_zoom.map_or(0.0, |zoom| web_mercator_resolution_for_zoom(zoom, dpi));

    // Zoom in only as far as needed to frame the geometry, never farther than
    // the point-object threshold and never zoom out from the user's closer view.
    let desired_resolution = fit_resolution.max(threshold_resolution);
    target = target.with_resolution(target.resolution().min(desired_resolution));

    let view_center = Point2::new(size.half_width(), size.half_height());
    let visible_center = visible_map_center(size.width(), size.height());
    target = target.translate_by_pixels(view_center, visible_center);
    map.animate_to(target, Duration::from_millis(350));
    map.redraw();
}

fn visible_map_center(width: f64, height: f64) -> Point2 {
    let visible_size = visible_map_size(width, height);
    Point2::new(visible_size.x() * 0.5, visible_size.y() * 0.5)
}

fn visible_map_size(width: f64, height: f64) -> Point2 {
    if height > width {
        return Point2::new(
            width,
            height * (1.0 - DEFAULT_PORTRAIT_HEIGHT_FRACTION as f64),
        );
    }

    #[cfg(any(target_os = "android", feature = "android-preview"))]
    let visible_width = width * (1.0 - DEFAULT_LANDSCAPE_WIDTH_FRACTION as f64);

    #[cfg(not(any(target_os = "android", feature = "android-preview")))]
    let visible_width = (width - (DEFAULT_PANEL_W as f64).min(width)).max(0.0);

    Point2::new(visible_width, height)
}
