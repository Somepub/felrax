use crate::map::renderer::pli::PliRenderFeature;
use crate::text::usvg_fontdb;
use galileo::Color;
use galileo::decoded_image::DecodedImage;
use galileo::layer::feature_layer::symbol::Symbol;
use galileo::render::point_paint::MarkerStyle;
use galileo::render::render_bundle::RenderBundle;
#[cfg(target_os = "android")]
use galileo::render::text::{
    FontStyle, FontWeight, HorizontalAlignment, TextStyle, VerticalAlignment,
};
use galileo_types::cartesian::{
    CartesianPoint2d as _, CartesianPoint3d as _, Point2, Point3, Size, Vector2,
};
use galileo_types::contour::Contour as _;
use galileo_types::geometry::Geom;
use galileo_types::impls::ClosedContour;
use resvg::usvg::Tree;
use resvg::{render, usvg};
#[cfg(not(target_os = "android"))]
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(not(target_os = "android"))]
use std::sync::Mutex;
use tiny_skia::{Pixmap, Transform};

#[cfg(not(target_os = "android"))]
#[derive(Clone)]
struct PliLabelImage {
    image: Arc<DecodedImage>,
    size: Size<u32>,
}

pub struct PliArrowSymbol {
    shape_pts: &'static [(f32, f32)],
    symbol_size_px: f32,
    #[cfg(target_os = "android")]
    label_style: TextStyle,
    #[cfg(not(target_os = "android"))]
    label_size_px: f32,
    #[cfg(not(target_os = "android"))]
    label_outline_px: f32,
    #[cfg(not(target_os = "android"))]
    label_cache: Mutex<HashMap<String, PliLabelImage>>,
    bubble_image: Option<Arc<DecodedImage>>,
}

impl PliArrowSymbol {
    pub fn new(symbol_size_px: f32, label_size_px: f32, label_outline_px: f32) -> Self {
        // Not sure if good idea to leak each contour that is constructed
        let contour = Box::leak(Box::new(pli_arrow_contour()));
        // Same here
        let shape_pts: &'static [(f32, f32)] = Box::leak(
            contour
                .iter_points()
                .map(|p| (p.x(), p.y()))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );

        #[cfg(target_os = "android")]
        let label_style = pli_label_style(label_size_px, Color::WHITE, label_outline_px);

        let svg_data = include_bytes!("../../../../assets/chat_bubble.svg");

        let mut opt = usvg::Options::default();
        opt.fontdb = usvg_fontdb();

        let bubble_render_px = 256.0;
        let bubble_image = match Tree::from_data(svg_data, &opt) {
            Ok(tree) => match Pixmap::new(bubble_render_px as u32, bubble_render_px as u32) {
                Some(mut pixmap) => {
                    let svg_size = tree.size();
                    let scale_x = bubble_render_px / svg_size.width();
                    let scale_y = bubble_render_px / svg_size.height();
                    render(
                        &tree,
                        Transform::from_scale(scale_x, scale_y),
                        &mut pixmap.as_mut(),
                    );
                    match DecodedImage::from_raw(
                        pixmap.data().to_vec(),
                        Size::new(pixmap.width(), pixmap.height()),
                    ) {
                        Ok(decoded) => Some(Arc::new(decoded)),
                        Err(error) => {
                            log::warn!("unable to create PLI notification image: {error}");
                            None
                        }
                    }
                }
                None => {
                    log::warn!("unable to allocate PLI notification image");
                    None
                }
            },
            Err(error) => {
                log::warn!("unable to parse PLI notification image: {error}");
                None
            }
        };

