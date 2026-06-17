use galileo::Color;
use galileo::layer::feature_layer::symbol::Symbol;
use galileo::render::render_bundle::RenderBundle;
use galileo::render::text::{
    FontStyle, FontWeight, HorizontalAlignment, TextStyle, VerticalAlignment,
};
use galileo_types::cartesian::{Point3, Vector2};
use galileo_types::geometry::Geom;

use crate::map::layer::PliFeature;

#[inline]
fn rgba8(c: Color) -> [u8; 4] {
    [c.r(), c.g(), c.b(), c.a()]
}

impl Default for SimplePliSymbol {
    fn default() -> Self {
        Self::new(7.0)
    }
}

pub struct SimplePliSymbol {
    size_px: f32,
    label_style: TextStyle,
}

impl SimplePliSymbol {
    pub fn new(size_px: f32) -> Self {
        let label_size_px = (size_px * 2.4).clamp(10.0, 26.0);
        let label_style = TextStyle {
            font_family: vec!["Noto Sans".into()],
            font_size: label_size_px,
            font_color: Color::WHITE,
            horizontal_alignment: HorizontalAlignment::Center,
            vertical_alignment: VerticalAlignment::Top,
            weight: FontWeight::BOLD,
            style: FontStyle::Normal,
            outline_width: (label_size_px * 0.20).clamp(1.5, 6.0),
            outline_color: Color::BLACK,
        };

        Self {
            size_px,
            label_style,
        }
    }
}

impl Symbol<PliFeature> for SimplePliSymbol {
    fn render(
        &self,
        feature: &PliFeature,
        geometry: &Geom<Point3>,
        _min_resolution: f64,
        bundle: &mut RenderBundle,
    ) {
        let Geom::Point(p) = geometry else { return };

        let fill = if feature.stale {
            rgba8(Color::rgba(160, 160, 160, 200))
        } else {
            rgba8(Color::rgba(37, 204, 247, 255))
        };

        let outline = Some((2.0, rgba8(Color::WHITE)));

        bundle.add_screen_circle(
            p,
            self.size_px,
            fill,
            outline,
            Vector2::new(0.0, 0.0),
            false,
        );

        let label_offset_y = self.size_px * 1.5;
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
