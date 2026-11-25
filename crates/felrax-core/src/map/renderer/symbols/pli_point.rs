//! Pli point handling for renderer symbols.

use crate::map::{
    MapSymbolSize,
    renderer::{VehicleModelCategory, VehicleModelIdentity},
};
use crate::text::usvg_fontdb;
use crate::{
    map::pli::PliSymbolAppearance,
    map::renderer::{
        RasterizedMilSymbol, pli::PliRenderFeature, rasterize_milsymbol_with_outline,
        rasterize_milsymbol_with_outline_stale, rasterize_phosphor_icon_with_outline,
        rasterize_phosphor_unread_icon, rasterize_vehicle_model_with_outline,
    },
    milsymbol::{MilSymbol, MilSymbolOptions},
    profile::PliSymbolStyle,
    ui_profile::map_render_target_scale,
};
use galileo::Color;
use galileo::decoded_image::DecodedImage;
use galileo::layer::feature_layer::symbol::Symbol;
use galileo::render::point_paint::MarkerStyle;
use galileo::render::render_bundle::RenderBundle;
use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Point3, Size, Vector2};
use galileo_types::contour::Contour as _;
use galileo_types::geometry::Geom;
use galileo_types::impls::ClosedContour;
use parking_lot::Mutex;
use resvg::usvg::Tree;
use resvg::{render, usvg};
use std::{
    borrow::Borrow,
    collections::{HashMap, VecDeque},
    hash::Hash,
    sync::Arc,
};
use tiny_skia::{Pixmap, Transform};

const PLI_OUTLINE_COLOR: [u8; 4] = [192, 132, 252, 255];
const PLI_STALE_OUTLINE_COLOR: [u8; 4] = [210, 210, 210, 235];
const PLI_LABEL_CACHE_ENTRIES: usize = 512;
const PLI_SYMBOL_CACHE_ENTRIES: usize = 256;

struct BoundedCache<K, V> {
    entries: HashMap<K, V>,
    insertion_order: VecDeque<K>,
    capacity: usize,
}

impl<K, V> BoundedCache<K, V>
where
    K: Clone + Eq + Hash,
{
    fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            insertion_order: VecDeque::new(),
            capacity,
        }
    }

    fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.entries.get(key)
    }

    fn insert(&mut self, key: K, value: V) {
        match self.entries.entry(key.clone()) {
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                entry.insert(value);
                return;
            }
            std::collections::hash_map::Entry::Vacant(_) => {}
        }
        if self.entries.len() >= self.capacity
            && let Some(oldest) = self.insertion_order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.insertion_order.push_back(key.clone());
        self.entries.insert(key, value);
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.insertion_order.clear();
    }
}

fn pli_outline_color(stale: bool) -> [u8; 4] {
    if stale {
        PLI_STALE_OUTLINE_COLOR
    } else {
        PLI_OUTLINE_COLOR
    }
}

#[derive(Clone)]
struct PliLabelImage {
    image: Arc<DecodedImage>,
    size: Size<u32>,
}

pub struct PliArrowSymbol {
    shape_pts: Vec<(f32, f32)>,
    dot_shape_pts: Vec<(f32, f32)>,
    hexagon_size_px: f32,
    dot_size_px: f32,
    milsymbol_size_px: f32,
    milsymbol_raster_scale: f32,
    icon_size_px: f32,
    vehicle_model_size_px: f32,
    label_size_px: f32,
    label_outline_px: f32,
    label_cache: Mutex<BoundedCache<String, PliLabelImage>>,
    symbol_cache: Mutex<BoundedCache<(PliSymbolAppearance, bool), RasterizedMilSymbol>>,
    chat_image: Option<Arc<DecodedImage>>,
}

pub(crate) struct PliArrowSymbolSizes {
    pub hexagon: f32,
    pub dot: f32,
    pub milsymbol: f32,
    pub milsymbol_raster_scale: f32,
    pub icon: f32,
    pub vehicle_model: f32,
    pub chat: f32,
    pub label: f32,
    pub label_outline: f32,
}

