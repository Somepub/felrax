use crate::milgraphics::reference::core::geometry::create_circular_arc;
use crate::milgraphics::reference::graphics::base::point_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P, RangeBand};

const DEFAULT_RADIUS_M: f64 = 1000.0;
const SECTOR_HALF_ARC_DEFAULT_DEG: f64 = 45.0;
const ARC_STEPS: usize = 60;
const ARROW_TIP_OFFSET_FRACTION: f64 = 0.20;
const ARROW_HEAD_LENGTH_FRACTION: f64 = 0.06;
const ARROW_HEAD_HALF_DEG: f64 = 25.0;

struct Sector {
    center_azimuth: f64,
    left_azimuth: f64,
    right_azimuth: f64,
}

fn range_of(opts: &Options) -> f64 {
    opts.size.unwrap_or(DEFAULT_RADIUS_M)
}

fn norm_azimuth(degrees: f64) -> f64 {
    ((degrees % 360.0) + 360.0) % 360.0
}

fn sector_of(opts: &Options) -> Sector {
    let center_azimuth = norm_azimuth(90.0 - opts.rotation);
    Sector {
        center_azimuth,
        left_azimuth: norm_azimuth(center_azimuth - SECTOR_HALF_ARC_DEFAULT_DEG),
        right_azimuth: norm_azimuth(center_azimuth + SECTOR_HALF_ARC_DEFAULT_DEG),
    }
}

fn point_at_azimuth(center: P, azimuth: f64, meters: f64) -> P {
    create_circular_arc(center, 90.0 - azimuth, meters, 0.0, 0.0, 1)[0]
}

fn arc_at_azimuth_range(center: P, left: f64, right: f64, meters: f64) -> Line {
    let end = if right < left { right + 360.0 } else { right };
    let sweep = end - left;
    (0..=ARC_STEPS)
        .map(|i| {
            let azimuth = left + (sweep * i as f64) / ARC_STEPS as f64;
            point_at_azimuth(center, azimuth, meters)
        })
        .collect()
}

fn sector_lines(center: P, range: f64, sector: &Sector) -> Vec<Line> {
    let tip = point_at_azimuth(
        center,
        sector.center_azimuth,
        range * (1.0 + ARROW_TIP_OFFSET_FRACTION),
    );
    let head = range * ARROW_HEAD_LENGTH_FRACTION;
    let back = (sector.center_azimuth + 180.0) % 360.0;
    let (left, right) = (sector.left_azimuth, sector.right_azimuth);
    vec![
        arc_at_azimuth_range(center, left, right, range),
        vec![center, point_at_azimuth(center, left, range)],
        vec![center, point_at_azimuth(center, right, range)],
        vec![center, tip],
        vec![tip, point_at_azimuth(tip, back - ARROW_HEAD_HALF_DEG, head)],
        vec![tip, point_at_azimuth(tip, back + ARROW_HEAD_HALF_DEG, head)],
    ]
}

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let center = point_of(base)?;
    let range = range_of(opts);
    Ok(Geom::MultiLineString(
        if name == Name::WeaponSensorRangeFanSector {
            sector_lines(center, range, &sector_of(opts))
        } else {
            vec![create_circular_arc(
                center,
                0.0,
                range,
                0.0,
                360.0,
                ARC_STEPS * 2,
            )]
        },
    ))
}

pub fn labels(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let center = point_of(base)?;
    let range = range_of(opts);
    let sector = sector_of(opts);
    let mut points = vec![
        center,
        point_at_azimuth(center, sector.center_azimuth, range / 2.0),
    ];
    if name == Name::WeaponSensorRangeFanSector {
        points.push(point_at_azimuth(center, sector.left_azimuth, range));
        points.push(point_at_azimuth(center, sector.right_azimuth, range));
    }
    Ok(Geom::MultiPoint(points))
}

pub fn resolve_range_fan_bands(name: Name, opts: &Options) -> Vec<RangeBand> {
    let sector = (name == Name::WeaponSensorRangeFanSector).then(|| sector_of(opts));
    vec![RangeBand {
        range: range_of(opts),
        label: None,
        altitude: None,
        left_azimuth: sector.as_ref().map(|sector| sector.left_azimuth),
        right_azimuth: sector.as_ref().map(|sector| sector.right_azimuth),
    }]
}
