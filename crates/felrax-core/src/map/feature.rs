//! Feature handling for the map model.

#[cfg(feature = "milgraphics")]
use crate::{
    bbox::BBox,
    milgraphics::{Cp, MilGraphic, MilGraphicOptions},
};
use crate::{
    envelope::{EnvelopeBuilder, EnvelopeError},
    felrax_message::{
        Feature as FeatureProto, ImageFeature, Rgba, Style, drawing, feature as proto_feature,
    },
    map::{
        MapError, MapSymbolSize, image_world_corners, lat_lon_to_web_mercator,
        renderer::{
            LayerType, ShapeFeature, ShapeStyle, VehicleModelIdentity, rasterize_milsymbol,
            rasterize_phosphor_icon, rasterize_vehicle_model_with_outline,
        },
    },
    milsymbol::{LEGACY_TAK_MILSYMBOL_FIELD, MilSymbol, MilSymbolOptions, TextFields},
};
use galileo::{Color, Map as GalileoMap, decoded_image::DecodedImage};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2, Size},
    geometry::Geom,
    impls::{ClosedContour, Contour, Polygon},
};
#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
use std::{
    collections::{HashMap, VecDeque, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::Arc,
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

    #[error("Invalid drawing geometry")]
    InvalidDrawing,
}

pub struct ShapeFeatureBuilder;

pub const MAX_IMAGE_FEATURE_BYTES: usize = 180 * 1024;
pub const MAX_IMAGE_FEATURE_DIMENSION: u32 = 1024;

const MAX_DECODED_IMAGE_FEATURES: usize = 8;

#[derive(Default)]
struct DecodedImageFeatureCache {
    images: HashMap<u64, Arc<DecodedImage>>,
    order: VecDeque<u64>,
}

#[cfg(not(target_arch = "wasm32"))]
static DECODED_IMAGE_FEATURES: OnceLock<parking_lot::Mutex<DecodedImageFeatureCache>> =
    OnceLock::new();
#[cfg(target_arch = "wasm32")]
thread_local! {
    static DECODED_IMAGE_FEATURES: RefCell<DecodedImageFeatureCache> = RefCell::default();
}

pub fn cache_image_feature_rgba(image: &ImageFeature, rgba: &[u8]) -> Result<(), FeatureError> {
    if !valid_image_feature(image) || rgba.len() != image.width as usize * image.height as usize * 4
    {
        return Err(FeatureError::InvalidImage);
    }

    let key = image_feature_cache_key(image);
    if cached_decoded_image(key).is_some() {
        return Ok(());
    }

    let decoded = DecodedImage::from_raw(rgba.to_vec(), Size::new(image.width, image.height))
        .map_err(|_| FeatureError::InvalidImage)?;
    cache_decoded_image(key, Arc::new(decoded));
    Ok(())
}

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
                let image = VehicleModelIdentity::from_icon_identifier(&icon.name)
                    .and_then(|model| {
                        rasterize_vehicle_model_with_outline(
                            &model,
                            color,
                            size_px,
                            MapSymbolSize::FeatureVehicleModelOutline.points(),
                            [255, 255, 255, 230],
                            false,
                        )
                        .map(|image| image.image)
                    })
                    .or_else(|| rasterize_phosphor_icon(&icon.name, color, size_px));
                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::PhosphorIcon {
                        image,
                        size_points: icon_size_points as u32,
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
                let size_px = MapSymbolSize::FeatureImageIcon
                    .render_pixels(map)
                    .ceil()
                    .max(1.0) as u32;
                if image.show_on_map {
                    let decoded = decode_image_feature(&image)?;
                    let corners = image_world_corners(
                        pos.lat,
                        pos.lon,
                        image.display_width_m,
                        image.width,
                        image.height,
                    );
                    Ok(ShapeFeature {
                        geom: Geom::Polygon(polygon_from_points(corners.to_vec())),
                        style: ShapeStyle::WorldImage {
                            image: decoded,
                            vertices: corners,
                        },
                    })
                } else {
                    let icon_name = if image.captured_with_camera {
                        "camera"
                    } else {
                        "image"
                    };
                    let icon = rasterize_phosphor_icon(icon_name, color, size_px);
                    let style = icon.map_or_else(
                        || ShapeStyle::Point {
                            color,
                            diameter_points: MapSymbolSize::FeatureImageIcon.points() as f64,
                        },
                        |image| ShapeStyle::ScreenImage {
                            image,
                            anchor: galileo_types::cartesian::Vector2::new(0.5, 0.5),
                            size_px: Size::new(size_px, size_px),
                        },
                    );
                    Ok(ShapeFeature {
                        geom: Geom::Point(point),
                        style,
                    })
                }
            }

            proto_feature::Geom::Text(_) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                let point = lat_lon_to_web_mercator(pos.lat, pos.lon);

                Ok(ShapeFeature {
                    geom: Geom::Point(point),
                    style: ShapeStyle::Point {
                        color: Color::rgba(0, 0, 0, 0),
                        diameter_points: MapSymbolSize::FeatureTextAnchor.points() as f64,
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

            proto_feature::Geom::Drawing(drawing) => {
                let kind = drawing::Kind::try_from(drawing.kind)
                    .map_err(|_| FeatureError::UnsupportedGeometry)?;
                let style = match kind {
                    drawing::Kind::Ellipse | drawing::Kind::Shape => {
                        polygon_style(&style_msg, &rgba_msg)
                    }
                    drawing::Kind::Freehand | drawing::Kind::Line => {
                        line_style(&style_msg, &rgba_msg)
                    }
                    drawing::Kind::Unspecified => {
                        return Err(FeatureError::UnsupportedGeometry.into());
                    }
                };
                match kind {
                    drawing::Kind::Ellipse => {
                        let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                        let center = lat_lon_to_web_mercator(pos.lat, pos.lon);
                        let polygon = ellipse_polygon(
                            center,
                            drawing.width_m,
                            drawing.height_m,
                            drawing.rotation_degrees,
                            64,
                        )?;
                        Ok(ShapeFeature {
                            geom: Geom::Polygon(polygon),
                            style,
                        })
                    }
                    drawing::Kind::Shape => {
                        if drawing.points.len() < 3 {
                            return Err(FeatureError::InvalidDrawing.into());
                        }
                        let points = drawing
                            .points
                            .iter()
                            .map(|point| lat_lon_to_web_mercator(point.lat, point.lon))
                            .collect::<Vec<_>>();
                        Ok(ShapeFeature {
                            geom: Geom::Polygon(polygon_from_points(points)),
                            style,
                        })
                    }
                    drawing::Kind::Freehand | drawing::Kind::Line => {
                        if drawing.points.len() < 2 {
                            return Err(FeatureError::InvalidDrawing.into());
                        }
                        let points = drawing
                            .points
                            .iter()
                            .map(|point| lat_lon_to_web_mercator(point.lat, point.lon))
                            .collect::<Vec<_>>();
                        Ok(ShapeFeature {
                            geom: Geom::Contour(Contour::new(points, false)),
                            style,
                        })
                    }
                    drawing::Kind::Unspecified => Err(FeatureError::UnsupportedGeometry.into()),
                }
            }

            proto_feature::Geom::Milsymbol(ms) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;
                let point = lat_lon_to_web_mercator(pos.lat, pos.lon);

                let size_px = MapSymbolSize::FeatureMilSymbol.render_pixels(map) as f64;

                let mut text_fields = TextFields::from_map(&ms.text_fields);
                if ms.text_fields.contains_key(LEGACY_TAK_MILSYMBOL_FIELD) {
                    text_fields.unique_designation = None;
                }

                let opts = MilSymbolOptions {
                    size: size_px,
                    text_fields,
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
                            MapSymbolSize::FeatureMilGraphicStroke.points() as f64
                        },
                        label_size_px: MapSymbolSize::FeatureMilGraphicLabel.points(),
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

pub fn decode_image_feature(image: &ImageFeature) -> Result<Arc<DecodedImage>, FeatureError> {
    if !valid_image_feature(image) {
        return Err(FeatureError::InvalidImage);
    }
    let key = image_feature_cache_key(image);
    if let Some(decoded) = cached_decoded_image(key) {
        return Ok(decoded);
    }

    let limits = avif_rust::NativeDecodeLimits::new(
        MAX_IMAGE_FEATURE_BYTES,
        MAX_IMAGE_FEATURE_DIMENSION as usize,
        MAX_IMAGE_FEATURE_DIMENSION as usize,
        1_048_576,
        32 * 1024 * 1024,
        4 * 1024 * 1024,
        1024 * 1024,
        32,
        256,
        256,
        8,
        1,
    )
    .with_max_live_allocation_bytes(32 * 1024 * 1024)
    .map_err(|_| FeatureError::InvalidImage)?;
    let decode_started = web_time::Instant::now();
    let decoded = avif_rust::decode_frame_bytes_strict_with_limits(&image.image_data, &limits)
        .map_err(|_| FeatureError::InvalidImage)?;
    let frame = decoded.into_frame();
    if frame.width != image.width as usize || frame.height != image.height as usize {
        return Err(FeatureError::InvalidImage);
    }
    let rgba = frame.to_rgba8().map_err(|_| FeatureError::InvalidImage)?;
    let decoded =
        DecodedImage::from_raw(rgba.rgba, Size::new(rgba.width as u32, rgba.height as u32))
            .map_err(|_| FeatureError::InvalidImage)?;
    let decoded = Arc::new(decoded);
    cache_decoded_image(key, decoded.clone());
    let decode_time = decode_started.elapsed();
    if decode_time >= web_time::Duration::from_millis(50) {
        log::warn!(
            "Slow AVIF map image decode width={} height={} encoded_bytes={} decode_ms={}",
            image.width,
            image.height,
            image.image_data.len(),
            decode_time.as_millis()
        );
    }
    Ok(decoded)
}

fn cache_decoded_image(key: u64, decoded: Arc<DecodedImage>) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let cache = DECODED_IMAGE_FEATURES
            .get_or_init(|| parking_lot::Mutex::new(DecodedImageFeatureCache::default()));
        insert_decoded_image(&mut cache.lock(), key, decoded);
    }
    #[cfg(target_arch = "wasm32")]
    DECODED_IMAGE_FEATURES
        .with(|cache| insert_decoded_image(&mut cache.borrow_mut(), key, decoded));
}

fn cached_decoded_image(key: u64) -> Option<Arc<DecodedImage>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        DECODED_IMAGE_FEATURES
            .get_or_init(|| parking_lot::Mutex::new(DecodedImageFeatureCache::default()))
            .lock()
            .images
            .get(&key)
            .cloned()
    }
    #[cfg(target_arch = "wasm32")]
    {
        DECODED_IMAGE_FEATURES.with(|cache| cache.borrow().images.get(&key).cloned())
    }
}

