#[cfg(feature = "milgraphics")]
use crate::{
    bbox::BBox,
    milgraphics::{Cp, MilGraphic, MilGraphicOptions},
};
use crate::{
    envelope::{EnvelopeBuilder, EnvelopeError},
    felrax_message::{Feature as FeatureProto, Rgba, Style, feature as proto_feature},
    map::{
        MapError, MapSymbolSize, MarkerLabelSize, lat_lon_to_web_mercator,
        renderer::{
            LayerType, ShapeFeature, ShapeStyle, rasterize_milsymbol, rasterize_phosphor_icon,
        },
    },
    milsymbol::{DStandard, MilSymbol, MilSymbolOptions, TextFields},
};
use galileo::{Color, Map as GalileoMap};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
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

    #[error("Invalid image feature")]
    InvalidImage,

    #[error("Unsupported geometry type")]
    UnsupportedGeometry,
}

pub struct ShapeFeatureBuilder;

pub const MAX_IMAGE_FEATURE_BYTES: usize = 180 * 1024;
pub const MAX_IMAGE_FEATURE_DIMENSION: u32 = 1024;

impl ShapeFeatureBuilder {
    pub fn from_proto(feature: FeatureProto, map: &GalileoMap) -> Result<ShapeFeature, MapError> {
        let geom = feature.geom.ok_or(EnvelopeError::MissingGeometry)?;

        #[cfg(feature = "milgraphics")]
        let has_explicit_style = feature.style.is_some();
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

                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::ScreenCircle {
                        fill_rgba: [
                            rgba_msg.r as u8,
                            rgba_msg.g as u8,
                            rgba_msg.b as u8,
                            rgba_msg.a as u8,
                        ],
                        radius_px: MapSymbolSize::PliDot.render_pixels(map),
                        outline: None,
                        hide_on_overlay: false,
                    },
                })
            }

            proto_feature::Geom::PhosphorIcon(icon) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                let point = lat_lon_to_web_mercator(pos.lat, pos.lon);
                let color = Color::rgba(
                    rgba_msg.r as u8,
                    rgba_msg.g as u8,
                    rgba_msg.b as u8,
                    rgba_msg.a as u8,
                );
                let icon_size_points = MapSymbolSize::phosphor_icon_points(icon.size_points);
                let size_px =
                    MapSymbolSize::render_pixels_at_points(icon_size_points, map).ceil() as u32;
                let image = rasterize_phosphor_icon(&icon.name, color, size_px);
                let label_color = icon
                    .label_rgba
                    .as_ref()
                    .map(|value| {
                        Color::rgba(value.r as u8, value.g as u8, value.b as u8, value.a as u8)
                    })
                    .unwrap_or(Color::WHITE);

                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::PhosphorIcon {
                        image,
                        label: icon.label,
                        label_color,
                        label_size: MarkerLabelSize::from_wire_value(icon.label_size).points(),
                        icon_size_points,
                    },
                })
            }

            proto_feature::Geom::Image(image) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                if image.image_data.is_empty()
                    || image.image_data.len() > MAX_IMAGE_FEATURE_BYTES
                    || image.width == 0
                    || image.height == 0
                    || image.width > MAX_IMAGE_FEATURE_DIMENSION
                    || image.height > MAX_IMAGE_FEATURE_DIMENSION
                    || u64::from(image.width) * u64::from(image.height) > 1_048_576
                    || !looks_like_avif(&image.image_data)
                {
                    return Err(FeatureError::InvalidImage.into());
                }
                let point = lat_lon_to_web_mercator(pos.lat, pos.lon);
                let color = Color::rgba(
                    rgba_msg.r as u8,
                    rgba_msg.g as u8,
                    rgba_msg.b as u8,
                    rgba_msg.a as u8,
                );
                let size_px = MapSymbolSize::FeaturePhosphorIcon.render_pixels(map).ceil() as u32;
                let image = rasterize_phosphor_icon("image", color, size_px);
                let style = image.map_or_else(
                    || ShapeStyle::Point {
                        color,
                        diameter_points: MapSymbolSize::FeaturePhosphorIcon.points() as f64,
                    },
                    |image| ShapeStyle::ScreenImage {
                        image,
                        anchor: galileo_types::cartesian::Vector2::new(0.5, 0.5),
                        size_px: galileo_types::cartesian::Size::new(size_px, size_px),
                    },
                );

                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style,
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

                let size_px = MapSymbolSize::FeatureMilSymbol.render_pixels(map) as f64;

                let opts = MilSymbolOptions {
                    size: size_px,
                    standard: DStandard::from_wire_value(ms.standard),
                    text_fields: TextFields::from_map(&ms.text_fields),
                    ..Default::default()
                };

                let symbol = MilSymbol::with_options(&ms.sidc, opts);

                if symbol.width() <= 0.0 || symbol.height() <= 0.0 {
                    return Err(FeatureError::MissingSymbol.into());
                }

                let rendered =
                    rasterize_milsymbol(&symbol, MapSymbolSize::FeatureMilSymbol.raster_scale(map))
                        .ok_or(FeatureError::InvalidSymbol)?;

                log::debug!(
                    "Milsymbol rasterized sidc={} dpi={:.2} target={:.1} logical={}x{} raster={}x{}",
                    ms.sidc,
                    map.view().dpi_scale_factor(),
                    size_px,
                    rendered.size.width(),
                    rendered.size.height(),
                    rendered.image.width(),
                    rendered.image.height(),
                );

                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::ScreenImage {
                        image: rendered.image,
                        anchor: rendered.anchor,
                        size_px: rendered.size,
                    },
                })
            }

            #[cfg(feature = "milgraphics")]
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

                let control_bb = map_cps.iter().fold(BBox::empty(), |mut bounds, point| {
                    bounds.expand(point.x, point.y);
                    bounds
                });
                let control_span = control_bb.width().hypot(control_bb.height()).max(1.0);
                let decoration_world_size = (control_span * 0.0125).clamp(4.0, 25_000.0);
                let doctrinal_rgba = milgraphic_identity_rgba(&graphic.sidc);
                let graphic_rgba = if has_explicit_style {
                    &rgba_msg
                } else {
                    &doctrinal_rgba
                };
                let stroke = format!(
                    "#{:02X}{:02X}{:02X}",
                    graphic_rgba.r as u8, graphic_rgba.g as u8, graphic_rgba.b as u8,
                );
                let fill_msg = style_msg.fill_rgba.as_ref();
                let fill = if style_msg.fill {
                    fill_msg
                        .map(|fill| {
                            format!(
                                "#{:02X}{:02X}{:02X}",
                                fill.r as u8, fill.g as u8, fill.b as u8,
                            )
                        })
                        .unwrap_or_else(|| stroke.clone())
                } else {
                    String::new()
                };
                let options = MilGraphicOptions {
                    stroke,
                    fill,
                    fill_opacity: fill_msg
                        .map(|fill| (fill.a as f64 / 255.0).clamp(0.0, 1.0))
                        .unwrap_or(0.2),
                    stroke_width: decoration_world_size,
                    font_size: decoration_world_size * 4.0,
                    ..Default::default()
                };
                let rendered = MilGraphic::with_options(&graphic.sidc, map_cps.clone(), options);
                let bb = rendered.bbox();

                if !bb.x1().is_finite()
                    || !bb.y1().is_finite()
                    || !bb.x2().is_finite()
                    || !bb.y2().is_finite()
                    || bb.width() <= 0.0
                    || bb.height() <= 0.0
                {
                    return Err(FeatureError::InvalidSymbol.into());
                }

                let vector = rendered
                    .as_vector()
                    .filter(|vector| !vector.paths.is_empty())
                    .ok_or(FeatureError::InvalidSymbol)?;

                let map_bl = Point2::new(bb.x1(), -bb.y2());
                let map_tl = Point2::new(bb.x1(), -bb.y1());
                let map_tr = Point2::new(bb.x2(), -bb.y1());
                let map_br = Point2::new(bb.x2(), -bb.y2());

                Ok(ShapeFeature {
                    geom: Geom::Point(Point2::new(map_cps[0].x, -map_cps[0].y)),
                    style: ShapeStyle::MilGraphic {
                        graphic: std::sync::Arc::new(vector),
                        stroke_width_points: if has_explicit_style && style_msg.stroke > 0.0 {
                            style_msg.stroke as f64
                        } else {
                            4.0
                        },
                        label_size_px: 16.0,
                        corners: [map_bl, map_tl, map_tr, map_br],
                    },
                })
            }

            #[cfg(not(feature = "milgraphics"))]
            proto_feature::Geom::Milgraphic(_) => Err(FeatureError::UnsupportedGeometry.into()),
        }
    }
}

