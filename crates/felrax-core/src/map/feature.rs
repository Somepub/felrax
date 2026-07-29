use crate::{
    envelope::{EnvelopeBuilder, EnvelopeError},
    felrax_message::{Feature as FeatureProto, feature as proto_feature},
    map::{
        MapError, MapSymbolSize, lat_lon_to_web_mercator, rasterize_symbol_svg,
        renderer::{LayerType, ShapeFeature, ShapeStyle},
    },
    milgraphics::{Cp, MilGraphic},
    milsymbol::{MilSymbol, MilSymbolOptions},
};
use galileo::{Color, Map as GalileoMap};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2, Size, Vector2},
    geometry::Geom,
    impls::{ClosedContour, Polygon},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum FeatureError {
    #[error("Missing symbol")]
    MissingSymbol,

    #[error("Invalid symbol")]
    InvalidSymbol,

    #[error("Unsupported geometry type")]
    UnsupportedGeometry,
}

pub struct ShapeFeatureBuilder;

impl ShapeFeatureBuilder {
    pub fn from_proto(feature: FeatureProto, map: &GalileoMap) -> Result<ShapeFeature, MapError> {
        let geom = feature.geom.ok_or(EnvelopeError::MissingGeometry)?;

        let style_msg = feature
            .style
            .unwrap_or_else(|| EnvelopeBuilder::default_style_for_geom(&geom));

        let rgba_msg = style_msg
            .rgba
            .clone()
            .unwrap_or_else(EnvelopeBuilder::default_outline_rgba);

        match geom {
            proto_feature::Geom::Dot(_) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                let point = lat_lon_to_web_mercator(pos.lat, pos.lon);

                let diameter_points = MapSymbolSize::FeatureDot.points();

                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::Point {
                        color: Color::rgba(
                            rgba_msg.r as u8,
                            rgba_msg.g as u8,
                            rgba_msg.b as u8,
                            rgba_msg.a as u8,
                        ),
                        diameter_points: diameter_points as f64,
                    },
                })
            }

            proto_feature::Geom::PhosphorIcon(_) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                let point = lat_lon_to_web_mercator(pos.lat, pos.lon);

                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::Point {
                        color: Color::rgba(0, 0, 0, 0),
                        diameter_points: MapSymbolSize::FeatureMilSymbol.points() as f64,
                    },
                })
            }

            proto_feature::Geom::Text(_) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                let point = lat_lon_to_web_mercator(pos.lat, pos.lon);

                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::Point {
                        color: Color::rgba(0, 0, 0, 0),
                        diameter_points: MapSymbolSize::FeatureMilSymbol.points() as f64,
                    },
                })
            }

            proto_feature::Geom::Rectangle(rectangle) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                let center = lat_lon_to_web_mercator(pos.lat, pos.lon);

                let half_w = rectangle.width_m * 0.5;
                let half_h = rectangle.height_m * 0.5;

                let p1 = Point2::new(center.x() - half_w, center.y() - half_h);
                let p2 = Point2::new(center.x() - half_w, center.y() + half_h);
                let p3 = Point2::new(center.x() + half_w, center.y() + half_h);
                let p4 = Point2::new(center.x() + half_w, center.y() - half_h);

                let contour = ClosedContour::new(vec![p1, p2, p3, p4, p1]);
                let polygon = Polygon::new(contour, vec![]);

                let style = polygon_style(&style_msg, &rgba_msg);

                Ok(ShapeFeature {
                    geom: Geom::Polygon(polygon),
                    style,
                })
            }

            proto_feature::Geom::Circle(circle) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                let center = lat_lon_to_web_mercator(pos.lat, pos.lon);

                let radius = circle.radius_m;
                let polygon = circle_polygon(center, radius, 64);

                let style = polygon_style(&style_msg, &rgba_msg);

                Ok(ShapeFeature {
                    geom: Geom::Polygon(polygon),
                    style,
                })
            }

            proto_feature::Geom::Milsymbol(ms) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                let point = lat_lon_to_web_mercator(pos.lat, pos.lon);

                let size_px = MapSymbolSize::FeatureMilSymbol.physical_pixels(map) as f64;

                let opts = MilSymbolOptions {
                    size: size_px,
                    standard: crate::milsymbol::DStandard::from_wire_value(ms.standard),
                    text_fields: crate::milsymbol::TextFields::from_map(&ms.text_fields),
                    ..Default::default()
                };

                let symbol = MilSymbol::with_options(&ms.sidc, opts);

                let width = symbol.width().ceil() as u32;
                let height = symbol.height().ceil() as u32;

                if width == 0 || height == 0 {
                    return Err(FeatureError::MissingSymbol.into());
                }

                let image = rasterize_symbol_svg(
                    symbol.as_svg(),
                    width,
                    height,
                    MapSymbolSize::FeatureMilSymbol.raster_scale(map),
                )
                .ok_or(FeatureError::InvalidSymbol)?;

                let (anchor_x, anchor_y) = symbol.anchor();

                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::ScreenImage {
                        image,
                        anchor: Vector2::new(
                            anchor_x as f32 / width as f32,
                            anchor_y as f32 / height as f32,
                        ),
                        size_px: Size::new(width, height),
                    },
                })
            }

            proto_feature::Geom::Milgraphic(graphic) => {
                let map_cps: Vec<Cp> = graphic
                    .control_points
                    .iter()
                    .map(|p| {
                        let map_point = lat_lon_to_web_mercator(p.lat, p.lon);
                        Cp::new(map_point.x(), -map_point.y())
                    })
                    .collect();

                if map_cps.is_empty() {
                    return Err(EnvelopeError::MissingPosition.into());
                }

                let g_tmp = MilGraphic::new(&graphic.sidc, map_cps.clone());
                let bb = g_tmp.bbox();

                if !bb.x1.is_finite()
                    || !bb.y1.is_finite()
                    || !bb.x2.is_finite()
                    || !bb.y2.is_finite()
                    || bb.width() <= 0.0
                    || bb.height() <= 0.0
                {
                    return Err(FeatureError::InvalidSymbol.into());
                }

                let local_pts: Vec<Cp> = map_cps
                    .iter()
                    .map(|p| Cp::new(p.x - bb.x1, p.y - bb.y1))
                    .collect();

                let graphic_svg = MilGraphic::new(&graphic.sidc, local_pts);

                let resolution = map.view().resolution();
                let dpi = map.view().dpi_scale_factor() as f64;
                let supersample = 4.0;

                let px_w = ((bb.width() / resolution) * dpi * supersample)
                    .ceil()
                    .max(32.0) as u32;

                let px_h = ((bb.height() / resolution) * dpi * supersample)
                    .ceil()
                    .max(32.0) as u32;

                let px_w = px_w.min(4096);
                let px_h = px_h.min(4096);

                log::trace!(
                    "milgraphic sidc={} cps={} bbox={}x{} px={}x{} res={} dpi={}",
                    graphic.sidc,
                    map_cps.len(),
                    bb.width(),
                    bb.height(),
                    px_w,
                    px_h,
                    resolution,
                    dpi,
                );

                let image = rasterize_symbol_svg(
                    graphic_svg.as_svg(),
                    px_w,
                    px_h,
                    map.view().dpi_scale_factor(),
                )
                .ok_or(FeatureError::InvalidSymbol)?;

                let map_bl = Point2::new(bb.x1, -bb.y2);
                let map_tl = Point2::new(bb.x1, -bb.y1);
                let map_tr = Point2::new(bb.x2, -bb.y1);
                let map_br = Point2::new(bb.x2, -bb.y2);

                Ok(ShapeFeature {
                    geom: Geom::Point(Point2::new(map_cps[0].x, -map_cps[0].y)),
                    style: ShapeStyle::WorldImage {
                        image,
                        corners: [map_bl, map_tl, map_tr, map_br],
                    },
                })
            }
        }
    }
}

pub fn feature_layer_kind(feature: &FeatureProto) -> Result<LayerType, MapError> {
    match feature.geom.as_ref() {
        Some(proto_feature::Geom::Dot(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Milsymbol(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::PhosphorIcon(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Rectangle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Circle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Text(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Milgraphic(_)) => Ok(LayerType::Draw),
        None => Err(EnvelopeError::MissingGeometry.into()),
    }
}

fn polygon_style(
    style_msg: &crate::felrax_message::Style,
    rgba_msg: &crate::felrax_message::Rgba,
) -> ShapeStyle {
    let outline = Color::rgba(
        rgba_msg.r as u8,
        rgba_msg.g as u8,
        rgba_msg.b as u8,
        rgba_msg.a as u8,
    );

    let fill_msg = style_msg.fill_rgba.clone().unwrap_or_default();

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
        stroke_width_points: MapSymbolSize::FeatureStroke.points() as f64,
    }
}

fn circle_polygon(center: Point2, radius: f64, points: usize) -> Polygon<Point2> {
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
