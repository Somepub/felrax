use crate::milgraphics::placement::RECTANGLE_HALF_WIDTH_PX;
use crate::milgraphics::reference::core::amplifiers::{
    hatched_when_planned, planned_dash, takes_identity_color,
};
use crate::milgraphics::reference::core::axis_width::{
    axis_of, generator_order, half_width_from_base,
};
use crate::milgraphics::reference::core::drawn_anchors::{drawn_anchor_frame, drawn_anchors};
use crate::milgraphics::reference::core::drawn_base::normalize_drawn_base;
use crate::milgraphics::reference::core::families::{
    arrowhead_px, axis_and_width, carries_width_point_in_base, decoration_px, drawn_size_px,
    is_corridor, is_movement_graphic, is_range_fan, is_rectangular, shaped_by_width,
    uses_drawn_anchors,
};
use crate::milgraphics::reference::core::js::{hypot, round};
use crate::milgraphics::reference::core::mercator::{ground_length, lon_lat_to_mercator};
use crate::milgraphics::reference::graphics::range_fan::resolve_range_fan_bands;
use crate::milgraphics::reference::name::{BaseKind, Name};
use crate::milgraphics::reference::registry;
use crate::milgraphics::reference::symbology::area_paints::hatched_fill;
use crate::milgraphics::reference::symbology::dash_fit::with_fitted_dashes;
use crate::milgraphics::reference::symbology::decorations::{lerp, topmost_segment_index};
use crate::milgraphics::reference::symbology::paint_functions::{
    with_legible_text, with_unobscured_names,
};
use crate::milgraphics::reference::types::{
    Bounds, Context, Feature, Geom, Line, Options, Paint, Props,
};
use std::f64::consts::PI;

const DEFAULT_SIZE_FRACTION: f64 = 1.0 / 20.0;
pub const RECTANGLE_LENGTH_SHARE: f64 = 0.25;
const DEFAULT_OFFSET_PX: f64 = 20.0;
pub const RADAR_START_SHARE: f64 = 0.4;

#[derive(Debug, Clone, PartialEq)]
pub struct Painted {
    pub props: Props,
    pub graphic: Feature,
    pub label: Option<Feature>,
}

pub fn base_length_meters(geometry: &Geom) -> f64 {
    const METERS_PER_DEGREE: f64 = 111_319.0;
    geometry
        .positions()
        .windows(2)
        .map(|pair| {
            let ([x1, y1], [x2, y2]) = (pair[0], pair[1]);
            let dx = (x2 - x1) * ((((y1 + y2) / 2.0) * PI) / 180.0).cos();
            hypot(dx, y2 - y1) * METERS_PER_DEGREE
        })
        .sum()
}

fn first_latitude(geometry: &Geom) -> f64 {
    let mut found = None;
    geometry.each(&mut |[_, latitude]| {
        found.get_or_insert(latitude);
    });
    found.unwrap_or(0.0)
}

fn with_size_defaults(name: Name, base: &Geom, own: &Props, resolution: Option<f64>) -> Props {
    let mut props = Props::default();
    let meters = resolution.map_or_else(
        || base_length_meters(base) * DEFAULT_SIZE_FRACTION,
        |resolution| resolution * DEFAULT_OFFSET_PX,
    );
    if meters <= 0.0 {
        return props;
    }
    if is_rectangular(name) && own.width.is_none() {
        let half = resolution.map_or_else(
            || base_length_meters(base) * RECTANGLE_LENGTH_SHARE,
            |resolution| RECTANGLE_HALF_WIDTH_PX * resolution,
        );
        props.width = Some(round(half * 2.0));
        return props;
    }
    let stated = own.radius.filter(|&radius| radius > 0.0);
    if name == Name::RadarSearchDoctrine
        && let Some(outer) = stated
    {
        props.start_range = Some(outer * RADAR_START_SHARE);
        props.stop_range = Some(outer);
        return props;
    }
    let half_width = stated.unwrap_or(meters);
    if let Some((length, width)) = axis_and_width(name, half_width) {
        props.length = Some(length);
        props.width = Some(width);
        return props;
    }
    if shaped_by_width(name) && name != Name::MinimumSafeDistanceMultipleStrike {
        props.width = Some(half_width * 2.0);
    }
    if own.radius.is_none()
        && let Some(resolution) = resolution
    {
        props.decoration_size = Some(
            decoration_px(name)
                .or(drawn_size_px(name))
                .map_or(meters, |px| px * resolution),
        );
    }
    props
}

