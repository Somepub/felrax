use super::{MapSymbolSize, PliLabelImage, RasterizedMilSymbol};
use crate::text::usvg_fontdb;
use galileo::Color;
use galileo::decoded_image::DecodedImage;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2, Size},
    contour::Contour as _,
    impls::ClosedContour,
};
use resvg::usvg::Tree;
use resvg::{render, usvg};
use std::sync::Arc;
use tiny_skia::{Pixmap, Transform};

pub(crate) fn course_arrow_shape(course_degrees: f64, start_distance: f32) -> [(f32, f32); 7] {
    let angle = course_degrees.to_radians() as f32;
    let direction = (angle.sin(), -angle.cos());
    let perpendicular = (angle.cos(), angle.sin());
    let tip_distance = start_distance + MapSymbolSize::PliCourseArrowLength.points();
    let head_base_distance = tip_distance - MapSymbolSize::PliCourseArrowHeadLength.points();
    let shaft_half_width = MapSymbolSize::PliCourseArrowShaftHalfWidth.points();
    let head_half_width = MapSymbolSize::PliCourseArrowHeadHalfWidth.points();
    let point = |distance: f32, side: f32| {
        (
            direction.0 * distance + perpendicular.0 * side,
            direction.1 * distance + perpendicular.1 * side,
        )
    };
    [
        point(start_distance, -shaft_half_width),
        point(head_base_distance, -shaft_half_width),
        point(head_base_distance, -head_half_width),
        point(tip_distance, 0.0),
        point(head_base_distance, head_half_width),
        point(head_base_distance, shaft_half_width),
        point(start_distance, shaft_half_width),
    ]
}

pub(super) fn hexagon_edge_distance(dx: f32, dy: f32) -> f32 {
    let vertices = [
        (1.0, 0.0),
        (0.5, 0.866_025_4),
        (-0.5, 0.866_025_4),
        (-1.0, 0.0),
        (-0.5, -0.866_025_4),
        (0.5, -0.866_025_4),
    ];
    let mut nearest = f32::INFINITY;
    for index in 0..vertices.len() {
        let a = vertices[index];
        let b = vertices[(index + 1) % vertices.len()];
        let edge = (b.0 - a.0, b.1 - a.1);
        let denominator = dx * edge.1 - dy * edge.0;
        if denominator.abs() < f32::EPSILON {
            continue;
        }
        let distance = (a.0 * edge.1 - a.1 * edge.0) / denominator;
        let segment_position = (a.0 * dy - a.1 * dx) / denominator;
        if distance >= 0.0 && (0.0..=1.0).contains(&segment_position) {
            nearest = nearest.min(distance);
        }
    }
    nearest
}

pub(super) fn image_edge_distance(image: &RasterizedMilSymbol, dx: f32, dy: f32) -> f32 {
    let width = image.size.width() as f32;
    let height = image.size.height() as f32;
    let left = -image.anchor.dx() * width;
    let right = (1.0 - image.anchor.dx()) * width;
    let top = -image.anchor.dy() * height;
    let bottom = (1.0 - image.anchor.dy()) * height;
    let horizontal = if dx > f32::EPSILON {
        right / dx
    } else if dx < -f32::EPSILON {
        left / dx
    } else {
        f32::INFINITY
    };
    let vertical = if dy > f32::EPSILON {
        bottom / dy
    } else if dy < -f32::EPSILON {
        top / dy
    } else {
        f32::INFINITY
    };
    horizontal.min(vertical).max(0.0)
}

pub(super) fn pli_circle_contour() -> ClosedContour<Point2<f32>> {
    let points = (0..32)
        .map(|index| {
            let angle = index as f32 * std::f32::consts::TAU / 32.0;
            Point2::new(angle.cos(), angle.sin())
        })
        .collect();
    ClosedContour::new(points)
}

pub(super) fn contour_points(contour: ClosedContour<Point2<f32>>) -> Vec<(f32, f32)> {
    contour
        .iter_points()
        .map(|point| (point.x(), point.y()))
        .collect()
}

pub(super) fn rasterize_pli_label(
    callsign: &str,
    font_size_px: f32,
    outline_px: f32,
) -> Option<PliLabelImage> {
    let scale = MapSymbolSize::PliLabelRasterScale.points();
    let padding = outline_px + MapSymbolSize::PliLabelRasterPadding.points();
    let width = (callsign.chars().count() as f32 * font_size_px + padding * 2.0)
        .ceil()
        .max(1.0) as u32;
    let height = (font_size_px * MapSymbolSize::PliLabelRasterHeight.points() + padding * 2.0)
        .ceil()
        .max(1.0) as u32;
    let baseline = padding + font_size_px;
    let text = escape_xml(callsign);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><text x="{padding}" y="{baseline}" font-family="Noto Sans" font-size="{font_size_px}" font-weight="700" fill="white" stroke="black" stroke-width="{outline_px}" stroke-linejoin="round" paint-order="stroke fill">{text}</text></svg>"#
    );

    let options = usvg::Options {
        fontdb: usvg_fontdb(),
        ..Default::default()
    };
    let tree = Tree::from_str(&svg, &options).ok()?;
    let raster_width = (width as f32 * scale).ceil() as u32;
    let raster_height = (height as f32 * scale).ceil() as u32;
    let mut pixmap = Pixmap::new(raster_width, raster_height)?;
    render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );

    let mut min_x = raster_width;
    let mut min_y = raster_height;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut found = false;

    for y in 0..raster_height {
        for x in 0..raster_width {
            if pixmap.pixel(x, y)?.alpha() > 0 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }

    if !found {
        return None;
    }

    let crop_width = max_x - min_x + 1;
    let crop_height = max_y - min_y + 1;
    let mut rgba = Vec::with_capacity((crop_width * crop_height * 4) as usize);
    let pixels = pixmap.pixels();

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let pixel = pixels[(y * raster_width + x) as usize];
            let alpha = pixel.alpha();
            if alpha == 0 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                rgba.extend_from_slice(&[
                    ((pixel.red() as u16 * 255) / alpha as u16) as u8,
                    ((pixel.green() as u16 * 255) / alpha as u16) as u8,
                    ((pixel.blue() as u16 * 255) / alpha as u16) as u8,
                    alpha,
                ]);
            }
        }
    }

    let image = DecodedImage::from_raw(rgba, Size::new(crop_width, crop_height)).ok()?;
    let display_width = (crop_width as f32 / scale).ceil().max(1.0) as u32;
    let display_height = (crop_height as f32 / scale).ceil().max(1.0) as u32;

    Some(PliLabelImage {
        image: Arc::new(image),
        size: Size::new(display_width, display_height),
    })
}

pub(super) fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub(super) fn pli_arrow_contour() -> ClosedContour<Point2<f32>> {
    // Hexagon
    let base: [(f32, f32); 6] = [
        (1.0, 0.0),         // right-most vertex
        (0.5, 0.8660254),   // upper-right vertex
        (-0.5, 0.8660254),  // upper-left vertex
        (-1.0, 0.0),        // left-most vertex
        (-0.5, -0.8660254), // lower-left vertex
        (0.5, -0.8660254),  // lower-right vertex
    ];

    let pts = base.iter().map(|(x, y)| Point2::new(*x, *y)).collect();
    ClosedContour::new(pts)
}

#[inline]
pub(super) fn rgba8(c: Color) -> [u8; 4] {
    [c.r(), c.g(), c.b(), c.a()]
}
