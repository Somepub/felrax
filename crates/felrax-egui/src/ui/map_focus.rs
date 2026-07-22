#[cfg(any(target_os = "android", feature = "android-preview"))]
use crate::ui::components::DEFAULT_LANDSCAPE_WIDTH_FRACTION;
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use crate::ui::components::DEFAULT_PANEL_W;
use crate::ui::components::DEFAULT_PORTRAIT_HEIGHT_FRACTION;
use galileo::Map;
use galileo_types::{
    cartesian::Point2,
    geo::{NewGeoPoint as _, impls::GeoPoint2d},
};
use std::time::Duration;

pub(crate) fn animate_to_object(
    map: &mut Map,
    lat: f64,
    lon: f64,
    max_logical_resolution: Option<f64>,
) {
    let mut centered = map
        .view()
        .clone()
        .with_position(&GeoPoint2d::latlon(lat, lon));

    if let Some(max_resolution) = max_logical_resolution {
        let dpi = centered.dpi_scale_factor().max(1.0) as f64;
        centered = centered.with_resolution(centered.resolution().min(max_resolution * dpi));
    }

    let size = centered.size();
    let view_center = Point2::new(size.half_width(), size.half_height());
    let visible_center = visible_map_center(size.width(), size.height());
    let target = match (
        centered.screen_to_map(view_center),
        centered.screen_to_map(visible_center),
    ) {
        (Some(from), Some(to)) => centered.translate(to - from),
        _ => centered,
    };

    map.animate_to(target, Duration::from_millis(350));
    map.redraw();
}

fn visible_map_center(width: f64, height: f64) -> Point2 {
    if height > width {
        return Point2::new(
            width * 0.5,
            height * (1.0 - DEFAULT_PORTRAIT_HEIGHT_FRACTION as f64) * 0.5,
        );
    }

    #[cfg(any(target_os = "android", feature = "android-preview"))]
    let visible_width = width * (1.0 - DEFAULT_LANDSCAPE_WIDTH_FRACTION as f64);
    #[cfg(not(any(target_os = "android", feature = "android-preview")))]
    let visible_width = (width - (DEFAULT_PANEL_W as f64).min(width)).max(0.0);

    Point2::new(visible_width * 0.5, height * 0.5)
}