fn merged_props(name: Name, base: &Geom, own: &Props, resolution: Option<f64>) -> Props {
    let mut props = with_size_defaults(name, base, own, resolution);
    if has_label_painter(name) {
        props.label_gap_degrees = Some(0.0);
    }
    if own.decoration_size.is_none()
        && let (Some(px), Some(resolution)) = (arrowhead_px(name), resolution)
    {
        props.decoration_size = Some(px * resolution);
    }
    if matches!(name, Name::Turn | Name::TacticalTurn) {
        props.label_gap = Some(0.0);
    }
    props.designation = own.designation.clone();
    props.identity = own.identity;
    props.planned = own.planned;
    props.direction = own.direction;
    props.echelon = own.echelon;
    props.hostile = own.hostile && takes_identity_color(name);
    props.width = own.width.or(props.width);
    props.length = own.length.or(props.length);
    props.radius = own.radius;
    props.rotation = own.rotation;
    props.mirrored = own.mirrored;
    props.decoration_size = own.decoration_size.or(props.decoration_size);
    props.start_range = own.start_range.or(props.start_range);
    props.stop_range = own.stop_range.or(props.stop_range);
    if let (Some(px), Some(resolution)) = (decoration_px(name), resolution) {
        let stamped = own.radius.filter(|_| !is_movement_graphic(name));
        props.radius = own.decoration_size.or(stamped).or(Some(px * resolution));
    }
    if uses_drawn_anchors(name)
        && let Some(frame) = base
            .as_line()
            .and_then(|coords| drawn_anchor_frame(name, coords))
    {
        props.radius = Some(frame.size);
        props.rotation = Some(frame.rotation);
        props.bend = frame.bend.or(props.bend);
    }
    props
}

