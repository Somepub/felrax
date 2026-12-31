use crate::milgraphics::reference::symbology::dash_fit::PLANNED_DASH_PX;
use crate::milgraphics::reference::symbology::decorations::{
    crenellated_path, cut_gap_along_path, encirclement_tooth_size, fortified_ring, gap_fits,
    obstacle_ring, ring_is_clockwise, split_at_corners, text_width, topmost_segment_index,
};
use crate::milgraphics::reference::symbology::label_fit::label_gap_px;
use crate::milgraphics::reference::symbology::paint_functions::{
    LABEL_COLOR, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{ENEMY, FONT, line_stroke};
use crate::milgraphics::reference::types::{
    Color, Context, Feature, Fill, Geom, Hatch, Line, P, Paint, Text,
};

const TARGET_LABEL_GAP_PX: f64 = 6.0;

pub fn hatched_fill(color: Color, size_px: f64, line_width_px: f64, cross: bool) -> Fill {
    Fill {
        color: color.with_opacity(0.25),
        pattern: Some(Hatch {
            cross,
            color,
            size_px,
            line_width_px,
        }),
    }
}

fn outlined(feature: &Feature, geometry: Geom, fill: Option<Fill>) -> Vec<Paint> {
    vec![Paint {
        fill,
        ..Paint::stroke(geometry, line_stroke(line_color_of(feature)))
    }]
}

fn outlined_rings(
    feature: &Feature,
    fill: Option<Fill>,
    ring: &dyn Fn(&Line) -> Line,
) -> Vec<Paint> {
    feature
        .geometry
        .as_polygon()
        .map_or_else(Vec::new, |rings| {
            outlined(
                feature,
                Geom::Polygon(rings.iter().map(ring).collect()),
                fill,
            )
        })
}

fn fillable_geometry(geometry: &Geom) -> Geom {
    if matches!(geometry, Geom::Polygon(_) | Geom::MultiPolygon(_)) {
        return geometry.clone();
    }
    let mut closed = geometry.line_work();
    closed.retain(|ring| ring.len() >= 3);
    if closed.is_empty() {
        geometry.clone()
    } else {
        Geom::Polygon(closed)
    }
}

pub fn obstacle_area_paint(
    outward: bool,
    hatched: bool,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let fill = hatched.then(|| hatched_fill(line_color_of(feature), 8.0, 1.0, false));
    outlined_rings(feature, fill, &|ring| {
        obstacle_ring(ring, context.resolution, outward)
    })
}

pub fn zone_of_fire_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    vec![Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)).dashed(&PLANNED_DASH_PX),
    )]
}

pub fn restricted_terrain_paint(dense: bool, feature: &Feature, _context: &Context) -> Vec<Paint> {
    let fill = hatched_fill(line_color_of(feature), 10.0, 1.0, dense);
    outlined(feature, fillable_geometry(&feature.geometry), Some(fill))
}

pub fn fortified_area_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    outlined_rings(feature, None, &|ring| {
        fortified_ring(ring, context.resolution)
    })
}

fn walk_opposite(ring: &[P], segment: usize) -> (Line, usize) {
    let count = ring.len() - 1;
    let middle = count / 2;
    let walk = (0..=count)
        .map(|step| ring[(segment + count - middle + step) % count])
        .collect();
    (walk, middle)
}

pub fn group_or_series_of_targets_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(ring) = feature
        .geometry
        .as_polygon()
        .and_then(|rings| rings.first())
        .filter(|ring| ring.len() >= 2)
    else {
        return Vec::new();
    };
    let top = topmost_segment_index(ring);
    let (walk, middle) = walk_opposite(ring, top);
    let text = feature.designation().trim();
    let scale = scale_of(feature, context);
    let half_gap = (text_width(text, FONT, scale) / 2.0 + label_gap_px(TARGET_LABEL_GAP_PX, scale))
        * context.resolution;
    let gapped = !text.is_empty() && half_gap > 0.0 && gap_fits(ring, top, 0.5, half_gap, true);
    let runs = if gapped {
        let cut = cut_gap_along_path(&walk, middle, 0.5, half_gap);
        let mut around = cut.after;
        around.extend(cut.before.iter().skip(1));
        split_at_corners(&around)
    } else {
        split_at_corners(&walk)
    };
    let stroke = line_stroke(line_color_of(feature));
    runs.into_iter()
        .filter(|run| run.len() > 1)
        .map(|run| Paint::stroke(Geom::LineString(run), stroke.clone()))
        .collect()
}

pub fn encirclement_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let mut lines = feature.geometry.line_work();
    let ring = lines.concat();
    let teeth = encirclement_tooth_size(&ring, context.resolution);
    let side = if ring_is_clockwise(&ring) { 1.0 } else { -1.0 };
    let toothed: Vec<Line> = lines
        .iter()
        .map(|path| crenellated_path(path, teeth.height_map, teeth.base_map, teeth.gap_map, side))
        .collect();
    lines.extend(toothed);
    let mut paints = outlined(feature, Geom::MultiLineString(lines), None);
    let members = feature.geometry.members();
    let marked = members
        .iter()
        .filter(|member| matches!(member, Geom::MultiPoint(_)));
    paints.extend(marked.map(|member| Paint {
        text: Some(Text {
            scale: Some(scale_of(feature, context)),
            ..Text::new(ENEMY, FONT, LABEL_COLOR)
        }),
        ..Paint::new(member.clone())
    }));
    paints
}

pub fn limited_access_area_paint(
    _hatch_is_line_work: bool,
    feature: &Feature,
    _context: &Context,
) -> Vec<Paint> {
    let fill = hatched_fill(line_color_of(feature), 16.0, 2.0, false);
    outlined(feature, fillable_geometry(&feature.geometry), Some(fill))
}

pub fn plain_outline_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    outlined(feature, feature.geometry.clone(), None)
}

pub fn free_fire_area_circular_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    plain_outline_paint(feature, context)
}
