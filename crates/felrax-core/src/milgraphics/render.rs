use crate::milgraphics::reference::core::axis_width::ends_with_width_point;
use crate::milgraphics::reference::core::families::{
    is_movement_graphic, is_rectangular, states_width,
};
use crate::milgraphics::reference::core::mercator::{
    ground_length, latitude_from_mercator_y, mercator_to_lon_lat, projected_length,
};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::engine;
use crate::milgraphics::reference::name::{BaseKind, Name};
use crate::milgraphics::reference::types::{
    Align, Baseline, Cap, Circle, Color, Context, Fill, Geom, Line, P, Paint, Props, Stroke, Text,
};
use crate::milgraphics::vector::{REFERENCE_FONT_SIZE_PX, REFERENCE_LINE_WIDTH_PX};
use crate::milgraphics::{
    BBox, CodeIdentity, Cp, MilGraphicOptions, VectorContour, VectorFillRule, VectorFontStyle,
    VectorHatch, VectorLabel, VectorLineCap, VectorLineJoin, VectorMilGraphic, VectorPaint,
    VectorPath, VectorRgba, VectorTextAnchor, VectorTextBaseline, VectorTextOutline,
    VectorTextStyle,
};
use std::f64::consts::TAU;

pub(super) const DEFAULT_RADIUS: f64 = 30_600.0;
const RUNAWAY_SPANS: f64 = 3.0;
const MAX_DRAWN_SPAN_PX: f64 = 32_768.0;
const NOMINAL_SPAN_PX: f64 = REFERENCE_FONT_SIZE_PX / 0.06;
const MIN_HATCH_PX: f64 = 3.0;
const CIRCLE_SEGMENTS: usize = 48;
const CONTAMINATION: Color = Color::rgb(0xFF, 0xEB, 0);

struct Placed {
    base: Geom,
    props: Props,
}

pub(crate) fn instantiate(
    name: Name,
    points: &[Cp],
    options: &MilGraphicOptions,
    resolution: Option<f64>,
) -> Option<(VectorMilGraphic, BBox)> {
    let mut placed = place(name, points)?;
    placed.props.designation = options.label.clone().filter(|label| !label.is_empty());
    placed.props.identity = options.identity.map(CodeIdentity::color);
    placed.props.hostile = options.identity.is_some_and(CodeIdentity::is_hostile);
    placed.props.planned = options.planned;
    placed.props.direction = options.direction;
    placed.props.echelon = options.echelon;
    placed.props.width = options
        .width
        .filter(|width| is_usable(width) && states_width(name));
    let drawing_resolution = settled(
        name,
        &placed,
        points,
        options.drawing_resolution.unwrap_or_default(),
    )?;
    let resolution = resolution
        .filter(is_usable)
        .or_else(|| nominal_resolution(name, &placed, points))?;
    let (painted, mut paints) = engine::render_built(
        name,
        &placed.base,
        &placed.props,
        drawing_resolution,
        &Context {
            resolution,
            arrowhead_resolution: drawing_resolution,
        },
    )?;
    if is_movement_graphic(name) {
        drop_runaway_vertices(points, resolution, &mut paints);
    }
    let mut writer = Writer::new(options, resolution);
    if name.base_kind() != BaseKind::Line || is_rectangular(name) {
        writer.user_fill(options, painted.graphic.ring.as_ref(), &paints);
    }
    paints.iter().for_each(|paint| writer.paint(paint));
    let mut bounds = writer.bounds;
    if writer.graphic.paint_order.is_empty() || bounds.is_empty() {
        return None;
    }
    bounds.pad(bounds.width().hypot(bounds.height()) * 0.01);
    Some((writer.graphic, bounds))
}

fn is_usable(resolution: &f64) -> bool {
    resolution.is_finite() && *resolution > 0.0
}

fn settled(name: Name, placed: &Placed, points: &[Cp], drawn: f64) -> Option<f64> {
    Some(drawn)
        .filter(is_usable)
        .and_then(|drawn| within_drawn_span(drawn, points))
        .or_else(|| nominal_resolution(name, placed, points))
}