pub fn has_label_painter(name: Name) -> bool {
    use crate::milgraphics::reference::name::Name::*;
    !matches!(
        name,
        PhaseLine
            | ObstacleLine
            | AntiTankWall
            | Capture
            | Seize
            | FollowAndAssume
            | FollowAndSupport
            | Escort
            | Demonstration
            | Evacuate
            | Recover
            | DecisionLine
            | MobilityCorridor
            | MinimumSafeDistanceZone
            | MinimumSafeDistanceMultipleStrike
            | ObstacleBypassEasy
            | ObstacleBypassDifficult
            | ObstacleBypassImpossible
            | Mineline
            | MinefieldStaticDepiction
            | MineCluster
            | TripWire
            | RaftSite
            | FortifiedPosition
            | ProbableLineOfDeployment
            | BattlefieldHandoverLine
            | BridgeheadLine
            | CommonSensorBoundary
            | DelayLine
            | FinalCoordinationLine
            | FireSupportCoordinationLine
            | ForwardEdgeOfBattleArea
            | IdentificationFriendOrFoeOff
            | IdentificationFriendOrFoeOn
            | IntelligenceCoordinationLine
            | LimitOfAdvance
            | LineOfDeparture
            | LineOfDepartureOrLineOfContact
            | ReleaseLine
            | LightLine
            | LineGeneric
            | HandoverLine
            | NamedAreaOfInterestLine
            | HoldingLine
            | NoFireLine
            | BattlefieldCoordinationLine
            | RestrictiveFireLine
            | WireUnspecified
            | WireSingleFence
            | WireDoubleFence
            | WireDoubleApronFence
            | WireLowWireFence
            | WireHighWireFence
            | WireSingleConcertina
            | WireDoubleStrandConcertina
            | WireTripleStrandConcertina
            | AntiTankDitchUnderConstruction
            | AntiTankDitchCompleted
            | AntiTankDitchReinforcedWithMines
            | FortifiedLine
            | DirectionOfMainAttack
            | DirectionOfSupportingAttack
            | AviationDirectionOfAttack
            | DirectionOfMainAttackFeint
            | Route
            | MainSupplyRoute
            | AlternateSupplyRoute
            | TacticalBlock
            | Penetration
            | Block
            | Bypass
            | Canalize
            | Breach
            | Clear
            | TacticalDisrupt
            | Disrupt
            | Infiltration
            | ExplosivesPlannedStateOfReadiness
            | ExplosivesStateOfReadiness1Safe
            | ExplosivesStateOfReadiness2ArmedButPassable
            | RoadblockCompleteExecuted
            | ActiveManeuverArea
            | CuedAcquisitionDoctrine
            | RadarSearchDoctrine
            | MovingConvoy
            | HaltedConvoy
            | SearchArea
            | NavigationalLine
            | CoordinatedFireLine
            | EngineerWorkLine
            | MunitionFlightPath
            | ForwardLineOfOwnTroops
            | LineOfContact
            | FieldsOfFire
            | FinalProtectiveFireLeft
            | FinalProtectiveFireRight
            | PrincipalDirectionOfFire
            | SecondaryDirectionOfFire
            | PassageLane
            | SafeLaneOrGap
            | OverheadWire
            | TacticalFix
            | Fix
            | FerryCrossing
            | AttackByFire
            | SupportByFire
            | Exploitation
            | Abatis
            | ReliefInPlace
            | Contain
            | Exfiltrate
            | BearingLine
            | BearingLineElectronic
            | BearingLineElectromagneticWarfare
            | BearingLineAcoustic
            | BearingLineAcousticAmbiguous
            | BearingLineTorpedo
            | BearingLineElectroOpticalIntercept
            | BearingLineJammer
            | BearingLineRadioDirectionFinder
            | NavigationalRhumbLine
            | Boundary
            | Cover
            | Guard
            | Screen
            | Delay
            | Withdraw
            | WithdrawUnderPressure
            | Disengage
            | Retirement
            | ForwardPassageOfLines
            | RearwardPassageOfLines
            | LinearTarget
            | LinearSmokeTarget
            | FinalProtectiveFire
    )
}

fn normalized_base(name: Name, base: &Geom) -> Geom {
    let Geom::LineString(coords) = base else {
        return base.clone();
    };
    let coords = normalize_drawn_base(name, coords);
    let canonical = if uses_drawn_anchors(name) {
        drawn_anchor_frame(name, &coords).and_then(|frame| drawn_anchors(name, &frame))
    } else {
        None
    };
    Geom::LineString(canonical.unwrap_or(coords))
}

fn unwrapped(base: &Geom) -> Geom {
    let crosses = |line: &Line| {
        line.windows(2)
            .any(|pair| (pair[1][0] - pair[0][0]).abs() > 180.0)
    };
    let unwrap = |line: &Line| {
        let mut previous = line.first().map_or(0.0, |point| point[0]);
        line.iter()
            .map(|&[lon, lat]| {
                previous = previous + ((((lon - previous) % 360.0) + 540.0) % 360.0) - 180.0;
                [previous, lat]
            })
            .collect::<Line>()
    };
    match base {
        Geom::LineString(line) if crosses(line) => Geom::LineString(unwrap(line)),
        Geom::Polygon(rings) if rings.iter().any(crosses) => {
            Geom::Polygon(rings.iter().map(unwrap).collect())
        }
        other => other.clone(),
    }
}