fn looks_like_avif(image_data: &[u8]) -> bool {
    image_data.len() >= 12
        && &image_data[4..8] == b"ftyp"
        && image_data[..image_data.len().min(64)]
            .windows(4)
            .any(|brand| brand == b"avif" || brand == b"avis")
}

#[cfg(feature = "milgraphics")]
fn milgraphic_identity_rgba(sidc: &str) -> Rgba {
    if sidc.starts_with("TG:") || sidc.starts_with("tg:") {
        return Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        };
    }
    let affiliation = sidc.chars().nth(1).unwrap_or('U').to_ascii_uppercase();
    let (r, g, b) = match affiliation {
        'F' | 'A' | 'D' | 'M' => (0, 168, 255),
        'H' | 'S' | 'J' | 'K' => (255, 48, 64),
        'N' | 'L' => (0, 200, 105),
        _ => (255, 205, 0),
    };
    Rgba { r, g, b, a: 255 }
}

pub fn feature_layer_kind(feature: &FeatureProto) -> Result<LayerType, MapError> {
    match feature.geom.as_ref() {
        Some(proto_feature::Geom::Dot(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Milsymbol(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::PhosphorIcon(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Image(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Rectangle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Circle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Text(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Milgraphic(_)) => Ok(LayerType::Draw),
        None => Err(EnvelopeError::MissingGeometry.into()),
    }
}

fn polygon_style(style_msg: &Style, rgba_msg: &Rgba) -> ShapeStyle {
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