        Self {
            shape_pts,
            symbol_size_px,
            #[cfg(target_os = "android")]
            label_style,
            #[cfg(not(target_os = "android"))]
            label_size_px,
            #[cfg(not(target_os = "android"))]
            label_outline_px,
            #[cfg(not(target_os = "android"))]
            label_cache: Mutex::new(HashMap::new()),
            bubble_image,
        }
    }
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

        #[cfg(not(target_os = "android"))]
        let outline_size = 3.0;
        #[cfg(target_os = "android")]
        let outline_size = 3.0;

        let fill = if feature.stale {
            rgba8(Color::rgba(160, 160, 160, 200))
        } else {
            rgba8(Color::rgba(37, 204, 247, 255))
        };
        let outline = Some((outline_size, rgba8(Color::WHITE)));

        #[cfg(not(target_os = "android"))]
        let multipler = 2.0;
        #[cfg(target_os = "android")]
        let multipler = 2.0;

        let margin_px = (self.symbol_size_px * 0.15).clamp(2.0, 10.0);
        let label_offset_y = (self.symbol_size_px * multipler) + margin_px;

        bundle.add_screen_shape(
            p,
            self.shape_pts,
            self.symbol_size_px,
            fill,
            outline,
            Vector2::new(0.0, 0.0),
            false,
        );

        #[cfg(target_os = "android")]
        bundle.add_label(
            p,
            &feature.callsign,
            &self.label_style,
            Vector2::new(0.0, label_offset_y),
            false,
            false,
            None,
        );

        #[cfg(not(target_os = "android"))]
        if let Some(label) = self.label_image(&feature.callsign) {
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

        if feature.has_unread {
            let Some(bubble_image) = &self.bubble_image else {
                return;
            };
            let bubble_size = self.symbol_size_px * 5.0;
            let offset_y = self.symbol_size_px * 1.2;

            bundle.add_marker(
                &Point3::new(p.x(), p.y() + offset_y as f64, p.z()),
                &MarkerStyle::Image {
                    image: bubble_image.clone(),
                    anchor: Vector2::new(0.0, 1.5),
                    size: Some(Size::new(bubble_size as u32, bubble_size as u32)),
                },
            );
        }
    }
}

#[cfg(not(target_os = "android"))]
impl PliArrowSymbol {
    fn label_image(&self, callsign: &str) -> Option<PliLabelImage> {
        if let Some(label) = self.label_cache.lock().ok()?.get(callsign).cloned() {
            return Some(label);
        }

        let label = rasterize_pli_label(callsign, self.label_size_px, self.label_outline_px)?;
        self.label_cache
            .lock()
            .ok()?
            .insert(callsign.to_owned(), label.clone());
        Some(label)
    }
}

#[cfg(not(target_os = "android"))]
fn rasterize_pli_label(
    callsign: &str,
    font_size_px: f32,
    outline_px: f32,
) -> Option<PliLabelImage> {
    let scale = 3.0;
    let padding = outline_px + 3.0;
    let width = (callsign.chars().count() as f32 * font_size_px + padding * 2.0)
        .ceil()
        .max(1.0) as u32;
    let height = (font_size_px * 1.8 + padding * 2.0).ceil().max(1.0) as u32;
    let baseline = padding + font_size_px;
    let text = escape_xml(callsign);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><text x="{padding}" y="{baseline}" font-family="Noto Sans" font-size="{font_size_px}" font-weight="700" fill="white" stroke="black" stroke-width="{outline_px}" stroke-linejoin="round" paint-order="stroke fill">{text}</text></svg>"#
    );

    let mut options = usvg::Options::default();
    options.fontdb = usvg_fontdb();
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

#[cfg(not(target_os = "android"))]
fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(target_os = "android")]
fn pli_label_style(label_size_px: f32, font_color: Color, label_outline_px: f32) -> TextStyle {
    TextStyle {
        font_family: vec!["Noto Sans".into()],
        font_size: label_size_px,
        font_color,
        horizontal_alignment: HorizontalAlignment::Center,
        vertical_alignment: VerticalAlignment::Top,
        weight: FontWeight::BOLD,
        style: FontStyle::Normal,
        outline_width: label_outline_px,
        outline_color: Color::BLACK,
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