pub(super) fn drawn_width(name: Name, points: &[Cp]) -> Option<f64> {
    if !states_width(name) {
        return None;
    }
    let placed = place(name, points)?;
    [None, Some(1.0)].into_iter().find_map(|resolution| {
        engine::build(name, &placed.base, &placed.props, resolution)?
            .props
            .width
    })
}

fn drop_runaway_vertices(points: &[Cp], resolution: f64, paints: &mut [Paint]) {
    let mut near = BBox::empty();
    points
        .iter()
        .for_each(|point| near.expand(point.x, -point.y));
    near.pad(RUNAWAY_SPANS * near.width().max(near.height()).max(resolution * 100.0));
    let keep = |line: &mut Line| {
        line.retain(|&[x, y]| x >= near.x1() && x <= near.x2() && y >= near.y1() && y <= near.y2());
    };
    for paint in paints {
        match &mut paint.geometry {
            Geom::LineString(line) => keep(line),
            Geom::MultiLineString(lines) | Geom::Polygon(lines) => lines.iter_mut().for_each(keep),
            _ => {}
        }
    }
}

fn place(name: Name, points: &[Cp]) -> Option<Placed> {
    if points
        .iter()
        .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return None;
    }
    let mut projected: Line = Vec::with_capacity(points.len());
    for point in points {
        let position = [point.x, -point.y];
        if projected.last() != Some(&position) {
            projected.push(position);
        }
    }
    let geographic = |line: &[P]| {
        line.iter()
            .copied()
            .map(mercator_to_lon_lat)
            .collect::<Line>()
    };
    let ring = |line: &Line| {
        let mut ring = line.clone();
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() < 3 {
            return None;
        }
        ring.push(ring[0]);
        Some(Geom::Polygon(vec![geographic(&ring)]))
    };
    let mut props = Props::default();
    let base = match name.base_kind() {
        BaseKind::Point => {
            let center = *projected.first()?;
            let ranges = match projected[1..] {
                [near, far] if name == Name::RadarSearchDoctrine => {
                    let reach =
                        |to| turf::distance(mercator_to_lon_lat(center), mercator_to_lon_lat(to));
                    Some((reach(near), reach(far)))
                }
                [_, _, ..] => return None,
                _ => None,
            };
            if let Some((near, far)) = ranges {
                props.start_range = Some(near.min(far));
                props.stop_range = Some(near.max(far));
            }
            props.radius = Some(DEFAULT_RADIUS);
            if let Some(edge) = projected.get(1) {
                let (dx, dy) = (edge[0] - center[0], edge[1] - center[1]);
                props.radius = Some(ground_length(
                    dx.hypot(dy),
                    latitude_from_mercator_y(center[1]),
                ));
                props.rotation = Some(dy.atan2(dx).to_degrees()).filter(|bearing| *bearing != 0.0);
            }
            Geom::Point(mercator_to_lon_lat(center))
        }
        BaseKind::Polygon => ring(&projected)?,
        BaseKind::Line if is_rectangular(name) && projected.len() > 2 => ring(&projected)?,
        BaseKind::Line => {
            if projected.len() < 2 || (projected.len() == 2 && saved_as_circle(name)) {
                return None;
            }
            let mut line = geographic(&projected);
            if name == Name::FrontalAttack && line.len() != 3 && !ends_with_width_point(name, &line)
            {
                return None;
            }
            if name == Name::Contain && has_no_arrow(&line) {
                line.truncate(2);
            }
            Geom::LineString(line)
        }
    };
    Some(Placed { base, props })
}

pub(super) fn has_no_arrow(opening: &[P]) -> bool {
    let &[first, second, tail, ..] = opening else {
        return false;
    };
    turf::distance(turf::midpoint(first, second), tail) <= turf::distance(first, second) * 1e-3
}

