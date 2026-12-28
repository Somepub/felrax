use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{Feature, Rgba, Style, feature::Geom as FeatureGeom},
    map::MapSymbolSize,
};

pub fn build_feature_at(
    latitude: f64,
    longitude: f64,
    geometry: FeatureGeom,
    style: Option<Style>,
) -> Feature {
    EnvelopeBuilder::feature_build((latitude, longitude), geometry, style)
}

pub fn quick_feature_style(rgba: [u8; 4], fill: bool, stroke_width: f32) -> Style {
    let color = Rgba {
        r: rgba[0].into(),
        g: rgba[1].into(),
        b: rgba[2].into(),
        a: rgba[3].into(),
    };
    Style {
        rgba: Some(color),
        stroke: stroke_width,
        size: MapSymbolSize::FeatureDot.points(),
        fill,
        fill_rgba: fill.then_some(Rgba { a: 40, ..color }),
        ..Default::default()
    }
}

pub fn quick_phosphor_icon_style(rgba: [u8; 4], size_points: u32) -> Style {
    let mut style = quick_feature_style(rgba, false, 0.0);
    style.size = MapSymbolSize::phosphor_icon_points(size_points);
    style
}
