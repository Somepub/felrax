use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::point_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};
use std::f64::consts::PI;

const DEFAULT_MAJOR_AXIS_M: f64 = 2000.0;
const DEFAULT_MINOR_RADIUS_M: f64 = 500.0;
const ELLIPSE_STEPS: usize = 72;
const RADAR_LABEL_FRACTION: f64 = 0.5;
const RADAR_DEFAULT_START_SHARE: f64 = 0.4;
const RADAR_DEFAULT_SIZE_M: f64 = 1000.0;
const SECTOR_HALF_ARC_DEG: f64 = 45.0;

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let center = point_of(base)?;
    Ok(match name {
        Name::RadarSearchDoctrine => radar_graphics(center, opts),
        _ => Geom::Polygon(vec![ellipse(center, opts)]),
    })
}

pub fn labels(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let center = point_of(base)?;
    Ok(Geom::Point(match name {
        Name::RadarSearchDoctrine => radar_label_anchor(center, &radar_frame(opts)),
        _ => center,
    }))
}

fn along(from: P, meters: f64, bearing: f64) -> P {
    if meters == 0.0 || !meters.is_finite() {
        from
    } else if meters > 0.0 {
        turf::destination(from, meters, bearing)
    } else {
        turf::destination(from, -meters, bearing + 180.0)
    }
}

fn ellipse(center: P, opts: &Options) -> Line {
    let stated = |value: Option<f64>, fallback| value.filter(|&v| v > 0.0).unwrap_or(fallback);
    let major = stated(opts.length, DEFAULT_MAJOR_AXIS_M) / 2.0;
    let minor = stated(opts.radius, DEFAULT_MINOR_RADIUS_M);
    let attitude = 90.0 - opts.rotation;
    let mut ring: Line = (0..ELLIPSE_STEPS)
        .map(|i| {
            let t = (i as f64 / ELLIPSE_STEPS as f64) * 2.0 * PI;
            let on_axis = along(center, major * t.cos(), attitude);
            along(on_axis, minor * t.sin(), attitude + 90.0)
        })
        .collect();
    ring.push(ring[0]);
    ring
}

struct RadarFrame {
    start: f64,
    stop: f64,
    axis: f64,
    left: f64,
    right: f64,
}

fn normalized(degrees: f64) -> f64 {
    ((degrees % 360.0) + 360.0) % 360.0
}

fn radar_frame(opts: &Options) -> RadarFrame {
    let axis = normalized(90.0 - opts.rotation);
    let half =
        normalized(normalized(axis + SECTOR_HALF_ARC_DEG) - normalized(axis - SECTOR_HALF_ARC_DEG))
            / 2.0;
    let stop = opts
        .stop_range
        .or(opts.size)
        .unwrap_or(RADAR_DEFAULT_SIZE_M)
        .max(1.0);
    let start = opts
        .start_range
        .unwrap_or(stop * RADAR_DEFAULT_START_SHARE)
        .min(stop)
        .max(0.0);
    RadarFrame {
        start,
        stop,
        axis,
        left: normalized(axis - half),
        right: normalized(axis + half),
    }
}

fn radar_label_anchor(center: P, frame: &RadarFrame) -> P {
    let reach = frame.start + (frame.stop - frame.start) * RADAR_LABEL_FRACTION;
    along(center, reach, frame.axis)
}

fn radar_graphics(center: P, opts: &Options) -> Geom {
    let frame = radar_frame(opts);
    let sweep = normalized(frame.right - frame.left);
    let steps = (sweep / 3.0).ceil().max(8.0) as usize;
    let at = |radius: f64, t: f64| along(center, radius, frame.left + sweep * t);
    let share = |i: usize| i as f64 / steps as f64;
    let mut ring: Line = (0..=steps).map(|i| at(frame.stop, share(i))).collect();
    ring.extend((0..=steps).map(|i| at(frame.start, 1.0 - share(i))));
    ring.push(ring[0]);
    Geom::Collection(vec![
        Geom::Polygon(vec![ring]),
        Geom::Point(radar_label_anchor(center, &frame)),
    ])
}