pub(super) fn saved_as_circle(name: Name) -> bool {
    matches!(
        name,
        Name::Ambush | Name::Contain | Name::Cover | Name::Guard | Name::Pursuit | Name::Screen
    )
}

fn control_span(points: &[Cp]) -> f64 {
    let mut controls = BBox::empty();
    points
        .iter()
        .for_each(|point| controls.expand(point.x, point.y));
    controls.width().hypot(controls.height())
}

fn within_drawn_span(resolution: f64, points: &[Cp]) -> Option<f64> {
    let span = control_span(points);
    (span.is_finite() && span > 0.0).then(|| resolution.clamp(span / MAX_DRAWN_SPAN_PX, span))
}

fn nominal_resolution(name: Name, placed: &Placed, points: &[Cp]) -> Option<f64> {
    let mut span = control_span(points);
    if let (Some(radius), Some(center)) = (placed.props.radius, placed.base.as_point()) {
        span = span.max(projected_length(radius, center[1]) * 2.0 * std::f64::consts::SQRT_2);
    }
    if !span.is_finite() || span <= 0.0 {
        return None;
    }
    let first = span / NOMINAL_SPAN_PX;
    let mut drawn = BBox::empty();
    for paint in engine::render(name, &placed.base, &placed.props, first)? {
        paint.geometry.each(&mut |[x, y]| drawn.expand(x, y));
    }
    let span = drawn.width().hypot(drawn.height());
    Some(if span.is_finite() && span > 0.0 {
        span / NOMINAL_SPAN_PX
    } else {
        first
    })
}

struct Writer {
    graphic: VectorMilGraphic,
    bounds: BBox,
    line_color: Option<VectorRgba>,
    resolution: f64,
}

impl Writer {
    fn new(options: &MilGraphicOptions, resolution: f64) -> Self {
        Self {
            graphic: VectorMilGraphic::default(),
            bounds: BBox::empty(),
            line_color: parse_color(&options.stroke),
            resolution,
        }
    }

