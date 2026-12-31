use crate::milgraphics::reference::symbology::decorations::{
    ARROWHEAD_MAX_SHARE, DECORATION_MIN_PX, SOLID_ARROWHEAD_HALF_ANGLE_DEG, SOLID_ARROWHEAD_PX,
    segment_length, solid_arrow_head,
};
use crate::milgraphics::reference::symbology::paint_functions::line_color_of;
use crate::milgraphics::reference::symbology::style::line_stroke;
use crate::milgraphics::reference::types::{Context, Feature, Fill, Geom, Line, P, Paint};
use std::f64::consts::PI;

pub fn search_area_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(arms) = feature.geometry.as_lines() else {
        return Vec::new();
    };
    let color = line_color_of(feature);
    let mut paints = vec![Paint::stroke(feature.geometry.clone(), line_stroke(color))];
    paints.extend(
        arms.iter()
            .filter_map(|path| arm_head(path, context.arrowhead_resolution))
            .map(|head| Paint::fill(Geom::Polygon(vec![head]), Fill::new(color))),
    );
    paints
}

fn arm_head(path: &[P], resolution: f64) -> Option<Line> {
    let &[.., from, tip] = path else {
        return None;
    };
    let reach_px = segment_length(path[0], tip) / resolution;
    let length_px = SOLID_ARROWHEAD_PX.min(reach_px * ARROWHEAD_MAX_SHARE);
    if length_px < DECORATION_MIN_PX {
        return None;
    }
    let barb = (length_px * resolution) / ((SOLID_ARROWHEAD_HALF_ANGLE_DEG * PI) / 180.0).cos();
    solid_arrow_head(from, tip, barb, SOLID_ARROWHEAD_HALF_ANGLE_DEG)
}
