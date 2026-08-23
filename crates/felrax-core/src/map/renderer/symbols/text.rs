use std::sync::Arc;

use galileo::{
    layer::feature_layer::Feature,
    render::{render_bundle::RenderBundle, text::TextStyle},
    symbol::Symbol,
};
use galileo_types::{
    cartesian::{Point3, Vector2},
    geo::impls::GeoPoint2d,
    geometry::Geom,
};
use parking_lot::RwLock;

#[derive(Default, Clone)]
pub struct PendingTextLabel {
    pub position: Option<GeoPoint2d>,
    pub show_input: bool,
    pub input: String,
    pub ready: bool,
}
pub type PendingTextLabelState = Arc<RwLock<PendingTextLabel>>;

pub struct TextPoint {
    pub position: GeoPoint2d,
    pub label: String,
}

impl Feature for TextPoint {
    type Geom = GeoPoint2d;
    fn geometry(&self) -> &Self::Geom {
        &self.position
    }
}

#[derive(Clone)]
pub struct TextSymbol {
    pub style: TextStyle,
    pub attach_to_map: bool,
}

impl Symbol<TextPoint> for TextSymbol {
    fn render(
        &self,
        feature: &TextPoint,
        geometry: &Geom<Point3>,
        min_resolution: f64,
        bundle: &mut RenderBundle,
    ) {
        let Geom::Point(point) = geometry else {
            return;
        };
        log::trace!("Rendering label: {} at {:?}", feature.label, point);

        bundle.add_label(
            point,
            &feature.label,
            &self.style,
            Vector2::new(0.0, 0.0),
            self.attach_to_map,
            false,
            None,
        );
    }
}