impl PliArrowSymbol {
    pub(crate) fn new(sizes: PliArrowSymbolSizes) -> Self {
        let shape_pts = contour_points(pli_arrow_contour());
        let dot_shape_pts = contour_points(pli_circle_contour());

        Self {
            shape_pts,
            dot_shape_pts,
            hexagon_size_px: sizes.hexagon,
            dot_size_px: sizes.dot,
            milsymbol_size_px: sizes.milsymbol,
            milsymbol_raster_scale: sizes.milsymbol_raster_scale,
            icon_size_px: sizes.icon,
            vehicle_model_size_px: sizes.vehicle_model,
            label_size_px: sizes.label,
            label_outline_px: sizes.label_outline,
            label_cache: Mutex::new(BoundedCache::new(PLI_LABEL_CACHE_ENTRIES)),
            symbol_cache: Mutex::new(BoundedCache::new(PLI_SYMBOL_CACHE_ENTRIES)),
            chat_image: rasterize_phosphor_unread_icon(
                "chat-dots",
                sizes.chat.ceil().max(1.0) as u32,
            ),
        }
    }
}

fn chat_badge_render_size(display_size: f32, render_scale: f32, visible_scale: f32) -> u32 {
    ((display_size * MapSymbolSize::PliChatBadgeScale.points()).clamp(
        MapSymbolSize::PliChatBadgeMin.points() * render_scale,
        MapSymbolSize::PliChatBadgeMax.points() * render_scale,
    ) * visible_scale)
        .round()
        .max(1.0) as u32
}

impl Symbol<PliRenderFeature> for PliArrowSymbol {
    fn render(
        &self,
        feature: &PliRenderFeature,
        geometry: &Geom<Point3>,
        _min_resolution: f64,
        bundle: &mut RenderBundle,
    ) {
        let Geom::Point(p) = geometry else {
            return;
        };

        let symbol = feature.symbol.as_ref();
        let style = symbol.map_or(PliSymbolStyle::Hexagon, |symbol| symbol.style);
        let display_size = self.display_size(style);

        if style != PliSymbolStyle::VehicleModel
            && let Some(course) = feature.course_degrees.filter(|course| course.is_finite())
        {
            self.draw_course_arrow(p, course, style, symbol, feature.stale, bundle);
        }

        if feature.has_unread
            && let Some(chat_image) = &self.chat_image
        {
            let render_scale = map_render_target_scale();
            let badge_size = chat_badge_render_size(
                display_size,
                render_scale,
                MapSymbolSize::PliChatBadgeVisibleScale.points(),
            );
            let badge_size = Size::new(badge_size, badge_size);
            let offset = display_size * 0.3;
            bundle.add_marker(
                p,
                &MarkerStyle::Image {
                    image: chat_image.clone(),
                    anchor: Vector2::new(
                        0.5 - offset / badge_size.width() as f32,
                        0.5 + offset / badge_size.height() as f32,
                    ),
                    size: Some(badge_size),
                },
            );
        }

        match style {
            PliSymbolStyle::Hexagon => self.draw_hexagon(p, feature.stale, bundle),
            PliSymbolStyle::Dot => self.draw_dot(p, feature.stale, bundle),
            PliSymbolStyle::Milsymbol
            | PliSymbolStyle::PhosphorIcon
            | PliSymbolStyle::VehicleModel => {
                if let Some(image) =
                    symbol.and_then(|symbol| self.symbol_image(symbol, feature.stale))
                {
                    bundle.add_marker(
                        p,
                        &MarkerStyle::Image {
                            image: image.image,
                            anchor: image.anchor,
                            size: Some(image.size),
                        },
                    );
                } else {
                    self.draw_hexagon(p, feature.stale, bundle);
                }
            }
        }

        let label_gap = (self.label_size_px * MapSymbolSize::PliLabelGapScale.points()).clamp(
            MapSymbolSize::PliLabelGap.points(),
            MapSymbolSize::PliLabelGapMax.points(),
        );
        if let Some(label) = self.label_image(&feature.callsign) {
            let heading_clearance = if style == PliSymbolStyle::VehicleModel {
                0.0
            } else {
                feature
                    .course_degrees
                    .filter(|course| course.is_finite())
                    .map(|course| {
                        (course.to_radians().cos().max(0.0)
                            * MapSymbolSize::PliCourseArrowLength.points() as f64)
                            as f32
                    })
                    .unwrap_or(0.0)
            };
            let label_offset_y = self.symbol_top_extent(style, symbol, feature.stale)
                + label_gap
                + heading_clearance
                + label.size.height() as f32;
            let anchor_y = label_offset_y / label.size.height() as f32;
            bundle.add_marker(
                p,
                &MarkerStyle::Image {
                    image: label.image,
                    anchor: Vector2::new(0.5, anchor_y),
                    size: Some(label.size),
                },
            );
        }
    }

    fn trim_memory(&mut self, _aggressive: bool) {
        self.label_cache.lock().clear();
        self.symbol_cache.lock().clear();
    }
}

#[cfg(test)]
mod chat_badge_tests {
    use super::chat_badge_render_size;