fn acceptable(name: Name, base: &Geom, props: &Props) -> bool {
    let positions = base.positions();
    let shaped = match (name.base_kind(), base) {
        (BaseKind::Point, Geom::Point(_)) => true,
        (BaseKind::Line, Geom::LineString(line)) => !line.is_empty(),
        (kind, Geom::Polygon(rings)) if kind == BaseKind::Polygon || is_rectangular(name) => {
            !rings.is_empty()
                && rings.iter().all(|ring| ring.len() >= 4)
                && positions.iter().any(|point| *point != positions[0])
        }
        _ => false,
    };
    let valid = |value: Option<f64>| value.is_none_or(|value| value.is_finite() && value > 0.0);
    shaped
        && positions
            .iter()
            .all(|[lon, lat]| lon.is_finite() && lat.is_finite() && lat.abs() <= 90.0)
        && [
            props.radius,
            props.width,
            props.length,
            props.decoration_size,
        ]
        .into_iter()
        .all(valid)
        && props.rotation.is_none_or(f64::is_finite)
}

fn outer_ring_of(geometry: &Geom) -> Option<Line> {
    let first = match geometry {
        Geom::Polygon(rings) => return rings.first().cloned(),
        Geom::MultiPolygon(polygons) => return polygons.first()?.first().cloned(),
        Geom::MultiLineString(lines) => lines.first()?,
        Geom::LineString(line) => line,
        _ => return None,
    };
    if first.len() < 4 {
        return None;
    }
    let (a, b) = (first[0], first[first.len() - 1]);
    ((a[0] - b[0]).abs() < 1.0 && (a[1] - b[1]).abs() < 1.0).then(|| first.clone())
}

fn projected(geometry: &Geom) -> Geom {
    geometry.map(&lon_lat_to_mercator)
}

pub fn build(
    name: Name,
    base: &Geom,
    own: &Props,
    drawing_resolution: Option<f64>,
) -> Option<Painted> {
    if !base.is_finite() || base.positions().is_empty() {
        return None;
    }
    let base = normalized_base(name, base);
    let sizing = drawing_resolution
        .map(|resolution| ground_length(resolution, first_latitude(&base)))
        .filter(|&resolution| resolution != 0.0);
    let props = merged_props(name, &base, own, sizing);
    if !acceptable(name, &base, &props) {
        return None;
    }
    let options = Options::from_props(&props);
    if name.base_kind() == BaseKind::Point && !options.size.is_some_and(f64::is_finite) {
        return None;
    }
    let (graphic, labels) = generated(name, &base, &options)?;
    if !graphic.is_finite() || !labels.is_finite() {
        return None;
    }
    let graphic = projected(&graphic);
    let labels = projected(&labels);
    let outer = outer_ring_of(&graphic);
    let shared = Feature {
        name,
        geometry: graphic.clone(),
        graphic_size: match props.width {
            Some(width) if is_corridor(name) && width != 0.0 => Some(width / 2.0),
            _ => props.radius,
        },
        drawing_resolution,
        graphic_center: base.as_point().map(lon_lat_to_mercator),
        graphic_label_point: match &labels {
            Geom::Point(point) => Some(*point),
            Geom::MultiPoint(points) => points.first().copied(),
            _ => None,
        },
        bounds: Bounds::of(&graphic),
        ring: outer_ring_of(&projected(&base)).or_else(|| outer.clone()),
        label_segment: None,
        range_fan_sector: name == Name::WeaponSensorRangeFanSector,
        range_fan_bands: if is_range_fan(name) {
            resolve_range_fan_bands(name, &options)
        } else {
            Vec::new()
        },
        props: for_standard(name, props.clone()),
    };
    let top_edge = outer
        .filter(|ring| name == Name::GroupOrSeriesOfTargets && ring.len() >= 2)
        .map(|ring| {
            let i = topmost_segment_index(&ring);
            [ring[i], ring[i + 1]]
        });
    let label = has_label_painter(name).then(|| Feature {
        geometry: match top_edge {
            Some([a, b]) => Geom::Point(lerp(a, b, 0.5)),
            None => labels,
        },
        label_segment: top_edge,
        ..shared.clone()
    });
    Some(Painted {
        props,
        graphic: shared,
        label,
    })
}

