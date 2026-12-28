use super::{FeatureError, MapError, MapSymbolSize};
use crate::envelope::EnvelopeError;
use crate::felrax_message::{
    Feature as FeatureProto, LineStyle, Rgba, Style, feature as proto_feature,
};
use crate::map::renderer::{LayerType, ShapeStyle};
use galileo::Color;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    impls::{ClosedContour, Polygon},
};

pub fn feature_layer_kind(feature: &FeatureProto) -> Result<LayerType, MapError> {
    match feature.geom.as_ref() {
        Some(proto_feature::Geom::Dot(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Milsymbol(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::PhosphorIcon(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Image(image)) if image.show_on_map && image.z_order == 0 => {
            Ok(LayerType::BackgroundImage)
        }
        Some(proto_feature::Geom::Image(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Rectangle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Circle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Drawing(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Text(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Milgraphic(_)) => Ok(LayerType::Draw),
        None => Err(EnvelopeError::MissingGeometry.into()),
    }
}

pub(super) fn polygon_style(style_msg: &Style, rgba_msg: &Rgba) -> ShapeStyle {
    let outline = Color::rgba(
        rgba_msg.r as u8,
        rgba_msg.g as u8,
        rgba_msg.b as u8,
        rgba_msg.a as u8,
    );

    let fill_msg = style_msg.fill_rgba.unwrap_or_default();

    let fill = if style_msg.fill {
        Color::rgba(
            fill_msg.r as u8,
            fill_msg.g as u8,
            fill_msg.b as u8,
            fill_msg.a as u8,
        )
    } else {
        Color::rgba(outline.r(), outline.g(), outline.b(), 20)
    };

    ShapeStyle::Polygon {
        fill,
        outline,
        stroke_width_points: effective_stroke(style_msg),
    }
}

pub(super) fn line_style(style_msg: &Style, rgba_msg: &Rgba) -> ShapeStyle {
    let dasharray = match LineStyle::try_from(style_msg.line_style).unwrap_or(LineStyle::Solid) {
        LineStyle::Solid => None,
        LineStyle::Dashed => Some(vec![12.0, 6.0]),
        LineStyle::Dotted => Some(vec![1.0, 4.0]),
        LineStyle::DashDot => Some(vec![12.0, 4.0, 1.0, 4.0]),
    };
    ShapeStyle::Line {
        color: Color::rgba(
            rgba_msg.r as u8,
            rgba_msg.g as u8,
            rgba_msg.b as u8,
            rgba_msg.a as u8,
        ),
        stroke_width_points: effective_stroke(style_msg),
        dasharray,
    }
}

pub(super) fn effective_stroke(style_msg: &Style) -> f64 {
    if style_msg.stroke.is_finite() && style_msg.stroke > 0.0 {
        style_msg.stroke as f64
    } else {
        MapSymbolSize::FeatureStroke.points() as f64
    }
}

pub(super) fn polygon_from_points(mut points: Vec<Point2>) -> Polygon<Point2> {
    if let Some(first) = points.first().copied()
        && points.last().is_some_and(|last| *last != first)
    {
        points.push(first);
    }
    Polygon::new(ClosedContour::new(points), vec![])
}

pub(super) fn ellipse_polygon(
    center: Point2,
    width_m: f64,
    height_m: f64,
    rotation_degrees: f64,
    segments: usize,
) -> Result<Polygon<Point2>, MapError> {
    if !width_m.is_finite()
        || width_m <= 0.0
        || !height_m.is_finite()
        || height_m <= 0.0
        || !rotation_degrees.is_finite()
    {
        return Err(FeatureError::InvalidDrawing.into());
    }

    let rotation = rotation_degrees.to_radians();
    let (sin_rotation, cos_rotation) = rotation.sin_cos();
    let half_width = width_m * 0.5;
    let half_height = height_m * 0.5;
    let mut points = (0..segments)
        .map(|index| {
            let angle = index as f64 * 2.0 * std::f64::consts::PI / segments as f64;
            let x = half_width * angle.cos();
            let y = half_height * angle.sin();
            Point2::new(
                center.x() + x * cos_rotation - y * sin_rotation,
                center.y() + x * sin_rotation + y * cos_rotation,
            )
        })
        .collect::<Vec<_>>();
    if let Some(first) = points.first().copied() {
        points.push(first);
    }
    Ok(Polygon::new(ClosedContour::new(points), vec![]))
}

pub(super) fn circle_polygon(center: Point2, radius: f64, points: usize) -> Polygon<Point2> {
    let mut pts = Vec::with_capacity(points + 1);

    for i in 0..points {
        let t = (i as f64) * 2.0 * std::f64::consts::PI / (points as f64);

        pts.push(Point2::new(
            center.x() + radius * t.cos(),
            center.y() + radius * t.sin(),
        ));
    }

    if let Some(first) = pts.first().copied() {
        pts.push(first);
    }

    let contour = ClosedContour::new(pts);
    Polygon::new(contour, vec![])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_style_uses_the_selected_pattern() {
        let style = Style {
            rgba: None,
            stroke: 2.0,
            size: 0.0,
            fill: false,
            fill_rgba: None,
            line_style: LineStyle::Dotted as i32,
        };
        let ShapeStyle::Line { dasharray, .. } = line_style(&style, &Rgba::default()) else {
            panic!("expected a line style");
        };
        assert_eq!(dasharray, Some(vec![1.0, 4.0]));
    }
}