    fn user_fill(&mut self, options: &MilGraphicOptions, ring: Option<&Line>, paints: &[Paint]) {
        let filled = paints.iter().any(|paint| {
            paint
                .fill
                .is_some_and(|fill| fill.pattern.is_some() || fill.color.a < 1.0)
        });
        let (Some(mut color), Some(ring), false) = (parse_color(&options.fill), ring, filled)
        else {
            return;
        };
        color.a = (options.fill_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        let contours = vec![contour(ring, true)];
        self.push_path(VectorPath {
            fill: Some(color),
            ..path(contours)
        });
    }

    fn colored(&self, color: Color) -> VectorRgba {
        let own = rgba(color);
        match self.line_color {
            Some(line)
                if color.with_opacity(1.0) != Color::WHITE
                    && color.with_opacity(1.0) != CONTAMINATION =>
            {
                VectorRgba {
                    a: (f64::from(line.a) * color.a.clamp(0.0, 1.0)).round() as u8,
                    ..line
                }
            }
            _ => own,
        }
    }

    fn paint(&mut self, paint: &Paint) {
        let polygons: Vec<&[Line]> = match &paint.geometry {
            Geom::Polygon(rings) => vec![rings],
            Geom::MultiPolygon(polygons) => polygons.iter().map(Vec::as_slice).collect(),
            _ => Vec::new(),
        };
        for rings in polygons {
            let contours = rings.iter().map(|ring| contour(ring, true)).collect();
            self.marks(contours, paint.fill.as_ref(), paint.stroke.as_ref());
        }
        let lines: &[Line] = match &paint.geometry {
            Geom::LineString(line) => std::slice::from_ref(line),
            Geom::MultiLineString(lines) => lines,
            _ => &[],
        };
        for line in lines {
            self.marks(vec![contour(line, false)], None, paint.stroke.as_ref());
        }
        if let Some(circle) = &paint.circle {
            for center in anchors(&paint.geometry) {
                self.circle(center, circle);
            }
        }
        if let Some(text) = &paint.text {
            let positions = match &paint.geometry {
                Geom::LineString(line) => line.first().copied().into_iter().collect(),
                other => anchors(other),
            };
            for position in positions {
                self.label(position, text);
            }
        }
    }

    fn circle(&mut self, [x, y]: P, circle: &Circle) {
        let radius = circle.radius_px * self.resolution;
        let ring: Line = (0..CIRCLE_SEGMENTS)
            .map(|index| {
                let (sin, cos) = (TAU * index as f64 / CIRCLE_SEGMENTS as f64).sin_cos();
                [x + radius * cos, y + radius * sin]
            })
            .collect();
        self.marks(
            vec![contour(&ring, true)],
            circle.fill.as_ref(),
            circle.stroke.as_ref(),
        );
    }

    fn marks(
        &mut self,
        contours: Vec<VectorContour>,
        fill: Option<&Fill>,
        stroke: Option<&Stroke>,
    ) {
        let contours: Vec<_> = contours
            .into_iter()
            .filter(|contour| contour.points.len() > 1)
            .collect();
        if contours.is_empty() || (fill.is_none() && stroke.is_none()) {
            return;
        }
        let mut drawn = path(contours);
        if let Some(fill) = fill {
            match fill.pattern {
                Some(pattern) => {
                    drawn.hatch = true;
                    drawn.hatch_style = Some(VectorHatch {
                        color: self.colored(pattern.color),
                        size: pattern.size_px.max(MIN_HATCH_PX),
                        width: pattern.line_width_px,
                        cross: pattern.cross,
                    });
                }
                None => drawn.fill = Some(self.colored(fill.color)),
            }
        }
        if let Some(stroke) = stroke {
            drawn.stroke = Some(self.colored(stroke.color));
            drawn.stroke_width_ratio = stroke.width_px / REFERENCE_LINE_WIDTH_PX;
            drawn.fixed_width = stroke.width_px != REFERENCE_LINE_WIDTH_PX;
            drawn.dasharray = stroke
                .dash_px
                .as_ref()
                .filter(|dash| !dash.is_empty() && stroke.width_px > 0.0)
                .map(|dash| dash.iter().map(|value| value / stroke.width_px).collect());
            drawn.line_cap = match stroke.cap {
                Some(Cap::Butt) => VectorLineCap::Butt,
                None => VectorLineCap::Round,
            };
        }
        self.push_path(drawn);
    }

    fn push_path(&mut self, path: VectorPath) {
        for (x, y) in path.contours.iter().flat_map(|contour| &contour.points) {
            self.bounds.expand(*x, *y);
        }
        self.graphic
            .paint_order
            .push(VectorPaint::Path(self.graphic.paths.len()));
        self.graphic.paths.push(path);
    }

    fn label(&mut self, [x, y]: P, text: &Text) {
        if text.text.trim().is_empty() || !x.is_finite() || !y.is_finite() {
            return;
        }
        self.bounds.expand(x, -y);
        self.graphic
            .paint_order
            .push(VectorPaint::Label(self.graphic.labels.len()));
        self.graphic.labels.push(VectorLabel {
            position: (x, -y),
            text: text.text.to_string(),
            color: rgba(text.fill),
            size_ratio: text.font.px * text.scale.unwrap_or(1.0) / REFERENCE_FONT_SIZE_PX,
            offset: (
                text.offset_x_px.unwrap_or(0.0) as f32,
                text.offset_y_px.unwrap_or(0.0) as f32,
            ),
            rotation: text.rotation.unwrap_or(0.0) as f32,
            anchor: match text.align {
                Some(Align::Left) => VectorTextAnchor::Start,
                Some(Align::Right) => VectorTextAnchor::End,
                Some(Align::Center) | None => VectorTextAnchor::Middle,
            },
            baseline: match text.baseline {
                Some(Baseline::Top) => VectorTextBaseline::Hanging,
                Some(Baseline::Bottom | Baseline::Alphabetic) => VectorTextBaseline::Alphabetic,
                Some(Baseline::Middle) | None => VectorTextBaseline::Central,
            },
            style: VectorTextStyle {
                family: "sans-serif".into(),
                weight: if text.font.bold { 700 } else { 400 },
                style: VectorFontStyle::Normal,
            },
            outline: text.halo.map(|halo| VectorTextOutline {
                color: rgba(halo.color),
                width_ratio: halo.width_px / REFERENCE_FONT_SIZE_PX,
                behind_fill: true,
            }),
        });
    }
}

fn anchors(geometry: &Geom) -> Vec<P> {
    match geometry {
        Geom::Point(point) => vec![*point],
        Geom::MultiPoint(points) => points.clone(),
        _ => Vec::new(),
    }
}

fn contour(line: &[P], closed: bool) -> VectorContour {
    let mut points: Vec<_> = line.iter().map(|&[x, y]| (x, -y)).collect();
    if closed && points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    VectorContour { points, closed }
}

fn path(contours: Vec<VectorContour>) -> VectorPath {
    VectorPath {
        contours,
        fill: None,
        fill_rule: VectorFillRule::EvenOdd,
        stroke: None,
        line_cap: VectorLineCap::Round,
        line_join: VectorLineJoin::Round,
        stroke_width_ratio: 1.0,
        fixed_width: false,
        dasharray: None,
        hatch: false,
        hatch_style: None,
    }
}

fn rgba(color: Color) -> VectorRgba {
    VectorRgba {
        r: color.r,
        g: color.g,
        b: color.b,
        a: (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    }
}

pub(crate) fn parse_color(value: &str) -> Option<VectorRgba> {
    let value = value.trim();
    let named = match value.to_ascii_lowercase().as_str() {
        "black" => Some("#000000"),
        "white" => Some("#ffffff"),
        _ => None,
    };
    let value = named.unwrap_or(value);
    if let Some(channels) = value
        .strip_prefix("rgba(")
        .or_else(|| value.strip_prefix("rgb("))
        .and_then(|value| value.strip_suffix(')'))
    {
        let parts: Vec<_> = channels.split(',').map(str::trim).collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let channel = |index: usize| parts[index].parse::<u8>().ok();
        let alpha = if parts.len() == 4 {
            let alpha = parts[3].parse::<f64>().ok()?;
            if !alpha.is_finite() {
                return None;
            }
            (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            255
        };
        return Some(VectorRgba {
            r: channel(0)?,
            g: channel(1)?,
            b: channel(2)?,
            a: alpha,
        });
    }
    let value = value.strip_prefix('#')?;
    if !value.is_ascii() {
        return None;
    }
    let (r, g, b, a) = match value.len() {
        6 => (
            u8::from_str_radix(&value[0..2], 16).ok()?,
            u8::from_str_radix(&value[2..4], 16).ok()?,
            u8::from_str_radix(&value[4..6], 16).ok()?,
            255,
        ),
        8 => (
            u8::from_str_radix(&value[0..2], 16).ok()?,
            u8::from_str_radix(&value[2..4], 16).ok()?,
            u8::from_str_radix(&value[4..6], 16).ok()?,
            u8::from_str_radix(&value[6..8], 16).ok()?,
        ),
        _ => return None,
    };
    Some(VectorRgba { r, g, b, a })
}

#[cfg(test)]
mod tests {
    use crate::milgraphics::VectorRgba;
    use crate::milgraphics::render::parse_color;

    #[test]
    fn reference_colors_keep_alpha() {
        assert_eq!(
            parse_color("rgba(85, 119, 136, 0.25)"),
            Some(VectorRgba {
                r: 85,
                g: 119,
                b: 136,
                a: 64
            })
        );
        assert_eq!(parse_color("white").unwrap().a, 255);
        assert!(parse_color("rgba(1,2,3,NaN)").is_none());
        assert!(parse_color("#ééé").is_none());
    }
}
