use std::sync::Arc;

use galileo::Color;
use galileo::decoded_image::DecodedImage;
use galileo::layer::feature_layer::symbol::Symbol;
use galileo::render::ImagePaint;
use galileo::render::point_paint::MarkerStyle;
use galileo::render::render_bundle::RenderBundle;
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
use tiny_skia::{Pixmap, Transform};

use crate::overlay::chat::ChatHandle;
use crate::overlay::layer::PliFeature;

pub struct PliArrowSymbol {
    shape_pts: &'static [(f32, f32)],
    symbol_size_px: f32,
    label_style: TextStyle,
    chat: ChatHandle,
    bubble_image: Arc<DecodedImage>,
    bubble_render_px: f32,
}

impl PliArrowSymbol {
    pub fn new(symbol_size_px: f32, chat: ChatHandle) -> Self {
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

        #[cfg(not(target_os = "android"))]
        let multipler = 2.4;
        #[cfg(target_os = "android")]
        let multipler = 1.7;

        let label_size_px = (symbol_size_px * multipler).clamp(10.0, 26.0);
        let label_style = pli_label_style(label_size_px);

        let svg_data = std::fs::read("crate/ui/assets/chat_bubble.svg")
            .expect("Failed to load chat_bubble.svg");

        let tree = Tree::from_data(&svg_data, &usvg::Options::default()).expect("Invalid SVG");

        let bubble_render_px = 256.0;

        let mut pixmap = Pixmap::new(bubble_render_px as u32, bubble_render_px as u32)
            .expect("Pixmap creation failed");

        let svg_size = tree.size();
        let scale_x = bubble_render_px / svg_size.width();
        let scale_y = bubble_render_px / svg_size.height();

        let transform = Transform::from_scale(scale_x, scale_y);

        render(&tree, transform, &mut pixmap.as_mut());

        let decoded = DecodedImage::from_raw(
            pixmap.data().to_vec(),
            Size::new(pixmap.width(), pixmap.height()),
        )
        .expect("Invalid RGBA buffer size");

        let bubble_image = Arc::new(decoded);

        Self {
            shape_pts,
            symbol_size_px,
            label_style,
            chat,
            bubble_image,
            bubble_render_px,
        }
    }
}

impl Symbol<PliFeature> for PliArrowSymbol {
    fn render(
        &self,
        feature: &PliFeature,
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
        let outline_size = 5.0;

        let fill = if feature.stale {
            rgba8(Color::rgba(160, 160, 160, 200))
        } else {
            rgba8(Color::rgba(37, 204, 247, 255))
        };
        let outline = Some((outline_size, rgba8(Color::WHITE)));

        #[cfg(not(target_os = "android"))]
        let multipler = 3.0;
        #[cfg(target_os = "android")]
        let multipler = 2.2;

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

        bundle.add_label(
            p,
            &feature.callsign,
            &self.label_style,
            Vector2::new(0.0, label_offset_y),
            false,
            false,
            None,
        );

        let bubble_size = self.symbol_size_px * 5.0;
        let offset_y = self.symbol_size_px * 1.2;

        bundle.add_marker(
            &Point3::new(p.x(), p.y() + offset_y as f64, p.z()),
            &MarkerStyle::Image {
                image: self.bubble_image.clone(),
                anchor: Vector2::new(0.0, 1.5),
                size: Some(Size::new(bubble_size as u32, bubble_size as u32)),
            },
        );

        let chat_read = self.chat.read();
        if let Some(active_uid) = &chat_read.active_uid {
            if active_uid == &feature.uid {
                let window_offset = Vector2::new(250.0, -200.0);

                let rect_shape = &[(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];

                bundle.add_screen_shape(
                    p,
                    rect_shape,
                    420.0,
                    [25, 25, 25, 240],
                    Some((2.0, [255, 255, 255, 255])),
                    window_offset,
                    false,
                );

                let text_style = TextStyle {
                    font_family: vec!["Noto Sans".into()],
                    font_size: 18.0,
                    font_color: Color::WHITE,
                    horizontal_alignment: HorizontalAlignment::Left,
                    vertical_alignment: VerticalAlignment::Top,
                    weight: FontWeight::NORMAL,
                    style: FontStyle::Normal,
                    outline_width: 0.0,
                    outline_color: Color::BLACK,
                };

                bundle.add_label(
                    p,
                    "Last reported\n12:43:22\n\nChat window...",
                    &text_style,
                    Vector2::new(window_offset.dx() - 190.0, window_offset.dy() - 90.0),
                    false,
                    false,
                    None,
                );
            }
        }
    }
}

fn pli_label_style(label_size_px: f32) -> TextStyle {
    #[cfg(not(target_os = "android"))]
    let multipler = 0.20;
    #[cfg(target_os = "android")]
    let multipler = 0.30;

    TextStyle {
        font_family: vec!["Noto Sans".into()],
        font_size: label_size_px,
        font_color: Color::WHITE,
        horizontal_alignment: HorizontalAlignment::Center,
        vertical_alignment: VerticalAlignment::Top,
        weight: FontWeight::BOLD,
        style: FontStyle::Normal,
        outline_width: (label_size_px * multipler).clamp(1.5, 6.0),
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
