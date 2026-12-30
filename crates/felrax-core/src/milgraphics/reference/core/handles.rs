use crate::milgraphics::reference::core::drawn_anchors::drawn_anchor_frame;
use crate::milgraphics::reference::core::families::{
    carries_width_point_in_base, draws_tip_first, uses_drawn_anchors,
};
use crate::milgraphics::reference::core::mercator::{lon_lat_to_mercator, mercator_to_lon_lat};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::security_operation::security_operation_anchors;
use crate::milgraphics::reference::name::Name::{self, *};
use crate::milgraphics::reference::types::P;

pub const RESERVED_LEAD_PX: f64 = 26.0;

pub fn only_stretches(name: Name) -> bool {
    matches!(
        name,
        BearingLine
            | BearingLineAcoustic
            | BearingLineAcousticAmbiguous
            | BearingLineElectroOpticalIntercept
            | BearingLineElectromagneticWarfare
            | BearingLineElectronic
            | BearingLineJammer
            | BearingLineRadioDirectionFinder
            | BearingLineTorpedo
            | FerryCrossing
            | FortifiedPosition
            | MineCluster
            | NavigationalRhumbLine
            | RaftSite
            | TripWire
    )
}

pub fn can_rotate(name: Name) -> bool {
    !matches!(
        name,
        Airfield | Defeat | Destroy | Interdict | Neutralize | Suppress
    )
}

pub fn can_resize(name: Name) -> bool {
    !matches!(
        name,
        WeaponSensorRangeFanCircular | WeaponSensorRangeFanSector
    )
}

pub fn anchor_vertex(name: Name) -> Option<usize> {
    match name {
        FieldsOfFire
        | FinalProtectiveFireLeft
        | FinalProtectiveFireRight
        | PrincipalDirectionOfFire
        | SecondaryDirectionOfFire
        | SearchArea
        | Capture
        | Seize
        | Evacuate
        | Recover
        | Escort
        | MinimumSafeDistanceZone => Some(0),
        Demonstration | ReliefInPlace => Some(3),
        _ => None,
    }
}

fn pivot_vertex(name: Name, count: usize) -> usize {
    let last = count - 1 - usize::from(carries_width_point_in_base(name) && count >= 3);
    match name {
        Exploitation => 1.min(count - 1),
        Block | TacticalBlock => last,
        _ if draws_tip_first(name) => last,
        _ => 0,
    }
}

pub fn line_anchor(name: Name, line: &[P]) -> P {
    let located = || {
        line.iter()
            .copied()
            .map(mercator_to_lon_lat)
            .collect::<Vec<_>>()
    };
    let middle = |a: P, b: P| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let own = match name {
        Ambush => line.get(1).copied(),
        Cover | Guard | Screen => security_operation_anchors(&located())
            .map(|anchors| lon_lat_to_mercator(turf::midpoint(anchors[1], anchors[2]))),
        NavigationalLine | MineCluster | FortifiedPosition => {
            Some(middle(line[0], line[line.len() - 1]))
        }
        _ if uses_drawn_anchors(name) => {
            drawn_anchor_frame(name, &located()).map(|frame| lon_lat_to_mercator(frame.center))
        }
        _ => None,
    };
    own.unwrap_or_else(|| line[pivot_vertex(name, line.len())])
}

pub fn line_pivot(name: Name, line: &[P]) -> P {
    let own = match name {
        Turn | TacticalTurn => line.get(2),
        Envelopment | Demonstration | ReliefInPlace => line.first(),
        _ => None,
    };
    own.copied().unwrap_or_else(|| line_anchor(name, line))
}

pub fn ring_anchor(ring: &[P]) -> P {
    let bound = |axis: usize, pick: fn(f64, f64) -> f64, start: f64| {
        ring.iter().map(|point| point[axis]).fold(start, pick)
    };
    let middle = [0, 1].map(|axis| {
        (bound(axis, f64::min, f64::INFINITY) + bound(axis, f64::max, f64::NEG_INFINITY)) / 2.0
    });
    let mut closed = ring.to_vec();
    closed.push(ring[0]);
    if turf::boolean_point_in_polygon(middle, &[closed]) {
        return middle;
    }
    let count = ring.len() as f64;
    [0, 1].map(|axis| ring.iter().map(|point| point[axis]).sum::<f64>() / count)
}