    #[test]
    fn unread_chat_badge_android_visible_size_is_larger() {
        for base_size in [6.0, 10.0, 22.0, 36.0] {
            let desktop = chat_badge_render_size(base_size * 1.2, 1.0, 1.0) as f32;
            let android = chat_badge_render_size(base_size * 1.2 * 0.8, 0.8, 1.5) as f32 / 0.8;

            assert!((android / desktop - 1.5).abs() < 0.06);
        }
    }
}

impl PliArrowSymbol {
    fn display_size(&self, style: PliSymbolStyle) -> f32 {
        match style {
            PliSymbolStyle::Hexagon => self.hexagon_size_px,
            PliSymbolStyle::Dot => self.dot_size_px,
            PliSymbolStyle::Milsymbol => self.milsymbol_size_px,
            PliSymbolStyle::PhosphorIcon => self.icon_size_px,
            PliSymbolStyle::VehicleModel => self.vehicle_model_size_px,
        }
    }

    fn symbol_top_extent(
        &self,
        style: PliSymbolStyle,
        symbol: Option<&PliSymbolAppearance>,
        stale: bool,
    ) -> f32 {
        match style {
            PliSymbolStyle::Hexagon => self.hexagon_size_px * 0.866_025_4,
            PliSymbolStyle::Dot => self.dot_size_px,
            PliSymbolStyle::Milsymbol
            | PliSymbolStyle::PhosphorIcon
            | PliSymbolStyle::VehicleModel => symbol
                .and_then(|symbol| self.symbol_image(symbol, stale))
                .map(|image| image.size.height() as f32 * image.anchor.dy())
                .unwrap_or_else(|| self.display_size(style) * 0.5),
        }
    }

    fn draw_hexagon(&self, point: &Point3, stale: bool, bundle: &mut RenderBundle) {
        let fill = if stale {
            rgba8(Color::rgba(160, 160, 160, 200))
        } else {
            rgba8(Color::rgba(37, 204, 247, 255))
        };
        let [red, green, blue, alpha] = pli_outline_color(stale);
        let outline = Color::rgba(red, green, blue, alpha);
        bundle.add_screen_shape(
            point,
            &self.shape_pts,
            self.hexagon_size_px,
            fill,
            Some((MapSymbolSize::PliHexagonOutline.points(), rgba8(outline))),
            Vector2::new(0.0, 0.0),
            false,
        );
    }

    fn draw_dot(&self, point: &Point3, stale: bool, bundle: &mut RenderBundle) {
        let fill = if stale {
            rgba8(Color::rgba(160, 160, 160, 210))
        } else {
            rgba8(Color::rgba(37, 204, 247, 255))
        };
        let [red, green, blue, alpha] = pli_outline_color(stale);
        let outline = Color::rgba(red, green, blue, alpha);
        bundle.add_screen_shape(
            point,
            &self.dot_shape_pts,
            self.dot_size_px,
            fill,
            Some((MapSymbolSize::PliSymbolOutline.points(), rgba8(outline))),
            Vector2::new(0.0, 0.0),
            false,
        );
    }

    fn draw_course_arrow(
        &self,
        point: &Point3,
        course_degrees: f64,
        style: PliSymbolStyle,
        symbol: Option<&PliSymbolAppearance>,
        stale: bool,
        bundle: &mut RenderBundle,
    ) {
        let angle = course_degrees.to_radians() as f32;
        let (dx, dy) = (angle.sin(), -angle.cos());
        let edge_distance = match style {
            PliSymbolStyle::Hexagon => hexagon_edge_distance(dx, dy) * self.hexagon_size_px,
            PliSymbolStyle::Dot => self.dot_size_px,
            PliSymbolStyle::Milsymbol
            | PliSymbolStyle::PhosphorIcon
            | PliSymbolStyle::VehicleModel => symbol
                .and_then(|symbol| self.symbol_image(symbol, stale))
                .map(|image| image_edge_distance(&image, dx, dy))
                .unwrap_or_else(|| self.display_size(style) * 0.5),
        };
        let arrow = course_arrow_shape(
            course_degrees,
            edge_distance + MapSymbolSize::PliCourseArrowOverlap.points(),
        );
        let fill = if stale {
            [185, 185, 185, 255]
        } else {
            [37, 204, 247, 255]
        };
        bundle.add_screen_shape(
            point,
            &arrow,
            1.0,
            fill,
            Some((
                MapSymbolSize::PliCourseArrowOutline.points(),
                [12, 12, 18, 255],
            )),
            Vector2::new(0.0, 0.0),
            false,
        );
    }