fn insert_decoded_image(
    cache: &mut DecodedImageFeatureCache,
    key: u64,
    decoded: Arc<DecodedImage>,
) {
    if cache.images.insert(key, decoded).is_none() {
        cache.order.push_back(key);
    }
    while cache.order.len() > MAX_DECODED_IMAGE_FEATURES {
        if let Some(expired) = cache.order.pop_front() {
            cache.images.remove(&expired);
        }
    }
}

fn image_feature_cache_key(image: &ImageFeature) -> u64 {
    let mut hasher = DefaultHasher::new();
    image.image_data.hash(&mut hasher);
    image.width.hash(&mut hasher);
    image.height.hash(&mut hasher);
    hasher.finish()
}

fn valid_image_feature(image: &ImageFeature) -> bool {
    !image.image_data.is_empty()
        && image.image_data.len() <= MAX_IMAGE_FEATURE_BYTES
        && image.width > 0
        && image.height > 0
        && image.width <= MAX_IMAGE_FEATURE_DIMENSION
        && image.height <= MAX_IMAGE_FEATURE_DIMENSION
        && u64::from(image.width) * u64::from(image.height) <= 1_048_576
        && looks_like_avif(&image.image_data)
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

fn polygon_style(style_msg: &Style, rgba_msg: &Rgba) -> ShapeStyle {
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

fn line_style(style_msg: &Style, rgba_msg: &Rgba) -> ShapeStyle {
    ShapeStyle::Line {
        color: Color::rgba(
            rgba_msg.r as u8,
            rgba_msg.g as u8,
            rgba_msg.b as u8,
            rgba_msg.a as u8,
        ),
        stroke_width_points: effective_stroke(style_msg),
    }
}

fn effective_stroke(style_msg: &Style) -> f64 {
    if style_msg.stroke.is_finite() && style_msg.stroke > 0.0 {
        style_msg.stroke as f64
    } else {
        MapSymbolSize::FeatureStroke.points() as f64
    }
}

fn polygon_from_points(mut points: Vec<Point2>) -> Polygon<Point2> {
    if let Some(first) = points.first().copied()
        && points.last().is_some_and(|last| *last != first)
    {
        points.push(first);
    }
    Polygon::new(ClosedContour::new(points), vec![])
}

fn ellipse_polygon(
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
