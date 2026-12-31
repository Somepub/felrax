use crate::milgraphics::reference::core::anchors::{frame_from_anchors, to_degrees, to_radians};
use crate::milgraphics::reference::core::geometry::{
    compute_arrowhead_points, create_circular_arc, generate_arc_triangles_with_gap,
    generate_radial_line_strings, translate_coordinates,
};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::{line_of, point_of};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::style::{
    CONTAIN_TIC_COUNT, arc_tic_count, arc_tic_fraction,
};
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options, P};

const OPENING_QUARTER_TURN: f64 = 90.0;
const DEFAULT_LABEL_GAP_DEGREES: f64 = 15.0;
const MAX_LABEL_GAP_DEGREES: f64 = 60.0;
const ARC_STEPS: usize = 100;
const RING_TEETH_HEIGHT: f64 = 0.2;
const RING_TEETH_UPPER: Teeth = (34.0, 151.0, 4, 23.0);
const RING_TEETH_LOWER: Teeth = (229.0, 346.0, 4, 23.0);
const DENY_LABEL_DEGREES: f64 = -35.0;
const DENY_UPPER_SPIKES: Teeth = (-20.0, 168.0, 7, 8.0);
const DENY_LOWER_SPIKES: Teeth = (245.0, 305.0, 2, 20.0);
const AREA_DEFENSE_UPPER_TEETH: Teeth = (30.0, 160.0, 4, 15.0);
const AREA_DEFENSE_LOWER_TEETH: Teeth = (240.0, 340.0, 3, 15.0);
const RETAIN_UPPER_TICS: (f64, f64) = (13.0, 177.0);
const RETAIN_LOWER_TICS: (f64, f64) = (208.0, 347.0);
const RETAIN_TIC_GAP_DEGREES: f64 = 2.0;
const CONTAIN_HEAD_SHARE: f64 = 0.2;

type Teeth = (f64, f64, usize, f64);

#[derive(Clone, Copy)]
struct Ring {
    center: P,
    rotation: f64,
    size: f64,
}

impl Ring {
    fn dropped(base: &Geom, opts: &Options) -> Drawn<Self> {
        Ok(Self {
            center: point_of(base)?,
            rotation: opts.rotation,
            size: opts.size.ok_or(CannotDraw)?,
        })
    }

    fn drawn(base: &Geom) -> Drawn<Self> {
        let coords = line_of(base)?;
        let frame = frame_from_anchors(&coords[..coords.len().min(2)]).ok_or(CannotDraw)?;
        Ok(Self {
            center: frame.center,
            rotation: to_degrees(frame.angle) + OPENING_QUARTER_TURN,
            size: frame.size,
        })
    }

    fn arc(&self, from: f64, to: f64) -> Line {
        create_circular_arc(self.center, self.rotation, self.size, from, to, ARC_STEPS)
    }

    fn arcs_around(&self, label_degrees: f64, gap: f64) -> (Line, Line) {
        (
            self.arc(label_degrees + gap, 175.0),
            self.arc(205.0, 360.0 + label_degrees - gap),
        )
    }

    fn at(&self, radius: f64, degrees: f64) -> P {
        translate_coordinates(self.center, radius, to_radians(self.rotation + degrees))
    }

    fn triangles(&self, teeth: Teeth, height: f64, as_polygon: bool) -> Drawn<Vec<Line>> {
        let (from, to, count, gap) = teeth;
        generate_arc_triangles_with_gap(
            self.center,
            self.size,
            self.rotation,
            from,
            to,
            height,
            count,
            gap,
            as_polygon,
        )
    }

    fn tics(&self, (from, to): (f64, f64)) -> Drawn<Vec<Line>> {
        generate_radial_line_strings(
            self.center,
            self.rotation,
            self.size,
            from,
            to,
            self.size * arc_tic_fraction(),
            arc_tic_count(to - from),
            RETAIN_TIC_GAP_DEGREES,
        )
    }
}

fn label_gap_degrees(opts: &Options) -> f64 {
    opts.label_gap_degrees
        .unwrap_or(DEFAULT_LABEL_GAP_DEGREES)
        .clamp(0.0, MAX_LABEL_GAP_DEGREES)
}

fn head_at_start(arc: &[P], length: f64, degrees: f64) -> Line {
    compute_arrowhead_points(arc[1], arc[0], length, degrees)
}

fn head_at_end(arc: &[P], length: f64, degrees: f64) -> Line {
    let last = arc.len() - 1;
    compute_arrowhead_points(arc[last - 1], arc[last], length, degrees)
}

fn with_parts(outline: Vec<Line>, upper: Vec<Line>, lower: Vec<Line>) -> Geom {
    Geom::Collection([outline, upper, lower].map(Geom::MultiLineString).to_vec())
}

fn deny(ring: &Ring, gap: f64) -> Drawn {
    let (upper, lower) = ring.arcs_around(DENY_LABEL_DEGREES, gap);
    let head = head_at_start(&lower, ring.size / 4.0, 30.0);
    let (left, tip, right) = (head[0], head[1], head[2]);
    let spikes = |teeth| ring.triangles(teeth, -ring.size / 3.0, false);
    Ok(Geom::Collection(vec![
        Geom::MultiLineString(vec![upper, lower]),
        Geom::MultiLineString(spikes(DENY_UPPER_SPIKES)?),
        Geom::MultiLineString(spikes(DENY_LOWER_SPIKES)?),
        Geom::Polygon(vec![vec![tip, left, right, tip]]),
    ]))
}

