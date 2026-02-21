use galileo::Color;
use galileo::layer::feature_layer::symbol::Symbol;
use galileo::render::render_bundle::RenderBundle;
use galileo::render::text::{
    FontStyle, FontWeight, HorizontalAlignment, TextStyle, VerticalAlignment,
};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Point3, Vector2};
use galileo_types::contour::Contour as _;
use galileo_types::geometry::Geom;
use galileo_types::impls::ClosedContour;

use crate::overlay::layer::PliFeature;

pub struct PliArrowSymbol {
    shape_pts: &'static [(f32, f32)],
    symbol_size_px: f32,
    label_style: TextStyle,
}

impl PliArrowSymbol {
    pub fn new(symbol_size_px: f32) -> Self {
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

        // Didn't find a good way to do this without using cfg
        // Otherwise font on desktop is blended and hard to see
        // TODO:: Find a way to make font smaller and look better on Desktop since its not perfect
        #[cfg(not(target_os = "android"))]
        let multipler = 2.4;
        #[cfg(target_os = "android")]
        let multipler = 1.7;

        let label_size_px = (symbol_size_px * multipler).clamp(10.0, 26.0);
        let label_style = pli_label_style(label_size_px);

        Self {
            shape_pts,
            symbol_size_px,
            label_style,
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