    fn symbol_image(
        &self,
        symbol: &PliSymbolAppearance,
        stale: bool,
    ) -> Option<RasterizedMilSymbol> {
        let key = (symbol.clone(), stale);
        if let Some(image) = self.symbol_cache.lock().get(&key).cloned() {
            return Some(image);
        }
        let outline_color = pli_outline_color(stale);
        let image = match symbol.style {
            PliSymbolStyle::Milsymbol => {
                let milsymbol = MilSymbol::with_options(
                    &symbol.milsymbol_sidc,
                    MilSymbolOptions {
                        size: self.milsymbol_size_px as f64,
                        ..MilSymbolOptions::default()
                    },
                );
                if stale {
                    rasterize_milsymbol_with_outline_stale(
                        &milsymbol,
                        self.milsymbol_raster_scale,
                        MapSymbolSize::PliSymbolOutline.points(),
                        outline_color,
                        true,
                    )
                } else {
                    rasterize_milsymbol_with_outline(
                        &milsymbol,
                        self.milsymbol_raster_scale,
                        MapSymbolSize::PliSymbolOutline.points(),
                        outline_color,
                    )
                }
            }
            PliSymbolStyle::PhosphorIcon => {
                let color = if stale {
                    Color::rgba(160, 160, 160, 220)
                } else {
                    Color::rgba(37, 204, 247, 255)
                };
                let size = self.icon_size_px.ceil().max(1.0) as u32;
                if let Some(model) =
                    VehicleModelIdentity::from_icon_identifier(symbol.phosphor_icon.trim())
                {
                    rasterize_vehicle_model_with_outline(
                        &model,
                        color,
                        size,
                        MapSymbolSize::PliSymbolOutline.points(),
                        outline_color,
                        stale,
                    )
                } else {
                    rasterize_phosphor_icon_with_outline(
                        symbol.phosphor_icon.trim(),
                        color,
                        size,
                        MapSymbolSize::PliSymbolOutline.points(),
                        outline_color,
                    )
                }
            }
            PliSymbolStyle::VehicleModel => {
                let model = VehicleModelIdentity::from_icon_identifier(symbol.phosphor_icon.trim())
                    .unwrap_or_else(|| {
                        VehicleModelIdentity::catalogued(VehicleModelCategory::Aircraft, "A-10")
                    });
                let color = if stale {
                    Color::rgba(160, 160, 160, 220)
                } else {
                    Color::rgba(37, 204, 247, 255)
                };
                rasterize_vehicle_model_with_outline(
                    &model,
                    color,
                    self.vehicle_model_size_px.ceil().max(1.0) as u32,
                    MapSymbolSize::PliSymbolOutline.points(),
                    outline_color,
                    stale,
                )
            }
            PliSymbolStyle::Hexagon | PliSymbolStyle::Dot => None,
        }?;
        self.symbol_cache.lock().insert(key, image.clone());
        Some(image)
    }

    fn label_image(&self, callsign: &str) -> Option<PliLabelImage> {
        if let Some(label) = self.label_cache.lock().get(callsign).cloned() {
            return Some(label);
        }

        let label = rasterize_pli_label(callsign, self.label_size_px, self.label_outline_px)?;
        self.label_cache
            .lock()
            .insert(callsign.to_owned(), label.clone());
        Some(label)
    }
}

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

fn hexagon_edge_distance(dx: f32, dy: f32) -> f32 {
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

fn image_edge_distance(image: &RasterizedMilSymbol, dx: f32, dy: f32) -> f32 {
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

fn pli_circle_contour() -> ClosedContour<Point2<f32>> {
    let points = (0..32)
        .map(|index| {
            let angle = index as f32 * std::f32::consts::TAU / 32.0;
            Point2::new(angle.cos(), angle.sin())
        })
        .collect();
    ClosedContour::new(points)
}

fn contour_points(contour: ClosedContour<Point2<f32>>) -> Vec<(f32, f32)> {
    contour
        .iter_points()
        .map(|point| (point.x(), point.y()))
        .collect()
}

fn rasterize_pli_label(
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

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::pli_outline_color;

    #[test]
    fn pli_outline_is_purple_until_stale_then_gray() {
        assert_eq!(pli_outline_color(false), [192, 132, 252, 255]);
        assert_eq!(pli_outline_color(true), [210, 210, 210, 235]);
    }
}

fn pli_arrow_contour() -> ClosedContour<Point2<f32>> {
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
pub fn rgba8(c: Color) -> [u8; 4] {
    [c.r(), c.g(), c.b(), c.a()]
}