fn area_defense(ring: &Ring, outline: Vec<Line>) -> Drawn {
    let teeth = |teeth| ring.triangles(teeth, -ring.size / 2.5, true);
    let filled = teeth(AREA_DEFENSE_UPPER_TEETH)?
        .into_iter()
        .chain(teeth(AREA_DEFENSE_LOWER_TEETH)?)
        .map(|triangle| Geom::Polygon(vec![triangle]));
    Ok(Geom::Collection(
        std::iter::once(Geom::MultiLineString(outline))
            .chain(filled)
            .collect(),
    ))
}

fn arc_task(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let ring = Ring::dropped(base, opts)?;
    let gap = label_gap_degrees(opts);
    if name == Name::Deny {
        return deny(&ring, gap);
    }
    let (upper, lower) = ring.arcs_around(0.0, gap);
    let head = ring.size / 4.0;
    let lower_head = head_at_start(&lower, head, 45.0);
    let upper_head = head_at_end(&upper, head, 45.0);
    let reversed_head = head_at_start(&lower, -ring.size / 4.0, 45.0);
    match name {
        Name::Control => Ok(Geom::MultiLineString(vec![
            upper, lower, lower_head, upper_head,
        ])),
        Name::Locate => Ok(Geom::MultiLineString(vec![
            upper, lower, upper_head, lower_head,
        ])),
        Name::Occupy => Ok(Geom::MultiLineString(vec![
            upper,
            lower,
            lower_head,
            reversed_head,
        ])),
        Name::AreaDefense => area_defense(&ring, vec![upper, lower, lower_head, upper_head]),
        Name::Retain => Ok(with_parts(
            vec![upper, lower, lower_head],
            ring.tics(RETAIN_UPPER_TICS)?,
            ring.tics(RETAIN_LOWER_TICS)?,
        )),
        Name::CordonAndSearch | Name::CordonAndKnock | Name::Isolate => {
            let teeth = |teeth| ring.triangles(teeth, ring.size * RING_TEETH_HEIGHT, false);
            Ok(with_parts(
                vec![upper, lower, lower_head],
                teeth(RING_TEETH_UPPER)?,
                teeth(RING_TEETH_LOWER)?,
            ))
        }
        _ => Ok(Geom::MultiLineString(vec![upper, lower, lower_head])),
    }
}

fn contain_tics(ring: &Ring) -> impl Iterator<Item = Line> + '_ {
    let step = 180.0 / (CONTAIN_TIC_COUNT - 1) as f64;
    let inner = ring.size * (1.0 - arc_tic_fraction());
    (0..CONTAIN_TIC_COUNT).map(move |i| {
        let degrees = 90.0 + i as f64 * step;
        let outer = if i == (CONTAIN_TIC_COUNT - 1) / 2 {
            ring.size - (ring.size - inner) / 2.0
        } else {
            ring.size
        };
        vec![ring.at(outer, degrees), ring.at(inner, degrees)]
    })
}

fn contain_arrow(ring: &Ring, tail: P) -> Vec<Line> {
    let shaft = turf::distance(tail, ring.center);
    if shaft.is_nan() || shaft <= 0.0 {
        return Vec::new();
    }
    let length = (ring.size * CONTAIN_HEAD_SHARE).min(shaft * 0.4);
    vec![
        vec![tail, ring.center],
        compute_arrowhead_points(tail, ring.center, length, 30.0),
    ]
}

fn contain(base: &Geom, opts: &Options) -> Drawn {
    let ring = Ring::drawn(base)?;
    let gap = label_gap_degrees(opts);
    let mut lines = vec![ring.arc(90.0, 180.0 - gap), ring.arc(180.0 + gap, 270.0)];
    lines.extend(contain_tics(&ring));
    if let Some(&tail) = line_of(base)?.get(2) {
        lines.extend(contain_arrow(&ring, tail));
    }
    Ok(Geom::MultiLineString(lines))
}

fn is_arc_task(name: Name) -> bool {
    matches!(
        name,
        Name::Control
            | Name::CordonAndSearch
            | Name::CordonAndKnock
            | Name::Locate
            | Name::Deny
            | Name::Isolate
            | Name::Retain
            | Name::Secure
            | Name::Occupy
            | Name::AreaDefense
    )
}

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    if name == Name::Contain {
        return contain(base, opts);
    }
    if is_arc_task(name) {
        return arc_task(name, base, opts);
    }
    let circle = Ring::dropped(base, opts)?.arc(0.0, 360.0);
    Ok(Geom::MultiLineString(vec![circle]))
}

pub fn labels(name: Name, base: &Geom, opts: &Options) -> Drawn {
    if name == Name::Contain {
        let ring = Ring::drawn(base)?;
        return Ok(Geom::Point(ring.at(-ring.size, 0.0)));
    }
    if !is_arc_task(name) {
        return point_of(base).map(Geom::Point);
    }
    let ring = Ring::dropped(base, opts)?;
    let degrees = if name == Name::Deny {
        DENY_LABEL_DEGREES
    } else {
        0.0
    };
    Ok(Geom::Point(ring.at(ring.size, degrees)))
}