fn for_standard(name: Name, mut props: Props) -> Props {
    if matches!(name, Name::CounterattackByFire | Name::SafeLaneOrGap) {
        props.designation = None;
    }
    if name == Name::SafeLaneOrGap {
        props.width = None;
    }
    props
}

fn generated(name: Name, base: &Geom, options: &Options) -> Option<(Geom, Geom)> {
    let continuous = unwrapped(base);
    let Geom::LineString(coords) = &continuous else {
        return registry::generate(name, &continuous, options).ok();
    };
    let drawn = Geom::LineString(generator_order(name, axis_of(name, coords)));
    let mut options = options.clone();
    if carries_width_point_in_base(name)
        && let Some(half) = half_width_from_base(name, coords).filter(|&half| half > 0.0)
    {
        options.radius = Some(half);
    }
    registry::generate(name, &drawn, &options).ok()
}

fn show_as_planned(graphic: &Feature, paints: &mut [Paint]) {
    let Some(planned) = planned_dash(graphic.name) else {
        return;
    };
    let count = if planned.first_only { 1 } else { paints.len() };
    let middle_stays_solid = graphic.name == Name::FollowAndAssume;
    for (i, paint) in paints.iter_mut().take(count).enumerate() {
        if middle_stays_solid && i == 1 {
            continue;
        }
        if let Some(stroke) = &mut paint.stroke
            && !stroke.always_solid
        {
            stroke.dash_px = Some(planned.dash_px.to_vec());
            if hatched_when_planned(graphic.name) {
                paint.fill = Some(hatched_fill(stroke.color, 8.0, 1.0, false));
            }
        }
    }
}

pub fn paint(painted: &Painted, context: &Context) -> Vec<Paint> {
    let finished = |paints: Vec<Paint>| {
        with_fitted_dashes(
            with_unobscured_names(with_legible_text(paints), context),
            context,
        )
    };
    let mut drawn = registry::paint_graphic(&painted.graphic, context);
    if painted.props.planned {
        show_as_planned(&painted.graphic, &mut drawn);
    }
    let mut paints = finished(drawn);
    if let Some(label) = &painted.label {
        paints.extend(finished(registry::paint_label(label, context)));
    }
    paints.retain(|paint| {
        paint
            .text
            .as_ref()
            .is_none_or(|text| !text.text.trim().is_empty())
            || paint.stroke.is_some()
            || paint.fill.is_some()
            || paint.circle.is_some()
    });
    paints.sort_by(|a, b| {
        a.z_index
            .unwrap_or(0.0)
            .total_cmp(&b.z_index.unwrap_or(0.0))
    });
    paints
}

pub fn render(name: Name, base: &Geom, own: &Props, resolution: f64) -> Option<Vec<Paint>> {
    let context = Context {
        resolution,
        arrowhead_resolution: resolution,
    };
    render_built(name, base, own, resolution, &context).map(|(_, paints)| paints)
}

pub fn render_built(
    name: Name,
    base: &Geom,
    own: &Props,
    drawing_resolution: f64,
    context: &Context,
) -> Option<(Painted, Vec<Paint>)> {
    let usable = |value: f64| value.is_finite() && value > 0.0;
    if ![
        drawing_resolution,
        context.resolution,
        context.arrowhead_resolution,
    ]
    .into_iter()
    .all(usable)
    {
        return None;
    }
    let described = build(name, base, own, None)?;
    let filed = Props {
        width: own.width.or(described.props.width),
        ..own.clone()
    };
    let painted = build(name, base, &filed, Some(drawing_resolution))?;
    let paints = paint(&painted, context);
    Some((painted, paints))
}
