use galileo::Color;
use galileo::layer::feature_layer::symbol::Symbol;
use galileo::render::point_paint::PointPaint;
use galileo::render::render_bundle::RenderBundle;
use galileo::render::text::{
    FontStyle, FontWeight, HorizontalAlignment, TextStyle, VerticalAlignment,
};
use galileo_types::MultiPoint as _;
use galileo_types::cartesian::{Point2, Point3, Vector2};
use galileo_types::geometry::Geom;
use galileo_types::impls::ClosedContour;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::overlay::layer::PliFeature;

pub struct PliArrowSymbol {
    outline_enabled: Arc<AtomicBool>,
    body: PointPaint<'static>,
    body_outline: PointPaint<'static>,
    label_style: TextStyle,
}

impl PliArrowSymbol {
    pub fn new(size_px: f32, outline_enabled: Arc<AtomicBool>, dpi_factor: f32) -> Self {
        let contour = Box::leak(Box::new(pli_arrow_contour()));

        let body = PointPaint::shape(Color::rgba(40, 77, 122, 220), contour, size_px);

        let body_outline = PointPaint::shape(Color::rgba(40, 77, 122, 220), contour, size_px)
            .with_outline(Color::WHITE, 0.25);

        let label_style = pli_label_style(dpi_factor);

        Self {
            outline_enabled,
            body,
            body_outline,
            label_style,
        }
    }
}

impl Symbol<PliFeature> for PliArrowSymbol {
    fn render(
        &self,
        feature: &PliFeature,
        geometry: &Geom<Point3>,
        min_resolution: f64,
        bundle: &mut RenderBundle,
    ) {
        let Geom::Point(p) = geometry else {
            return;
        };

        let outlined = self.outline_enabled.load(Ordering::Relaxed);

        if outlined {
            bundle.add_point(p, &self.body_outline, min_resolution);
        }
        //bundle.add_point(p, &self.body, min_resolution);

        bundle.add_label(
            p,
            &feature.callsign,
            &self.label_style,
            Vector2::new(0.0, -5.0),
            false,
        );
    }
}

fn pli_label_style(dpi_factor: f32) -> TextStyle {
    TextStyle {
        font_family: vec!["Noto Sans".into()],
        font_size: 10.0 * dpi_factor,
        font_color: Color::WHITE,
        horizontal_alignment: HorizontalAlignment::Center,
        vertical_alignment: VerticalAlignment::Top,
        weight: FontWeight::BOLD,
        style: FontStyle::Normal,
        outline_width: 12.0,
        outline_color: Color::BLACK,
    }
}

fn pli_arrow_contour() -> ClosedContour<Point2<f32>> {
    let base: [(f32, f32); 5] = [
        (0.0, -1.6), // tip
        (1.0, 0.8),  // right shoulder
        (0.6, 1.6),  // right tail
        (-0.6, 1.6), // left tail
        (-1.0, 0.8), // left shoulder
    ];

    let pts = base.iter().map(|(x, y)| Point2::new(*x, *y)).collect();

    ClosedContour::new(pts)
}
